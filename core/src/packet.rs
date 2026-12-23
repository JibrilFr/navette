//! What a device sends to others in one go (`docs/protocol.md` §8.5): an item with its chunks, or a small message.
//!
//! An item can be large, so its packet is never whole in memory: [`ItemFrame`] says where everything is.

use crate::ack::Ack;
use crate::book::Entry;
use crate::cbor::{Reader, Writer, wide};
use crate::id::EntryId;
use crate::item::{PADDING_MARKER, SealedItem};
use crate::padding::padded_len;
use crate::receive_key::Announcement;
use crate::stream::{CHUNK_LEN, TAG_LEN};
use crate::{Error, Result};

/// The longest list a small packet can hold.
const MAX_LIST: usize = 4_096;

/// The most bytes to read at the start of the packet of an item to find its [`ItemFrame`].
pub const MAX_ITEM_PREFIX: usize = 16 * 1024;

/// The CBOR head of an encrypted chunk: one byte, then its length as four bytes, or two if it is short.
const LONG_HEAD: u64 = 5;

/// A packet that is not an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Packet {
    /// An item was received.
    Ack(Ack),
    /// The heads of the sender's book: "send me what I do not have".
    BookSync(Vec<EntryId>),
    /// Entries of the device book, encrypted with a group secret.
    SealedEntries(Vec<Vec<u8>>),
    /// Entries that carry a group secret, not encrypted.
    ClearEntries(Vec<Entry>),
    /// New receive keys.
    Announcements(Vec<Announcement>),
    /// A kind of packet of a later version: it is confirmed and ignored.
    Unknown,
}

impl Packet {
    /// Returns the padded packet.
    ///
    /// # Errors
    /// If it is too large.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut writer = Writer::new();
        writer.array(2);
        match self {
            Self::Ack(ack) => {
                writer.uint(1).encoded(&ack.encode());
            }
            Self::BookSync(heads) => {
                writer.uint(2).map(1).uint(1).array(heads.len());
                for head in heads {
                    writer.bytes(head.as_bytes());
                }
            }
            Self::SealedEntries(entries) => {
                writer.uint(3).array(entries.len());
                for entry in entries {
                    writer.encoded(entry);
                }
            }
            Self::ClearEntries(entries) => {
                writer.uint(4).array(entries.len());
                for entry in entries {
                    writer.encoded(entry.encoded());
                }
            }
            Self::Announcements(announcements) => {
                writer.uint(5).array(announcements.len());
                for announcement in announcements {
                    writer.encoded(&announcement.encode());
                }
            }
            Self::Unknown => return Err(Error::InvalidContent),
        }
        let mut bytes = writer.into_bytes();
        bytes.push(PADDING_MARKER);
        let padded = padded_len(wide(bytes.len())).ok_or(Error::TooLarge)?;
        bytes.resize(usize::try_from(padded).map_err(|_| Error::TooLarge)?, 0);
        Ok(bytes)
    }

    /// Whether these bytes, which [`Self::encode`] made, are about the device book.
    #[must_use]
    pub fn is_about_book(padded: &[u8]) -> bool {
        // An array of two, then the kind.
        matches!(padded, [0x82, 2..=4, ..])
    }

    /// Reads a packet that is not an item. Nothing in it is verified.
    ///
    /// # Errors
    /// If the packet is malformed or holds an item.
    pub fn decode(padded: &[u8]) -> Result<Self> {
        let end = padded.iter().rposition(|byte| *byte != 0).ok_or(Error::InvalidContent)?;
        let (bytes, marker) = padded.split_at_checked(end).ok_or(Error::InvalidContent)?;
        if marker.first() != Some(&PADDING_MARKER) || padded_len(wide(end) + 1) != Some(wide(padded.len())) {
            return Err(Error::InvalidContent);
        }
        let mut reader = Reader::new(bytes);
        reader.array_of(2)?;
        let packet = match reader.uint()? {
            0 => return Err(Error::InvalidContent),
            1 => return Ok(Self::Ack(Ack::decode(reader.rest())?)),
            2 => {
                let mut map = reader.map()?;
                reader.key(&mut map, 1)?;
                let heads = read_list(&mut reader, |reader| Ok(EntryId(reader.fixed()?)))?;
                reader.end(&map)?;
                Self::BookSync(heads)
            }
            3 => Self::SealedEntries(read_list(&mut reader, |reader| Ok(reader.item()?.to_vec()))?),
            4 => Self::ClearEntries(read_list(&mut reader, |reader| Entry::decode(reader.item()?))?),
            5 => Self::Announcements(read_list(&mut reader, |reader| Announcement::decode(reader.item()?))?),
            _ => return Ok(Self::Unknown),
        };
        reader.finish()?;
        Ok(packet)
    }
}

fn read_list<T>(reader: &mut Reader<'_>, read: impl Fn(&mut Reader<'_>) -> Result<T>) -> Result<Vec<T>> {
    let count = reader.array()?;
    if count > MAX_LIST {
        return Err(Error::TooLarge);
    }
    (0..count).map(|_| read(reader)).collect()
}

/// Where the chunks of an item are in its packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemFrame {
    prefix_len: u64,
    chunk_count: u32,
    /// The encrypted length of the last chunk.
    last_len: u64,
}

/// Tells from its first bytes whether a packet holds an item.
#[must_use]
pub fn is_item(start: &[u8]) -> bool {
    matches!(start, [0x83, 0, ..])
}

