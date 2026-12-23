//! The invitation to pair a new device, shown as a QR code or as a short code to type (`docs/protocol.md` §9.1).

use crate::cbor::{Reader, Writer};
use crate::hash::label;
use crate::id::DeviceId;
use crate::relay_url::RelayUrl;
use crate::{Error, PROTOCOL_VERSION, Result, hash, rng};
use rand_core::CryptoRng;
use std::fmt;
use zeroize::Zeroizing;

/// How long a QR code is valid.
pub const INVITATION_LIFETIME_MS: u64 = 90_000;
/// How long a short code is valid: typing it takes longer.
pub const CODE_LIFETIME_MS: u64 = 600_000;

const PREFIX: &str = "navette://pair/";
/// More addresses than any computer has.
const MAX_ADDRESSES: usize = 16;
const MAX_ADDRESS_LEN: usize = 64;

/// Without the letters that look like a digit, and without U.
const CODE_LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_LEN: usize = 8;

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

/// What a device shows to add another one. Whoever sees it could try to pair: this is why the icons are compared.
#[derive(Clone, PartialEq, Eq)]
pub struct Invitation {
    pub(crate) psk: Zeroizing<[u8; 16]>,
    /// Only a QR code has room for it.
    scanned: Option<(DeviceId, Rendezvous)>,
}

impl fmt::Debug for Invitation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Invitation({:?}, <redacted>)", self.scanned)
    }
}

impl Invitation {
    /// Creates an invitation to show as a QR code.
    pub fn new(rng: &mut impl CryptoRng, inviter: DeviceId, rendezvous: Rendezvous) -> Self {
        Self { psk: Zeroizing::new(rng::random(rng)), scanned: Some((inviter, rendezvous)) }
    }

    /// Creates an invitation to type, and its code.
    pub fn with_code(rng: &mut impl CryptoRng) -> (Self, Zeroizing<String>) {
        let bytes: Zeroizing<[u8; CODE_LEN]> = Zeroizing::new(rng::random(rng));
        // 256 is a multiple of 32: every letter is as likely.
        let letters = bytes.iter().filter_map(|byte| CODE_LETTERS.get(usize::from(byte % 32)));
        let code: Zeroizing<String> = Zeroizing::new(letters.copied().map(char::from).collect());
        let shown = code.split_at_checked(CODE_LEN / 2).map(|(start, end)| format!("{start}-{end}"));
        (Self::of_code(&code), Zeroizing::new(shown.unwrap_or_default()))
    }

