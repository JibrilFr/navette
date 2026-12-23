//! Attacks on the device book, with real keys and signatures. An independent review found each of them against an
//! earlier version of the rules.

use super::*;
use crate::device::DeviceKind;
use crate::recovery::RecoveryWords;
use crate::rng::system_rng;
use zeroize::Zeroizing;

pub(super) fn keys(seed: u8) -> DeviceKeys {
    DeviceKeys::from_secrets(&[seed; 32], Zeroizing::new([seed; 32]), Zeroizing::new([seed ^ 0x77; 32]))
}

pub(super) fn record(keys: &DeviceKeys) -> DeviceRecord {
    keys.record(DeviceKind::Phone, "device").unwrap()
}

pub(super) fn words(seed: u8) -> RecoveryKeys {
    RecoveryWords::from_entropy([seed; 16]).keys().unwrap()
}

pub(super) fn create(first: &DeviceKeys, recovery: Option<&RecoveryKeys>) -> (Book, GroupSecrets) {
    Book::create(&mut system_rng().unwrap(), first, record(first), recovery, 1).unwrap()
}

/// Signs an entry after any entries, without the checks that an honest device makes first.
pub(super) fn forge(
    book: &Book,
    parents: &[EntryId],
    signer: Signer<'_>,
    operation: Operation,
    created_at: u64,
) -> Entry {
    let mut parents = parents.to_vec();
    parents.sort_unstable();
    let lamport = 1 + parents.iter().map(|id| book.entry(*id).unwrap().body.lamport).max().unwrap();
    let (author, key) = match signer {
        Signer::Device(keys) => (Author::Device(keys.device_id()), keys.identity()),
        Signer::Recovery(keys) => (Author::Recovery, keys.signing_key()),
    };
    let network_id = Some(book.network_id());
    Entry::sign(Body { network_id, parents, author, lamport, created_at, operation }, key)
}

pub(super) fn add(book: &mut Book, author: &DeviceKeys, device: &DeviceKeys) {
    book.append(Signer::Device(author), Operation::Add(record(device)), 2).unwrap();
}

pub(super) fn remove(book: &mut Book, author: &DeviceKeys, device: &DeviceKeys) {
    book.append(Signer::Device(author), Operation::Remove(device.device_id()), 3).unwrap();
}

pub(super) fn is_active(book: &Book, device: &DeviceKeys) -> bool {
    book.state().active_device(device.device_id()).is_some()
}

#[test]
fn the_old_words_cannot_take_the_network_after_their_replacement() {
    let mut rng = system_rng().unwrap();
    let (owner, thief, old, new) = (keys(1), keys(2), words(1), words(2));
    let (mut book, mut secrets) = create(&owner, Some(&old));
    let mut tip = book.heads();
    let devices = [record(&owner)];
    let restart = Restart { device: owner.device_id(), devices: &devices, new_recovery: Some(&new), relay: None };
    book.reset(&mut rng, &mut secrets, &old, restart, 5).unwrap();
    assert!(is_active(&book, &owner) && !book.state().is_frozen());

    // The thief knows the old words and the new public keys. It makes its reset come last in the common order.
    for number in 0..5 {
        let rename = Operation::Rename(owner.device_id(), format!("{number}"));
        let entry = forge(&book, &tip, Signer::Recovery(&old), rename, 6);
        tip = vec![entry.id()];
        book.insert(entry).unwrap();
    }
    let lamport = 1 + book.entry(tip[0]).unwrap().body.lamport;
    let devices = vec![record(&thief).without_name()];
    let place = (book.network_id(), Author::Recovery, lamport);
    let secret = GroupSecret::generate(&mut rng);
    let reset = Reset {
        generation: 1,
        recovery: new.public(),
        group_secret: secret::seal(&mut rng, &secret, place, devices.iter(), Some(new.public())).unwrap(),
        devices,
        relay: None,
        rules: Rules::new(),
        minimum_suite: SUITE_1,
    };
    let entry = forge(&book, &tip, Signer::Recovery(&old), Operation::Reset(reset), 7);
    book.insert(entry).unwrap();
    assert!(book.state().is_frozen() && !is_active(&book, &thief));
}

