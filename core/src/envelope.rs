//! HPKE, RFC 9180 (`docs/protocol.md` §2): encrypting a small secret to a public key.

use crate::{Error, Result};
use hpke::aead::ChaCha20Poly1305;
use hpke::kdf::HkdfSha256;
use hpke::kem::X25519HkdfSha256;
use hpke::{Deserializable as _, Kem, OpModeR, OpModeS, Serializable as _};
use rand_core::CryptoRng;
use zeroize::Zeroizing;

type SecretKey = <X25519HkdfSha256 as Kem>::PrivateKey;
type PublicKey = <X25519HkdfSha256 as Kem>::PublicKey;
type Encapsulated = <X25519HkdfSha256 as Kem>::EncappedKey;

/// What HPKE produces: the encapsulated key and the ciphertext.
pub(crate) struct Sealed {
    pub(crate) encapsulated: [u8; 32],
    pub(crate) ciphertext: Vec<u8>,
}

/// Computes the public key of a secret key.
pub(crate) fn public_key(secret: &[u8; 32]) -> Result<[u8; 32]> {
    let secret = SecretKey::from_bytes(secret).map_err(|_| Error::InvalidKey)?;
    Ok(X25519HkdfSha256::sk_to_pk(&secret).to_bytes().into())
}

/// Tells whether a public key is of small order: with any secret, it gives the same all-zero result. HPKE refuses to
/// encrypt to it, so accepting it would let one device block the items sent to all the others.
pub(crate) fn is_weak(public: &[u8; 32]) -> bool {
    x25519_dalek::x25519([1; 32], *public) == [0; 32]
}

/// Encrypts `plaintext` to `recipient`, in base mode, single-shot.
pub(crate) fn seal(
    rng: &mut impl CryptoRng,
    recipient: &[u8; 32],
    info: &[u8],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Sealed> {
    let recipient = PublicKey::from_bytes(recipient).map_err(|_| Error::InvalidKey)?;
    let (encapsulated, ciphertext) = hpke::single_shot_seal_with_rng::<ChaCha20Poly1305, HkdfSha256, X25519HkdfSha256>(
        &OpModeS::Base,
        &recipient,
        info,
        plaintext,
        aad,
        rng,
    )
    .map_err(|_| Error::Encryption)?;
    Ok(Sealed { encapsulated: encapsulated.to_bytes().into(), ciphertext })
}

/// Decrypts what [`seal`] made.
pub(crate) fn open(
    recipient: &[u8; 32],
    encapsulated: &[u8; 32],
    info: &[u8],
    aad: &[u8],
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>> {
    let recipient = SecretKey::from_bytes(recipient).map_err(|_| Error::InvalidKey)?;
    let encapsulated = Encapsulated::from_bytes(encapsulated).map_err(|_| Error::Decryption)?;
    hpke::single_shot_open::<ChaCha20Poly1305, HkdfSha256, X25519HkdfSha256>(
        &OpModeR::Base,
        &recipient,
        &encapsulated,
        info,
        ciphertext,
        aad,
    )
    .map(Zeroizing::new)
    .map_err(|_| Error::Decryption)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::system_rng;

    fn unhex(value: &serde_json::Value) -> Vec<u8> {
        let text = value.as_str().unwrap();
        (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
    }

    /// Official vector of RFC 9180 for our suite, from <https://github.com/cfrg/draft-irtf-cfrg-hpke>.
    #[test]
    fn follows_rfc_9180() {
        let vector: serde_json::Value =
            serde_json::from_str(include_str!("../tests/vectors/hpke-suite-1.json")).unwrap();
        let field = |name: &str| unhex(&vector[name]);
        let secret = field("skRm").try_into().unwrap();
        assert_eq!(public_key(&secret).unwrap().to_vec(), field("pkRm"));
        let first = &vector["encryptions"][0];
        let plaintext = open(
            &secret,
            &field("enc").try_into().unwrap(),
            &field("info"),
            &unhex(&first["aad"]),
            &unhex(&first["ct"]),
        );
        assert_eq!(plaintext.unwrap().to_vec(), unhex(&first["pt"]));
    }

    #[test]
    fn only_opens_with_the_same_key_and_binding() {
        let (secret, other) = ([7; 32], [8; 32]);
        let mut rng = system_rng().unwrap();
        let sealed = seal(&mut rng, &public_key(&secret).unwrap(), b"info", b"aad", b"secret").unwrap();
        let try_open = |key, info, aad| open(key, &sealed.encapsulated, info, aad, &sealed.ciphertext);
        assert_eq!(try_open(&secret, b"info", b"aad").unwrap().as_slice(), b"secret");
        assert!(try_open(&other, b"info", b"aad").is_err());
        assert!(try_open(&secret, b"other", b"aad").is_err());
        assert!(try_open(&secret, b"info", b"aae").is_err());
    }

    #[test]
    fn refuses_a_public_key_of_small_order() {
        let mut one = [0; 32];
        one[0] = 1;
        // The same points with the ignored top bit set, and p, which is another way to write 0.
        let mut p = [0xff; 32];
        p[0] = 0xed;
        p[31] = 0x7f;
        let high_bit = |mut key: [u8; 32]| {
            key[31] |= 0x80;
            key
        };
        assert!(!is_weak(&public_key(&[7; 32]).unwrap()));
        for key in [[0; 32], one, p, high_bit([0; 32]), high_bit(one), high_bit(p)] {
            assert!(is_weak(&key));
            assert!(seal(&mut system_rng().unwrap(), &key, b"", b"", b"secret").is_err());
        }
    }
}
