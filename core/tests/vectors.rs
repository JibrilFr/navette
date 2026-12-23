//! Navette's own test vectors (`tests/vectors/navette-*.json`), for anyone who writes another implementation.
//!
//! Once version 1 of the protocol is published, they must never change: a difference means that existing devices would no longer
//! understand each other. `tests/vectors/check.mjs` verifies them without any code of this crate.

#![cfg(test)]

use navette_core::ack::{Ack, Outcome};
use navette_core::book::{Book, Entry, GroupSecrets, Operation, Relay, Restart, Signer, State};
use navette_core::content::{Description, Kind};
use navette_core::device::{DeviceKeys, DeviceKind};
use navette_core::receive_key::{EPOCH_MS, ReceiveKey, expiry};
use navette_core::receiving::Incoming;
use navette_core::recovery::{RecoveryKeys, RecoveryWords};
use navette_core::relay_url::RelayUrl;
use navette_core::replay::ReplayGuard;
use navette_core::sending::{Outgoing, seal};
use navette_core::words::Language;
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

/// Three devices in a network with a recovery key. The third one was added and nothing more.
fn network() -> ([DeviceKeys; 3], Book, GroupSecrets) {
    let mut rng = Counter(0x80);
    let keys = [0x22_u8, 0x33, 0x66].map(|seed| {
        let secret = |add| Zeroizing::new([seed + add; 32]);
        DeviceKeys::from_secrets(&[seed; 32], secret(1), secret(2))
    });
    let record = |keys: &DeviceKeys, kind, name| keys.record(kind, name).unwrap();
    let first = record(&keys[0], DeviceKind::Laptop, "Laptop");
    let (mut book, mut secrets) = Book::create(&mut rng, &keys[0], first, Some(&words(1)), 1_000).unwrap();
    let author = Signer::Device(&keys[0]);
    let phone = record(&keys[1], DeviceKind::Phone, "Téléphone");
    book.append(author, Operation::Add(phone), 1_002).unwrap();
    book.append(author, Operation::Add(record(&keys[2], DeviceKind::Desktop, "Desktop")), 1_003).unwrap();
    book.renew_group_secret(&mut rng, &mut secrets, author, 1_004).unwrap();
    (keys, book, secrets)
}

fn words(seed: u8) -> RecoveryKeys {
    RecoveryWords::from_entropy([seed; 16]).keys().unwrap()
}

/// What an implementation must find for a book.
fn expected(book: &Book) -> Value {
    let state: &State = book.state();
    let names: serde_json::Map<_, _> = state
        .active()
        .map(|device| (hex(device.device_id().as_bytes()).as_str().unwrap().to_owned(), json!(device.name())))
        .collect();
    json!({
        "entries": book.entries().map(|entry| hex(entry.encoded())).collect::<Vec<_>>(),
        "book_head": hex(book.head().as_bytes()),
        "active": names,
        "paused": state.paused().map(|device| hex(device.device_id().as_bytes())).collect::<Vec<_>>(),
        "group_secret_entry": hex(state.group_secret().unwrap().as_bytes()),
        "group_secret_is_stale": state.needs_new_group_secret(),
    })
}