#[test]
fn nobody_can_give_other_keys_to_a_device() {
    let (owner, thief, honest) = (keys(1), keys(2), keys(3));
    let (mut book, _) = create(&owner, None);
    add(&mut book, &owner, &thief);
    let mut false_record = record(&honest);
    false_record.wrap = record(&thief).wrap;
    let entry = forge(&book, &book.heads(), Signer::Device(&thief), Operation::Add(false_record), 3);
    assert!(matches!(Entry::decode(entry.encoded()), Err(Error::BadSignature)));
}

#[test]
fn a_secret_made_by_a_removed_device_is_replaced_even_if_it_hid_that_it_knows_it() {
    let mut rng = system_rng().unwrap();
    let (owner, honest, thief, recovery) = (keys(1), keys(2), keys(3), words(1));
    let (mut book, mut secrets) = create(&owner, Some(&recovery));
    add(&mut book, &owner, &honest);
    add(&mut book, &owner, &thief);
    let parents = book.heads();
    let lamport = 1 + book.entry(parents[0]).unwrap().body.lamport;
    let place = (book.network_id(), Author::Device(thief.device_id()), lamport);
    let known = GroupSecret::generate(&mut rng);
    let devices = [record(&owner), record(&honest)];
    let sealed = secret::seal(&mut rng, &known, place, devices.iter(), Some(recovery.public())).unwrap();
    book.insert(forge(&book, &parents, Signer::Device(&thief), Operation::NewGroupSecret(sealed), 3)).unwrap();
    remove(&mut book, &owner, &thief);
    secrets.learn(&book, &owner);
    assert!(book.state().needs_new_group_secret());
    let refused = secrets.seal_entry(&mut rng, &book, book.entries().next().unwrap());
    assert!(matches!(refused, Err(Error::StaleGroupSecret)));
    book.renew_group_secret(&mut rng, &mut secrets, Signer::Device(&owner), 10).unwrap();
    assert!(!book.state().needs_new_group_secret());
    assert!(secrets.current(book.state()).unwrap().1.as_bytes() != known.as_bytes());
}

#[test]
fn a_removed_device_cannot_force_endless_renewals() {
    let mut rng = system_rng().unwrap();
    let (owner, thief, recovery) = (keys(1), keys(2), words(1));
    let (mut book, mut secrets) = create(&owner, Some(&recovery));
    add(&mut book, &owner, &thief);
    remove(&mut book, &owner, &thief);
    let renewal = book.renew_group_secret(&mut rng, &mut secrets, Signer::Device(&owner), 10).unwrap();
    let again = Operation::Add(record(&thief));
    book.insert(forge(&book, &[renewal.id()], Signer::Device(&thief), again, 11)).unwrap();
    assert!(!book.state().needs_new_group_secret());
}

/// A thief added before other devices pretends that it had removed the first device before it added them.
#[test]
fn devices_lost_by_a_backdated_removal_are_shown_and_can_be_kept() {
    let (owner, thief, honest, recovery) = (keys(1), keys(2), keys(3), words(1));
    for is_contested in [false, true] {
        let (mut book, _) = create(&owner, Some(&recovery));
        add(&mut book, &owner, &thief);
        let before = book.heads();
        add(&mut book, &owner, &honest);
        if is_contested {
            remove(&mut book, &owner, &thief);
        }
        let removal = Operation::Remove(owner.device_id());
        book.insert(forge(&book, &before, Signer::Device(&thief), removal, 9)).unwrap();
        if is_contested {
            let paused: Vec<_> = book.state().paused().map(DeviceRecord::device_id).collect();
            assert_eq!(paused.len(), 3);
        } else {
            let unrelated: Vec<_> = book.state().unrelated().map(DeviceRecord::device_id).collect();
            assert_eq!(unrelated, [honest.device_id()]);
        }
        // The recovery key puts everything right.
        let by_recovery = Signer::Recovery(&recovery);
        book.append(by_recovery, Operation::Remove(thief.device_id()), 10).unwrap();
        for device in [&owner, &honest] {
            if !is_active(&book, device) {
                book.append(by_recovery, Operation::Add(record(device)), 11).unwrap();
            }
        }
        assert!(is_active(&book, &owner) && is_active(&book, &honest) && !is_active(&book, &thief));
        assert_eq!(book.state().conflicts().len(), 0);
    }
}

