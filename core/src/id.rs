//! Identifiers (`docs/protocol.md` §3). They are public.

use std::fmt;

macro_rules! identifier {
    ($(#[$doc:meta])* $name:ident, $length:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub [u8; $length]);

        impl $name {
            /// Returns the bytes of the identifier.
            #[must_use]
            pub fn as_bytes(&self) -> &[u8] {
                &self.0
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}(", stringify!($name))?;
                for byte in self.0 {
                    write!(f, "{byte:02x}")?;
                }
                write!(f, ")")
            }
        }
    };
}

identifier!(
    /// Identifies a device: derived from its identity key.
    DeviceId,
    16
);
identifier!(
    /// Identifies the network of one person: derived from the first entry of its device book.
    NetworkId,
    16
);
identifier!(
    /// Identifies an item: chosen at random by its sender.
    ItemId,
    16
);
identifier!(
    /// Fingerprint of what a device knows of the device book.
    BookHead,
    32
);
identifier!(
    /// Identifies an entry of the device book: the hash of the signed entry.
    EntryId,
    32
);
