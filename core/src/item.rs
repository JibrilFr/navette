//! Sealed items (`docs/protocol.md` §5.3 and §5.4): what travels before the encrypted chunks.

use crate::cbor::{DecodeError, Reader, Writer};
use crate::hash::{hash, label};
use crate::id::{BookHead, DeviceId, ItemId, NetworkId};
use crate::sign::{Context, IdentityKey, IdentityPublicKey, Signature};
use crate::stream::{ChunkCipher, ContentKey, Layout, NONCE_PREFIX_LEN};
use crate::{Error, PROTOCOL_VERSION, Result, is_defined_suite};

/// The most recipients an item can have: the most devices of a network (`docs/protocol.md` §14).
pub const MAX_RECIPIENTS: usize = 32;

/// The marker that ends the content, before the zeros of the padding.
pub(crate) const PADDING_MARKER: u8 = 0x80;

/// The signed description of the encrypted content. The relay can read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Header {
    pub(crate) suite: u64,
    pub(crate) item_id: ItemId,
    pub(crate) network_id: NetworkId,
    pub(crate) sender: DeviceId,
    pub(crate) created_at: u64,
    pub(crate) book_head: BookHead,
    pub(crate) key_commitment: [u8; 32],
    pub(crate) nonce_prefix: [u8; NONCE_PREFIX_LEN],
    pub(crate) layout: Layout,
    pub(crate) ciphertext_digest: [u8; 32],
}

impl Header {
    fn encode(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.map(12);
        writer.uint(1).uint(u64::from(PROTOCOL_VERSION));
        writer.uint(2).uint(self.suite);
        writer.uint(3).bytes(self.item_id.as_bytes());
        writer.uint(4).bytes(self.network_id.as_bytes());
        writer.uint(5).bytes(self.sender.as_bytes());
        writer.uint(6).uint(self.created_at);
        writer.uint(7).bytes(self.book_head.as_bytes());
        writer.uint(8).bytes(&self.key_commitment);
        writer.uint(9).bytes(&self.nonce_prefix);
        writer.uint(10).uint(self.layout.padded_len);
        writer.uint(11).uint(u64::from(self.layout.chunk_count));
        writer.uint(12).bytes(&self.ciphertext_digest);
        writer.into_bytes()
    }

    fn decode(reader: &mut Reader<'_>) -> Result<Self> {
        let mut map = reader.map()?;
        reader.key(&mut map, 1)?;
        if reader.uint()? != u64::from(PROTOCOL_VERSION) {
            return Err(Error::UnsupportedVersion);
        }
        reader.key(&mut map, 2)?;
        let suite = reader.uint()?;
        if !is_defined_suite(suite) {
            return Err(Error::UnsupportedSuite);
        }
        reader.key(&mut map, 3)?;
        let item_id = ItemId(reader.fixed()?);
        reader.key(&mut map, 4)?;
        let network_id = NetworkId(reader.fixed()?);
        reader.key(&mut map, 5)?;
        let sender = DeviceId(reader.fixed()?);
        reader.key(&mut map, 6)?;
        let created_at = reader.uint()?;
        reader.key(&mut map, 7)?;
        let book_head = BookHead(reader.fixed()?);
        reader.key(&mut map, 8)?;
        let key_commitment = reader.fixed()?;
        reader.key(&mut map, 9)?;
        let nonce_prefix = reader.fixed()?;
        reader.key(&mut map, 10)?;
        let layout = Layout::new(reader.uint()?)?;
        reader.key(&mut map, 11)?;
        if reader.uint()? != u64::from(layout.chunk_count) {
            return Err(Error::InvalidLength);
        }
        reader.key(&mut map, 12)?;
        let ciphertext_digest = reader.fixed()?;
        reader.end(&map)?;
        Ok(Self {
            suite,
            item_id,
            network_id,
            sender,
            created_at,
            book_head,
            key_commitment,
            nonce_prefix,
            layout,
            ciphertext_digest,
        })
    }

    /// What the envelopes are bound to, besides their own `info`.
    pub(crate) fn envelope_aad(&self) -> [u8; 32] {
        hash("header", &self.encode())
    }

    pub(crate) fn envelope_info(&self, recipient: DeviceId, epoch: u64) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.array(6);
        writer
            .bytes(self.network_id.as_bytes())
            .bytes(self.sender.as_bytes())
            .bytes(recipient.as_bytes());
        writer.bytes(self.item_id.as_bytes()).uint(epoch).uint(self.suite);
        let mut info = label("envelope");
        info.extend_from_slice(&writer.into_bytes());
        info
    }

    pub(crate) fn cipher(&self, key: &ContentKey) -> ChunkCipher {
        ChunkCipher::new(key, self.nonce_prefix, self.item_id, self.layout)
    }
}

