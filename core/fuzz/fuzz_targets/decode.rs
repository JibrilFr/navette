//! Whatever the network sends, decoding never panics, and what is accepted has exactly one encoding.
#![no_main]

use libfuzzer_sys::fuzz_target;
use navette_core::ack::Ack;
use navette_core::item::SealedItem;
use navette_core::receive_key::Announcement;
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
});
