//! What several unit tests need.

use crate::membership::{Membership, device_keys};
use crate::storage::Storage;
use crate::storage::testing::MemorySecrets;
use navette_core::book::{Book, Operation, Signer};
use navette_core::device::DeviceKind;
use navette_core::receive_key::EPOCH_MS;
use navette_core::rng::system_rng;
use std::path::Path;

pub(crate) const NOW: u64 = 1_000 * EPOCH_MS + 5;

/// Two devices of the same network, that know the receive keys of each other.
pub(crate) fn pair(directory: &Path) -> (Membership, Membership) {
    let storage = |name| Storage::open(Box::new(MemorySecrets::default()), directory.join(name)).unwrap();
    let (first, second) = (storage("first"), storage("second"));
    let (keys, other) = (device_keys(&first).unwrap(), device_keys(&second).unwrap());
    let record = keys.record(DeviceKind::Laptop, "Laptop").unwrap();
    let (mut book, secrets) = Book::create(&mut system_rng().unwrap(), &keys, record, None, NOW).unwrap();
    let record = other.record(DeviceKind::Phone, "Phone").unwrap();
    book.append(Signer::Device(&keys), Operation::Add(record), NOW).unwrap();
    let mut first = Membership::join(first, book.clone(), secrets.clone(), NOW).unwrap();
    let mut second = Membership::join(second, book, secrets, NOW).unwrap();
    first.receive_announcements(second.own_announcements().unwrap()).unwrap();
    second.receive_announcements(first.own_announcements().unwrap()).unwrap();
    (first, second)
}
