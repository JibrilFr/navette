//! Sizes seen by the relay (`docs/protocol.md` §5.1): they are rounded up, so that a password cannot be told from
//! another short text.

use crate::stream::CHUNK_LEN;

/// The smallest padded length.
pub const MIN_PADDED_LEN: u64 = 256;

/// The largest item content that goes through the relay (`docs/protocol.md` §14).
pub const RELAY_MAX_CONTENT_LEN: u64 = 100 * 1024 * 1024;

/// The largest padded length that goes through the relay (`docs/protocol.md` §14).
pub const RELAY_MAX_PADDED_LEN: u64 = 112 * 1024 * 1024;

/// `P(n)`: the padded length for `n` bytes, marker included. A power of two up to 64 KiB, then Padmé (at most about
/// 12 % more). Returns `None` if the result does not fit in 64 bits.
#[must_use]
pub fn padded_len(n: u64) -> Option<u64> {
    if n <= CHUNK_LEN {
        return n.checked_next_power_of_two().map(|length| length.max(MIN_PADDED_LEN));
    }
    let exponent = n.ilog2();
    let kept_bits = exponent.ilog2() + 1;
    let step = 1_u64 << (exponent - kept_bits);
    n.checked_next_multiple_of(step)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn follows_the_specification() {
        for (n, expected) in [(1, 256), (256, 256), (257, 512), (65_535, 65_536), (65_536, 65_536)] {
            assert_eq!(padded_len(n), Some(expected), "{n}");
        }
        // Padmé: E = 16, S = 5, so multiples of 2^11.
        assert_eq!(padded_len(65_537), Some(67_584));
        assert_eq!(padded_len(u64::MAX), None);
    }

    #[test]
    fn the_relay_limits_agree() {
        // Room for the description of the item and for the marker.
        let largest = padded_len(RELAY_MAX_CONTENT_LEN + 4096).unwrap();
        assert!(largest <= RELAY_MAX_PADDED_LEN);
    }

    proptest! {
        #[test]
        fn grows_a_little_and_is_stable(n in 1_u64..1 << 50) {
            let padded = padded_len(n).unwrap();
            prop_assert!(padded >= n && padded >= MIN_PADDED_LEN);
            prop_assert_eq!(padded_len(padded), Some(padded));
            if n > CHUNK_LEN {
                prop_assert!((padded - n) * 100 <= n * 12);
            }
        }
    }
}
