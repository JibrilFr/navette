//! Navette's own test vectors (`tests/vectors/navette-v1.json`), for anyone who writes another implementation.
//!
//! They must never change within version 1 of the protocol: a difference means that existing devices would no longer
//! understand each other. `tests/vectors/check.mjs` verifies them without any code of this crate.

#![cfg(test)]

use navette_core::ack::{Ack, Outcome};
use navette_core::content::{Description, Kind};
use navette_core::id::{BookHead, NetworkId};
use navette_core::receive_key::{AnnouncementPolicy, EPOCH_MS, ReceiveKey, expiry};
use navette_core::receiving::Incoming;
use navette_core::replay::ReplayGuard;
use navette_core::sending::{Outgoing, seal};
use navette_core::sign::IdentityKey;
use rand_core::{TryCryptoRng, TryRng};
use serde_json::{Value, json};
use std::convert::Infallible;
use zeroize::Zeroizing;

/// Predictable "random" bytes: 0, 1, 2… For test vectors only.
struct Counter(u8);

impl TryRng for Counter {
    type Error = Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Infallible> {
        let mut bytes = [0; 4];
        self.try_fill_bytes(&mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn try_next_u64(&mut self) -> Result<u64, Infallible> {
        let mut bytes = [0; 8];
        self.try_fill_bytes(&mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn try_fill_bytes(&mut self, bytes: &mut [u8]) -> Result<(), Infallible> {
        for byte in bytes {
            *byte = self.0;
            self.0 = self.0.wrapping_add(1);
        }
        Ok(())
    }
}

impl TryCryptoRng for Counter {}

fn hex(bytes: &[u8]) -> Value {
    use std::fmt::Write as _;
    let mut text = String::new();
    for byte in bytes {
        write!(text, "{byte:02x}").unwrap();
    }
    Value::String(text)
}

fn vectors() -> Value {
    let network_id = NetworkId([0x11; 16]);
    let epoch = 20_000;
    let now = epoch * EPOCH_MS + 1;
    let (sender, receiver) = (IdentityKey::from_seed(&[0x22; 32]), IdentityKey::from_seed(&[0x33; 32]));
    let receive_key = ReceiveKey::from_secret(epoch, expiry(epoch, 24), Zeroizing::new([0x44; 32]));
    let announcement = receive_key.announce(&receiver, network_id).unwrap();
    let policy = AnnouncementPolicy { network_id, minimum_suite: 1 };
    let recipients = [announcement.verify(receiver.public(), policy).unwrap()];

    let description = Description {
        kind: Kind::File { name: Some("note.txt".to_owned()) },
        one_time: false,
        sensitive: true,
        mime_type: Some("text/plain".to_owned()),
    };
    // Two chunks, so that the end of the stream is covered too.
    let content = b"Navette ".repeat(9_000);
    let outgoing = Outgoing {
        sender: &sender,
        network_id,
        book_head: BookHead([0x55; 32]),
        created_at: now,
        recipients: &recipients,
        description: &description,
    };
    let mut chunks = Vec::new();
    let mut sink = |chunk: &[u8]| {
        chunks.extend_from_slice(chunk);
        Ok(())
    };
    let length = content.len().try_into().unwrap();
    let item = seal(&mut Counter(0), &outgoing, length, &mut content.as_slice(), &mut sink).unwrap();

    let mut replays = ReplayGuard::new();
    let mut incoming = item
        .open(&Incoming {
            network_id,
            device_id: receiver.device_id(),
            minimum_suite: 1,
            sender: sender.public(),
            receive_keys: &[receive_key],
            replays: &replays,
            max_padded_len: 1 << 20,
            now,
        })
        .unwrap();
    let mut output = Vec::new();
    for chunk in chunks.chunks(65_536 + 16) {
        incoming.push(chunk, &mut output).unwrap();
    }
    assert!(output == content);
    let accepted = incoming.finish(&mut replays, now).unwrap();
    let ack = Ack::new(&receiver, &accepted, now + 5, Outcome::Kept);
    json!({
        "network_id": hex(network_id.as_bytes()),
        "sender_identity_seed": hex(&*sender.to_seed()),
        "receiver_identity_seed": hex(&*receiver.to_seed()),
        "receive_key_secret": hex(&[0x44; 32]),
        "announcement": hex(&announcement.encode()),
        "content_repeats_9000_times": "Navette ",
        "sealed_item": hex(&item.encode()),
        "chunk_tags": [hex(&chunks[65_536..65_552]), hex(&chunks[chunks.len() - 16..])],
        "ack": hex(&ack.encode()),
    })
}

#[test]
fn the_vectors_of_version_1_never_change() {
    let expected: Value = serde_json::from_str(include_str!("vectors/navette-v1.json")).unwrap();
    let actual = vectors();
    assert!(actual == expected, "{}", serde_json::to_string_pretty(&actual).unwrap());
}
