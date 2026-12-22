//! Encryption of the content by chunks (`docs/protocol.md` §5.2): XChaCha20-Poly1305 in the STREAM construction.

use crate::hash::{hash, label};
use crate::id::ItemId;
use crate::{Error, Result};
use chacha20poly1305::aead::{Aead as _, KeyInit as _, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

/// Length of every plaintext chunk but the last one.
pub(crate) const CHUNK_LEN: u64 = 65_536;
/// Length added to each chunk by its authentication tag.
pub(crate) const TAG_LEN: u64 = 16;
/// Length of the random part of the nonces of an item.
pub(crate) const NONCE_PREFIX_LEN: usize = 19;

/// The secret key of one item.
pub(crate) type ContentKey = Zeroizing<[u8; 32]>;

/// The commitment to a content key, put in the signed header so that every recipient decrypts the same thing.
pub(crate) fn key_commitment(key: &ContentKey) -> [u8; 32] {
    hash("key-commitment", key.as_slice())
}

/// The lengths of an item, checked together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    pub(crate) padded_len: u64,
    pub(crate) chunk_count: u32,
}

impl Layout {
    pub(crate) fn new(padded_len: u64) -> Result<Self> {
        let chunk_count = u32::try_from(padded_len.div_ceil(CHUNK_LEN)).map_err(|_| Error::TooLarge)?;
        Ok(Self {
            padded_len,
            chunk_count,
        })
    }

    /// The plaintext length of chunk `index`, or `None` after the last one.
    pub(crate) fn chunk_len(self, index: u32) -> Option<u64> {
        let start = u64::from(index) * CHUNK_LEN;
        let left = self.padded_len.checked_sub(start)?;
        if left == 0 { None } else { Some(left.min(CHUNK_LEN)) }
    }

    fn is_last(self, index: u32) -> bool {
        index.checked_add(1) == Some(self.chunk_count)
    }
}

/// Encrypts or decrypts the chunks of one item.
pub(crate) struct ChunkCipher {
    cipher: XChaCha20Poly1305,
    nonce_prefix: [u8; NONCE_PREFIX_LEN],
    aad: Vec<u8>,
    layout: Layout,
}

impl ChunkCipher {
    pub(crate) fn new(key: &ContentKey, nonce_prefix: [u8; NONCE_PREFIX_LEN], item_id: ItemId, layout: Layout) -> Self {
        let mut aad = label("chunk");
        aad.extend_from_slice(item_id.as_bytes());
        aad.extend_from_slice(&layout.padded_len.to_be_bytes());
        aad.extend_from_slice(&layout.chunk_count.to_be_bytes());
        Self {
            cipher: XChaCha20Poly1305::new((&**key).into()),
            nonce_prefix,
            aad,
            layout,
        }
    }

    pub(crate) fn seal(&self, index: u32, chunk: &[u8]) -> Result<Vec<u8>> {
        let payload = Payload {
            msg: chunk,
            aad: &self.aad,
        };
        self.cipher
            .encrypt(&self.nonce(index), payload)
            .map_err(|_| Error::Encryption)
    }

    pub(crate) fn open(&self, index: u32, chunk: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let payload = Payload {
            msg: chunk,
            aad: &self.aad,
        };
        self.cipher
            .decrypt(&self.nonce(index), payload)
            .map(Zeroizing::new)
            .map_err(|_| Error::Decryption)
    }

    fn nonce(&self, index: u32) -> XNonce {
        let mut nonce = [0; 24];
        let last = u8::from(self.layout.is_last(index));
        let parts = self.nonce_prefix.into_iter().chain(index.to_be_bytes()).chain([last]);
        for (byte, part) in nonce.iter_mut().zip(parts) {
            *byte = part;
        }
        nonce.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vector of draft-irtf-cfrg-xchacha-03, A.3.1.
    #[test]
    fn follows_the_xchacha_draft() {
        let key: [u8; 32] = std::array::from_fn(|i| 0x80 + u8::try_from(i).unwrap());
        let nonce: [u8; 24] = std::array::from_fn(|i| 0x40 + u8::try_from(i).unwrap());
        let aad = [0x50, 0x51, 0x52, 0x53, 0xc0, 0xc1, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7];
        let message = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, \
            sunscreen would be it.";
        let cipher = XChaCha20Poly1305::new((&key).into());
        let sealed = cipher
            .encrypt(
                &nonce.into(),
                Payload {
                    msg: message,
                    aad: &aad,
                },
            )
            .unwrap();
        let expected = "bd6d179d3e83d43b9576579493c0e939572a1700252bfaccbed2902c21396cbb\
            731c7f1b0b4aa6440bf3a82f4eda7e39ae64c6708c54c216cb96b72e1213b452\
            2f8c9ba40db5d945b11b69b982c1bb9e3f3fac2bc369488f76b2383565d3fff9\
            21f9664c97637da9768812f615c68b13b52e\
            c0875924c1c7987947deafd8780acf49";
        assert_eq!(sealed.len() * 2, expected.len());
        for (i, byte) in sealed.iter().enumerate() {
            assert_eq!(format!("{byte:02x}"), expected[2 * i..2 * i + 2]);
        }
    }

    #[test]
    fn layouts_cut_at_chunk_boundaries() {
        let lengths = |padded| {
            let layout = Layout::new(padded).unwrap();
            (
                layout.chunk_count,
                (0..4).map_while(|i| layout.chunk_len(i)).collect::<Vec<_>>(),
            )
        };
        assert_eq!(lengths(256), (1, vec![256]));
        assert_eq!(lengths(CHUNK_LEN), (1, vec![CHUNK_LEN]));
        assert_eq!(lengths(2 * CHUNK_LEN + 1), (3, vec![CHUNK_LEN, CHUNK_LEN, 1]));
        assert!(Layout::new(u64::MAX).is_err());
    }

    #[test]
    fn a_chunk_only_opens_at_its_place() {
        let layout = Layout::new(3 * CHUNK_LEN).unwrap();
        let cipher = ChunkCipher::new(&Zeroizing::new([1; 32]), [2; 19], ItemId([3; 16]), layout);
        let sealed = cipher.seal(1, b"chunk").unwrap();
        assert_eq!(cipher.open(1, &sealed).unwrap().as_slice(), b"chunk");
        assert!(cipher.open(0, &sealed).is_err() && cipher.open(2, &sealed).is_err());
        // The same chunk, presented as the last of a shorter item.
        let shorter = Layout::new(2 * CHUNK_LEN).unwrap();
        let cipher = ChunkCipher::new(&Zeroizing::new([1; 32]), [2; 19], ItemId([3; 16]), shorter);
        assert!(cipher.open(1, &sealed).is_err());
    }
}
