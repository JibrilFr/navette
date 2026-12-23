//! Whatever the network sends, decoding never panics, and what is accepted has exactly one encoding.
#![no_main]

use libfuzzer_sys::fuzz_target;
use navette_core::ack::Ack;
use navette_core::book::{Book, Entry};
use navette_core::invitation::Invitation;
use navette_core::item::SealedItem;
use navette_core::message::Message;
use navette_core::receive_key::Announcement;
use navette_core::recovery::RecoveryWords;
use navette_core::relay_url::RelayUrl;
use navette_core::replay::ReplayGuard;

fuzz_target!(|bytes: &[u8]| {
    if let Ok(item) = SealedItem::decode(bytes) {
        assert_eq!(item.encode(), bytes);
    }
    if let Ok(ack) = Ack::decode(bytes) {
        assert_eq!(ack.encode(), bytes);
    }
    if let Ok(announcement) = Announcement::decode(bytes) {
        assert_eq!(announcement.encode(), bytes);
    }
    if let Ok(guard) = ReplayGuard::decode(bytes) {
        assert_eq!(guard.encode(), bytes);
    }
    if let Ok(entry) = Entry::decode(bytes) {
        assert_eq!(entry.encoded(), bytes);
        let _ = Book::from_entries(&[entry]);
    }
    if let Ok(Some(message)) = Message::decode(bytes) {
        // A later version can add something, which is ignored.
        assert_eq!(Message::decode(&message.encode()).unwrap(), Some(message));
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        let _ = RecoveryWords::parse(text);
        let _ = Invitation::from_code(text);
        if let Ok(invitation) = Invitation::from_link(text) {
            assert_eq!(Invitation::from_link(&invitation.to_link().unwrap()).unwrap(), invitation);
        }
        if let Ok(url) = RelayUrl::parse(text) {
            // What is normalised once stays the same.
            assert_eq!(RelayUrl::from_normalised(url.as_str()).unwrap(), url);
        }
    }
});
