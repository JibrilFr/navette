//! Navette core: protocol, cryptography, devices and synchronisation.
//!
//! This crate has no user interface and no platform code, so it can be tested on any machine.
//! The Android app (through `navette-ffi`) and the Windows app (`navette-desktop`) both use it;
//! neither reimplements any part of it.
//!
//! It implements `docs/protocol.md`; every module names the sections it covers. Nothing here has been audited.

// The core never uses `unsafe`, not even generated: it holds all the cryptography.
#![forbid(unsafe_code)]

pub mod ack;
pub mod book;
pub mod cbor;
pub mod content;
// Only public for fuzzing (`core/fuzz`): apps use `receiving`.
#[doc(hidden)]
pub mod content_reader;
pub mod device;
mod envelope;
mod error;
mod hash;
pub mod icons;
pub mod id;
pub mod invitation;
pub mod item;
pub mod lan;
pub mod message;
pub mod packet;
pub mod padding;
pub mod pairing;
pub mod receive_key;
pub mod receiving;
pub mod recovery;
pub mod relay_frame;
pub mod relay_url;
pub mod replay;
pub mod rng;
pub mod sending;
pub mod sign;
mod stream;
#[cfg(test)]
mod testing;
pub mod words;

pub use error::{Error, Result};

/// Version of the Navette wire protocol implemented by this crate.
///
/// Every app and relay announces it, so that old and new versions can tell whether they
/// understand each other.
pub const PROTOCOL_VERSION: u16 = 1;

/// The only cipher suite defined so far (`docs/protocol.md` §2).
pub const SUITE_1: u64 = 1;

/// Tells whether a cipher suite is defined by this version of the protocol.
#[must_use]
pub fn is_defined_suite(suite: u64) -> bool {
    suite == SUITE_1
}

/// Returns the version of this crate, as declared in its `Cargo.toml`.
///
/// ```
/// assert!(!navette_core::crate_version().is_empty());
/// ```
#[must_use]
pub fn crate_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_version_starts_at_one() {
        assert_eq!(PROTOCOL_VERSION, 1);
    }

    #[test]
    fn crate_version_matches_the_manifest() {
        assert_eq!(crate_version(), env!("CARGO_PKG_VERSION"));
    }
}
