//! Items from one device to others: what must work, and every attack that must fail (`docs/threat-model.md`).

#![cfg(test)]

use navette_core::ack::{Ack, Outcome};
use navette_core::book::{Book, Operation, Signer};
use navette_core::content::{Description, Kind};
use navette_core::device::{DeviceKeys, DeviceKind};
use navette_core::id::{BookHead, DeviceId, NetworkId};
use navette_core::item::SealedItem;
use navette_core::padding::RELAY_MAX_PADDED_LEN;
use navette_core::receive_key::{Announcement, EPOCH_MS, ReceiveKey, RecipientKey, expiry};
use navette_core::receiving::{AcceptedItem, Incoming};
use navette_core::replay::ReplayGuard;
use navette_core::rng::system_rng;
use navette_core::sending::{Outgoing, seal};
use navette_core::{Error, Result};
use proptest::prelude::*;

const EPOCH: u64 = 20_000;
const NOW: u64 = EPOCH * EPOCH_MS + 1_000;

/// A device of the network, with one receive key.
struct Device {
    keys: DeviceKeys,
    book: Book,
    receive_keys: Vec<ReceiveKey>,
    replays: ReplayGuard,
}

/// What travels.
#[derive(Clone)]
struct Parcel {
    sealed: Vec<u8>,
    chunks: Vec<Vec<u8>>,
}

/// The devices of a new network.
fn devices<const N: usize>() -> [Device; N] {
    let mut rng = system_rng().unwrap();
    let keys: [DeviceKeys; N] = std::array::from_fn(|_| DeviceKeys::generate(&mut rng));
    let record = |keys: &DeviceKeys| keys.record(DeviceKind::Other, "device").unwrap();
    let (mut book, _) = Book::create(&mut rng, &keys[0], record(&keys[0]), None, 0).unwrap();
    for other in &keys[1..] {
        book.append(Signer::Device(&keys[0]), Operation::Add(record(other)), 0).unwrap();
    }
    keys.map(|keys| Device {
        keys,
        book: book.clone(),
        receive_keys: vec![ReceiveKey::generate(&mut rng, EPOCH, expiry(EPOCH, 24))],
        replays: ReplayGuard::new(),
    })
}

impl Device {
    fn id(&self) -> DeviceId {
        self.keys.device_id()
    }

    fn announcement(&self) -> Announcement {
        self.receive_keys[0].announce(self.keys.identity(), self.book.network_id()).unwrap()
    }

    fn recipient_key(&self) -> RecipientKey {
        self.announcement().verify(&self.book).unwrap()
    }

    fn send(&self, recipients: &[&Device], description: &Description, content: &[u8]) -> Parcel {
        let recipients: Vec<_> = recipients.iter().map(|device| device.recipient_key()).collect();
        let outgoing = Outgoing {
            sender: self.keys.identity(),
            network_id: self.book.network_id(),
            book_head: self.book.head(),
            created_at: NOW,
            recipients: &recipients,
            description,
        };
        let mut chunks = Vec::new();
        let length = content.len().try_into().unwrap();
        let mut sink = |chunk: &[u8]| {
            chunks.push(chunk.to_vec());
            Ok(())
        };
        let sealed = seal(&mut system_rng().unwrap(), &outgoing, length, &mut &content[..], &mut sink).unwrap();
        Parcel { sealed: sealed.encode(), chunks }
    }

    fn incoming(&self) -> Incoming<'_> {
        Incoming {
            book: &self.book,
            device_id: self.id(),
            receive_keys: &self.receive_keys,
            replays: &self.replays,
            max_padded_len: RELAY_MAX_PADDED_LEN,
            now: NOW,
        }
    }

    fn receive(&mut self, parcel: &Parcel) -> Result<(Description, Vec<u8>)> {
        let (item, content) = self.accept(parcel)?;
        Ok((item.description().clone(), content))
    }

    fn accept(&mut self, parcel: &Parcel) -> Result<(AcceptedItem, Vec<u8>)> {
        let mut receiver = SealedItem::decode(&parcel.sealed)?.open(&self.incoming())?;
        let mut content = Vec::new();
        for chunk in &parcel.chunks {
            receiver.push(chunk, &mut content)?;
        }
        Ok((receiver.finish(&self.book, &mut self.replays, NOW)?, content))
    }
}

fn text() -> Description {
    Description::new(Kind::Text)
}

