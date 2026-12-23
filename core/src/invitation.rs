//! The invitation shown as a QR code to pair a new device (`docs/protocol.md` §9.1).

use crate::cbor::{Reader, Writer};
use crate::id::DeviceId;
use crate::relay_url::RelayUrl;
use crate::words::Language;
use crate::{Error, PROTOCOL_VERSION, Result, hash, rng};
use rand_core::CryptoRng;
use std::fmt;
use zeroize::Zeroizing;

/// How long an invitation is valid.
pub const INVITATION_LIFETIME_MS: u64 = 90_000;

const PREFIX: &str = "navette:1:";
/// More addresses than any computer has.
const MAX_ADDRESSES: usize = 16;
const MAX_ADDRESS_LEN: usize = 64;

/// Where the two devices meet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rendezvous {
    /// Through this relay.
    Relay(RelayUrl),
    /// Directly, on the local network.
    Local {
        /// The addresses of the inviter.
        addresses: Vec<String>,
        /// Its TCP port.
        port: u16,
    },
}

/// What the QR code says. Whoever sees it could try to pair: this is why the check words are compared.
#[derive(Clone, PartialEq, Eq)]
pub struct Invitation {
    pub(crate) psk: Zeroizing<[u8; 16]>,
    inviter: DeviceId,
    expires_at: u64,
    rendezvous: Rendezvous,
    language: Language,
}

impl fmt::Debug for Invitation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Invitation({:?}, {:?}, <redacted>)", self.inviter, self.rendezvous)
    }
}

impl Invitation {
    /// Creates an invitation, valid from now. `language` is that of the check words, on both devices.
    pub fn new(
        rng: &mut impl CryptoRng,
        inviter: DeviceId,
        rendezvous: Rendezvous,
        language: Language,
        now: u64,
    ) -> Self {
        let expires_at = now.saturating_add(INVITATION_LIFETIME_MS);
        Self { psk: Zeroizing::new(rng::random(rng)), inviter, expires_at, rendezvous, language }
    }

    /// The device that invites.
    #[must_use]
    pub fn inviter(&self) -> DeviceId {
        self.inviter
    }

    /// Where the two devices meet.
    #[must_use]
    pub fn rendezvous(&self) -> &Rendezvous {
        &self.rendezvous
    }

    /// The language of the check words.
    #[must_use]
    pub fn language(&self) -> Language {
        self.language
    }

    /// When the invitation stops being valid, on the clock of the inviter.
    #[must_use]
    pub fn expires_at(&self) -> u64 {
        self.expires_at
    }

    /// The meeting point on the relay, which reveals nothing of the invitation.
    #[must_use]
    pub fn rendezvous_id(&self) -> [u8; 16] {
        hash::hash16("rendezvous", &*self.psk)
    }

    /// The text of the QR code.
    #[must_use]
    pub fn to_text(&self) -> Zeroizing<String> {
        Zeroizing::new(format!("{PREFIX}{}", to_base64url(&self.encode())))
    }

    /// Reads the text of a QR code.
    ///
    /// Its time limit is not checked here, since the clocks of the two devices may differ: the inviter enforces it.
    ///
    /// # Errors
    /// If it is not an invitation, or if it needs a newer version of the app.
    pub fn from_text(text: &str) -> Result<Self> {
        let encoded = text.trim().strip_prefix("navette:").ok_or(Error::InvalidInvitation)?;
        let (version, encoded) = encoded.split_once(':').ok_or(Error::InvalidInvitation)?;
        if version != "1" {
            return Err(Error::UnsupportedVersion);
        }
        Self::decode(&from_base64url(encoded).ok_or(Error::InvalidInvitation)?)
    }

    pub(crate) fn encode(&self) -> Zeroizing<Vec<u8>> {
        let mut writer = Writer::new();
        writer.map(6);
        writer.uint(1).uint(PROTOCOL_VERSION.into());
        writer.uint(2).bytes(&*self.psk);
        writer.uint(3).bytes(self.inviter.as_bytes());
        writer.uint(4).uint(self.expires_at);
        writer.uint(5);
        match &self.rendezvous {
            Rendezvous::Relay(url) => {
                writer.array(2).uint(0).text(url.as_str());
            }
            Rendezvous::Local { addresses, port } => {
                writer.array(3).uint(1).array(addresses.len());
                for address in addresses {
                    writer.text(address);
                }
                writer.uint((*port).into());
            }
        }
        writer.uint(6).uint(match self.language {
            Language::English => 0,
            Language::French => 1,
        });
        Zeroizing::new(writer.into_bytes())
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        let mut map = reader.map()?;
        reader.key(&mut map, 1)?;
        if reader.uint()? != u64::from(PROTOCOL_VERSION) {
            return Err(Error::UnsupportedVersion);
        }
        reader.key(&mut map, 2)?;
        let psk = Zeroizing::new(reader.fixed()?);
        reader.key(&mut map, 3)?;
        let inviter = DeviceId(reader.fixed()?);
        reader.key(&mut map, 4)?;
        let expires_at = reader.uint()?;
        reader.key(&mut map, 5)?;
        let rendezvous = Self::read_rendezvous(&mut reader)?;
        reader.key(&mut map, 6)?;
        let language = match reader.uint()? {
            0 => Language::English,
            1 => Language::French,
            _ => return Err(Error::InvalidInvitation),
        };
        reader.end(&map)?;
        reader.finish()?;
        Ok(Self { psk, inviter, expires_at, rendezvous, language })
    }

