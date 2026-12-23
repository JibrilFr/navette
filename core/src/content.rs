//! What an item carries, encrypted (`docs/protocol.md` §5.1): its description, then its bytes.

use crate::cbor::{Reader, Writer};
use crate::{Error, Result};
use std::fmt;

/// The longest MIME type, in bytes.
pub const MAX_MIME_LEN: usize = 255;
/// The longest file name, in bytes.
pub const MAX_FILE_NAME_LEN: usize = 1024;

const ONE_TIME: u64 = 1;
const SENSITIVE: u64 = 2;

/// The kind of an item.
#[derive(Clone, PartialEq, Eq)]
pub enum Kind {
    /// A text of the clipboard.
    Text,
    /// An image of the clipboard.
    Image,
    /// A file, with its name if it has one.
    ///
    /// The name has no path nor invisible character, but it still comes from outside: the app adapts it to the platform
    /// before using it. On Windows, that means `:` (alternate streams), `<>"|?*`, final dots and spaces, and reserved
    /// names such as `CON`.
    File {
        /// The name of the file.
        name: Option<String>,
    },
    /// A [`crate::message::Message`].
    Message,
}

impl fmt::Debug for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Text => "Text",
            Self::Image => "Image",
            Self::File { .. } => "File(<redacted>)",
            Self::Message => "Message",
        })
    }
}

/// The description of an item. Only its recipients can read it, so its `Debug` output hides the names.
#[derive(Clone, PartialEq, Eq)]
pub struct Description {
    /// The kind of item.
    pub kind: Kind,
    /// To be erased once pasted, and never kept in the history.
    pub one_time: bool,
    /// Marked as secret where it was copied: its preview is hidden.
    pub sensitive: bool,
    /// The MIME type, if known.
    pub mime_type: Option<String>,
}

impl fmt::Debug for Description {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Description({:?}, one_time: {}, sensitive: {})", self.kind, self.one_time, self.sensitive)
    }
}

impl Description {
    /// Describes an ordinary item of this kind.
    #[must_use]
    pub fn new(kind: Kind) -> Self {
        Self { kind, one_time: false, sensitive: false, mime_type: None }
    }

    /// Encodes everything that comes before the bytes of the item.
    pub(crate) fn encode_prefix(&self, content_length: u64) -> Result<Vec<u8>> {
        self.check()?;
        let (kind, name) = match &self.kind {
            Kind::Text => (0, None),
            Kind::Image => (1, None),
            Kind::File { name } => (2, name.as_ref()),
            Kind::Message => (3, None),
        };
        let flags = if self.one_time { ONE_TIME } else { 0 } | if self.sensitive { SENSITIVE } else { 0 };
        let mut writer = Writer::new();
        writer.array(2).map(2 + usize::from(self.mime_type.is_some()) + usize::from(name.is_some()));
        writer.uint(1).uint(kind);
        writer.uint(2).uint(flags);
        if let Some(mime_type) = &self.mime_type {
            writer.uint(3).text(mime_type);
        }
        if let Some(name) = name {
            writer.uint(4).text(name);
        }
        writer.bytes_head(content_length);
        Ok(writer.into_bytes())
    }

    /// Reads what [`Self::encode_prefix`] wrote. Returns the description, the length of the content, and what follows.
    pub(crate) fn decode_prefix(plaintext: &[u8]) -> Result<(Self, u64, &[u8])> {
        let mut reader = Reader::new(plaintext);
        reader.array_of(2)?;
        let mut map = reader.map()?;
        reader.key(&mut map, 1)?;
        let kind = reader.uint()?;
        reader.key(&mut map, 2)?;
        let flags = reader.uint()?;
        let mime_type = if reader.optional_key(&mut map, 3)? { Some(reader.text()?.to_owned()) } else { None };
        let name = if reader.optional_key(&mut map, 4)? { Some(reader.text()?.to_owned()) } else { None };
        reader.skip_later_keys(&mut map, 4)?;
        let content_length = reader.bytes_head()?;
        let kind = match (kind, name) {
            (0, None) => Kind::Text,
            (1, None) => Kind::Image,
            (2, name) => Kind::File { name },
            (3, None) => Kind::Message,
            _ => return Err(Error::InvalidContent),
        };
        if flags & !(ONE_TIME | SENSITIVE) != 0 {
            return Err(Error::InvalidContent);
        }
        let description = Self { kind, one_time: flags & ONE_TIME != 0, sensitive: flags & SENSITIVE != 0, mime_type };
        description.check()?;
        Ok((description, content_length, reader.rest()))
    }

