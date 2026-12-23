//! What several unit tests need.

use crate::book::Book;
use crate::device::{DeviceKeys, DeviceKind};
use crate::rng::system_rng;

/// A new network with a single device.
pub(crate) fn network() -> (DeviceKeys, Book) {
    let mut rng = system_rng().unwrap();
    let keys = DeviceKeys::generate(&mut rng);
    let record = keys.record(DeviceKind::Laptop, "Laptop").unwrap();
    let (book, _) = Book::create(&mut rng, &keys, record, None, 0).unwrap();
    (keys, book)
}
