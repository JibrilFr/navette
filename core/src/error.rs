//! The errors of the core. They never contain a secret nor a content.

use crate::cbor::DecodeError;

/// Result of a core operation.
pub type Result<T> = std::result::Result<T, Error>;

/// Why a core operation failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The bytes are not a valid structure of the protocol.
    #[error("malformed data: {0}")]
    Decode(#[from] DecodeError),
    /// The data was made by a version of the protocol this crate does not know.
    #[error("unsupported protocol version")]
    UnsupportedVersion,
    /// The cipher suite is unknown, or below the minimum of the network.
    #[error("unsupported or too weak cipher suite")]
    UnsupportedSuite,
    /// The data belongs to another network.
    #[error("data of another network")]
    WrongNetwork,
    /// The data claims an author that is not the one whose key was given.
    #[error("the key does not belong to the claimed device")]
    WrongDevice,
    /// The device does not belong to the network now: unknown, removed or paused.
    #[error("the device does not belong to the network")]
    NotActive,
    /// A public key is not acceptable (`docs/protocol.md` §1.3).
    #[error("invalid public key")]
    InvalidKey,
    /// A signature does not verify.
    #[error("invalid signature")]
    BadSignature,
    /// A receive key announcement is valid for too long.
    #[error("the receive key is announced for too long")]
    InvalidLifetime,
    /// The item has no recipient, too many, or the same one twice.
    #[error("invalid list of recipients")]
    InvalidRecipients,
    /// The item has no envelope for this device.
    #[error("the item is not addressed to this device")]
    NotForUs,
    /// The receive key of the envelope is unknown, destroyed or expired.
    #[error("no usable receive key for this item")]
    NoReceiveKey,
    /// A device that is not active knows the group secret: it must be replaced before it protects anything else.
    #[error("the group secret must be replaced first")]
    StaleGroupSecret,
    /// Decryption failed: the data was modified, or is not meant for this key.
    #[error("decryption failed")]
    Decryption,
    /// Encryption failed.
    #[error("encryption failed")]
    Encryption,
    /// The lengths announced by an item do not match each other or what was received.
    #[error("inconsistent lengths")]
    InvalidLength,
    /// The item is larger than allowed.
    #[error("the item is too large")]
    TooLarge,
    /// The content of an item is not valid once decrypted.
    #[error("invalid content")]
    InvalidContent,
    /// The item was already accepted.
    #[error("the item was already received")]
    Replayed,
    /// The item is older than what the relay may keep.
    #[error("the item is too old")]
    TooOld,
    /// The item comes from the future: a clock is wrong.
    #[error("the item comes from the future")]
    FromTheFuture,
    /// An entry of the device book breaks a rule that does not depend on what else is known.
    #[error("invalid device book entry: {0}")]
    InvalidEntry(&'static str),
    /// The author may not do this, or it makes no sense in the current state of the device book.
    #[error("this change of the device book is not possible")]
    NotAllowed,
    /// The recovery key was used to make two contradictory resets: the network must be started over.
    #[error("the network is frozen: its recovery key was misused")]
    Frozen,
    /// The address is not an acceptable relay address.
    #[error("invalid relay address")]
    InvalidRelay,
    /// The words are not a valid recovery key.
    #[error("invalid recovery words")]
    InvalidWords,
    /// The QR code or the text is not an invitation, or it has expired.
    #[error("invalid or expired invitation")]
    InvalidInvitation,
    /// The other device did not follow the protocol, does not hold the right key, or was too slow.
    #[error("the secure connection with the other device failed")]
    Handshake,
    /// The secure random generator of the system failed.
    #[error("the system could not provide random bytes")]
    Random,
    /// Reading the content or writing the result failed.
    #[error("input or output failed")]
    Io(#[from] std::io::Error),
}

impl From<snow::Error> for Error {
    /// The cause is not kept: whatever it is, the connection is over.
    fn from(_: snow::Error) -> Self {
        Self::Handshake
    }
}
