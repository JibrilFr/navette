//! Navette core: protocol, cryptography, devices and synchronisation.
//!
//! This crate has no user interface and no platform code, so it can be tested on any machine.
//! The Android app (through `navette-ffi`) and the Windows app (`navette-desktop`) both use it;
//! neither reimplements any part of it.

// The core never uses `unsafe`, not even generated: it holds all the cryptography.
#![forbid(unsafe_code)]

/// Version of the Navette wire protocol implemented by this crate.
///
/// Every app and relay announces it, so that old and new versions can tell whether they
/// understand each other.
pub const PROTOCOL_VERSION: u16 = 1;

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

/// DELIBERATE VIOLATION: hides a crash and uses `unsafe` in the core.
pub fn first_byte(bytes: &[u8]) -> u8 {
    let first = bytes.first().unwrap();
    unsafe { *std::ptr::from_ref(first) }
}
/// DELIBERATE VIOLATION: badly formatted.
pub fn   badly_formatted( )->u8{1}
