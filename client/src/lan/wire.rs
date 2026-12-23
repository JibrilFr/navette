//! Messages over TCP: each one is prefixed with its length, as `uint16_be`.

use navette_core::lan::MAX_MESSAGE_LEN;
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

pub(crate) async fn read_message(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<Vec<u8>> {
    let length = stream.read_u16().await?;
    let mut message = vec![0; length.into()];
    stream.read_exact(&mut message).await?;
    Ok(message)
}

pub(crate) async fn write_message(stream: &mut (impl AsyncWrite + Unpin), message: &[u8]) -> io::Result<()> {
    debug_assert!(message.len() <= MAX_MESSAGE_LEN);
    let length = u16::try_from(message.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
    // In one piece, or the system could wait for the answer to the first one.
    let bytes = [&length.to_be_bytes()[..], message].concat();
    stream.write_all(&bytes).await
}
