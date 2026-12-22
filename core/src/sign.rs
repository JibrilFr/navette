//! Device identities and signatures (`docs/protocol.md` §1.3 and §3.1).

use crate::hash::{hash16, label};
use crate::id::DeviceId;
use crate::{Error, Result, rng};
use ed25519_dalek::{Signer as _, SigningKey, VerifyingKey};
use rand_core::CryptoRng;
use std::fmt;
use zeroize::Zeroizing;

/// Length of an encoded signature.
pub const SIGNATURE_LEN: usize = 64;

/// An encoded Ed25519 signature.
pub type Signature = [u8; SIGNATURE_LEN];

/// What a signature is for. A signature made for one use never verifies for another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Context {
    /// An entry of the device book.
    BookEntry,
    /// A receive key announcement.
    ReceiveKey,
    /// An item header and its envelopes.
    Item,
    /// An acknowledgement.
    Ack,
    /// The answer to the relay's challenge.
    RelayAuth,
    /// An order changing the relay's allow list.
    RelayOrder,
    /// The claim of a new relay.
    RelaySetup,
    /// A request to read the stored book with the recovery key.
    RelayRecoverRead,
    /// A recovery reset of the relay.
    RelayRecover,
    /// The new device's data during pairing.
    PairingJoiner,
    /// The inviter's confirmation during pairing.
    PairingInviter,
    /// The first message of a local connection.
    LanHello,
}

impl Context {
    /// Every context, to test that they never mix.
    pub const ALL: [Self; 12] = [
        Self::BookEntry,
        Self::ReceiveKey,
        Self::Item,
        Self::Ack,
        Self::RelayAuth,
        Self::RelayOrder,
        Self::RelaySetup,
        Self::RelayRecoverRead,
        Self::RelayRecover,
        Self::PairingJoiner,
        Self::PairingInviter,
        Self::LanHello,
    ];

    /// The name of the context in the specification.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::BookEntry => "book-entry",
            Self::ReceiveKey => "receive-key",
            Self::Item => "item",
            Self::Ack => "ack",
            Self::RelayAuth => "relay-auth",
            Self::RelayOrder => "relay-order",
            Self::RelaySetup => "relay-setup",
            Self::RelayRecoverRead => "relay-recover-read",
            Self::RelayRecover => "relay-recover",
            Self::PairingJoiner => "pairing-joiner",
            Self::PairingInviter => "pairing-inviter",
            Self::LanHello => "lan-hello",
        }
    }

    fn message(self, data: &[u8]) -> Vec<u8> {
        let mut message = label(self.name());
        message.extend_from_slice(data);
        message
    }
}

/// The secret identity key of a device (`IK`). It signs everything the device does, and is erased from memory when
/// dropped.
pub struct IdentityKey(SigningKey);

impl IdentityKey {
    /// Creates a new identity.
    pub fn generate(rng: &mut impl CryptoRng) -> Self {
        Self::from_seed(&Zeroizing::new(rng::random(rng)))
    }

    /// Restores an identity from the seed kept by the platform's protected storage.
    #[must_use]
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self(SigningKey::from_bytes(seed))
    }

    /// Returns the seed, to be kept in the platform's protected storage and nowhere else.
    #[must_use]
    pub fn to_seed(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.0.to_bytes())
    }

    /// Returns the public part of the identity.
    #[must_use]
    pub fn public(&self) -> IdentityPublicKey {
        IdentityPublicKey(self.0.verifying_key())
    }

    /// Returns the identifier of the device.
    #[must_use]
    pub fn device_id(&self) -> DeviceId {
        self.public().device_id()
    }

    /// Signs `data` for one use.
    #[must_use]
    pub fn sign(&self, context: Context, data: &[u8]) -> Signature {
        self.0.sign(&context.message(data)).to_bytes()
    }
}

impl fmt::Debug for IdentityKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "IdentityKey({:?}, <redacted>)", self.device_id())
    }
}

/// The public identity key of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentityPublicKey(VerifyingKey);

impl IdentityPublicKey {
    /// Checks and accepts a public key received from outside.
    ///
    /// # Errors
    /// If the key is not a point of the curve, is not in its canonical form, or is of small order.
    pub fn from_bytes(bytes: &[u8; 32]) -> Result<Self> {
        if !is_canonical(bytes) {
            return Err(Error::InvalidKey);
        }
        let key = VerifyingKey::from_bytes(bytes).map_err(|_| Error::InvalidKey)?;
        if key.is_weak() {
            Err(Error::InvalidKey)
        } else {
            Ok(Self(key))
        }
    }

    /// Returns the encoded key.
    #[must_use]
    pub fn to_bytes(self) -> [u8; 32] {
        self.0.to_bytes()
    }