/// The content key of an item, encrypted for one recipient.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Envelope {
    pub(crate) recipient: DeviceId,
    pub(crate) epoch: u64,
    pub(crate) encapsulated: [u8; 32],
    pub(crate) wrapped_key: [u8; 48],
}

/// Everything about an item except its encrypted chunks, which travel after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedItem {
    pub(crate) header: Header,
    pub(crate) envelopes: Vec<Envelope>,
    signature: Signature,
}

impl SealedItem {
    /// The identifier of the item.
    #[must_use]
    pub fn item_id(&self) -> ItemId {
        self.header.item_id
    }

    /// The device that claims to have sent the item. It is only a claim until the item is opened.
    #[must_use]
    pub fn sender(&self) -> DeviceId {
        self.header.sender
    }

    /// The state of the device book known by the sender. If it is unknown here, the book is synchronised first.
    #[must_use]
    pub fn book_head(&self) -> BookHead {
        self.header.book_head
    }

    /// When the item was made, by the sender's clock (Unix time in milliseconds).
    #[must_use]
    pub fn created_at(&self) -> u64 {
        self.header.created_at
    }

    /// The number of encrypted chunks that follow.
    #[must_use]
    pub fn chunk_count(&self) -> u32 {
        self.header.layout.chunk_count
    }

    /// The fingerprint that an acknowledgement carries.
    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        hash("sealed-item", &self.encode())
    }

    /// Returns the encoded sealed item.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.map(3);
        writer.uint(1).encoded(&self.header.encode());
        writer.uint(2).encoded(&encode_envelopes(&self.envelopes));
        writer.uint(3).bytes(&self.signature);
        writer.into_bytes()
    }

    /// Reads a sealed item, without verifying it.
    ///
    /// # Errors
    /// If the bytes are malformed, or made by an unknown version or suite.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        let mut map = reader.map()?;
        reader.key(&mut map, 1)?;
        let header = Header::decode(&mut reader)?;
        reader.key(&mut map, 2)?;
        let envelopes = decode_envelopes(&mut reader)?;
        reader.key(&mut map, 3)?;
        let signature = reader.fixed()?;
        reader.end(&map)?;
        reader.finish()?;
        Ok(Self {
            header,
            envelopes,
            signature,
        })
    }

    pub(crate) fn sign(header: Header, envelopes: Vec<Envelope>, sender: &IdentityKey) -> Self {
        let signature = sender.sign(Context::Item, &signed_part(&header, &envelopes));
        Self {
            header,
            envelopes,
            signature,
        }
    }

    pub(crate) fn verify_signature(&self, sender: IdentityPublicKey) -> Result<()> {
        sender.verify(
            Context::Item,
            &signed_part(&self.header, &self.envelopes),
            &self.signature,
        )
    }
}

fn encode_envelopes(envelopes: &[Envelope]) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.array(envelopes.len());
    for envelope in envelopes {
        writer.map(4);
        writer.uint(1).bytes(envelope.recipient.as_bytes());
        writer.uint(2).uint(envelope.epoch);
        writer.uint(3).bytes(&envelope.encapsulated);
        writer.uint(4).bytes(&envelope.wrapped_key);
    }
    writer.into_bytes()
}

fn decode_envelopes(reader: &mut Reader<'_>) -> Result<Vec<Envelope>> {
    let count = reader.array()?;
    if count == 0 || count > MAX_RECIPIENTS {
        return Err(Error::InvalidRecipients);
    }
    let mut envelopes: Vec<Envelope> = Vec::with_capacity(count);
    for _ in 0..count {
        let mut map = reader.map()?;
        reader.key(&mut map, 1)?;
        let recipient = DeviceId(reader.fixed()?);
        if envelopes.last().is_some_and(|previous| previous.recipient >= recipient) {
            return Err(DecodeError::NotSorted.into());
        }
        reader.key(&mut map, 2)?;
        let epoch = reader.uint()?;
        reader.key(&mut map, 3)?;
        let encapsulated = reader.fixed()?;
        reader.key(&mut map, 4)?;
        let wrapped_key = reader.fixed()?;
        reader.end(&map)?;
        envelopes.push(Envelope {
            recipient,
            epoch,
            encapsulated,
            wrapped_key,
        });
    }
    Ok(envelopes)
}

fn signed_part(header: &Header, envelopes: &[Envelope]) -> Vec<u8> {
    let mut writer = Writer::new();
    writer
        .array(2)
        .encoded(&header.encode())
        .encoded(&encode_envelopes(envelopes));
    writer.into_bytes()
}