/// Every device that can act is visible, so it can be removed, however many a thief adds.
#[test]
fn there_is_no_invisible_device() {
    let (owner, honest, thief) = (keys(1), keys(2), keys(3));
    let (mut book, mut secrets) = create(&owner, None);
    add(&mut book, &owner, &honest);
    add(&mut book, &owner, &thief);
    let accomplices: Vec<_> = (10..50).map(keys).collect();
    for accomplice in &accomplices {
        let entry = forge(&book, &book.heads(), Signer::Device(&thief), Operation::Add(record(accomplice)), 3);
        book.insert(entry).unwrap();
    }
    assert!(accomplices.iter().all(|accomplice| is_active(&book, accomplice)));
    // The network still works meanwhile, but no honest device can be added.
    let mut rng = system_rng().unwrap();
    book.renew_group_secret(&mut rng, &mut secrets, Signer::Device(&owner), 4).unwrap();
    assert!(book.append(Signer::Device(&owner), Operation::Add(record(&keys(60))), 4).is_err());
    for device in accomplices.iter().chain([&thief]) {
        remove(&mut book, &honest, device);
    }
    assert_eq!(book.state().active().len(), 2);
}

/// Without precautions, the first of these took minutes.
#[test]
fn hostile_entries_do_not_make_the_book_slow() {
    let (owner, thief) = (keys(1), keys(3));
    let (mut book, _) = create(&owner, None);
    add(&mut book, &owner, &thief);
    let mut other = create(&thief, Some(&words(1))).0;
    while other.entries().len() < 35 {
        let name = Operation::Rename(thief.device_id(), format!("{}", other.entries().len()));
        other.append(Signer::Device(&thief), name, 2).unwrap();
    }
    let offered: Vec<Entry> = other.entries().cloned().collect();
    for number in 0..2_000 {
        let operation = match number {
            0..20 => Operation::Move(offered.clone()),
            _ => Operation::Remove(thief.device_id()),
        };
        let entry = forge(&book, &book.heads(), Signer::Device(&thief), operation, number);
        book.insert_one(entry).unwrap();
    }
    let start = std::time::Instant::now();
    let state = state::compute(book.graph.nodes());
    assert!(state.active_device(owner.device_id()).is_some());
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

#[test]
fn unsigned_entries_cannot_fill_the_waiting_list() {
    let owner = keys(1);
    let (mut book, _) = create(&owner, None);
    let mut other = book.clone();
    let [first, second] = ["first", "second"].map(|name| {
        let rename = Operation::Rename(owner.device_id(), name.to_owned());
        other.append(Signer::Device(&owner), rename, 2).unwrap()
    });
    let unsigned = (0..1_100).map(|created_at| {
        let parents = vec![EntryId([9; 32])];
        let network_id = Some(book.network_id());
        let operation = Operation::SetRelay(None);
        Entry::new(Body { network_id, parents, author: Author::Recovery, lamport: 5, created_at, operation }, [0; 64])
    });
    let unsigned: Vec<_> = unsigned.collect();
    book.insert_all(unsigned).unwrap();
    book.insert_all([second, first]).unwrap();
    assert_eq!(book.state().active_device(owner.device_id()).unwrap().name(), Some("second"));
}

/// One bad entry does not hide the good ones that come with it.
#[test]
fn a_bad_entry_does_not_stop_the_others() {
    let owner = keys(1);
    let (mut book, _) = create(&owner, None);
    let bad = forge(&book, &book.heads(), Signer::Device(&keys(9)), Operation::SetRelay(None), 2);
    let good = forge(&book, &book.heads(), Signer::Device(&owner), Operation::Rename(owner.device_id(), "x".into()), 2);
    assert!(book.insert_all([bad, good]).is_err());
    assert_eq!(book.state().active_device(owner.device_id()).unwrap().name(), Some("x"));
}
