//! The device book between several devices: what must work, and what must be refused.

#![cfg(test)]

use navette_core::book::{Book, Entry, GroupSecret, GroupSecrets, Inserted, Operation, Relay, Restart, Signer, State};
use navette_core::device::{DeviceKeys, DeviceKind, DeviceRecord};
use navette_core::id::DeviceId;
use navette_core::recovery::{RecoveryKeys, RecoveryWords};
use navette_core::relay_url::RelayUrl;
use navette_core::rng::system_rng;
use navette_core::{Error, Result};
use proptest::prelude::*;

/// A device with what it knows.
struct Device {
    keys: DeviceKeys,
    book: Book,
    secrets: GroupSecrets,
}

fn new_keys() -> DeviceKeys {
    DeviceKeys::generate(&mut system_rng().unwrap())
}

fn record(keys: &DeviceKeys, name: &str) -> DeviceRecord {
    keys.record(DeviceKind::Phone, name).unwrap()
}

fn relay() -> Relay {
    Relay { url: RelayUrl::parse("relay.example").unwrap(), retention_hours: 24 }
}

fn recovery(seed: u8) -> RecoveryKeys {
    RecoveryWords::from_entropy([seed; 16]).keys().unwrap()
}

/// The devices of a new network, paired one after the other by the first one.
fn devices<const N: usize>(recovery: Option<&RecoveryKeys>) -> [Device; N] {
    let mut rng = system_rng().unwrap();
    let keys: [DeviceKeys; N] = std::array::from_fn(|_| new_keys());
    let (mut book, mut secrets) = Book::create(&mut rng, &keys[0], record(&keys[0], "first"), recovery, 1).unwrap();
    for other in &keys[1..] {
        book.append(Signer::Device(&keys[0]), Operation::Add(record(other, "other")), 2).unwrap();
    }
    if book.state().needs_new_group_secret() {
        book.renew_group_secret(&mut rng, &mut secrets, Signer::Device(&keys[0]), 3).unwrap();
    }
    keys.map(|keys| Device { keys, book: book.clone(), secrets: secrets.clone() })
}

impl Device {
    fn id(&self) -> DeviceId {
        self.keys.device_id()
    }

    fn state(&self) -> &State {
        self.book.state()
    }

    fn append(&mut self, operation: Operation) -> Result<Entry> {
        self.book.append(Signer::Device(&self.keys), operation, 10)
    }

    fn renew(&mut self) -> Entry {
        let signer = Signer::Device(&self.keys);
        self.book.renew_group_secret(&mut system_rng().unwrap(), &mut self.secrets, signer, 11).unwrap()
    }

    /// Receives what this device is missing.
    fn catch_up(&mut self, other: &Device) {
        let missing: Vec<Entry> = other.book.missing_for(&self.book.heads()).into_iter().cloned().collect();
        self.book.insert_all(missing).unwrap();
        self.secrets.learn(&self.book, &self.keys);
    }
}

fn sync(a: &mut Device, b: &mut Device) {
    a.catch_up(b);
    b.catch_up(a);
    assert_eq!(a.book.head(), b.book.head());
    assert_eq!(a.state(), b.state());
}

#[test]
fn changes_made_apart_come_together() {
    let [mut a, mut b] = devices(Some(&recovery(1)));
    a.append(Operation::Rename(b.id(), "Phone".to_owned())).unwrap();
    a.append(Operation::SetRelay(Some(relay()))).unwrap();
    b.append(Operation::SetRules([(a.id(), b.id())].into())).unwrap();
    assert_ne!(a.book.head(), b.book.head());
    sync(&mut a, &mut b);
    let state = a.state();
    assert_eq!(state.active_device(b.id()).unwrap().name(), Some("Phone"));
    assert_eq!(state.relay(), Some(&relay()));
    assert!(!state.shares_clipboard(a.id(), b.id()) && state.shares_clipboard(b.id(), a.id()));
}

#[test]
fn entries_wait_for_their_parents() {
    let [mut a, mut b] = devices(None);
    let first = a.append(Operation::Rename(b.id(), "1".to_owned())).unwrap();
    let second = a.append(Operation::Rename(b.id(), "2".to_owned())).unwrap();
    assert_eq!(b.book.insert(second.clone()).unwrap(), Inserted::Waiting);
    assert_eq!(b.book.insert(second).unwrap(), Inserted::Known);
    assert_eq!(b.book.insert(first).unwrap(), Inserted::Added);
    assert_eq!(b.state().active_device(b.id()).unwrap().name(), Some("2"));
    assert_eq!(a.book.head(), b.book.head());
}