fn book_vectors() -> Value {
    let (keys, book, mut secrets) = network();
    let [laptop, phone, desktop] = keys.each_ref().map(Signer::Device);
    let remove = |device: usize| Operation::Remove(keys[device].device_id());
    let copy = |entries: &Book, into: &mut Book| {
        into.insert_all(entries.entries().cloned().collect::<Vec<_>>()).unwrap();
    };

    // The phone removes the desktop, which was adding a stranger and renaming itself without knowing.
    let (mut removed, mut elsewhere) = (book.clone(), book.clone());
    let stranger = DeviceKeys::from_secrets(&[0x77; 32], Zeroizing::new([0x78; 32]), Zeroizing::new([0x79; 32]));
    let record = stranger.record(DeviceKind::Tablet, "Stranger").unwrap();
    elsewhere.append(desktop, Operation::Add(record.clone()), 2_000).unwrap();
    elsewhere.append(Signer::Device(&stranger), remove(0), 2_001).unwrap();
    removed.append(phone, remove(2), 2_002).unwrap();
    copy(&elsewhere, &mut removed);

    // The laptop and the desktop remove each other, then the phone settles it.
    let (mut conflict, mut elsewhere) = (book.clone(), book.clone());
    conflict.append(laptop, remove(2), 2_000).unwrap();
    elsewhere.append(desktop, remove(0), 2_000).unwrap();
    copy(&elsewhere, &mut conflict);
    let mut settled = conflict.clone();
    settled.append(phone, remove(2), 2_001).unwrap();

    // The laptop had also added the stranger. Once the conflict is settled, it is sold: the stranger stays.
    let mut sold = book.clone();
    sold.append(laptop, Operation::Add(record), 2_000).unwrap();
    sold.append(laptop, remove(2), 2_000).unwrap();
    copy(&conflict, &mut sold);
    for device in [2, 0] {
        sold.append(phone, remove(device), 2_001).unwrap();
    }

    // The person replaces the words and keeps two devices, then names one of them.
    let mut reset = conflict.clone();
    let mut rng = Counter(0x40);
    let relay = Relay { url: RelayUrl::parse("navette.example.workers.dev").unwrap(), retention_hours: 24 };
    let devices: Vec<_> = reset
        .state()
        .paused()
        .take(1)
        .cloned()
        .chain(reset.state().active().map(|device| (**device).clone()))
        .collect();
    let restart =
        Restart { device: keys[1].device_id(), devices: &devices, new_recovery: Some(&words(2)), relay: Some(relay) };
    reset.reset(&mut rng, &mut secrets, &words(1), restart, 3_000).unwrap();
    reset.append(phone, Operation::Rename(keys[1].device_id(), "Phone".to_owned()), 3_001).unwrap();

    let last: &Entry = reset.entries().last().unwrap();
    let sealed = secrets.seal_entry(&mut rng, &reset, last).unwrap();
    let secrets: serde_json::Map<_, _> = secrets
        .iter()
        .map(|(entry, secret)| (hex(entry.as_bytes()).as_str().unwrap().to_owned(), hex(&**secret.as_bytes())))
        .collect();
    let entropy: [u8; 16] = std::array::from_fn(|byte| 17 * u8::try_from(byte).unwrap());
    let recovery = RecoveryWords::from_entropy(entropy);
    json!({
        "network_id": hex(book.network_id().as_bytes()),
        "recovery_entropy": hex(&[1; 16]),
        "new_recovery_entropy": hex(&[2; 16]),
        "phone_wrap_key": hex(&**keys[1].wrap()),
        "group_secrets": secrets,
        "sealed_entry_of_the_last_book": hex(&sealed),
        "recovery_words": {
            "entropy": hex(&entropy),
            "english": *recovery.words(Language::English),
            "french": *recovery.words(Language::French),
        },
        "books": {
            "1 three devices": expected(&book),
            "2 a removal cancels what happens in parallel": expected(&removed),
            "3 devices that remove each other are paused": expected(&conflict),
            "4 a third device settles it": expected(&settled),
            "5 a device is sold after a conflict": expected(&sold),
            "6 the words are replaced": expected(&reset),
        },
    })
}

fn vectors() -> Value {
    let (keys, book, _) = network();
    let network_id = book.network_id();
    let epoch = 20_000;
    let now = epoch * EPOCH_MS + 1;
    let [sender, receiver, _] = keys.each_ref().map(DeviceKeys::identity);
    let receive_key = ReceiveKey::from_secret(epoch, expiry(epoch, 24), Zeroizing::new([0x44; 32]));
    let announcement = receive_key.announce(receiver, network_id).unwrap();
    let recipients = [announcement.verify(&book).unwrap()];

    let description = Description {
        kind: Kind::File { name: Some("note.txt".to_owned()) },
        one_time: false,
        sensitive: true,
        mime_type: Some("text/plain".to_owned()),
    };
    // Two chunks, so that the end of the stream is covered too.
    let content = b"Navette ".repeat(9_000);
    let outgoing = Outgoing {
        sender,
        network_id,
        book_head: book.head(),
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
            book: &book,
            device_id: receiver.device_id(),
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
    let accepted = incoming.finish(&book, &mut replays, now).unwrap();
    let ack = Ack::new(receiver, &accepted, now + 5, Outcome::Kept);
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

fn check(actual: &Value, expected: &str) {
    let expected: Value = serde_json::from_str(expected).unwrap();
    assert!(*actual == expected, "{}", serde_json::to_string_pretty(&actual).unwrap());
}

#[test]
fn the_item_vectors_never_change() {
    check(&vectors(), include_str!("vectors/navette-v1.json"));
}

#[test]
fn the_book_vectors_never_change() {
    check(&book_vectors(), include_str!("vectors/navette-book-v1.json"));
}
