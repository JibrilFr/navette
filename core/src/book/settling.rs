//! Attacks and accidents that a second independent review found, with real keys and signatures: what becomes of old
//! removals, additions and secrets once other devices leave.

use super::attacks::{add, create, forge, is_active, keys, record, remove, words};
use super::*;
use crate::device::DeviceKind;
use crate::relay_url::RelayUrl;
use crate::rng::system_rng;

fn is_unrelated(book: &Book, device: &DeviceKeys) -> bool {
    book.state().unrelated().any(|unrelated| unrelated.device_id() == device.device_id())
}

fn merge(a: &mut Book, b: &mut Book) {
    let (of_a, of_b): (Vec<Entry>, Vec<Entry>) = (a.entries().cloned().collect(), b.entries().cloned().collect());
    a.insert_all(of_b).unwrap();
    b.insert_all(of_a).unwrap();
    assert_eq!(a.state(), b.state());
}

/// `owner` removed the thieves `accomplice` and `thief`, and added `added`. The thief `thief` tried to remove `owner` in parallel. `settle` ends the
/// conflict; then `owner` is sold.
fn sell_after_a_conflict(settle: impl FnOnce(&mut Book, &DeviceKeys)) {
    let [owner, heir, thief, accomplice, added] = [1, 2, 3, 4, 5].map(keys);
    let (mut book, _) = create(&owner, Some(&words(1)));
    for device in [&heir, &accomplice, &thief] {
        add(&mut book, &owner, device);
    }
    let before = book.heads();
    add(&mut book, &owner, &added);
    remove(&mut book, &owner, &accomplice);
    remove(&mut book, &owner, &thief);
    book.insert(forge(&book, &before, Signer::Device(&thief), Operation::Remove(owner.device_id()), 3)).unwrap();
    settle(&mut book, &thief);
    assert!(
        [&owner, &heir, &added].iter().all(|device| is_active(&book, device)) && book.state().conflicts().len() == 0
    );
    remove(&mut book, &heir, &owner);
    assert!(!is_active(&book, &accomplice) && !is_active(&book, &thief) && !is_active(&book, &owner));
    assert!(is_active(&book, &added) && is_active(&book, &heir));
}

#[test]
fn selling_a_device_keeps_what_it_did_after_a_settled_conflict() {
    sell_after_a_conflict(|book, thief| remove(book, &keys(2), thief));
    sell_after_a_conflict(|book, thief| {
        book.append(Signer::Recovery(&words(1)), Operation::Remove(thief.device_id()), 4).unwrap();
    });
}

/// The thief acts after its removal: no conflict is ever shown.
#[test]
fn an_entry_without_effect_does_not_wait_for_a_sale() {
    let [owner, heir, thief, accomplice, added] = [1, 2, 3, 4, 5].map(keys);
    let (mut book, _) = create(&owner, Some(&words(1)));
    for device in [&heir, &accomplice, &thief] {
        add(&mut book, &owner, device);
    }
    remove(&mut book, &owner, &thief);
    let after = book.heads();
    remove(&mut book, &owner, &accomplice);
    add(&mut book, &owner, &added);
    book.insert(forge(&book, &after, Signer::Device(&thief), Operation::Remove(owner.device_id()), 3)).unwrap();
    assert!(book.state().conflicts().len() == 0 && book.state().active().len() == 3);
    remove(&mut book, &heir, &owner);
    assert!(!is_active(&book, &accomplice) && is_active(&book, &added));
}

#[test]
fn a_cancelled_removal_does_not_prevent_adding_a_device_again() {
    let (a, n, x, m) = (keys(1), keys(2), keys(3), keys(4));
    let (mut book, _) = create(&a, None);
    add(&mut book, &a, &n);
    add(&mut book, &a, &x);
    let mut elsewhere = book.clone();
    add(&mut elsewhere, &n, &m);
    // The thief `x` removes `m`, while `a` removes `x` and `n`, without having seen `m`.
    let theft = Operation::Remove(m.device_id());
    elsewhere.insert(forge(&elsewhere, &elsewhere.heads(), Signer::Device(&x), theft, 3)).unwrap();
    remove(&mut book, &a, &x);
    remove(&mut book, &a, &n);
    merge(&mut book, &mut elsewhere);
    assert!(is_unrelated(&book, &m));
    add(&mut book, &a, &m);
    assert!(is_active(&book, &m));
}

#[test]
fn a_removal_of_a_stranger_does_not_hide_it() {
    let (a, h, t, m) = (keys(1), keys(2), keys(3), keys(4));
    let (mut book, _) = create(&a, None);
    add(&mut book, &a, &h);
    add(&mut book, &a, &t);
    let before = book.heads();
    add(&mut book, &a, &m);
    book.insert(forge(&book, &before, Signer::Device(&t), Operation::Remove(m.device_id()), 3)).unwrap();
    assert!(is_active(&book, &m));
    book.insert(forge(&book, &before, Signer::Device(&t), Operation::Remove(a.device_id()), 3)).unwrap();
    assert!(is_unrelated(&book, &m));
}