#[test]
fn a_removed_device_does_not_learn_the_next_secret() {
    let [mut a, mut b, mut thief] = devices(Some(&recovery(1)));
    assert!(!a.state().needs_new_group_secret());
    a.append(Operation::Remove(thief.id())).unwrap();
    assert!(a.state().needs_new_group_secret());
    a.renew();
    assert!(!a.state().needs_new_group_secret());
    b.catch_up(&a);
    let (id, secret) = a.secrets.current(a.state()).unwrap();
    assert_eq!(b.secrets.current(b.state()).unwrap().1.as_bytes(), secret.as_bytes());

    // The thief can still read the old entries, not the new ones.
    let renamed = b.append(Operation::Rename(b.id(), "secret name".to_owned())).unwrap();
    let sealed = b.secrets.seal_entry(&mut system_rng().unwrap(), &b.book, &renamed).unwrap();
    assert!(!sealed.windows(11).any(|bytes| bytes == b"secret name"));
    assert_eq!(a.secrets.open_entry(a.book.network_id(), &sealed).unwrap(), renamed);
    let network_id = thief.book.network_id();
    thief.book.insert_all(b.book.entries().cloned().collect::<Vec<_>>()).unwrap();
    thief.secrets.learn(&b.book, &thief.keys);
    assert!(matches!(thief.secrets.open_entry(network_id, &sealed), Err(Error::NoReceiveKey)));
    // Claiming another secret for the same bytes does not work either.
    let guess = thief.secrets.iter().last().unwrap().1.as_bytes().clone();
    thief.secrets.insert(id, GroupSecret::from_bytes(guess));
    assert!(matches!(thief.secrets.open_entry(network_id, &sealed), Err(Error::Decryption)));
}

/// Two devices replace the secret at the same time, one of them before it knows about the removal.
#[test]
fn a_secret_that_a_removed_device_knows_is_replaced_again() {
    let [mut a, mut b, thief] = devices(None);
    a.append(Operation::Remove(thief.id())).unwrap();
    a.renew();
    for _ in 0..3 {
        b.renew(); // later in the order than the one of `a`, and sealed for the thief too
    }
    sync(&mut a, &mut b);
    assert!(a.state().needs_new_group_secret());
    b.renew();
    sync(&mut a, &mut b);
    assert!(!a.state().needs_new_group_secret());
    assert!(a.secrets.current(a.state()).is_some());
}

#[test]
fn useless_or_forbidden_changes_are_refused_at_once() {
    let [mut a, mut b] = devices(None);
    let stranger = new_keys();
    let rename = |device| Operation::Rename(device, "x".to_owned());
    for operation in [
        Operation::Add(record(&b.keys, "again")),
        Operation::Remove(stranger.device_id()),
        rename(stranger.device_id()),
        Operation::SetRelay(Some(relay())), // a local network has no recovery key
        Operation::SetMinimumSuite(1),
        Operation::SetMinimumSuite(2),
        Operation::Unknown { code: 99, body: Vec::new() },
    ] {
        assert!(matches!(a.append(operation.clone()), Err(Error::NotAllowed)), "{operation:?}");
    }
    assert!(a.append(Operation::Rename(b.id(), String::new())).is_err());
    a.append(Operation::Remove(b.id())).unwrap();
    assert!(matches!(a.append(Operation::Add(record(&b.keys, "back"))), Err(Error::NotAllowed)));
    b.catch_up(&a);
    assert!(matches!(b.append(rename(b.id())), Err(Error::NotAllowed)));
    let words = recovery(1);
    let removal = Operation::Remove(b.id());
    assert!(matches!(a.book.append(Signer::Recovery(&words), removal, 5), Err(Error::InvalidWords)));
}

