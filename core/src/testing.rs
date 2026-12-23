//! What several unit tests need.

use crate::book::Book;
use crate::content::{Description, Kind};
use crate::device::{DeviceKeys, DeviceKind};
use crate::item::SealedItem;
use crate::receive_key::{ReceiveKey, epoch_at, expiry};
use crate::rng::system_rng;
use crate::sending::{Outgoing, seal};

/// A new network with a single device.
pub(crate) fn network() -> (DeviceKeys, Book) {
    let mut rng = system_rng().unwrap();
    let keys = DeviceKeys::generate(&mut rng);
    let record = keys.record(DeviceKind::Laptop, "Laptop").unwrap();
    let (book, _) = Book::create(&mut rng, &keys, record, None, 0).unwrap();
    (keys, book)
}

/// An item with this content, that a device sends to itself, and its encrypted chunks.
pub(crate) fn sealed(content: &[u8]) -> (SealedItem, Vec<Vec<u8>>) {
    let (keys, book) = network();
    let mut rng = system_rng().unwrap();
    let key = ReceiveKey::generate(&mut rng, epoch_at(0), expiry(epoch_at(0), 24));
    let recipient = key.announce(keys.identity(), book.network_id()).unwrap().verify(&book).unwrap();
    let outgoing = Outgoing {
        sender: keys.identity(),
        network_id: book.network_id(),
        book_head: book.head(),
        created_at: 0,
        recipients: &[recipient],
        description: &Description::new(Kind::Text),
    };
    let mut chunks = Vec::new();
    let mut source = content;
    let length = u64::try_from(content.len()).unwrap();
    let item = seal(&mut rng, &outgoing, length, &mut source, &mut |chunk| {
        chunks.push(chunk.to_vec());
        Ok(())
    });
    (item.unwrap(), chunks)
}
