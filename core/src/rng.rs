//! Secure randomness.

use crate::{Error, Result};
use getrandom::SysRng;
use rand_core::{CryptoRng, TryRng as _, UnwrapErr};

/// Returns the secure random generator of the operating system.
///
/// It is tried once first, so that a system without randomness gives an error here. If it failed later, the operation
/// would stop at once rather than continue with predictable bytes.
///
/// # Errors
/// If the system cannot provide random bytes.
pub fn system_rng() -> Result<impl CryptoRng> {
    let mut probe = [0; 16];
    SysRng.try_fill_bytes(&mut probe).map_err(|_| Error::Random)?;
    Ok(UnwrapErr(SysRng))
}

/// Draws `N` random bytes.
pub(crate) fn random<const N: usize>(rng: &mut impl CryptoRng) -> [u8; N] {
    let mut bytes = [0; N];
    rng.fill_bytes(&mut bytes);
    bytes
}
