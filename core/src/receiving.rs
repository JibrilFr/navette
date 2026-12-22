//! Opening items (`docs/protocol.md` §5.5), one chunk at a time.

use crate::cbor::wide;
use crate::content::Description;
use crate::content_reader::ContentReader;
use crate::hash::hasher;
use crate::id::{DeviceId, ItemId, NetworkId};
use crate::item::SealedItem;
use crate::padding::MIN_PADDED_LEN;
use crate::receive_key::ReceiveKey;
use crate::replay::ReplayGuard;
use crate::sign::IdentityPublicKey;
use crate::stream::{ChunkCipher, ContentKey, Layout, TAG_LEN, key_commitment};
use crate::{Error, Result, envelope};
use sha2::{Digest as _, Sha256};
use std::io::Write;
use subtle::ConstantTimeEq as _;
use zeroize::Zeroizing;

/// What an item is checked against.
#[derive(Clone, Copy, Debug)]
pub struct Incoming<'a> {
    /// The network of this device.
    pub network_id: NetworkId,
    /// This device.
    pub device_id: DeviceId,
    /// The minimum suite of the device book.
    pub minimum_suite: u64,
    /// The identity key of the sender, taken from the device book. The caller has already checked that the sender is
    /// active.
    pub sender: IdentityPublicKey,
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
    created_at: u64,
    layout: Layout,
    expected_digest: [u8; 32],
    cipher: ChunkCipher,
    digest: Sha256,
    next: u32,
    content: ContentReader,
}

impl SealedItem {
    /// Verifies this item and opens its envelope. The chunks can then be decrypted.
    ///
    /// # Errors
    /// If the item is not acceptable. Nothing of it may be used then.
    pub fn open(&self, incoming: &Incoming<'_>) -> Result<ItemReceiver> {
        let header = &self.header;
        if header.network_id != incoming.network_id {
            return Err(Error::WrongNetwork);
        }
        if header.suite < incoming.minimum_suite {
            return Err(Error::UnsupportedSuite);
        }
        if header.layout.padded_len < MIN_PADDED_LEN {
            return Err(Error::InvalidLength);
        }
        if header.layout.padded_len > incoming.max_padded_len {
            return Err(Error::TooLarge);
        }
        if incoming.sender.device_id() != header.sender {
            return Err(Error::WrongDevice);
        }
        self.verify_signature(incoming.sender)?;
        incoming
            .replays
            .check(header.sender, header.item_id, header.created_at, incoming.now)?;

        let ours = self
            .envelopes
            .iter()
            .find(|envelope| envelope.recipient == incoming.device_id);
        let ours = ours.ok_or(Error::NotForUs)?;
        let receive_key = incoming
            .receive_keys
            .iter()
            .find(|key| key.epoch() == ours.epoch && incoming.now <= key.not_after())
            .ok_or(Error::NoReceiveKey)?;
        let info = header.envelope_info(ours.recipient, ours.epoch);
        let opened = envelope::open(
            receive_key.secret(),
            &ours.encapsulated,
            &info,
            &header.envelope_aad(),
            &ours.wrapped_key,
        )?;
        let key: ContentKey = Zeroizing::new(opened.as_slice().try_into().map_err(|_| Error::Decryption)?);
        if !bool::from(key_commitment(&key).ct_eq(&header.key_commitment)) {
            return Err(Error::Decryption);
        }

        Ok(ItemReceiver {
            sender: header.sender,
            item_id: header.item_id,
            created_at: header.created_at,
            layout: header.layout,
            expected_digest: header.ciphertext_digest,
            cipher: header.cipher(&key),
            digest: hasher("ciphertext"),
            next: 0,
            content: ContentReader::default(),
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
        let expected = self.layout.chunk_len(self.next).ok_or(Error::InvalidLength)?;
        if Some(wide(chunk.len())) != expected.checked_add(TAG_LEN) {
            return Err(Error::InvalidLength);
        }
        self.digest.update(chunk);
        let plaintext = self.cipher.open(self.next, chunk)?;
        self.next = self.next.checked_add(1).ok_or(Error::InvalidLength)?;
        self.content.push(&plaintext, output)
    }

    /// Ends the reception: checks that every chunk came, that they are the ones the sender signed, and that the item
    /// was not accepted meanwhile through another path. The item is then recorded as accepted.
    ///
    /// # Errors
    /// If the item must be refused. Everything written to `output` must then be erased.
    pub fn finish(self, replays: &mut ReplayGuard, now: u64) -> Result<Description> {
        if self.next != self.layout.chunk_count {
            return Err(Error::InvalidLength);
        }
        let digest: [u8; 32] = self.digest.finalize().into();
        if digest != self.expected_digest {
            return Err(Error::Decryption);
        }
        let description = self.content.finish()?;
        replays.check(self.sender, self.item_id, self.created_at, now)?;
        replays.record(self.sender, self.item_id, now);
        Ok(description)
    }
}