#[test]
fn every_recipient_gets_the_same_content() {
    let [laptop, mut phone, mut desktop] = devices();
    let parcel = laptop.send(&[&phone, &desktop], &text(), "café".as_bytes());
    for device in [&mut phone, &mut desktop] {
        assert_eq!(device.receive(&parcel).unwrap(), (text(), "café".as_bytes().to_vec()));
    }
}

#[test]
fn contents_around_the_chunk_boundaries_survive() {
    let [sender, mut receiver] = devices();
    let description = Description::new(Kind::File { name: Some("a.bin".to_owned()) });
    // The marker falls on every side of the end of the first chunk, and the content itself looks like padding.
    for length in [0, 1, 200, 300, 131_072].into_iter().chain(65_500..65_540) {
        let mut content = vec![0; length];
        content.iter_mut().step_by(3).for_each(|byte| *byte = 0x80);
        let parcel = sender.send(&[&receiver], &description, &content);
        assert!(receiver.receive(&parcel).unwrap() == (description.clone(), content), "{length}");
    }
}

#[test]
fn short_contents_look_the_same_to_the_relay() {
    let [sender, receiver] = devices();
    let mut password = text();
    password.sensitive = true;
    let contents = [(text(), "a"), (password, "correct horse battery staple"), (Description::new(Kind::Image), "")];
    let sizes = contents.map(|(description, content)| {
        let parcel = sender.send(&[&receiver], &description, content.as_bytes());
        (parcel.sealed.len(), parcel.chunks.iter().map(Vec::len).collect::<Vec<_>>())
    });
    assert!(sizes.iter().all(|size| *size == sizes[0]));
}

#[test]
fn an_item_is_accepted_once_whatever_the_path() {
    let [sender, mut receiver] = devices();
    let parcel = sender.send(&[&receiver], &text(), b"once");
    // Both copies are being received at the same time, through the relay and the local network.
    let sealed = SealedItem::decode(&parcel.sealed).unwrap();
    let mut second = sealed.open(&receiver.incoming()).unwrap();
    receiver.receive(&parcel).unwrap();
    second.push(&parcel.chunks[0], &mut Vec::new()).unwrap();
    assert!(matches!(second.finish(&receiver.book, &mut receiver.replays, NOW), Err(Error::Replayed)));
    assert!(matches!(receiver.receive(&parcel), Err(Error::Replayed)));
}

#[test]
fn an_abandoned_item_can_be_received_again() {
    let [sender, mut receiver] = devices();
    let parcel = sender.send(&[&receiver], &text(), b"cut");
    let cut = Parcel { chunks: Vec::new(), ..parcel.clone() };
    assert!(matches!(receiver.receive(&cut), Err(Error::InvalidLength)));
    receiver.receive(&parcel).unwrap();
}

#[test]
fn a_device_cannot_speak_for_another() {
    let [laptop, mut phone, mut desktop] = devices();
    let parcel = phone.send(&[&desktop], &text(), b"from the phone");
    // The phone claims to be the laptop.
    let mut forged = parcel.clone();
    let sender_at = parcel.sealed.windows(16).position(|bytes| bytes == phone.id().as_bytes()).unwrap();
    forged.sealed[sender_at..sender_at + 16].copy_from_slice(laptop.id().as_bytes());
    assert!(matches!(desktop.receive(&forged), Err(Error::BadSignature)));
    // An item that is not for this device.
    let private = laptop.send(&[&desktop], &text(), b"private");
    assert!(matches!(phone.receive(&private), Err(Error::NotForUs)));
}

#[test]
fn chunks_of_another_item_are_refused() {
    let [sender, mut honest, other] = devices();
    let original = sender.send(&[&honest, &other], &text(), b"original");
    let another = sender.send(&[&honest, &other], &text(), b"replaced");
    let swapped = Parcel { sealed: original.sealed.clone(), chunks: another.chunks };
    assert!(matches!(honest.receive(&swapped), Err(Error::Decryption)));
    honest.receive(&original).unwrap();
}

#[test]
fn chunks_cannot_be_removed_added_or_reordered() {
    let [sender, mut receiver] = devices();
    let parcel = sender.send(&[&receiver], &Description::new(Kind::File { name: None }), &vec![7; 200_000]);
    assert!(parcel.chunks.len() >= 4);
    let mut refused = |change: &dyn Fn(&mut Vec<Vec<u8>>)| {
        let mut changed = parcel.clone();
        change(&mut changed.chunks);
        receiver.receive(&changed).unwrap_err()
    };
    assert!(matches!(refused(&|chunks| chunks.truncate(chunks.len() - 1)), Error::InvalidLength));
    assert!(matches!(refused(&|chunks| chunks.rotate_left(1)), Error::Decryption));
    assert!(matches!(refused(&|chunks| chunks.swap(0, 1)), Error::Decryption));
    assert!(matches!(refused(&|chunks| chunks.push(chunks[0].clone())), Error::InvalidLength));
    assert!(matches!(refused(&|chunks| chunks[0].truncate(100)), Error::InvalidLength));
    receiver.receive(&parcel).unwrap();
}

