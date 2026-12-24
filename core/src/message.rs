//! Short messages between devices: a call, a notification, a phone to find (`docs/protocol.md` §5.8).
//!
//! They travel as items, encrypted and signed like the others. Texts come from outside: the app shows them as they are,
//! never as a format that could do something.

use crate::cbor::{Reader, Writer};
use crate::{Error, Result};
use std::fmt;

/// The largest message, in bytes.
pub const MAX_LEN: usize = 64 * 1024;
/// The longest text of a notification or of a reply, in bytes. The longer ones are cut.
pub const MAX_TEXT_LEN: usize = 8 * 1024;
/// The longest identifier or name, in bytes. The longer ones are cut.
pub const MAX_NAME_LEN: usize = 512;

/// A notification of a phone.
#[derive(Clone, PartialEq, Eq)]
pub struct Notification {
    /// Its identifier, which only makes sense for the phone.
    pub key: String,
    /// The identifier of its app, for the phone.
    pub app: String,
    /// The name of its app.
    pub app_name: String,
    /// Its title.
    pub title: String,
    /// Its text.
    pub text: String,
    /// Whether a text can answer it.
    pub can_reply: bool,
}

impl fmt::Debug for Notification {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Notification(<redacted>)")
    }
}

/// What a phone does when it is asked to ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ringing {
    /// It does not ring, or not anymore.
    Stopped,
    /// It rings.
    Started,
    /// The person did not allow it on the phone.
    NotAllowed,
}

/// A message.
#[derive(Clone, PartialEq, Eq)]
pub enum Message {
    /// A call starts or ends on this phone.
    Call {
        /// It rings, or someone talks.
        is_active: bool,
    },
    /// Asks a phone to ring, or to stop.
    Ring {
        /// Whether to ring.
        is_on: bool,
    },
    /// Answers [`Self::Ring`], and tells when the phone stops by itself.
    Ringing(Ringing),
    /// A notification appeared or changed on this phone.
    Notification(Notification),
    /// The notification with this key is gone from this phone.
    NotificationGone {
        /// Its identifier.
        key: String,
    },
    /// Answers a notification.
    Reply {
        /// The identifier of the notification.
        key: String,
        /// The answer.
        text: String,
    },
    /// The notifications of this app are not wanted anymore.
    MuteApp {
        /// The identifier of the app.
        app: String,
    },
    /// The answer to the notification with this key could not be used.
    ReplyFailed {
        /// Its identifier.
        key: String,
    },
    /// The person sent this link on purpose.
    Link {
        /// The link: see [`link`].
        url: String,
        /// They shared the link itself with this device: it can be opened at once. Otherwise they sent what was on their
        /// clipboard, and it is only opened if they ask for it here too.
        is_shared: bool,
    },
    /// Asks a phone for a photo, which it sends as a file.
    AskPhoto,
}

impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Call { .. } => "Call",
            Self::Ring { .. } => "Ring",
            Self::Ringing(_) => "Ringing",
            Self::Notification(_) => "Notification(<redacted>)",
            Self::NotificationGone { .. } => "NotificationGone",
            Self::Reply { .. } => "Reply(<redacted>)",
            Self::MuteApp { .. } => "MuteApp",
            Self::ReplyFailed { .. } => "ReplyFailed",
            Self::Link { .. } => "Link(<redacted>)",
            Self::AskPhoto => "AskPhoto",
        })
    }
}

/// The web address that a text is, if it is nothing else.
#[must_use]
pub fn link(text: &str) -> Option<&str> {
    let text = text.trim();
    let has_scheme = |scheme: &str| {
        let start = text.get(..scheme.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(scheme)) && text.len() > scheme.len()
    };
    let is_plain = !text.contains(|c: char| c.is_whitespace() || c.is_control());
    let is_link = (has_scheme("https://") || has_scheme("http://")) && is_plain && text.len() <= MAX_TEXT_LEN;
    is_link.then_some(text)
}

/// Cuts a text between two characters.
fn cut(text: &str, length: usize) -> &str {
    text.get(..text.floor_char_boundary(length)).unwrap_or_default()
}

fn flag(reader: &mut Reader<'_>) -> Result<bool> {
    match reader.uint()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(Error::InvalidContent),
    }
}