#[test]
fn thousands_of_parallel_entries_do_not_prevent_publishing() {
    let mut rng = system_rng().unwrap();
    let (a, t, w) = (keys(1), keys(3), words(1));
    let (mut book, mut secrets) = create(&a, Some(&w));
    add(&mut book, &a, &t);
    let before = book.heads();
    let spam = |number| forge(&book, &before, Signer::Device(&t), Operation::SetRelay(None), number);
    let spam: Vec<Entry> = (0..2_000).map(spam).collect();
    book.insert_all(spam).unwrap();

    let heads = book.heads();
    let mut by_device = book.clone();
    remove(&mut by_device, &a, &t);
    by_device.renew_group_secret(&mut rng, &mut secrets.clone(), Signer::Device(&a), 4).unwrap();
    assert!(!is_active(&by_device, &t) && by_device.heads().len() == 1);
    let mut elsewhere = book.clone();
    let new: Vec<Entry> = by_device.missing_for(&heads).into_iter().cloned().collect();
    assert!(new.len() > 2);
    elsewhere.insert_all(new).unwrap();
    assert_eq!(elsewhere.state(), by_device.state());

    let mut by_recovery = book.clone();
    by_recovery.append(Signer::Recovery(&w), Operation::Remove(t.device_id()), 3).unwrap();
    assert!(!is_active(&by_recovery, &t));
    let restart = Restart { device: a.device_id(), devices: &[record(&a)], new_recovery: None, relay: None };
    book.reset(&mut rng, &mut secrets, &w, restart, 9).unwrap();
    assert!(is_active(&book, &a) && !is_active(&book, &t));
}

#[test]
fn a_device_added_again_without_pairing_needs_a_new_secret() {
    let mut rng = system_rng().unwrap();
    let (a, m, w) = (keys(1), keys(2), words(1));
    let (mut book, mut secrets) = create(&a, Some(&w));
    add(&mut book, &a, &m);
    remove(&mut book, &a, &m);
    book.renew_group_secret(&mut rng, &mut secrets, Signer::Device(&a), 4).unwrap();
    book.append(Signer::Recovery(&w), Operation::Add(record(&m)), 5).unwrap();
    assert!(is_active(&book, &m) && book.state().needs_new_group_secret());
    book.renew_group_secret(&mut rng, &mut secrets, Signer::Device(&a), 6).unwrap();
    let mut of_m = GroupSecrets::new();
    of_m.learn(&book, &m);
    assert!(!book.state().needs_new_group_secret() && of_m.current(book.state()).is_some());
}

/// The last secret is cancelled, and a device paired in between never had the previous one.
#[test]
fn a_cancelled_secret_leaves_nobody_behind() {
    let mut rng = system_rng().unwrap();
    let (a, b, m, x) = (keys(1), keys(2), keys(3), keys(4));
    let (mut book, mut secrets) = create(&a, Some(&words(1)));
    add(&mut book, &a, &b);
    add(&mut book, &a, &m);
    book.renew_group_secret(&mut rng, &mut secrets, Signer::Device(&a), 4).unwrap();
    let mut elsewhere = book.clone();
    book.renew_group_secret(&mut rng, &mut GroupSecrets::new(), Signer::Device(&m), 5).unwrap();
    add(&mut book, &b, &x);
    remove(&mut elsewhere, &a, &m);
    merge(&mut book, &mut elsewhere);
    assert!(is_active(&book, &x) && !is_active(&book, &m) && book.state().needs_new_group_secret());
}

#[test]
fn a_full_network_with_every_rule_can_move() {
    let a = keys(1);
    let (mut book, _) = create(&a, None);
    for seed in 2..=32 {
        let device = keys(seed).record(DeviceKind::Phone, &"\u{1F600}".repeat(64)).unwrap();
        book.append(Signer::Device(&a), Operation::Add(device), 2).unwrap();
    }
    let ids: Vec<DeviceId> = book.state().active().map(|device| device.device_id()).collect();
    let rules = ids.iter().flat_map(|from| ids.iter().map(move |to| (*from, *to))).filter(|(from, to)| from != to);
    book.append(Signer::Device(&a), Operation::SetRules(rules.collect()), 3).unwrap();
    let relay = Relay { url: RelayUrl::parse("relay.example").unwrap(), retention_hours: 24 };
    let (next, _) = book.with_relay(&mut system_rng().unwrap(), &a, &words(1), relay, 5).unwrap();
    book.append(Signer::Device(&a), Operation::Move(next.entries().cloned().collect()), 6).unwrap();
    assert!(book.state().move_offer().is_some());
}

#[test]
fn a_reset_keeps_the_device_that_makes_it() {
    let (a, b, w) = (keys(1), keys(2), words(1));
    let (mut book, mut secrets) = create(&a, Some(&w));
    let restart = Restart { device: a.device_id(), devices: &[record(&b)], new_recovery: None, relay: None };
    let result = book.reset(&mut system_rng().unwrap(), &mut secrets, &w, restart, 9);
    assert!(matches!(result, Err(Error::NotAllowed)));
}
