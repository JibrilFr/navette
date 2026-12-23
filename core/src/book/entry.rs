//! Signed entries of the device book (`docs/protocol.md` §4.1). Their envelope never changes.

use super::operation::Operation;
use crate::cbor::{DecodeError, Reader, Writer, wide};
use crate::hash;
use crate::id::{DeviceId, EntryId, NetworkId};
use crate::sign::{Context, IdentityKey, IdentityPublicKey, Signature};
use crate::{Error, Result};

/// The largest encoded entry. A move of 32 devices with every rule and the longest names is just below.
pub const MAX_ENTRY_LEN: usize = 65_536;

/// The most parents an entry can have. Otherwise, whoever makes thousands of entries in parallel would leave no room
/// in the next one, which names them all.
pub(crate) const MAX_PARENTS: usize = 128;

/// Who made an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Author {
    /// A device.
    Device(DeviceId),
    /// The person, with the recovery words.
    Recovery,
}

const RECOVERY: &str = "recovery";

impl Author {
    pub(crate) fn write(self, writer: &mut Writer) {
        match self {
            Self::Device(device) => writer.bytes(device.as_bytes()),
            Self::Recovery => writer.text(RECOVERY),
        };
    }

    pub(crate) fn read(reader: &mut Reader<'_>) -> Result<Self> {
        let mut ahead = reader.clone();
        match ahead.text() {
            Ok(RECOVERY) => {
                *reader = ahead;
                Ok(Self::Recovery)
            }
            Ok(_) => Err(DecodeError::OutOfRange.into()),
            Err(_) => Ok(Self::Device(DeviceId(reader.fixed()?))),
        }
    }
}

/// What the author of an entry signs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Body {
    /// Absent from the genesis entry only, which defines it.
    pub(crate) network_id: Option<NetworkId>,
    /// Sorted.
    pub(crate) parents: Vec<EntryId>,
    pub(crate) author: Author,
    pub(crate) lamport: u64,
    pub(crate) created_at: u64,
    pub(crate) operation: Operation,
}

/// A signed entry. Reading one checks its form only; [`super::Book::insert`] checks the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub(crate) body: Body,
    signature: Signature,
    id: EntryId,
    encoded: Vec<u8>,
}

impl Entry {
    /// The identifier of the entry.
    #[must_use]
    pub fn id(&self) -> EntryId {
        self.id
    }

    /// Who made the entry.
    #[must_use]
    pub fn author(&self) -> Author {
        self.body.author
    }

    /// When the entry was made, according to its author (Unix time in milliseconds): only to be shown to people.
    #[must_use]
    pub fn created_at(&self) -> u64 {
        self.body.created_at
    }

    /// What the entry changes.
    #[must_use]
    pub fn operation(&self) -> &Operation {
        &self.body.operation
    }

    /// The encoded entry.
    #[must_use]
    pub fn encoded(&self) -> &[u8] {
        &self.encoded
    }

    /// Entries that carry a group secret also travel unencrypted, so that a device that does not have it yet can read
    /// them (§4.7).
    #[must_use]
    pub fn travels_in_clear(&self) -> bool {
        self.body.operation.sealed_group_secret().is_some()
    }

    /// Reads an entry, without verifying it.
    ///
    /// # Errors
    /// If it is malformed.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_ENTRY_LEN {
            return Err(Error::TooLarge);
        }
        let mut reader = Reader::new(bytes);
        let entry = Self::read(&mut reader, false)?;
        reader.finish()?;
        Ok(entry)
    }

    /// Position of the entry in the common order: ancestors always come first, since their `lamport` is smaller.
    pub(crate) fn order(&self) -> (u64, EntryId) {
        (self.body.lamport, self.id)
    }

    pub(crate) fn sign(body: Body, key: &IdentityKey) -> Self {
        let signature = key.sign(Context::BookEntry, &body.encode());
        Self::new(body, signature)
    }

    pub(crate) fn verify(&self, key: IdentityPublicKey) -> Result<()> {
        key.verify(Context::BookEntry, &self.body.encode(), &self.signature)
    }

    pub(crate) fn new(body: Body, signature: Signature) -> Self {
        let mut writer = Writer::new();
        writer.array(2).encoded(&body.encode()).bytes(&signature);
        let encoded = writer.into_bytes();
        Self { body, signature, id: EntryId(hash::hash("entry", &encoded)), encoded }
    }

    pub(crate) fn read(reader: &mut Reader<'_>, nested: bool) -> Result<Self> {
        reader.array_of(2)?;
        let mut map = reader.map()?;
        let network_id = if reader.optional_key(&mut map, 1)? { Some(NetworkId(reader.fixed()?)) } else { None };
        reader.key(&mut map, 2)?;
        let count = reader.array()?;
        if count > MAX_PARENTS {
            return Err(Error::InvalidEntry("too many parents"));
        }
        let mut parents = Vec::with_capacity(count);
        for _ in 0..count {
            parents.push(EntryId(reader.fixed()?));
        }
        if !parents.is_sorted_by(|a, b| a < b) {
            return Err(DecodeError::NotSorted.into());
        }
        reader.key(&mut map, 3)?;
        let author = Author::read(reader)?;
        reader.key(&mut map, 4)?;
        let lamport = reader.uint()?;
        reader.key(&mut map, 5)?;
        let created_at = reader.uint()?;
        reader.key(&mut map, 6)?;
        let code = reader.uint()?;
        reader.key(&mut map, 7)?;
        let operation = Operation::decode(code, reader.bytes()?, nested)?;
        reader.end(&map)?;
        let signature = reader.fixed()?;

        let body = Body { network_id, parents, author, lamport, created_at, operation };
        body.check_genesis()?;
        Ok(Self::new(body, signature))
    }
}

impl Body {
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.map(if self.network_id.is_some() { 7 } else { 6 });
        if let Some(network_id) = self.network_id {
            writer.uint(1).bytes(network_id.as_bytes());
        }
        writer.uint(2).array(self.parents.len());
        for parent in &self.parents {
            writer.bytes(parent.as_bytes());
        }
        writer.uint(3);
        self.author.write(&mut writer);
        writer.uint(4).uint(self.lamport);
        writer.uint(5).uint(self.created_at);
        writer.uint(6).uint(self.operation.code());
        writer.uint(7).bytes(&self.operation.encode_body());
        writer.into_bytes()
    }

    /// Checks that the genesis entry, and only it, has no network, no parents and a `lamport` of 0.
    fn check_genesis(&self) -> Result<()> {
        let is_consistent = if let Operation::Genesis(genesis) = &self.operation {
            self.network_id.is_none()
                && self.parents.is_empty()
                && self.lamport == 0
                && self.author == Author::Device(genesis.device.device_id())
        } else {
            self.network_id.is_some() && !self.parents.is_empty()
        };
        if is_consistent { Ok(()) } else { Err(Error::InvalidEntry("inconsistent beginning of a book")) }
    }
}

/// `network_id` of the book that starts with `genesis`.
pub(crate) fn network_id(genesis: EntryId) -> NetworkId {
    NetworkId(hash::hash16("network-id", genesis.as_bytes()))
}

/// `book_head`: the fingerprint of a set of heads, which must be sorted.
pub(crate) fn book_head(heads: &[EntryId]) -> crate::id::BookHead {
    let mut writer = Writer::new();
    writer.array(heads.len());
    for head in heads {
        writer.bytes(head.as_bytes());
    }
    debug_assert!(wide(heads.len()) > 0, "a book has at least its genesis entry");
    crate::id::BookHead(hash::hash("book-head", &writer.into_bytes()))
}
