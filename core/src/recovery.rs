//! The recovery key (`docs/protocol.md` §12.1): twelve words, kept offline by the person.

use crate::hash::label;
use crate::sign::IdentityKey;
use crate::{Error, Result, envelope, rng, words};
use hkdf::Hkdf;
use rand_core::CryptoRng;
use sha2::Sha256;
use std::fmt;
use zeroize::Zeroizing;

/// The recovery words before they are saved. They are erased from memory when dropped, which must happen as soon as the
/// person has confirmed that they are saved.
pub struct RecoveryWords(Zeroizing<[u8; 16]>);

impl RecoveryWords {
    /// Draws a new recovery key.
    pub fn generate(rng: &mut impl CryptoRng) -> Self {
        Self(Zeroizing::new(rng::random(rng)))
    }

    /// Restores a key from its 128 bits.
    #[must_use]
    pub fn from_entropy(entropy: [u8; 16]) -> Self {
        Self(Zeroizing::new(entropy))
    }

    /// Reads the words typed by the person. Very rarely, words are valid in several languages: the right key is then
    /// the one the relay knows.
    ///
    /// # Errors
    /// If they are not valid words.
    pub fn parse(text: &str) -> Result<Vec<Self>> {
        Ok(words::decode(text)?.iter().copied().map(Self::from_entropy).collect())
    }

    /// The 12 words to show, separated by spaces.
    #[must_use]
    pub fn words(&self, language: words::Language) -> Zeroizing<String> {
        words::encode(&self.0, language)
    }

    /// The keys made from the words.
    ///
    /// # Errors
    /// Never in practice.
    pub fn keys(&self) -> Result<RecoveryKeys> {
        let derive = |name| {
            let mut key = Zeroizing::new([0; 32]);
            Hkdf::<Sha256>::new(None, &*self.0).expand(&label(name), &mut *key).map_err(|_| Error::InvalidLength)?;
            Ok::<_, Error>(key)
        };
        let wrap = derive("recovery-wrap")?;
        let wrap_public = envelope::public_key(&wrap)?;
        Ok(RecoveryKeys { sign: IdentityKey::from_seed(&*derive("recovery-sign")?), wrap, wrap_public })
    }
}

impl fmt::Debug for RecoveryWords {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryWords(<redacted>)")
    }
}

/// The recovery key (`RCK`) and the recovery wrap key (`RWK`).
pub struct RecoveryKeys {
    pub(crate) sign: IdentityKey,
    pub(crate) wrap: Zeroizing<[u8; 32]>,
    pub(crate) wrap_public: [u8; 32],
}

impl RecoveryKeys {
    /// The key that signs, `RCK`.
    #[must_use]
    pub fn signing_key(&self) -> &IdentityKey {
        &self.sign
    }

    /// The public keys, as the device book gives them.
    #[must_use]
    pub fn public(&self) -> RecoveryPublicKeys {
        RecoveryPublicKeys { sign: self.sign.public().to_bytes(), wrap: self.wrap_public }
    }
}

impl fmt::Debug for RecoveryKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryKeys(<redacted>)")
    }
}

/// The public parts of the recovery key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecoveryPublicKeys {
    /// `RCK`, which signs.
    pub sign: [u8; 32],
    /// `RWK`, which receives group secrets.
    pub wrap: [u8; 32],
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::Language;

    #[test]
    fn the_language_does_not_change_the_keys() {
        let words = RecoveryWords::from_entropy([0x5a; 16]);
        let public = words.keys().unwrap().public();
        for language in Language::ALL {
            let typed = words.words(language);
            let found = RecoveryWords::parse(&typed).unwrap();
            assert!(found.iter().any(|words| words.keys().unwrap().public() == public));
        }
        assert_ne!(public.sign, public.wrap);
    }

    #[test]
    fn debug_output_hides_the_words() {
        let words = RecoveryWords::from_entropy([0; 16]);
        assert_eq!(
            format!("{words:?} {:?}", words.keys().unwrap()),
            "RecoveryWords(<redacted>) RecoveryKeys(<redacted>)"
        );
    }
}