#[test]
fn a_destroyed_or_expired_receive_key_opens_nothing() {
    let [sender, mut receiver] = devices();
    let parcel = sender.send(&[&receiver], &text(), b"yesterday");
    let sealed = SealedItem::decode(&parcel.sealed).unwrap();
    let late = Incoming { now: expiry(EPOCH, 24) + 1, ..receiver.incoming() };
    assert!(matches!(sealed.open(&late), Err(Error::NoReceiveKey)));
    receiver.receive_keys.clear();
    assert!(matches!(receiver.receive(&parcel), Err(Error::NoReceiveKey)));
}

#[test]
fn the_policy_of_the_receiver_is_applied() {
    let [sender, receiver] = devices();
    let [elsewhere] = devices();
    let sealed = SealedItem::decode(&sender.send(&[&receiver], &text(), b"hello").sealed).unwrap();
    let incoming = receiver.incoming();
    let refusal = |incoming: Incoming<'_>| sealed.open(&incoming).err().unwrap();
    assert!(matches!(refusal(Incoming { book: &elsewhere.book, ..incoming }), Error::WrongNetwork));
    assert!(matches!(refusal(Incoming { max_padded_len: 255, ..incoming }), Error::TooLarge));
    assert!(matches!(refusal(Incoming { now: NOW - 3_600_000, ..incoming }), Error::FromTheFuture));
}

#[test]
fn a_removed_device_is_not_heard_anymore() {
    let [phone, mut laptop, stolen] = devices();
    let parcel = stolen.send(&[&laptop], &text(), b"hello");
    let ack = Ack::new(stolen.keys.identity(), &laptop.accept(&parcel).unwrap().0, NOW, Outcome::Kept);
    let last = stolen.send(&[&laptop], &text(), b"long");
    let long = SealedItem::decode(&last.sealed).unwrap();
    let mut long = long.open(&laptop.incoming()).unwrap();
    long.push(&last.chunks[0], &mut Vec::new()).unwrap();

    laptop.book.append(Signer::Device(&laptop.keys), Operation::Remove(stolen.id()), NOW).unwrap();
    // Even what was already being received is refused.
    assert!(matches!(long.finish(&laptop.book, &mut laptop.replays, NOW), Err(Error::NotActive)));
    let late = stolen.send(&[&laptop], &text(), b"late");
    assert!(matches!(laptop.receive(&late), Err(Error::NotActive)));
    assert!(matches!(stolen.announcement().verify(&laptop.book), Err(Error::NotActive)));
    let sent = SealedItem::decode(&phone.send(&[&stolen], &text(), b"").sealed).unwrap();
    assert!(matches!(ack.verify(&laptop.book, &sent), Err(Error::NotActive)));
}

#[test]
fn a_file_that_changes_while_it_is_read_is_not_sent() {
    let [sender, receiver] = devices();
    let recipients = [receiver.recipient_key()];
    let send = |recipients: &[RecipientKey], length| {
        let outgoing = Outgoing {
            sender: sender.keys.identity(),
            network_id: sender.book.network_id(),
            book_head: BookHead([0; 32]),
            created_at: NOW,
            recipients,
            description: &text(),
        };
        seal(&mut system_rng().unwrap(), &outgoing, length, &mut &b"12345"[..], &mut |_| Ok(()))
    };
    send(&recipients, 5).unwrap();
    assert!(matches!(send(&recipients, 6), Err(Error::Io(_))));
    assert!(matches!(send(&recipients, 4), Err(Error::InvalidLength)));
    assert!(matches!(send(&[], 5), Err(Error::InvalidRecipients)));
    assert!(matches!(send(&[recipients[0]; 2], 5), Err(Error::InvalidRecipients)));
}