    fn read_rendezvous(reader: &mut Reader<'_>) -> Result<Rendezvous> {
        let items = reader.array()?;
        match (reader.uint()?, items) {
            (0, 2) => Ok(Rendezvous::Relay(RelayUrl::from_normalised(reader.text()?)?)),
            (1, 3) => {
                let count = reader.array()?;
                if !(1..=MAX_ADDRESSES).contains(&count) {
                    return Err(Error::InvalidInvitation);
                }
                let mut addresses = Vec::with_capacity(count);
                for _ in 0..count {
                    let address = reader.text()?;
                    if address.is_empty() || address.len() > MAX_ADDRESS_LEN {
                        return Err(Error::InvalidInvitation);
                    }
                    addresses.push(address.to_owned());
                }
                let port = u16::try_from(reader.uint()?).map_err(|_| Error::InvalidInvitation)?;
                if port == 0 { Err(Error::InvalidInvitation) } else { Ok(Rendezvous::Local { addresses, port }) }
            }
            _ => Err(Error::InvalidInvitation),
        }
    }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64url without padding (RFC 4648 §5).
fn to_base64url(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let bits = group.iter().fold(0_u32, |bits, byte| bits << 8 | u32::from(*byte)) << (8 * (3 - group.len()));
        for index in 0..=group.len() {
            let digit = usize::try_from(bits >> (18 - 6 * index) & 63).ok().and_then(|digit| ALPHABET.get(digit));
            text.extend(digit.copied().map(char::from));
        }
    }
    text
}

/// Reads base64url. Only what [`to_base64url`] writes is accepted.
fn from_base64url(text: &str) -> Option<Zeroizing<Vec<u8>>> {
    let mut bytes = Zeroizing::new(Vec::with_capacity(text.len() / 4 * 3 + 3));
    for group in text.as_bytes().chunks(4) {
        let mut bits = 0_u32;
        for character in group {
            bits = bits << 6 | u32::try_from(ALPHABET.iter().position(|digit| digit == character)?).ok()?;
        }
        let [_, decoded @ ..] = (bits << (6 * (4 - group.len()))).to_be_bytes();
        let (used, unused) = decoded.split_at_checked(group.len() - 1)?;
        if used.is_empty() || unused.iter().any(|byte| *byte != 0) {
            return None;
        }
        bytes.extend_from_slice(used);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::system_rng;
    use proptest::prelude::*;

    fn invitation(rendezvous: Rendezvous) -> Invitation {
        Invitation::new(&mut system_rng().unwrap(), DeviceId([7; 16]), rendezvous, Language::French, 1_000)
    }

    #[test]
    fn survives_the_qr_code() {
        let relay = Rendezvous::Relay(RelayUrl::parse("relay.example").unwrap());
        let local = Rendezvous::Local { addresses: vec!["192.168.1.2".to_owned(), "fe80::1".to_owned()], port: 4_242 };
        for rendezvous in [relay, local] {
            let invitation = invitation(rendezvous);
            let text = invitation.to_text();
            assert!(text.starts_with(PREFIX));
            assert_eq!(Invitation::from_text(&text).unwrap(), invitation);
        }
    }

    #[test]
    fn refuses_other_texts() {
        let invitation = invitation(Rendezvous::Relay(RelayUrl::parse("relay.example").unwrap()));
        let text = invitation.to_text();
        assert!(matches!(Invitation::from_text(&text.replace(":1:", ":2:")), Err(Error::UnsupportedVersion)));
        for other in ["", "https://example.com", "navette:", "navette:1:", "navette:1:!!!!", &text[..text.len() - 1]] {
            assert!(Invitation::from_text(other).is_err(), "{other}");
        }
        let nowhere = Rendezvous::Local { addresses: vec![], port: 1 };
        assert!(Invitation::decode(&self::invitation(nowhere).encode()).is_err());
        let no_port = Rendezvous::Local { addresses: vec!["::1".to_owned()], port: 0 };
        assert!(Invitation::decode(&self::invitation(no_port).encode()).is_err());
    }

    #[test]
    fn debug_output_hides_the_secret() {
        let invitation = invitation(Rendezvous::Relay(RelayUrl::parse("relay.example").unwrap()));
        assert!(format!("{invitation:?}").contains("<redacted>"));
    }

    #[test]
    fn base64url_follows_the_rfc() {
        for (bytes, text) in [("", ""), ("f", "Zg"), ("fa", "ZmE"), ("foo", "Zm9v"), ("foob", "Zm9vYg")] {
            assert_eq!(to_base64url(bytes.as_bytes()), text);
        }
        assert_eq!(to_base64url(&[0xfb, 0xff]), "-_8");
        for wrong in ["Z", "Zh", "Zg==", "Zm9vZ", "Zm 9"] {
            assert!(from_base64url(wrong).is_none(), "{wrong}");
        }
    }

    proptest! {
        #[test]
        fn base64url_reads_what_it_writes(bytes: Vec<u8>) {
            prop_assert_eq!(&*from_base64url(&to_base64url(&bytes)).unwrap(), &bytes);
        }

        #[test]
        fn never_crashes(text in "navette:1:[A-Za-z0-9_-]{0,200}") {
            let _ = Invitation::from_text(&text);
        }
    }
}