fn write(kind: u64, pairs: usize, fill: impl FnOnce(&mut Writer)) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.array(2).uint(kind).map(pairs);
    fill(&mut writer);
    writer.into_bytes()
}

impl Message {
    /// Its bytes, which are the content of an item.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let flag = |kind, value: u64| {
            write(kind, 1, |writer| {
                writer.uint(1).uint(value);
            })
        };
        let name = |kind, value: &str| {
            write(kind, 1, |writer| {
                writer.uint(1).text(cut(value, MAX_NAME_LEN));
            })
        };
        match self {
            Self::Call { is_active } => flag(1, u64::from(*is_active)),
            Self::Ring { is_on } => flag(2, u64::from(*is_on)),
            Self::Ringing(ringing) => flag(
                3,
                match ringing {
                    Ringing::Stopped => 0,
                    Ringing::Started => 1,
                    Ringing::NotAllowed => 2,
                },
            ),
            Self::Notification(notification) => write(4, 6, |writer| {
                writer.uint(1).text(cut(&notification.key, MAX_NAME_LEN));
                writer.uint(2).text(cut(&notification.app, MAX_NAME_LEN));
                writer.uint(3).text(cut(&notification.app_name, MAX_NAME_LEN));
                writer.uint(4).text(cut(&notification.title, MAX_NAME_LEN));
                writer.uint(5).text(cut(&notification.text, MAX_TEXT_LEN));
                writer.uint(6).uint(u64::from(notification.can_reply));
            }),
            Self::NotificationGone { key } => name(5, key),
            Self::Reply { key, text } => write(6, 2, |writer| {
                writer.uint(1).text(cut(key, MAX_NAME_LEN)).uint(2).text(cut(text, MAX_TEXT_LEN));
            }),
            Self::MuteApp { app } => name(7, app),
            Self::ReplyFailed { key } => name(8, key),
            Self::Link { url, is_shared } => write(9, 2, |writer| {
                writer.uint(1).text(cut(url, MAX_TEXT_LEN)).uint(2).uint(u64::from(*is_shared));
            }),
            Self::AskPhoto => write(10, 0, |_| {}),
        }
    }

    /// Reads a message. A kind that this version does not know is `None`.
    ///
    /// # Errors
    /// If it makes no sense.
    pub fn decode(bytes: &[u8]) -> Result<Option<Self>> {
        if bytes.len() > MAX_LEN {
            return Err(Error::TooLarge);
        }
        let mut reader = Reader::new(bytes);
        reader.array_of(2)?;
        let kind = reader.uint()?;
        match kind {
            0 => return Err(Error::InvalidContent),
            1..=10 => {}
            _ => return Ok(None),
        }
        let mut map = reader.map()?;
        let mut number = |reader: &mut Reader<'_>, key, max| {
            reader.key(&mut map, key)?;
            let value = reader.uint()?;
            if value <= max { Ok(value) } else { Err(Error::InvalidContent) }
        };
        let message = if kind <= 3 {
            let value = number(&mut reader, 1, if kind == 3 { 2 } else { 1 })?;
            match (kind, value) {
                (1, _) => Self::Call { is_active: value == 1 },
                (2, _) => Self::Ring { is_on: value == 1 },
                (_, 0) => Self::Ringing(Ringing::Stopped),
                (_, 1) => Self::Ringing(Ringing::Started),
                _ => Self::Ringing(Ringing::NotAllowed),
            }
        } else if kind == 10 {
            Self::AskPhoto
        } else {
            let mut text = |reader: &mut Reader<'_>, key, max| {
                reader.key(&mut map, key)?;
                let text = reader.text()?;
                if text.len() <= max { Ok(text.to_owned()) } else { Err(Error::InvalidContent) }
            };
            let first = text(&mut reader, 1, if kind == 9 { MAX_TEXT_LEN } else { MAX_NAME_LEN })?;
            match kind {
                4 => {
                    let app = text(&mut reader, 2, MAX_NAME_LEN)?;
                    let app_name = text(&mut reader, 3, MAX_NAME_LEN)?;
                    let title = text(&mut reader, 4, MAX_NAME_LEN)?;
                    let content = text(&mut reader, 5, MAX_TEXT_LEN)?;
                    reader.key(&mut map, 6)?;
                    let can_reply = flag(&mut reader)?;
                    Self::Notification(Notification { key: first, app, app_name, title, text: content, can_reply })
                }
                5 => Self::NotificationGone { key: first },
                6 => Self::Reply { key: first, text: text(&mut reader, 2, MAX_TEXT_LEN)? },
                7 => Self::MuteApp { app: first },
                8 => Self::ReplyFailed { key: first },
                // Nothing else can be opened: an address can make another app do something.
                _ if link(&first) == Some(&first) => {
                    reader.key(&mut map, 2)?;
                    Self::Link { url: first, is_shared: flag(&mut reader)? }
                }
                _ => return Err(Error::InvalidContent),
            }
        };
        let last = match kind {
            4 => 6,
            6 | 9 => 2,
            10 => 0,
            _ => 1,
        };
        reader.skip_later_keys(&mut map, last)?;
        reader.finish()?;
        Ok(Some(message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification(text: &str) -> Message {
        let name = |text: &str| text.to_owned();
        Message::Notification(Notification {
            key: name("0|chat|1"),
            app: name("org.example.chat"),
            app_name: name("Chat"),
            title: name("Zoé"),
            text: name(text),
            can_reply: true,
        })
    }

    #[test]
    fn survives_encoding() {
        let (key, app, text) = ("key".to_owned(), "app".to_owned(), "à plus".to_owned());
        for message in [
            Message::Call { is_active: true },
            Message::Call { is_active: false },
            Message::Ring { is_on: true },
            Message::Ringing(Ringing::Stopped),
            Message::Ringing(Ringing::Started),
            Message::Ringing(Ringing::NotAllowed),
            notification("hello"),
            Message::NotificationGone { key: key.clone() },
            Message::Reply { key: key.clone(), text },
            Message::ReplyFailed { key },
            Message::MuteApp { app },
            Message::Link { url: "https://example.org/é?a=b".to_owned(), is_shared: true },
            Message::Link { url: "http://example.org".to_owned(), is_shared: false },
            Message::AskPhoto,
        ] {
            assert_eq!(Message::decode(&message.encode()).unwrap(), Some(message));
        }
    }

    #[test]
    fn long_texts_are_cut_between_two_characters() {
        let Ok(Some(Message::Notification(cut))) = Message::decode(&notification(&"é".repeat(9000)).encode()) else {
            panic!("not a notification");
        };
        assert_eq!(cut.text, "é".repeat(MAX_TEXT_LEN / 2));
    }

    #[test]
    fn ignores_later_kinds_and_refuses_nonsense() {
        assert_eq!(Message::decode(&[0x82, 11, 0xa1, 1, 1]).unwrap(), None);
        // A later version can say more.
        assert_eq!(Message::decode(&[0x82, 1, 0xa2, 1, 1, 2, 7]).unwrap(), Some(Message::Call { is_active: true }));
        assert_eq!(Message::decode(&[0x82, 10, 0xa1, 1, 0]).unwrap(), Some(Message::AskPhoto));
        // An unknown value, a kind that cannot exist, something after the end, a missing key, a repeated one.
        for bytes in [
            &[0x82, 1, 0xa1, 1, 2][..],
            &[0x82, 0, 0xa0],
            &[0x82, 1, 0xa1, 1, 1, 0],
            &[0x82, 1, 0xa0],
            &[],
            &[0x82, 5],
            &[0x82, 1, 0xa2, 1, 1, 1, 1],
        ] {
            assert!(Message::decode(bytes).is_err(), "{bytes:?}");
        }
    }

    #[test]
    fn only_a_web_address_is_a_link() {
        for (text, expected) in [
            (" https://example.org/a \n", Some("https://example.org/a")),
            ("HTTP://example.org", Some("HTTP://example.org")),
            ("https://", None),
            ("see https://example.org", None),
            ("https://example.org two", None),
            ("javascript:alert(1)", None),
            ("intent://example.org", None),
            ("file:///etc/passwd", None),
            ("é", None),
            ("", None),
        ] {
            assert_eq!(link(text), expected, "{text}");
        }
        assert_eq!(link(&format!("https://{}", "a".repeat(MAX_TEXT_LEN))), None);
        assert!(Message::decode(&Message::Link { url: "file:///a".to_owned(), is_shared: true }.encode()).is_err());
    }

    #[test]
    fn debug_output_hides_the_content() {
        assert!(!format!("{:?}", notification("a secret")).contains("secret"));
    }
}
