//! Bridge between the Navette core and the Android app.
//!
//! UniFFI generates the Kotlin bindings from the functions exported here. Only thin wrappers
//! live in this crate: all the logic stays in `navette-core`.

uniffi::setup_scaffolding!();

/// Returns the version of the Navette core linked into the app.
#[uniffi::export]
#[must_use]
pub fn core_version() -> String {
    navette_core::crate_version().to_owned()
}

/// Returns the version of the wire protocol implemented by the core.
#[uniffi::export]
#[must_use]
pub fn protocol_version() -> u16 {
    navette_core::PROTOCOL_VERSION
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_the_core_versions() {
        assert_eq!(core_version(), navette_core::crate_version());
        assert_eq!(protocol_version(), navette_core::PROTOCOL_VERSION);
    }
}
