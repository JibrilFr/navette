//! The BIP-39 word lists (`docs/protocol.md` §9.4 and §12.1), copied unchanged from
//! <https://github.com/bitcoin/bips/tree/master/bip-0039>.

use crate::{Error, Result};
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

/// The number of recovery words.
pub const WORD_COUNT: usize = 12;

const BITS_PER_WORD: u32 = 11;

/// The language of a word list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    /// English.
    English,
    /// French.
    French,
}

impl Language {
    /// Every language.
    pub const ALL: [Self; 2] = [Self::English, Self::French];

    /// Returns the word of an 11-bit number, or `None` above 2047.
    #[must_use]
    pub fn word(self, index: u16) -> Option<&'static str> {
        self.list().nth(index.into())
    }

    /// Returns the number of a word, whatever its case, its accents and their encoding.
    #[must_use]
    pub fn index(self, word: &str) -> Option<u16> {
        let word = fold(word);
        self.list().position(|candidate| *fold(candidate) == *word).and_then(|index| u16::try_from(index).ok())
    }

    /// The words that start with `prefix`, to help typing.
    pub fn suggestions(self, prefix: &str) -> impl Iterator<Item = &'static str> {
        let prefix = fold(prefix);
        self.list().filter(move |word| fold(word).starts_with(prefix.as_str()))
    }

    fn list(self) -> std::str::Lines<'static> {
        match self {
            Self::English => include_str!("words/english.txt"),
            Self::French => include_str!("words/french.txt"),
        }
        .lines()
    }
}

/// Encodes 128 bits as 12 words, separated by spaces.
#[must_use]
pub fn encode(entropy: &[u8; 16], language: Language) -> Zeroizing<String> {
    let bits = Zeroizing::new(u128::from_be_bytes(*entropy));
    // Large enough for every word, so that no copy is left behind when the text grows.
    let mut text = Zeroizing::new(String::with_capacity(16 * WORD_COUNT));
    // 11 words hold 11 bits each; the last one holds the last 7 bits, then the checksum.
    for shift in (7..128).step_by(11).rev() {
        text.push_str(language.word(low_bits(*bits >> shift, BITS_PER_WORD)).unwrap_or_default());
        text.push(' ');
    }
    let last = low_bits(*bits, 7) << 4 | checksum(entropy);
    text.push_str(language.word(last).unwrap_or_default());
    text
}

/// Reads 12 words. The same words may be valid in several languages: every possible key is returned.
///
/// # Errors
/// If there are not exactly 12 words, or if they are not valid in any language.
pub fn decode(text: &str) -> Result<Zeroizing<Vec<[u8; 16]>>> {
    let mut found = Zeroizing::new(Vec::with_capacity(Language::ALL.len()));
    for language in Language::ALL {
        if let Some(entropy) = decode_in(text, language)
            && !found.contains(&*entropy)
        {
            found.push(*entropy);
        }
    }
    if found.is_empty() { Err(Error::InvalidWords) } else { Ok(found) }
}

fn decode_in(text: &str, language: Language) -> Option<Zeroizing<[u8; 16]>> {
    if text.split_whitespace().count() != WORD_COUNT {
        return None;
    }
    let mut bits = Zeroizing::new(0_u128);
    let mut last = 0;
    for (position, word) in text.split_whitespace().enumerate() {
        let index = language.index(word)?;
        if position + 1 < WORD_COUNT {
            *bits = *bits << BITS_PER_WORD | u128::from(index);
        } else {
            *bits = *bits << 7 | u128::from(index >> 4);
            last = index;
        }
    }
    let entropy = Zeroizing::new(bits.to_be_bytes());
    (checksum(&entropy) == last & 0xf).then_some(entropy)
}

fn low_bits(value: u128, count: u32) -> u16 {
    u16::try_from(value & ((1 << count) - 1)).unwrap_or_default()
}

/// The first 4 bits of the hash.
fn checksum(entropy: &[u8; 16]) -> u16 {
    Sha256::digest(entropy).first().map_or(0, |byte| u16::from(byte >> 4))
}

/// Lowercase without accents. The words of both lists stay distinct (BIP-39 guarantees it, and a test checks it), so
/// people can type them without accents, and the encoding of the accents does not matter.
fn fold(word: &str) -> Zeroizing<String> {
    let mut folded = Zeroizing::new(String::with_capacity(word.len()));
    for character in word.chars().flat_map(char::to_lowercase) {
        folded.push(match character {
            '\u{300}'..='\u{36f}' => continue,
            'à' | 'â' | 'ä' => 'a',
            'ç' => 'c',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            other => other,
        });
    }
    folded
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_lists_are_complete_and_distinct_without_accents() {
        for language in Language::ALL {
            let folded: HashSet<String> = language.list().map(|word| fold(word).to_string()).collect();
            assert_eq!(folded.len(), 2048);
            assert!(folded.iter().all(|word| word.bytes().all(|byte| byte.is_ascii_lowercase())), "{language:?}");
        }
        assert_eq!(Language::English.word(2048), None);
    }

    /// Official vectors: <https://github.com/trezor/python-mnemonic/blob/master/vectors.json>.
    #[test]
    fn follows_bip_39() {
        for (entropy, words) in [
            (
                [0x00; 16],
                "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
            ),
            ([0x7f; 16], "legal winner thank year wave sausage worth useful legal winner thank yellow"),
            ([0x80; 16], "letter advice cage absurd amount doctor acoustic avoid letter advice cage above"),
            ([0xff; 16], "zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo wrong"),
        ] {
            assert_eq!(*encode(&entropy, Language::English), words);
            assert!(decode(words).unwrap().contains(&entropy));
        }
    }

    #[test]
    fn reads_what_people_type() {
        let entropy: [u8; 16] = std::array::from_fn(|i| u8::try_from(i * 37 % 256).unwrap());
        for language in Language::ALL {
            let words = encode(&entropy, language);
            assert!(decode(&format!("  {}\n", words.replace(' ', "  ").to_uppercase())).unwrap().contains(&entropy));
        }
        assert_eq!(Language::French.index("ÉCOLE"), Language::French.index("ecole"));
        assert!(Language::French.index("école").is_some());
        assert_eq!(Language::English.suggestions("zo").collect::<Vec<_>>(), ["zone", "zoo"]);
    }

    #[test]
    fn refuses_a_wrong_word_checksum_or_count() {
        let eleven = "zoo ".repeat(11);
        for text in [format!("{eleven}zoo"), format!("{eleven}zzz"), eleven.clone(), format!("{eleven}wrong wrong")] {
            assert!(matches!(decode(&text), Err(Error::InvalidWords)), "{text}");
        }
    }
}
