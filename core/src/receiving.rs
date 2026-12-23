//! Opening items (`docs/protocol.md` §5.5), one chunk at a time.

use crate::book::Book;
use crate::cbor::wide;
use crate::content::Description;
use crate::content_reader::ContentReader;
use crate::hash::hasher;
use crate::id::{DeviceId, ItemId};
use crate::item::SealedItem;
use crate::padding::MIN_PADDED_LEN;
use crate::receive_key::ReceiveKey;
use crate::replay::ReplayGuard;
use crate::stream::{ChunkCipher, ContentKey, Layout, TAG_LEN, key_commitment};
use crate::{Error, Result, envelope};
use sha2::{Digest as _, Sha256};
use std::io::Write;
use subtle::ConstantTimeEq as _;
use zeroize::Zeroizing;

/// What an item is checked against.
#[derive(Clone, Copy, Debug)]
pub struct Incoming<'a> {
    /// The device book of the network. The sender must be active in it.
    pub book: &'a Book,
    /// This device.
    pub device_id: DeviceId,
    /// The receive keys of this device that are not destroyed yet.
    pub receive_keys: &'a [ReceiveKey],
    /// The items already accepted.
    pub replays: &'a ReplayGuard,
    /// The largest padded length accepted: [`crate::padding::RELAY_MAX_PADDED_LEN`] through the relay, or more on the
    /// local network.
    pub max_padded_len: u64,
    /// Now (Unix time in milliseconds).
    pub now: u64,
}

/// An item being received. Its header is verified; its chunks are given to [`Self::push`], in order.
///
/// What is written before [`Self::finish`] succeeds is **provisional**: the caller keeps it in a temporary place, and
/// erases it if anything fails.
pub struct ItemReceiver {
    sender: DeviceId,
    item_id: ItemId,
    item_digest: [u8; 32],
    created_at: u64,
    layout: Layout,
    expected_digest: [u8; 32],
    cipher: ChunkCipher,
    digest: Sha256,
    next: u32,
    content: ContentReader,
    /// Set as soon as a chunk is refused: nothing can save the item then, even if the caller goes on.
    failed: bool,
}

/// An item that passed every check. Before using it, the app stores the [`ReplayGuard`]; then it publishes the
/// content, and only then sends the acknowledgement, which can only be made from this.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcceptedItem {
    pub(crate) item_id: ItemId,
    pub(crate) item_digest: [u8; 32],
    sender: DeviceId,
    created_at: u64,
    description: Description,
}

impl AcceptedItem {
    /// The identifier of the item.
    #[must_use]
    pub fn item_id(&self) -> ItemId {
        self.item_id
    }

    /// The device that sent the item.
    #[must_use]
    pub fn sender(&self) -> DeviceId {
        self.sender
    }

    /// When it was made, according to the clock of the sender, in milliseconds since 1970.
    #[must_use]
    pub fn created_at(&self) -> u64 {
        self.created_at
    }

    /// The kind of item and what goes with it.
    #[must_use]
    pub fn description(&self) -> &Description {
        &self.description
    }
}

impl SealedItem {
    /// Verifies this item and opens its envelope. The chunks can then be decrypted.
    ///
    /// # Errors
    /// If the item is not acceptable. Nothing of it may be used then.
    pub fn open(&self, incoming: &Incoming<'_>) -> Result<ItemReceiver> {
        let header = &self.header;
        if header.network_id != incoming.book.network_id() {
            return Err(Error::WrongNetwork);
        }
        if header.suite < incoming.book.state().minimum_suite() {
            return Err(Error::UnsupportedSuite);
        }
        if header.layout.padded_len < MIN_PADDED_LEN {
            return Err(Error::InvalidLength);
        }
        if header.layout.padded_len > incoming.max_padded_len {
            return Err(Error::TooLarge);
        }
        self.verify_signature(incoming.book.active_device(header.sender)?.identity())?;
        incoming.replays.check(header.sender, header.item_id, header.created_at, incoming.now)?;

        let ours = self.envelopes.iter().find(|envelope| envelope.recipient == incoming.device_id);
        let ours = ours.ok_or(Error::NotForUs)?;
        let receive_key = incoming
            .receive_keys
            .iter()
            .find(|key| key.epoch() == ours.epoch && incoming.now <= key.not_after())
            .ok_or(Error::NoReceiveKey)?;
        let info = header.envelope_info(ours.recipient, ours.epoch);
        let opened =
            envelope::open(receive_key.secret(), &ours.encapsulated, &info, &header.envelope_aad(), &ours.wrapped_key)?;
        let key: ContentKey = Zeroizing::new(opened.as_slice().try_into().map_err(|_| Error::Decryption)?);
        if !bool::from(key_commitment(&key).ct_eq(&header.key_commitment)) {
            return Err(Error::Decryption);
        }

        Ok(ItemReceiver {
            sender: header.sender,
            item_id: header.item_id,
            item_digest: self.digest(),
            created_at: header.created_at,
            layout: header.layout,
            expected_digest: header.ciphertext_digest,
            cipher: header.cipher(&key),
            digest: hasher("ciphertext"),
            next: 0,
            content: ContentReader::default(),
            failed: false,
        })
    }
}