    /// Reads a code that a person typed, whatever its case and its spaces.
    ///
    /// # Errors
    /// If it is not a code.
    pub fn from_code(text: &str) -> Result<Self> {
        let mut code = Zeroizing::new(String::with_capacity(CODE_LEN));
        for letter in text.chars().filter(|letter| !letter.is_whitespace() && *letter != '-') {
            let letter = match letter.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                letter => letter,
            };
            if code.len() == CODE_LEN || !u8::try_from(letter).is_ok_and(|letter| CODE_LETTERS.contains(&letter)) {
                return Err(Error::InvalidInvitation);
            }
            code.push(letter);
        }
        if code.len() == CODE_LEN { Ok(Self::of_code(&code)) } else { Err(Error::InvalidInvitation) }
    }

    fn of_code(code: &str) -> Self {
        Self { psk: Zeroizing::new(hash::hash16("pairing-code", code.as_bytes())), scanned: None }
    }

    /// The device that invites, if it is known before meeting it.
    #[must_use]
    pub fn inviter(&self) -> Option<DeviceId> {
        self.scanned.as_ref().map(|(inviter, _)| *inviter)
    }

    /// Where the two devices meet, if the invitation says it.
    #[must_use]
    pub fn rendezvous(&self) -> Option<&Rendezvous> {
        self.scanned.as_ref().map(|(_, rendezvous)| rendezvous)
    }

    /// The meeting point, which only those who have the invitation know.
    #[must_use]
    pub fn rendezvous_id(&self) -> [u8; 16] {
        hash::hash16("rendezvous", &*self.psk)
    }

    /// The name that the inviter announces on the local network while it shows a short code. It is not the meeting
    /// point, so that hearing it is not enough to use up the invitation.
    #[must_use]
    pub fn local_name(&self) -> String {
        let hash = hash::hash16("pairing-name", &*self.psk);
        format!("{:032x}", u128::from_be_bytes(hash))
    }

    /// The text of the QR code. It is a link, so that any app that scans it can open Navette.
    ///
    /// # Errors
    /// If the invitation is a code to type.
    pub fn to_link(&self) -> Result<Zeroizing<String>> {
        let encoded = to_base64url(&self.encode()?);
        Ok(Zeroizing::new(format!("{PREFIX}{PROTOCOL_VERSION}/{encoded}")))
    }

    /// Whether this text is meant to be read by [`Self::from_link`].
    #[must_use]
    pub fn is_link(text: &str) -> bool {
        text.trim().starts_with(PREFIX)
    }

    /// Reads the text of a QR code.
    ///
    /// # Errors
    /// If it is not an invitation, or if it needs a newer version of the app.
    pub fn from_link(text: &str) -> Result<Self> {
        let rest = text.trim().strip_prefix(PREFIX).ok_or(Error::InvalidInvitation)?;
        let (version, encoded) = rest.split_once('/').ok_or(Error::InvalidInvitation)?;
        if version != PROTOCOL_VERSION.to_string() {
            return Err(Error::UnsupportedVersion);
        }
        Self::decode(&from_base64url(encoded).ok_or(Error::InvalidInvitation)?)
    }

    /// What both devices must agree on before they talk.
    pub(crate) fn prologue(&self) -> Result<Zeroizing<Vec<u8>>> {
        let (name, content) = match self.scanned {
            Some(_) => ("pairing", self.encode()?),
            None => ("pairing-by-code", Zeroizing::new(self.psk.to_vec())),
        };
        let mut prologue = Zeroizing::new(label(name));
        prologue.extend_from_slice(&content);
        Ok(prologue)
    }

    fn encode(&self) -> Result<Zeroizing<Vec<u8>>> {
        let (inviter, rendezvous) = self.scanned.as_ref().ok_or(Error::InvalidInvitation)?;
        let mut writer = Writer::new();
        writer.map(4);
        writer.uint(1).uint(PROTOCOL_VERSION.into());
        writer.uint(2).bytes(&*self.psk);
        writer.uint(3).bytes(inviter.as_bytes());
        writer.uint(4);
        match rendezvous {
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
        Ok(Zeroizing::new(writer.into_bytes()))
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
        let rendezvous = Self::read_rendezvous(&mut reader)?;
        reader.end(&map)?;
        reader.finish()?;
        Ok(Self { psk, scanned: Some((inviter, rendezvous)) })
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
        Invitation::new(&mut system_rng().unwrap(), DeviceId([7; 16]), rendezvous)
    }

    #[test]
    fn survives_the_qr_code() {
        let relay = Rendezvous::Relay(RelayUrl::parse("relay.example").unwrap());
        let local = Rendezvous::Local { addresses: vec!["192.168.1.2".to_owned(), "fe80::1".to_owned()], port: 4_242 };
        for rendezvous in [relay, local] {
            let invitation = invitation(rendezvous);
            let text = invitation.to_link().unwrap();
            assert!(Invitation::is_link(&text));
            assert_eq!(Invitation::from_link(&text).unwrap(), invitation);
        }
    }

    #[test]
    fn a_code_is_read_as_people_type_it() {
        let (invitation, code) = Invitation::with_code(&mut system_rng().unwrap());
        assert_eq!(code.len(), 9);
        assert_eq!(Invitation::from_code(&code).unwrap(), invitation);
        assert_eq!(Invitation::from_code(&code.to_lowercase().replace('-', " ")).unwrap(), invitation);
        assert_eq!(Invitation::from_code("oil0-1abc").unwrap(), Invitation::from_code("0110-1ABC").unwrap());
        for wrong in ["", "ABCD-EFG", "ABCD-EFGHJ", "ABCD-EFGU", "ABCD-EFG!", "ABCD-EFGé"] {
            assert!(Invitation::from_code(wrong).is_err(), "{wrong}");
        }
        assert!(invitation.to_link().is_err());
    }

    #[test]
    fn what_is_announced_does_not_give_the_meeting_point() {
        let (invitation, _) = Invitation::with_code(&mut system_rng().unwrap());
        let meeting = format!("{:032x}", u128::from_be_bytes(invitation.rendezvous_id()));
        assert_ne!(invitation.local_name(), meeting);
    }

    #[test]
    fn refuses_other_texts() {
        let invitation = invitation(Rendezvous::Relay(RelayUrl::parse("relay.example").unwrap()));
        let text = invitation.to_link().unwrap();
        assert!(matches!(Invitation::from_link(&text.replace("/1/", "/2/")), Err(Error::UnsupportedVersion)));
        for other in [
            "",
            "https://example.com",
            "navette:",
            "navette://pair/1/",
            "navette://pair/1/!!!!",
            &text[..text.len() - 1],
        ] {
            assert!(Invitation::from_link(other).is_err(), "{other}");
        }
        let nowhere = Rendezvous::Local { addresses: vec![], port: 1 };
        assert!(Invitation::decode(&self::invitation(nowhere).encode().unwrap()).is_err());
        let no_port = Rendezvous::Local { addresses: vec!["::1".to_owned()], port: 0 };
        assert!(Invitation::decode(&self::invitation(no_port).encode().unwrap()).is_err());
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
        fn never_crashes(text in "navette://pair/1/[A-Za-z0-9_-]{0,200}", code: String) {
            let _ = Invitation::from_link(&text);
            let _ = Invitation::from_code(&code);
        }
    }
}
