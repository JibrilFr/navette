//! Acknowledgements (`docs/protocol.md` §6): "I have received your item".

use crate::book::Book;
use crate::cbor::{Reader, Writer};
use crate::id::{DeviceId, ItemId};
use crate::item::SealedItem;
use crate::receiving::AcceptedItem;
use crate::sign::{Context, IdentityKey, Signature};
use crate::{Error, Result};

/// What became of an accepted item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It was placed on the clipboard, or the file was kept.
    Kept,
    /// A later copy had already replaced it.
    Superseded,
    /// The person did not want it: its content was not received.
    Refused,
}

/// A signed acknowledgement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ack {
    item_id: ItemId,
    item_digest: [u8; 32],
    recipient: DeviceId,
    received_at: u64,
    outcome: Outcome,
    signature: Signature,
}

impl Ack {
    /// Acknowledges an item that passed every check.
    #[must_use]
    pub fn new(identity: &IdentityKey, item: &AcceptedItem, received_at: u64, outcome: Outcome) -> Self {
        Self::sign(identity, (item.item_id, item.item_digest), received_at, outcome)
    }

    /// Tells the sender that the person does not want this item, whose content has not come entirely.
    #[must_use]
    pub fn refuse(identity: &IdentityKey, item: &SealedItem, received_at: u64) -> Self {
        Self::sign(identity, (item.item_id(), item.digest()), received_at, Outcome::Refused)
    }

    fn sign(identity: &IdentityKey, item: (ItemId, [u8; 32]), received_at: u64, outcome: Outcome) -> Self {
        let mut ack = Self {
            item_id: item.0,
            item_digest: item.1,
            recipient: identity.device_id(),
            received_at,
            outcome,
            signature: [0; 64],
        };
        ack.signature = identity.sign(Context::Ack, &ack.signed_part());
        ack
    }

    /// The item that was received.
    #[must_use]
    pub fn item_id(&self) -> ItemId {
        self.item_id
    }

    /// The device that says it received the item. It is only a claim until [`Self::verify`] succeeds.
    #[must_use]
    pub fn recipient(&self) -> DeviceId {
        self.recipient
    }

    /// What became of the item.
    #[must_use]
    pub fn outcome(&self) -> Outcome {
        self.outcome
    }

    /// Checks the acknowledgement of `item`, made by a device that belongs to the network now.
    ///
    /// # Errors
    /// If it is not a genuine acknowledgement of this item by one of its recipients.
    pub fn verify(&self, book: &Book, item: &SealedItem) -> Result<()> {
        let identity = book.active_device(self.recipient)?.identity();
        identity.verify(Context::Ack, &self.signed_part(), &self.signature)?;
        if self.item_id != item.item_id() || self.item_digest != item.digest() {
            return Err(Error::BadSignature);
        }
        let addressed = item.envelopes.iter().any(|envelope| envelope.recipient == self.recipient);
        if addressed { Ok(()) } else { Err(Error::InvalidRecipients) }
    }

    /// Returns the encoded acknowledgement.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.array(2).encoded(&self.signed_part()).bytes(&self.signature);
        writer.into_bytes()
    }

    /// Reads an acknowledgement, without verifying it.
    ///
    /// # Errors
    /// If the bytes are malformed.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        reader.array_of(2)?;
        let mut map = reader.map()?;
        reader.key(&mut map, 1)?;
        let item_id = ItemId(reader.fixed()?);
        reader.key(&mut map, 2)?;
        let item_digest = reader.fixed()?;
        reader.key(&mut map, 3)?;
        let recipient = DeviceId(reader.fixed()?);
        reader.key(&mut map, 4)?;
        let received_at = reader.uint()?;
        reader.key(&mut map, 5)?;
        let outcome = match reader.uint()? {
            0 => Outcome::Kept,
            1 => Outcome::Superseded,
            2 => Outcome::Refused,
            _ => return Err(crate::cbor::DecodeError::OutOfRange.into()),
        };
        reader.end(&map)?;
        let signature = reader.fixed()?;
        reader.finish()?;
        Ok(Self { item_id, item_digest, recipient, received_at, outcome, signature })
    }

    fn signed_part(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.map(5);
        writer.uint(1).bytes(self.item_id.as_bytes());
        writer.uint(2).bytes(&self.item_digest);
        writer.uint(3).bytes(self.recipient.as_bytes());
        writer.uint(4).uint(self.received_at);
        writer.uint(5).uint(match self.outcome {
            Outcome::Kept => 0,
            Outcome::Superseded => 1,
            Outcome::Refused => 2,
        });
        writer.into_bytes()
    }
}
