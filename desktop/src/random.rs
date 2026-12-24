//! Names that nobody can guess, and that are never given twice.

/// A new name, for a file or a pipe.
pub(crate) fn name() -> std::io::Result<String> {
    let mut random = [0_u8; 16];
    getrandom::fill(&mut random).map_err(std::io::Error::other)?;
    Ok(format!("{:032x}", u128::from_be_bytes(random)))
}
