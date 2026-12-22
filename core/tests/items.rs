//! Items from one device to others: what must work, and every attack that must fail (`docs/threat-model.md`).

#![cfg(test)]

use navette_core::ack::{Ack, Outcome};
use navette_core::content::{Description, Kind};
use navette_core::id::{BookHead, DeviceId, NetworkId};
use navette_core::item::SealedItem;
use navette_core::padding::RELAY_MAX_PADDED_LEN;
use navette_core::receive_key::{Announcement, AnnouncementPolicy, EPOCH_MS, ReceiveKey, RecipientKey, expiry};
use navette_core::receiving::Incoming;
use navette_core::replay::ReplayGuard;
use navette_core::rng::system_rng;
use navette_core::sending::{Outgoing, seal};
use navette_core::sign::IdentityKey;
use navette_core::{Error, Result, SUITE_1};
use proptest::prelude::*;

const NETWORK: NetworkId = NetworkId([9; 16]);
const EPOCH: u64 = 20_000;
const NOW: u64 = EPOCH * EPOCH_MS + 1_000;

/// A device of the network, with one receive key.
struct Device {
    identity: IdentityKey,
    receive_keys: Vec<ReceiveKey>,
    replays: ReplayGuard,
}

/// What travels.
#[derive(Clone)]
struct Parcel {
    sealed: Vec<u8>,
    chunks: Vec<Vec<u8>>,
}

impl Device {
    fn new() -> Self {
        let mut rng = system_rng().unwrap();
        Self {
            identity: IdentityKey::generate(&mut rng),
            receive_keys: vec![ReceiveKey::generate(&mut rng, EPOCH, expiry(EPOCH, 24))],
            replays: ReplayGuard::new(),
        }
    }

    fn id(&self) -> DeviceId {
        self.identity.device_id()
    }

    fn recipient_key(&self) -> RecipientKey {
        let announcement = self.receive_keys[0].announce(&self.identity, NETWORK).unwrap();
        let policy = AnnouncementPolicy {
            network_id: NETWORK,
            minimum_suite: SUITE_1,
        };
        announcement.verify(self.identity.public(), policy).unwrap()
    }

    fn send(&self, recipients: &[&Device], description: &Description, content: &[u8]) -> Parcel {
        let recipients: Vec<_> = recipients.iter().map(|device| device.recipient_key()).collect();
        let outgoing = Outgoing {
            sender: &self.identity,
            network_id: NETWORK,
            book_head: BookHead([5; 32]),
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
        let sealed = seal(
            &mut system_rng().unwrap(),
            &outgoing,
            length,
            &mut &content[..],
            &mut sink,
        )
        .unwrap();
        Parcel {
            sealed: sealed.encode(),
            chunks,
        }
    }

    fn incoming(&self, sender: &IdentityKey) -> Incoming<'_> {
        Incoming {
            network_id: NETWORK,
            device_id: self.id(),
            minimum_suite: SUITE_1,
            sender: sender.public(),
            receive_keys: &self.receive_keys,
            replays: &self.replays,
            max_padded_len: RELAY_MAX_PADDED_LEN,
            now: NOW,
        }
    }

    fn receive(&mut self, sender: &Device, parcel: &Parcel) -> Result<(Description, Vec<u8>)> {
        let mut receiver = SealedItem::decode(&parcel.sealed)?.open(&self.incoming(&sender.identity))?;
        let mut content = Vec::new();
        for chunk in &parcel.chunks {
            receiver.push(chunk, &mut content)?;
        }
        Ok((receiver.finish(&mut self.replays, NOW)?, content))
    }
}

fn text() -> Description {
    Description::new(Kind::Text)
}

#[test]
fn every_recipient_gets_the_same_content() {
    let (laptop, mut phone, mut desktop) = (Device::new(), Device::new(), Device::new());
    let parcel = laptop.send(&[&phone, &desktop], &text(), "café".as_bytes());
    for device in [&mut phone, &mut desktop] {
        assert_eq!(
            device.receive(&laptop, &parcel).unwrap(),
            (text(), "café".as_bytes().to_vec())
        );
    }
}

#[test]
fn contents_around_the_chunk_boundaries_survive() {
    let (sender, mut receiver) = (Device::new(), Device::new());
    let description = Description::new(Kind::File {
        name: Some("a.bin".to_owned()),
    });
    // The marker falls on every side of the end of the first chunk, and the content itself looks like padding.
    for length in [0, 1, 200, 300, 131_072].into_iter().chain(65_500..65_540) {
        let mut content = vec![0; length];
        content.iter_mut().step_by(3).for_each(|byte| *byte = 0x80);
        let parcel = sender.send(&[&receiver], &description, &content);
        assert!(
            receiver.receive(&sender, &parcel).unwrap() == (description.clone(), content),
            "{length}"
        );
    }
}

