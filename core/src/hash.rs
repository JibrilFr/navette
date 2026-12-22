//! Labelled hashes (`docs/protocol.md` §1.2).

use sha2::{Digest, Sha256};

const PREFIX: &[u8] = b"navette/v1/";

/// `L(x)`: the label that starts every hashed, derived or signed input, so that no input of one use can be read as the
/// input of another.
pub(crate) fn label(name: &str) -> Vec<u8> {
    let mut label = Vec::with_capacity(PREFIX.len() + name.len() + 1);
    label.extend_from_slice(PREFIX);
    label.extend_from_slice(name.as_bytes());
    label.push(0);
    label
}

/// A hasher that has already absorbed the label `name`.
pub(crate) fn hasher(name: &str) -> Sha256 {
    Sha256::new_with_prefix(label(name))
}

/// `H(L(name) || data)`.
pub(crate) fn hash(name: &str, data: &[u8]) -> [u8; 32] {
    hasher(name).chain_update(data).finalize().into()
}

/// `H16(L(name) || data)`: the first 16 bytes.
pub(crate) fn hash16(name: &str, data: &[u8]) -> [u8; 16] {
    let hash = hash(name, data);
    std::array::from_fn(|i| hash.get(i).copied().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_end_with_a_zero() {
        assert_eq!(label("item"), b"navette/v1/item\0");
    }

    #[test]
    fn short_hash_is_the_beginning_of_the_long_one() {
        assert_eq!(hash16("x", b"data"), hash("x", b"data")[..16]);
    }
}