#[test]
fn entries_from_outside_are_refused() {
    let [mut a, mut b] = devices(None);
    let [mut c] = devices(None);
    let foreign = c.append(Operation::Rename(c.id(), "x".to_owned())).unwrap();
    assert!(matches!(a.book.insert(foreign), Err(Error::WrongNetwork)));
    let entry = b.append(Operation::Rename(b.id(), "abcdef".to_owned())).unwrap();
    let at = entry.encoded().windows(6).position(|bytes| bytes == b"abcdef").unwrap();
    let mut changed = entry.encoded().to_vec();
    changed[at] = b'x';
    assert!(matches!(a.book.insert(Entry::decode(&changed).unwrap()), Err(Error::BadSignature)));
    let genesis = b.book.entries().next().unwrap();
    assert!(Book::from_entries(&[entry]).is_err());
    assert_eq!(a.book.insert(genesis.clone()).unwrap(), Inserted::Known);
    assert!(a.book.insert(c.book.entries().next().unwrap().clone()).is_err());
}

#[test]
fn the_recovery_words_take_the_network_back_from_a_thief() {
    let words = recovery(1);
    let [mut a, mut b, mut thief] = devices(Some(&words));
    thief.append(Operation::Remove(a.id())).unwrap();
    thief.append(Operation::Remove(b.id())).unwrap();
    a.catch_up(&thief);
    assert_eq!(a.state().active().len(), 1);

    let devices = [record(&a.keys, "a"), record(&b.keys, "b")];
    let new = recovery(2);
    let id = a.id();
    let restart = || Restart { device: id, devices: &devices, new_recovery: Some(&new), relay: Some(relay()) };
    let mut rng = system_rng().unwrap();
    assert!(matches!(a.book.reset(&mut rng, &mut a.secrets, &new, restart(), 20), Err(Error::InvalidWords)));
    let reset = a.book.reset(&mut rng, &mut a.secrets, &words, restart(), 20).unwrap();
    assert!(reset.travels_in_clear() && !reset.encoded().windows(5).any(|bytes| bytes == b"other"));
    b.catch_up(&a);
    for state in [a.state(), b.state()] {
        assert_eq!(state.active().len(), 2);
        assert!(state.active_device(thief.id()).is_none());
        assert_eq!(state.recovery().unwrap().generation, 1);
        assert!(!state.needs_new_group_secret());
    }
    assert!(b.secrets.current(b.state()).is_some());
    // The old words have no power anymore, and the thief neither.
    let removal = Operation::Remove(b.id());
    assert!(matches!(a.book.append(Signer::Recovery(&words), removal, 21), Err(Error::InvalidWords)));
    thief.append(Operation::Rename(thief.id(), "still here".to_owned())).unwrap();
    a.catch_up(&thief);
    assert!(a.state().active_device(thief.id()).is_none());
}

#[test]
fn two_different_keys_for_one_generation_freeze_the_network() {
    let words = recovery(1);
    let [mut a, mut b] = devices(Some(&words));
    for (device, new) in [(&mut a, recovery(2)), (&mut b, recovery(3))] {
        let list = [record(&device.keys, "x")];
        let restart = Restart { device: device.id(), devices: &list, new_recovery: Some(&new), relay: None };
        device.book.reset(&mut system_rng().unwrap(), &mut device.secrets, &words, restart, 20).unwrap();
    }
    a.catch_up(&b);
    assert!(a.state().is_frozen() && a.state().active().len() == 0);
    assert!(matches!(a.append(Operation::Rename(a.id(), "x".to_owned())), Err(Error::Frozen)));
}

/// Every device is lost: a new one reads the book kept by the relay with the words.
#[test]
fn the_words_open_the_stored_book() {
    let words = recovery(1);
    let [mut a, b] = devices(Some(&words));
    a.append(Operation::Remove(b.id())).unwrap();
    a.renew();
    a.append(Operation::Rename(a.id(), "Laptop".to_owned())).unwrap();
    let mut rng = system_rng().unwrap();
    let stored: Vec<_> =
        a.book.entries().map(|entry| a.secrets.seal_entry(&mut rng, &a.book, entry).unwrap()).collect();
    let in_clear: Vec<_> = a.book.entries().filter(|entry| entry.travels_in_clear()).cloned().collect();

    // Only the entries that travel in clear give the secret.
    let mut secrets = GroupSecrets::new();
    assert_eq!(secrets.recover_from(a.book.network_id(), &in_clear, &recovery(9)), 0);
    assert!(secrets.recover_from(a.book.network_id(), &in_clear, &words) >= 2);
    let entries: Vec<_> =
        stored.iter().map(|sealed| secrets.open_entry(a.book.network_id(), sealed).unwrap()).collect();
    let mut book = Book::from_entries(&entries).unwrap();
    assert_eq!(book.state(), a.state());
    assert_eq!(book.state().recovery().unwrap().keys, words.public());

    let new = new_keys();
    let list = [record(&new, "New phone")];
    let restart = Restart { device: new.device_id(), devices: &list, new_recovery: None, relay: Some(relay()) };
    book.reset(&mut rng, &mut secrets, &words, restart, 30).unwrap();
    book.append(Signer::Device(&new), Operation::Rename(new.device_id(), "New phone".to_owned()), 31).unwrap();
    assert_eq!(book.state().active().map(|device| device.name().unwrap()).collect::<Vec<_>>(), ["New phone"]);
}