    fn check(&self) -> Result<()> {
        let mime_ok = self.mime_type.as_ref().is_none_or(|mime| mime.len() <= MAX_MIME_LEN);
        let name_ok = match &self.kind {
            Kind::File { name: Some(name) } => is_plain_file_name(name),
            _ => true,
        };
        if mime_ok && name_ok { Ok(()) } else { Err(Error::InvalidContent) }
    }
}

/// Tells whether a name is only a name: no folder, no way to climb out of the reception folder, no control character.
fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_FILE_NAME_LEN
        && name != "."
        && name != ".."
        && !name.chars().any(|c| matches!(c, '/' | '\\') || c.is_control() || changes_direction(c))
}

/// Invisible characters that change the direction of the text: they can make `exe.jpg` out of `gpj.exe`.
fn changes_direction(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> Description {
        Description::new(Kind::File { name: Some(name.to_owned()) })
    }

    #[test]
    fn survives_encoding() {
        let mut described = file("photo d'été.jpg");
        described.mime_type = Some("image/jpeg".to_owned());
        described.sensitive = true;
        let mut one_time = Description::new(Kind::Text);
        one_time.one_time = true;
        for description in [
            described,
            one_time,
            Description::new(Kind::Message),
            Description::new(Kind::Image),
            Description::new(Kind::File { name: None }),
        ] {
            let mut bytes = description.encode_prefix(5).unwrap();
            bytes.extend_from_slice(b"hello");
            assert_eq!(Description::decode_prefix(&bytes).unwrap(), (description, 5, &b"hello"[..]));
        }
    }

    #[test]
    fn refuses_names_that_are_paths() {
        for name in [
            "",
            ".",
            "..",
            "../x",
            "a/b",
            "a\\b",
            "a\0b",
            "a\nb",
            "a\u{202e}gpj.exe",
            &"x".repeat(MAX_FILE_NAME_LEN + 1),
        ] {
            assert!(matches!(file(name).encode_prefix(0), Err(Error::InvalidContent)), "{name:?}");
        }
    }

    #[test]
    fn debug_output_hides_the_names() {
        let mut description = file("salary.pdf");
        description.mime_type = Some("application/pdf".to_owned());
        let text = format!("{description:?}");
        assert!(text.contains("<redacted>") && !text.contains("salary") && !text.contains("pdf"));
    }

    #[test]
    fn ignores_what_a_later_version_says() {
        // [{1: 0, 2: 1, 5: "a", 7: [0]}, b"b"]
        let bytes = [0x82, 0xa4, 1, 0, 2, 1, 5, 0x61, b'a', 7, 0x81, 0, 0x41, b'b'];
        let (description, length, rest) = Description::decode_prefix(&bytes).unwrap();
        assert_eq!((description.kind, description.one_time, length, rest), (Kind::Text, true, 1, &b"b"[..]));
    }

    #[test]
    fn refuses_unknown_kinds_flags_and_a_name_on_a_text() {
        // [{1: 4, 2: 0}, b""], [{1: 0, 2: 4}, b""], [{1: 0, 2: 0, 4: "a"}, b""]
        for bytes in [
            &[0x82, 0xa2, 1, 4, 2, 0, 0x40][..],
            &[0x82, 0xa2, 1, 0, 2, 4, 0x40],
            &[0x82, 0xa3, 1, 0, 2, 0, 4, 0x61, b'a', 0x40],
        ] {
            assert!(matches!(Description::decode_prefix(bytes), Err(Error::InvalidContent)));
        }
    }
}