#[test]
fn receive_keys_are_only_used_in_their_network_and_time() {
    let [sender, receiver] = devices();
    let recipients = [receiver.recipient_key()];
    let send = |network_id, created_at| {
        let outgoing = Outgoing {
            sender: sender.keys.identity(),
            network_id,
            book_head: BookHead([0; 32]),
            created_at,
            recipients: &recipients,
            description: &text(),
        };
        seal(&mut system_rng().unwrap(), &outgoing, 0, &mut &b""[..], &mut |_| panic!("nothing may be sent"))
    };
    assert!(matches!(send(NetworkId([1; 16]), NOW), Err(Error::WrongNetwork)));
    assert!(matches!(send(sender.book.network_id(), expiry(EPOCH, 24) + 1), Err(Error::NoReceiveKey)));
    assert!(matches!(send(sender.book.network_id(), NOW - EPOCH_MS), Err(Error::NoReceiveKey)));
}

#[test]
fn an_acknowledgement_only_counts_for_its_item_and_its_author() {
    let [sender, mut receiver, stranger] = devices();
    let (first, second) = (sender.send(&[&receiver], &text(), b"a"), sender.send(&[&receiver], &text(), b"b"));
    let (accepted, _) = receiver.accept(&first).unwrap();
    let ack = Ack::new(receiver.keys.identity(), &accepted, NOW, Outcome::Superseded);
    let ack = Ack::decode(&ack.encode()).unwrap();
    let [first, second] = [first, second].map(|parcel| SealedItem::decode(&parcel.sealed).unwrap());
    assert_eq!((ack.recipient(), ack.outcome()), (receiver.id(), Outcome::Superseded));
    ack.verify(&sender.book, &first).unwrap();
    assert!(ack.verify(&sender.book, &second).is_err());
    let refusal = Ack::refuse(receiver.keys.identity(), &first, NOW);
    let refusal = Ack::decode(&refusal.encode()).unwrap();
    refusal.verify(&sender.book, &first).unwrap();
    assert_eq!(refusal.outcome(), Outcome::Refused);
    // A device that was not a recipient.
    let foreign = Ack::new(stranger.keys.identity(), &accepted, NOW, Outcome::Kept);
    assert!(matches!(foreign.verify(&sender.book, &first), Err(Error::InvalidRecipients)));
}

/// Checks that bytes are refused, or are the only encoding of what they mean.
fn has_one_encoding(bytes: &[u8]) -> bool {
    SealedItem::decode(bytes).map_or(true, |item| item.encode() == bytes)
        && Ack::decode(bytes).map_or(true, |ack| ack.encode() == bytes)
        && Announcement::decode(bytes).map_or(true, |announcement| announcement.encode() == bytes)
        && ReplayGuard::decode(bytes).map_or(true, |guard| guard.encode() == bytes)
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

    #[test]
    fn any_content_survives(content in prop::collection::vec(any::<u8>(), 0..2_000), sensitive: bool, one_time: bool) {
        let [sender, mut receiver] = devices();
        let description = Description { sensitive, one_time, ..text() };
        let parcel = sender.send(&[&receiver], &description, &content);
        prop_assert_eq!(receiver.receive(&parcel).unwrap(), (description, content));
    }

    #[test]
    fn any_modified_bit_is_refused(at: prop::sample::Index, bit in 0..8) {
        let [sender, mut receiver] = devices();
        let mut parcel = sender.send(&[&receiver], &text(), b"content");
        let sealed = parcel.sealed.len();
        let at = at.index(sealed + parcel.chunks[0].len());
        let byte = if at < sealed { &mut parcel.sealed[at] } else { &mut parcel.chunks[0][at - sealed] };
        *byte ^= 1_u8 << bit;
        prop_assert!(receiver.receive(&parcel).is_err());
    }

    #[test]
    fn valid_data_changed_anywhere_never_panics_and_has_one_encoding(
        which in 0..4_usize,
        changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..4),
        cut: prop::sample::Index,
        tail in prop::collection::vec(any::<u8>(), 0..3),
    ) {
        let [sender, mut receiver] = devices();
        let parcel = sender.send(&[&receiver], &text(), b"content");
        let (accepted, _) = receiver.accept(&parcel).unwrap();
        let ack = Ack::new(receiver.keys.identity(), &accepted, NOW, Outcome::Kept).encode();
        let announcement = receiver.announcement().encode();
        let mut bytes = [parcel.sealed, ack, announcement, receiver.replays.encode()][which].clone();
        prop_assert!(has_one_encoding(&bytes));
        for (at, value) in &changes {
            let at = at.index(bytes.len());
            bytes[at] = *value;
        }
        prop_assert!(has_one_encoding(&bytes));
        bytes.truncate(cut.index(bytes.len() + 1));
        bytes.extend(tail);
        prop_assert!(has_one_encoding(&bytes));
    }
}