impl ItemFrame {
    /// Returns the frame of an item to send, and the bytes that come before its chunks.
    #[must_use]
    pub fn new(item: &SealedItem) -> (Self, Vec<u8>) {
        let mut writer = Writer::new();
        writer.array(3).uint(0).encoded(&item.encode());
        writer.array(usize::try_from(item.chunk_count()).unwrap_or(usize::MAX));
        let prefix = writer.into_bytes();
        (Self::with_prefix(item, prefix.len()), prefix)
    }

    fn with_prefix(item: &SealedItem, prefix_len: usize) -> Self {
        let last = item.chunk_count().saturating_sub(1);
        let last_len = item.header.layout.chunk_len(last).unwrap_or_default().saturating_add(TAG_LEN);
        Self { prefix_len: wide(prefix_len), chunk_count: item.chunk_count(), last_len }
    }

    /// Reads the item at the start of a packet: [`MAX_ITEM_PREFIX`] bytes are enough. Nothing is verified.
    ///
    /// # Errors
    /// If this is not the start of the packet of an item.
    pub fn read(start: &[u8]) -> Result<(Self, SealedItem)> {
        let mut reader = Reader::new(start);
        reader.array_of(3)?;
        if reader.uint()? != 0 {
            return Err(Error::InvalidContent);
        }
        let item = SealedItem::read(&mut reader)?;
        // The chunks are not here: there can be more of them than bytes.
        if reader.array_head()? != u64::from(item.chunk_count()) {
            return Err(Error::InvalidLength);
        }
        let prefix_len = start.len().saturating_sub(reader.rest().len());
        Ok((Self::with_prefix(&item, prefix_len), item))
    }

    /// The bytes that come before a chunk of this length.
    #[must_use]
    pub fn chunk_head(chunk_len: usize) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.bytes_head(wide(chunk_len));
        writer.into_bytes()
    }

    /// The position and the length of each encrypted chunk, without its head, in order. A reader MUST also check that
    /// [`Self::chunk_head`] is just before it.
    pub fn chunks(&self) -> impl Iterator<Item = (u64, usize)> + use<> {
        let Self { prefix_len, chunk_count, last_len } = *self;
        let full = CHUNK_LEN + TAG_LEN;
        (0..chunk_count).map(move |index| {
            let length = if index + 1 == chunk_count { last_len } else { full };
            let length = usize::try_from(length).unwrap_or(usize::MAX);
            let start = prefix_len + u64::from(index) * (full + LONG_HEAD);
            (start + wide(Self::chunk_head(length).len()), length)
        })
    }

    /// The length of the packet: without its padding, and with it.
    #[must_use]
    pub fn packet_len(&self) -> (u64, Option<u64>) {
        let used = self.chunks().last().map_or(0, |(start, length)| start + wide(length));
        (used, padded_len(used + 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_can_have_more_chunks_than_the_bytes_that_were_read() {
        let mut writer = Writer::new();
        writer.array(100_000);
        assert_eq!(Reader::new(&writer.into_bytes()).array_head().unwrap(), 100_000);
    }
    use crate::testing::sealed;

    fn sealed_value() -> Vec<u8> {
        let mut writer = Writer::new();
        writer.map(1).uint(1).bytes(b"sealed");
        writer.into_bytes()
    }

    #[test]
    fn small_packets_survive_encoding() {
        let heads = vec![EntryId([1; 32]), EntryId([2; 32])];
        for packet in [
            Packet::BookSync(heads),
            Packet::SealedEntries(vec![sealed_value(); 3]),
            Packet::ClearEntries(Vec::new()),
            Packet::Announcements(Vec::new()),
        ] {
            let bytes = packet.encode().unwrap();
            assert_eq!(bytes.len(), 256);
            assert_eq!(Packet::decode(&bytes).unwrap(), packet);
            assert!(Packet::decode(&bytes[..255]).is_err());
            let mut changed = bytes.clone();
            changed[255] = 1;
            assert!(Packet::decode(&changed).is_err());
        }
        let later = [&[0x82, 0x18, 99, 0xf6, 0x80][..], &[0; 251]].concat();
        assert_eq!(Packet::decode(&later).unwrap(), Packet::Unknown);
        assert!(Packet::decode(&[0; 256]).is_err() && Packet::decode(&[]).is_err());
    }

    #[test]
    fn chunks_are_where_the_frame_says() {
        for length in [1, 300, 65_000, 65_536, 200_000] {
            let (item, chunks) = sealed(&vec![7; length]);
            let (frame, prefix) = ItemFrame::new(&item);
            assert!(is_item(&prefix));
            let mut packet = prefix;
            for chunk in &chunks {
                packet.extend(ItemFrame::chunk_head(chunk.len()));
                packet.extend(chunk);
            }
            let (used, padded) = frame.packet_len();
            assert_eq!(used, wide(packet.len()));
            packet.push(PADDING_MARKER);
            packet.resize(usize::try_from(padded.unwrap()).unwrap(), 0);
            let start = &packet[..packet.len().min(MAX_ITEM_PREFIX)];
            assert_eq!(ItemFrame::read(start).unwrap(), (frame, item));
            for (chunk, (start, length)) in chunks.iter().zip(frame.chunks()) {
                let start = usize::try_from(start).unwrap();
                assert_eq!(packet[start..start + length], chunk[..]);
            }
            assert!(Packet::decode(&packet).is_err());
        }
    }
}