    /// Returns the identifier of the device that has this key.
    #[must_use]
    pub fn device_id(self) -> DeviceId {
        DeviceId(hash16("device-id", self.0.as_bytes()))
    }

    /// Verifies a signature made for one use, with the strict rules of the specification.
    ///
    /// # Errors
    /// If the signature is not valid.
    pub fn verify(self, context: Context, data: &[u8], signature: &Signature) -> Result<()> {
        self.verify_raw(&context.message(data), signature)
    }

    fn verify_raw(self, message: &[u8], signature: &Signature) -> Result<()> {
        // `verify_strict` refuses S >= L and small orders, but not a non-canonical R that happens to be used as is.
        let r = signature.first_chunk::<32>().ok_or(Error::BadSignature)?;
        if !is_canonical(r) {
            return Err(Error::BadSignature);
        }
        let signature = ed25519_dalek::Signature::from_bytes(signature);
        self.0
            .verify_strict(message, &signature)
            .map_err(|_| Error::BadSignature)
    }
}

/// Tells whether an encoded point has a y-coordinate below p = 2^255 - 19. The other non-canonical form, x = 0 with
/// the sign bit set, only exists for two points of small order, which are refused anyway.
fn is_canonical(point: &[u8; 32]) -> bool {
    let [low, middle @ .., high] = point;
    !(high & 0x7f == 0x7f && middle.iter().all(|&byte| byte == 0xff) && *low >= 0xed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::system_rng;

    fn unhex<const N: usize>(text: &str) -> [u8; N] {
        let bytes: Vec<u8> = (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect();
        bytes.try_into().unwrap()
    }

    /// Secret key, public key, message and signature of RFC 8032 §7.1, tests 1 to 3.
    const RFC_8032: [(&str, &str, &[u8], &str); 3] = [
        (
            "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
            "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
            &[],
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
        ),
        (
            "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
            "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
            &[0x72],
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
        ),
        (
            "c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7",
            "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
            &[0xaf, 0x82],
            "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
        ),
    ];

    #[test]
    fn follows_rfc_8032() {
        for (secret, public, message, signature) in RFC_8032 {
            let key = IdentityKey::from_seed(&unhex(secret));
            assert_eq!(key.public().to_bytes(), unhex(public));
            assert_eq!(key.0.sign(message).to_bytes(), unhex(signature));
            key.public().verify_raw(message, &unhex(signature)).unwrap();
        }
    }

    /// Edge cases of `Taming the many EdDSAs` (Chalkias et al.), <https://github.com/novifinancial/ed25519-speccheck>.
    #[test]
    fn refuses_the_edge_cases_of_ed25519() {
        let cases: serde_json::Value =
            serde_json::from_str(include_str!("../tests/vectors/ed25519-speccheck.json")).unwrap();
        let accepted: Vec<bool> = cases
            .as_array()
            .unwrap()
            .iter()
            .map(|case| {
                let field = |name: &str| case[name].as_str().unwrap();
                IdentityPublicKey::from_bytes(&unhex(field("pub_key")))
                    .and_then(|key| key.verify_raw(&unhex::<32>(field("message")), &unhex(field("signature"))))
                    .is_ok()
            })
            .collect();
        // Only case 3 is acceptable under strict cofactorless rules: mixed-order points, but a valid equation.
        let expected: Vec<bool> = (0..12).map(|i| i == 3).collect();
        assert_eq!(accepted, expected);
    }

    #[test]
    fn refuses_public_keys_that_are_not_canonical_or_weak() {
        let mut above_p = [0xff; 32];
        above_p[0] = 0xf0;
        above_p[31] = 0x7f;
        let mut identity_point = [0; 32];
        identity_point[0] = 1;
        let mut negative_zero = identity_point;
        negative_zero[31] = 0x80;
        for bytes in [above_p, identity_point, negative_zero, [0; 32]] {
            assert!(matches!(IdentityPublicKey::from_bytes(&bytes), Err(Error::InvalidKey)));
        }
    }

    #[test]
    fn a_signature_is_only_valid_for_its_use() {
        let key = IdentityKey::generate(&mut system_rng().unwrap());
        for made_for in Context::ALL {
            let signature = key.sign(made_for, b"data");
            for used_for in Context::ALL {
                assert_eq!(
                    key.public().verify(used_for, b"data", &signature).is_ok(),
                    made_for == used_for
                );
            }
        }
    }

    #[test]
    fn debug_output_hides_the_secret() {
        let key = IdentityKey::from_seed(&[0xab; 32]);
        let text = format!("{key:?}");
        assert!(text.contains("<redacted>") && !text.contains("abab") && !text.contains("171"));
    }
}