impl ItemReceiver {
    /// The description of the item, once the first chunk has been decrypted. It is as provisional as the content.
    #[must_use]
    pub fn description(&self) -> Option<&Description> {
        self.content.description()
    }

    /// Decrypts the next chunk and writes its content to `output`.
    ///
    /// # Errors
    /// If the chunk is not the expected one, or if `output` fails. The whole item must then be abandoned.
    pub fn push(&mut self, chunk: &[u8], output: &mut impl Write) -> Result<()> {
        let result = if self.failed { Err(Error::InvalidContent) } else { self.push_next(chunk, output) };
        self.failed = result.is_err();
        result
    }

    fn push_next(&mut self, chunk: &[u8], output: &mut impl Write) -> Result<()> {
        let expected = self.layout.chunk_len(self.next).ok_or(Error::InvalidLength)?;
        if Some(wide(chunk.len())) != expected.checked_add(TAG_LEN) {
            return Err(Error::InvalidLength);
        }
        self.digest.update(chunk);
        let plaintext = self.cipher.open(self.next, chunk)?;
        self.next = self.next.checked_add(1).ok_or(Error::InvalidLength)?;
        self.content.push(&plaintext, output)
    }

    /// Ends the reception: checks that every chunk came, that they are the ones the sender signed, that the sender was
    /// not removed meanwhile, and that the item was not accepted meanwhile through another path. The item is then recorded as accepted.
    ///
    /// # Errors
    /// If the item must be refused. Everything written to `output` must then be erased.
    pub fn finish(self, book: &Book, replays: &mut ReplayGuard, now: u64) -> Result<AcceptedItem> {
        if self.failed {
            return Err(Error::InvalidContent);
        }
        if self.next != self.layout.chunk_count {
            return Err(Error::InvalidLength);
        }
        let digest: [u8; 32] = self.digest.finalize().into();
        if digest != self.expected_digest {
            return Err(Error::Decryption);
        }
        let description = self.content.finish()?;
        book.active_device(self.sender)?;
        replays.check(self.sender, self.item_id, self.created_at, now)?;
        replays.record(self.sender, self.item_id, now);
        Ok(AcceptedItem {
            item_id: self.item_id,
            item_digest: self.item_digest,
            sender: self.sender,
            created_at: self.created_at,
            description,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SUITE_1;
    use crate::content::Kind;
    use crate::device::DeviceKeys;
    use crate::id::BookHead;
    use crate::item::Header;
    use crate::receive_key::{EPOCH_MS, RecipientKey, expiry};
    use crate::rng::system_rng;
    use crate::sending::wrap_key;
    use crate::testing::network;

    const EPOCH: u64 = 20_000;
    const NOW: u64 = EPOCH * EPOCH_MS;

    /// A sender that knows the format and breaks one rule at a time, and an honest receiver.
    struct Scene {
        /// The only device of the network: it sends to itself, which changes nothing for these tests.
        device: DeviceKeys,
        book: Book,
        receive_keys: [ReceiveKey; 1],
        recipient: RecipientKey,
        key: ContentKey,
        plaintext: Vec<u8>,
    }

    impl Scene {
        fn new() -> Self {
            let mut rng = system_rng().unwrap();
            let (device, book) = network();
            let receive_key = ReceiveKey::generate(&mut rng, EPOCH, expiry(EPOCH, 24));
            let announcement = receive_key.announce(device.identity(), book.network_id()).unwrap();
            let mut plaintext = Description::new(Kind::Text).encode_prefix(5).unwrap();
            plaintext.extend_from_slice(b"hello\x80");
            plaintext.resize(256, 0);
            Self {
                recipient: announcement.verify(&book).unwrap(),
                device,
                book,
                receive_keys: [receive_key],
                key: Zeroizing::new([3; 32]),
                plaintext,
            }
        }

        /// Encrypts the plaintext as one chunk, then signs the header once `change` has modified it.
        fn seal(&self, change: impl FnOnce(&mut Header)) -> (SealedItem, Vec<u8>) {
            let mut header = Header {
                suite: SUITE_1,
                item_id: ItemId([4; 16]),
                network_id: self.book.network_id(),
                sender: self.device.device_id(),
                created_at: NOW,
                book_head: BookHead([5; 32]),
                key_commitment: key_commitment(&self.key),
                nonce_prefix: [6; 19],
                layout: Layout::new(wide(self.plaintext.len())).unwrap(),
                ciphertext_digest: [0; 32],
            };
            let chunk = header.cipher(&self.key).seal(0, &self.plaintext).unwrap();
            header.ciphertext_digest = hasher("ciphertext").chain_update(&chunk).finalize().into();
            change(&mut header);
            let envelopes = wrap_key(&mut system_rng().unwrap(), &header, &self.key, &[self.recipient]).unwrap();
            (SealedItem::sign(header, envelopes, self.device.identity()), chunk)
        }

        fn receive(&self, item: &SealedItem, chunk: &[u8]) -> Result<Vec<u8>> {
            let mut replays = ReplayGuard::new();
            let mut receiver = item.open(&Incoming {
                book: &self.book,
                device_id: self.device.device_id(),
                receive_keys: &self.receive_keys,
                replays: &replays,
                max_padded_len: 1024,
                now: NOW,
            })?;
            let mut output = Vec::new();
            // Goes on after an error, like a careless caller: `finish` must still refuse the item.
            let pushed = receiver.push(chunk, &mut output);
            let finished = receiver.finish(&self.book, &mut replays, NOW);
            assert!(pushed.is_ok() || finished.is_err());
            pushed.and(finished).map(|_| output)
        }
    }

    #[test]
    fn accepts_what_follows_the_rules() {
        let scene = Scene::new();
        let (item, chunk) = scene.seal(|_| ());
        assert_eq!(scene.receive(&SealedItem::decode(&item.encode()).unwrap(), &chunk).unwrap(), b"hello");
    }

    /// Every recipient knows the content key: only the signed digest stops one of them, helped by the relay, from
    /// giving the others something else.
    #[test]
    fn refuses_a_chunk_encrypted_again_with_the_right_key() {
        let mut scene = Scene::new();
        let (item, original) = scene.seal(|_| ());
        let hello = scene.plaintext.windows(5).position(|bytes| bytes == b"hello").unwrap();
        scene.plaintext[hello..hello + 5].copy_from_slice(b"HELLO");
        let (_, replaced) = scene.seal(|_| ());
        assert_eq!(item.header.cipher(&scene.key).open(0, &replaced).unwrap().as_slice(), scene.plaintext);
        assert!(matches!(scene.receive(&item, &replaced), Err(Error::Decryption)));
        scene.receive(&item, &original).unwrap();
    }

    #[test]
    fn refuses_a_key_that_is_not_the_committed_one() {
        let scene = Scene::new();
        let (item, chunk) = scene.seal(|header| header.key_commitment[0] ^= 1);
        assert!(matches!(scene.receive(&item, &chunk), Err(Error::Decryption)));
    }

    #[test]
    fn refuses_lengths_that_break_the_rules() {
        let mut scene = Scene::new();
        let (item, _) = scene.seal(|header| header.layout.chunk_count = 2);
        assert!(matches!(SealedItem::decode(&item.encode()), Err(Error::InvalidLength)));
        scene.plaintext.truncate(255);
        let (item, chunk) = scene.seal(|_| ());
        assert!(matches!(scene.receive(&item, &chunk), Err(Error::InvalidLength)));
    }

    #[test]
    fn a_refused_chunk_condemns_the_item() {
        let mut scene = Scene::new();
        *scene.plaintext.last_mut().unwrap() = 1; // something hidden in the padding
        let (item, chunk) = scene.seal(|_| ());
        assert!(matches!(scene.receive(&item, &chunk), Err(Error::InvalidContent)));
    }

    #[test]
    fn refuses_bad_lists_of_recipients() {
        let scene = Scene::new();
        let (item, _) = scene.seal(|_| ());
        let envelope = item.envelopes.first().unwrap();
        let with = |ids: &[u8]| {
            let mut item = item.clone();
            item.envelopes = ids
                .iter()
                .map(|&id| crate::item::Envelope { recipient: DeviceId([id; 16]), ..envelope.clone() })
                .collect();
            SealedItem::decode(&item.encode())
        };
        with(&(0..32).collect::<Vec<_>>()).unwrap();
        for ids in [&[][..], &[1, 1], &[2, 1], &(0..33).collect::<Vec<_>>()] {
            assert!(with(ids).is_err(), "{ids:?}");
        }
    }
}
