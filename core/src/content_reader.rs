//! Separating the content of an item from its description and its padding, as its chunks are decrypted.
//!
//! The plaintext is authenticated, but its author may be a compromised device: it is read as carefully as the rest.

use crate::cbor::wide;
use crate::content::Description;
use crate::item::PADDING_MARKER;
use crate::{Error, Result};
use std::io::Write;

/// Reads the plaintext of one item, chunk after chunk.
#[derive(Default)]
pub struct ContentReader(Progress);

/// Where the reader is in the plaintext.
#[derive(Default)]
enum Progress {
    /// Nothing was read yet.
    #[default]
    Start,
    /// In the bytes of the item.
    Content { description: Description, left: u64 },
    /// In the zeros that follow the marker.
    Padding { description: Description },
}

impl ContentReader {
    /// The description of the item, once the first chunk has been read.
    pub(crate) fn description(&self) -> Option<&Description> {
        match &self.0 {
            Progress::Start => None,
            Progress::Content { description, .. } | Progress::Padding { description } => Some(description),
        }
    }

    /// Reads the next chunk, and writes its part of the content to `output`.
    ///
    /// # Errors
    /// If the content is not valid, or if `output` fails.
    pub fn push(&mut self, plaintext: &[u8], output: &mut impl Write) -> Result<()> {
        let mut rest = plaintext;
        if let Progress::Start = self.0 {
            let (description, left, after) = Description::decode_prefix(plaintext)?;
            self.0 = Progress::Content { description, left };
            rest = after;
        }
        if let Progress::Content { description, left } = &mut self.0 {
            let here = usize::try_from(*left).unwrap_or(usize::MAX).min(rest.len());
            let (content, after) = rest.split_at_checked(here).ok_or(Error::InvalidLength)?;
            output.write_all(content)?;
            *left = left.saturating_sub(wide(here));
            // The marker comes right after the content, maybe at the beginning of the next chunk.
            let Some((&marker, zeros)) = after.split_first() else {
                return Ok(());
            };
            if marker != PADDING_MARKER {
                return Err(Error::InvalidContent);
            }
            self.0 = Progress::Padding {
                description: description.clone(),
            };
            rest = zeros;
        }
        if rest.iter().all(|&byte| byte == 0) {
            Ok(())
        } else {
            Err(Error::InvalidContent)
        }
    }

    /// Checks that the content was complete, and returns its description.
    ///
    /// # Errors
    /// If the plaintext stopped before the marker.
    pub fn finish(self) -> Result<Description> {
        if let Progress::Padding { description } = self.0 {
            Ok(description)
        } else {
            Err(Error::InvalidContent)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::Kind;

    fn read(chunks: &[&[u8]]) -> Result<Vec<u8>> {
        let mut reader = ContentReader::default();
        let mut output = Vec::new();
        for chunk in chunks {
            reader.push(chunk, &mut output)?;
        }
        reader.finish().map(|_| output)
    }

    fn prefix(length: u64) -> Vec<u8> {
        Description::new(Kind::Text).encode_prefix(length).unwrap()
    }

    #[test]
    fn the_cut_between_chunks_does_not_matter() {
        let start = [&prefix(3)[..], b"a"].concat();
        assert_eq!(read(&[&start, b"b", b"c", &[0x80, 0], &[0, 0]]).unwrap(), b"abc");
        assert_eq!(read(&[&start, b"bc", &[0x80]]).unwrap(), b"abc");
    }

    #[test]
    fn refuses_what_a_compromised_device_could_send() {
        let start = prefix(2);
        for rest in [
            &b"ab"[..],                // no marker
            b"a",                      // announced more than it has
            &[b'a', b'b', 0],          // zeros without the marker
            &[b'a', b'b', b'c', 0x80], // longer than announced
            &[b'a', b'b', 0x80, 0, 1], // something hidden in the padding
            &[b'a', b'b', 0x80, 0x80], // two markers
        ] {
            assert!(matches!(read(&[&start, rest]), Err(Error::InvalidContent)), "{rest:?}");
        }
        assert!(read(&[&prefix(u64::MAX), b"a"]).is_err());
        assert!(read(&[]).is_err());
        assert!(read(&[b""]).is_err());
    }
}
