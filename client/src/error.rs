//! The errors of this crate.

/// The result of an operation of this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Why an operation failed. The messages never contain a secret nor a content.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A rule of the protocol was not respected.
    #[error(transparent)]
    Core(#[from] navette_core::Error),
    /// A file could not be read or written.
    #[error("storage: {0}")]
    Io(#[from] std::io::Error),
    /// The protected storage of the platform failed.
    #[error("protected storage: {0}")]
    ProtectedStorage(String),
    /// Something stored is missing or was changed by something else than Navette.
    #[error("the stored data is damaged")]
    Damaged,
    /// Too many items are waiting to be sent.
    #[error("too many items are waiting to be sent")]
    TooManyItems,
    /// The relay cannot be used now.
    #[error(transparent)]
    Relay(#[from] crate::relay::RelayError),
}

impl From<navette_core::cbor::DecodeError> for Error {
    fn from(error: navette_core::cbor::DecodeError) -> Self {
        Self::Core(error.into())
    }
}
