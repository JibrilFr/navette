//! The address of a relay (`docs/protocol.md` §8.2), always in the same form, since both sides hash it.

use crate::{Error, Result, hash};
use std::fmt;

/// The longest host name allowed by DNS.
const MAX_HOST_LEN: usize = 253;

/// A normalised relay address: `https://host` or `https://host:port`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RelayUrl(String);

impl RelayUrl {
    /// Reads an address typed or pasted by a person: `HTTPS://Relay.Example/` or `relay.example` are understood.
    ///
    /// # Errors
    /// If it is not the address of a server, has a path, or is not encrypted (`http`).
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim().to_ascii_lowercase();
        let rest = text.strip_prefix("https://").unwrap_or(&text);
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        let rest = rest.strip_suffix(":443").unwrap_or(rest);
        Self::from_normalised(&format!("https://{rest}"))
    }

    /// Accepts an address that must already be in the normalised form.
    ///
    /// # Errors
    /// If it is not.
    pub fn from_normalised(text: &str) -> Result<Self> {
        let rest = text.strip_prefix("https://").ok_or(Error::InvalidRelay)?;
        let (host, port) = rest.split_once(':').map_or((rest, None), |(host, port)| (host, Some(port)));
        let label_is_valid = |label: &str| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        };
        if host.len() > MAX_HOST_LEN || !host.split('.').all(label_is_valid) {
            return Err(Error::InvalidRelay);
        }
        if let Some(port) = port {
            let number: u16 = port.parse().map_err(|_| Error::InvalidRelay)?;
            if number == 0 || number == 443 || number.to_string() != port {
                return Err(Error::InvalidRelay);
            }
        }
        Ok(Self(text.to_owned()))
    }

    /// The address as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `relay_id`: what signatures meant for this relay are bound to.
    #[must_use]
    pub fn relay_id(&self) -> [u8; 32] {
        hash::hash("relay-id", self.0.as_bytes())
    }
}

impl fmt::Display for RelayUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_what_people_type() {
        for text in
            ["navette.me.workers.dev", " HTTPS://Navette.me.workers.dev/ ", "https://navette.me.workers.dev:443"]
        {
            assert_eq!(RelayUrl::parse(text).unwrap().as_str(), "https://navette.me.workers.dev");
        }
        assert_eq!(RelayUrl::parse("relay:8443").unwrap().as_str(), "https://relay:8443");
    }

    #[test]
    fn refuses_everything_else() {
        for text in [
            "",
            "http://relay.example",
            "relay.example/path",
            "relay.example?x",
            "relay.example#x",
            "me@relay.example",
            "relay..example",
            "-relay.example",
            "relay.example:0",
            "relay.example:080",
            "relay.example:99999",
            "été.fr",
            "relay.example:+80",
            "relay example",
        ] {
            assert!(RelayUrl::parse(text).is_err(), "{text}");
        }
        for text in ["https://Relay.example", "https://relay.example/", "https://relay.example:443", "relay.example"] {
            assert!(RelayUrl::from_normalised(text).is_err(), "{text}");
        }
    }
}