#[test]
fn adding_a_relay_moves_to_a_new_network() {
    let [mut a, mut b] = devices(None);
    let words = recovery(1);
    a.append(Operation::Rename(b.id(), "Phone".to_owned())).unwrap();
    a.append(Operation::SetRules([(a.id(), b.id())].into())).unwrap();
    let (next, _) = a.book.with_relay(&mut system_rng().unwrap(), &a.keys, &words, relay(), 50).unwrap();
    assert_ne!(next.network_id(), a.book.network_id());
    let offer = a.append(Operation::Move(next.entries().cloned().collect())).unwrap();
    b.catch_up(&a);
    assert_eq!(b.state().move_offer().map(|offer| (offer.entry, offer.author)), Some((offer.id(), a.id())));
    // Following it gives the same devices, and the new secret.
    let Operation::Move(entries) = offer.operation() else { panic!("not a move") };
    let followed = Book::from_entries(entries).unwrap();
    assert_eq!(followed.state(), next.state());
    assert_eq!(followed.state().active_device(b.id()).unwrap().name(), Some("Phone"));
    assert_eq!(followed.state().rules(), a.state().rules());
    let mut secrets = GroupSecrets::new();
    secrets.learn(&followed, &b.keys);
    assert!(secrets.current(followed.state()).is_some() && !followed.state().needs_new_group_secret());

    // A network that has a recovery key never moves.
    assert!(next.with_relay(&mut system_rng().unwrap(), &a.keys, &words, relay(), 51).is_err());
}

/// A thief offers a network with its own devices.
#[test]
fn a_move_that_changes_the_devices_has_no_effect() {
    let [mut a, thief] = devices(None);
    let accomplice = new_keys();
    let mut other = thief.book.clone();
    let signer = Signer::Device(&thief.keys);
    other.append(signer, Operation::Add(record(&accomplice, "x")), 49).unwrap();
    let mut rng = system_rng().unwrap();
    let (next, _) = other.with_relay(&mut rng, &thief.keys, &recovery(9), relay(), 50).unwrap();
    let entries: Vec<_> = next.entries().cloned().collect();
    let offer = thief.book.clone().append(signer, Operation::Move(entries), 51).unwrap();
    a.book.insert(offer).unwrap();
    assert_eq!(a.state().move_offer(), None);
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

    #[test]
    fn a_changed_entry_never_panics_and_has_one_encoding(
        which: prop::sample::Index,
        changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..4),
        cut: prop::sample::Index,
    ) {
        let words = recovery(1);
        let [mut a, b] = devices(Some(&words));
        a.append(Operation::SetRules([(a.id(), b.id())].into())).unwrap();
        a.append(Operation::SetRelay(Some(relay()))).unwrap();
        let list = [record(&a.keys, "a"), record(&b.keys, "b")];
        let restart = Restart { device: a.id(), devices: &list, new_recovery: None, relay: None };
        a.book.reset(&mut system_rng().unwrap(), &mut a.secrets, &words, restart, 20).unwrap();
        let entries: Vec<&Entry> = a.book.entries().collect();
        let mut bytes = which.get(&entries).encoded().to_vec();
        for (at, value) in &changes {
            let at = at.index(bytes.len());
            bytes[at] = *value;
        }
        if cut.index(4) == 0 {
            bytes.truncate(cut.index(bytes.len() + 1));
        }
        if let Ok(entry) = Entry::decode(&bytes) {
            prop_assert_eq!(entry.encoded(), &bytes[..]);
        }
    }
}