#[test]
fn short_contents_look_the_same_to_the_relay() {
    let (sender, receiver) = (Device::new(), Device::new());
    let mut password = text();
    password.sensitive = true;
    let contents = [
        (text(), "a"),
        (password, "correct horse battery staple"),
        (Description::new(Kind::Image), ""),
    ];
    let sizes = contents.map(|(description, content)| {
        let parcel = sender.send(&[&receiver], &description, content.as_bytes());
        (
            parcel.sealed.len(),
            parcel.chunks.iter().map(Vec::len).collect::<Vec<_>>(),
        )
    });
    assert!(sizes.iter().all(|size| *size == sizes[0]));
}

#[test]
fn an_item_is_accepted_once_whatever_the_path() {
    let (sender, mut receiver) = (Device::new(), Device::new());
    let parcel = sender.send(&[&receiver], &text(), b"once");
    // Both copies are being received at the same time, through the relay and the local network.
    let sealed = SealedItem::decode(&parcel.sealed).unwrap();
    let mut second = sealed.open(&receiver.incoming(&sender.identity)).unwrap();
    receiver.receive(&sender, &parcel).unwrap();
    second.push(&parcel.chunks[0], &mut Vec::new()).unwrap();
    assert!(matches!(
        second.finish(&mut receiver.replays, NOW),
        Err(Error::Replayed)
    ));
    assert!(matches!(receiver.receive(&sender, &parcel), Err(Error::Replayed)));
}

#[test]
fn an_abandoned_item_can_be_received_again() {
    let (sender, mut receiver) = (Device::new(), Device::new());
    let parcel = sender.send(&[&receiver], &text(), b"cut");
    let cut = Parcel {
        chunks: Vec::new(),
        ..parcel.clone()
    };
    assert!(matches!(receiver.receive(&sender, &cut), Err(Error::InvalidLength)));
    receiver.receive(&sender, &parcel).unwrap();
}

#[test]
fn a_device_cannot_speak_for_another() {
    let (laptop, mut phone, mut desktop) = (Device::new(), Device::new(), Device::new());
    let parcel = phone.send(&[&desktop], &text(), b"from the phone");
    assert!(matches!(desktop.receive(&laptop, &parcel), Err(Error::WrongDevice)));
    // The phone claims to be the laptop.
    let mut forged = parcel.clone();
    let sender_at = parcel
        .sealed
        .windows(16)
        .position(|bytes| bytes == phone.id().as_bytes())
        .unwrap();
    forged.sealed[sender_at..sender_at + 16].copy_from_slice(laptop.id().as_bytes());
    assert!(matches!(desktop.receive(&laptop, &forged), Err(Error::BadSignature)));
    // An item that is not for this device.
    let private = laptop.send(&[&desktop], &text(), b"private");
    assert!(matches!(phone.receive(&laptop, &private), Err(Error::NotForUs)));
}

#[test]
fn a_malicious_recipient_cannot_change_what_the_others_receive() {
    let (sender, mut honest, malicious) = (Device::new(), Device::new(), Device::new());
    let original = sender.send(&[&honest, &malicious], &text(), b"original");
    let other = sender.send(&[&honest, &malicious], &text(), b"replaced");
    let swapped = Parcel {
        sealed: original.sealed.clone(),
        chunks: other.chunks,
    };
    assert!(matches!(honest.receive(&sender, &swapped), Err(Error::Decryption)));
    honest.receive(&sender, &original).unwrap();
}

#[test]
fn chunks_cannot_be_removed_added_or_reordered() {
    let (sender, mut receiver) = (Device::new(), Device::new());
    let parcel = sender.send(
        &[&receiver],
        &Description::new(Kind::File { name: None }),
        &vec![7; 200_000],
    );
    assert!(parcel.chunks.len() >= 4);
    let mut refused = |change: &dyn Fn(&mut Vec<Vec<u8>>)| {
        let mut changed = parcel.clone();
        change(&mut changed.chunks);
        receiver.receive(&sender, &changed).unwrap_err()
    };
    assert!(matches!(
        refused(&|chunks| chunks.truncate(chunks.len() - 1)),
        Error::InvalidLength
    ));
    assert!(matches!(refused(&|chunks| chunks.rotate_left(1)), Error::Decryption));
    assert!(matches!(refused(&|chunks| chunks.swap(0, 1)), Error::Decryption));
    assert!(matches!(
        refused(&|chunks| chunks.push(chunks[0].clone())),
        Error::InvalidLength
    ));
    assert!(matches!(
        refused(&|chunks| chunks[0].truncate(100)),
        Error::InvalidLength
    ));
    receiver.receive(&sender, &parcel).unwrap();
}

#[test]
fn a_destroyed_or_expired_receive_key_opens_nothing() {
    let (sender, mut receiver) = (Device::new(), Device::new());
    let parcel = sender.send(&[&receiver], &text(), b"yesterday");
    let sealed = SealedItem::decode(&parcel.sealed).unwrap();
    let late = Incoming {
        now: expiry(EPOCH, 24) + 1,
        ..receiver.incoming(&sender.identity)
    };
    assert!(matches!(sealed.open(&late), Err(Error::NoReceiveKey)));
    receiver.receive_keys.clear();
    assert!(matches!(receiver.receive(&sender, &parcel), Err(Error::NoReceiveKey)));
}

#[test]
fn the_policy_of_the_receiver_is_applied() {
    let (sender, receiver) = (Device::new(), Device::new());
    let sealed = SealedItem::decode(&sender.send(&[&receiver], &text(), b"hello").sealed).unwrap();
    let incoming = receiver.incoming(&sender.identity);
    let refusal = |incoming: Incoming<'_>| sealed.open(&incoming).err().unwrap();
    assert!(matches!(
        refusal(Incoming {
            network_id: NetworkId([1; 16]),
            ..incoming
        }),
        Error::WrongNetwork
    ));
    assert!(matches!(
        refusal(Incoming {
            minimum_suite: 2,
            ..incoming
        }),
        Error::UnsupportedSuite
    ));
    assert!(matches!(
        refusal(Incoming {
            max_padded_len: 255,
            ..incoming
        }),
        Error::TooLarge
    ));
    assert!(matches!(
        refusal(Incoming {
            now: NOW - 3_600_000,
            ..incoming
        }),
        Error::FromTheFuture
    ));
}

#[test]
fn a_file_that_changes_while_it_is_read_is_not_sent() {
    let (sender, receiver) = (Device::new(), Device::new());
    let recipients = [receiver.recipient_key()];
    let send = |recipients: &[RecipientKey], length| {
        let outgoing = Outgoing {
            sender: &sender.identity,
            network_id: NETWORK,
            book_head: BookHead([0; 32]),
            created_at: NOW,
            recipients,
            description: &text(),
        };
        seal(
            &mut system_rng().unwrap(),
            &outgoing,
            length,
            &mut &b"12345"[..],
            &mut |_| Ok(()),
        )
    };
    send(&recipients, 5).unwrap();
    assert!(matches!(send(&recipients, 6), Err(Error::Io(_))));
    assert!(matches!(send(&recipients, 4), Err(Error::InvalidLength)));
    assert!(matches!(send(&[], 5), Err(Error::InvalidRecipients)));
    assert!(matches!(send(&[recipients[0]; 2], 5), Err(Error::InvalidRecipients)));
}

#[test]
fn an_acknowledgement_only_counts_for_its_item_and_its_author() {
    let (sender, receiver, stranger) = (Device::new(), Device::new(), Device::new());
    let item = |content| SealedItem::decode(&sender.send(&[&receiver], &text(), content).sealed).unwrap();
    let (first, second) = (item(b"first"), item(b"other"));
    let ack = Ack::decode(&Ack::new(&receiver.identity, &first, NOW, Outcome::Superseded).encode()).unwrap();
    assert_eq!((ack.recipient(), ack.outcome()), (receiver.id(), Outcome::Superseded));
    ack.verify(receiver.identity.public(), &first).unwrap();
    assert!(ack.verify(receiver.identity.public(), &second).is_err());
    assert!(ack.verify(sender.identity.public(), &first).is_err());
    let foreign = Ack::new(&stranger.identity, &first, NOW, Outcome::Kept);
    assert!(matches!(
        foreign.verify(stranger.identity.public(), &first),
        Err(Error::InvalidRecipients)
    ));
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

    #[test]
    fn any_content_survives(content in prop::collection::vec(any::<u8>(), 0..2_000), sensitive: bool, one_time: bool) {
        let (sender, mut receiver) = (Device::new(), Device::new());
        let description = Description { sensitive, one_time, ..text() };
        let parcel = sender.send(&[&receiver], &description, &content);
        prop_assert_eq!(receiver.receive(&sender, &parcel).unwrap(), (description, content));
    }

    #[test]
    fn any_modified_bit_is_refused(at: prop::sample::Index, bit in 0..8) {
        let (sender, mut receiver) = (Device::new(), Device::new());
        let mut parcel = sender.send(&[&receiver], &text(), b"content");
        let sealed = parcel.sealed.len();
        let at = at.index(sealed + parcel.chunks[0].len());
        let byte = if at < sealed { &mut parcel.sealed[at] } else { &mut parcel.chunks[0][at - sealed] };
        *byte ^= 1_u8 << bit;
        prop_assert!(receiver.receive(&sender, &parcel).is_err());
    }

    #[test]
    fn random_bytes_never_panic_and_have_one_encoding(bytes in prop::collection::vec(any::<u8>(), 0..600)) {
        if let Ok(item) = SealedItem::decode(&bytes) { prop_assert_eq!(item.encode(), bytes.clone()); }
        if let Ok(ack) = Ack::decode(&bytes) { prop_assert_eq!(ack.encode(), bytes.clone()); }
        if let Ok(key) = Announcement::decode(&bytes) { prop_assert_eq!(key.encode(), bytes.clone()); }
        if let Ok(guard) = ReplayGuard::decode(&bytes) { prop_assert_eq!(guard.encode(), bytes); }
    }
}
