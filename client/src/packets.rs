//! Making the packet of an item, and opening one, through files: an item of any size never has to fit in memory.

use crate::membership::Membership;
use crate::storage::Storage;
use crate::{Error, Result};
use navette_core::ack::{Ack, Outcome};
use navette_core::content::Description;
use navette_core::device::DeviceKeys;
use navette_core::id::{BookHead, NetworkId};
use navette_core::item::SealedItem;
use navette_core::packet::{ItemFrame, MAX_ITEM_PREFIX};
use navette_core::receive_key::RecipientKey;
use navette_core::receiving::{AcceptedItem, Incoming, ItemReceiver};
use navette_core::rng;
use navette_core::sending::{Outgoing, seal};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek as _, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The byte that ends a packet, before the zeros.
const MARKER: u8 = 0x80;

/// The packet of an item to send: a few bytes, then the encrypted chunks in a file, then zeros.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemPacket {
    item: SealedItem,
    prefix: Vec<u8>,
    /// The length without the padding.
    used: u64,
    length: u64,
}

/// Who seals an item, and when.
#[derive(Clone)]
pub struct Sender {
    keys: Arc<DeviceKeys>,
    network: NetworkId,
    head: BookHead,
    now: u64,
}

impl std::fmt::Debug for Sender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sender")
    }
}

impl Sender {
    /// This device, now.
    #[must_use]
    pub fn new(membership: &Membership, now: u64) -> Self {
        let (keys, book) = (Arc::clone(membership.keys()), membership.book());
        Self { keys, network: book.network_id(), head: book.head(), now }
    }
}

/// What to send: its description, its length, and where to read it.
#[derive(Debug)]
pub struct Content<'a, R> {
    /// The kind of item and what goes with it.
    pub description: &'a Description,
    /// The exact number of bytes.
    pub length: u64,
    /// The bytes.
    pub source: &'a mut R,
}

impl ItemPacket {
    /// Encrypts an item for these recipients. Its chunks go to the file `body`.
    ///
    /// # Errors
    /// If the content or the recipients are not valid, or if a file cannot be read or written.
    pub fn seal<R: Read>(
        sender: &Sender,
        recipients: &[RecipientKey],
        content: &mut Content<'_, R>,
        body: &Path,
    ) -> Result<Self> {
        let outgoing = Outgoing {
            sender: sender.keys.identity(),
            network_id: sender.network,
            book_head: sender.head,
            created_at: sender.now,
            recipients,
            description: content.description,
        };
        let mut file = BufWriter::new(File::create(body)?);
        let mut sink = |chunk: &[u8]| {
            file.write_all(&ItemFrame::chunk_head(chunk.len()))?;
            file.write_all(chunk)
        };
        let item = seal(&mut rng::system_rng()?, &outgoing, content.length, content.source, &mut sink)?;
        file.into_inner().map_err(std::io::IntoInnerError::into_error)?.sync_all()?;
        Self::new(item)
    }

    /// Finds again the packet of an item that was sealed before.
    ///
    /// # Errors
    /// If the item is too large.
    pub fn new(item: SealedItem) -> Result<Self> {
        let (frame, prefix) = ItemFrame::new(&item);
        let (used, length) = frame.packet_len();
        let length = length.ok_or(navette_core::Error::TooLarge)?;
        Ok(Self { item, prefix, used, length })
    }

    /// The item.
    #[must_use]
    pub fn item(&self) -> &SealedItem {
        &self.item
    }

    /// The length of the packet, padding included.
    #[must_use]
    pub fn length(&self) -> u64 {
        self.length
    }

    /// Reads a piece of the packet. It is shorter than `length` only at the end of the packet.
    ///
    /// # Errors
    /// If the file cannot be read, or is not complete.
    pub fn read(&self, body: &Path, start: u64, length: usize) -> Result<Vec<u8>> {
        let left = self.length.saturating_sub(start);
        let length = usize::try_from(left).map_or(length, |left| left.min(length));
        let prefix_len = to_u64(self.prefix.len());
        let mut piece = Vec::with_capacity(length);
        let skipped = usize::try_from(start).unwrap_or(usize::MAX);
        piece.extend(self.prefix.iter().skip(skipped).take(length));
        let position = start.saturating_add(to_u64(piece.len()));
        if position < self.used && piece.len() < length {
            let mut file = File::open(body)?;
            file.seek(SeekFrom::Start(position.saturating_sub(prefix_len)))?;
            let wanted = to_u64(length.saturating_sub(piece.len())).min(self.used.saturating_sub(position));
            if to_u64(file.take(wanted).read_to_end(&mut piece)?) != wanted {
                return Err(Error::Damaged);
            }
        }
        if piece.len() < length && start.saturating_add(to_u64(piece.len())) == self.used {
            piece.push(MARKER);
        }
        piece.resize(length, 0);
        Ok(piece)
    }
}

/// Reads the item at the start of a packet that was received in a file, without verifying it.
///
/// # Errors
/// If the file cannot be read, or does not start with an item.
pub fn read_item(packet: &Path) -> Result<SealedItem> {
    Ok(read_frame(&mut File::open(packet)?)?.1)
}

fn read_frame(file: &mut File) -> Result<(ItemFrame, SealedItem)> {
    let mut start = Vec::new();
    file.take(to_u64(MAX_ITEM_PREFIX)).read_to_end(&mut start)?;
    Ok(ItemFrame::read(&start)?)
}

/// An item received in a file, while it is opened. [`Self::run`] takes seconds for a large file and needs nothing else,
/// so that it can run apart.
pub struct Opening {
    receiver: ItemReceiver,
    frame: ItemFrame,
    packet: PathBuf,
}

impl std::fmt::Debug for Opening {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Opening")
    }
}

impl Opening {
    /// Verifies the head of the item in the file `packet`, which can still be incomplete.
    ///
    /// # Errors
    /// If the item must be refused, or if the file cannot be read.
    pub fn start(membership: &Membership, packet: &Path, max_padded_len: u64, now: u64) -> Result<Self> {
        let (frame, item) = read_frame(&mut File::open(packet)?)?;
        let receiver = item.open(&Incoming {
            book: membership.book(),
            device_id: membership.keys().device_id(),
            receive_keys: membership.receive_keys(),
            replays: membership.replays(),
            max_padded_len,
            now,
        })?;
        Ok(Self { receiver, frame, packet: packet.to_owned() })
    }

    /// What the item is, as its first chunk says it. Nothing proves it before the end.
    fn describe(mut self) -> Result<Description> {
        let (start, length) = self.frame.chunks().next().ok_or(navette_core::Error::InvalidLength)?;
        let mut file = File::open(&self.packet)?;
        file.seek(SeekFrom::Start(start))?;
        let mut chunk = vec![0; length];
        file.read_exact(&mut chunk)?;
        self.receiver.push(&chunk, &mut std::io::sink())?;
        Ok(self.receiver.description().ok_or(navette_core::Error::InvalidContent)?.clone())
    }

    /// Verifies the content and writes it to `output`, unless `is_stopped` becomes true. What is in `output` MUST be
    /// erased if this fails, or if [`Self::finish`] does.
    ///
    /// # Errors
    /// If the item must be refused, if a file cannot be read or written, or if it is stopped.
    pub fn run<W: Write>(&mut self, output: &mut W, is_stopped: &AtomicBool) -> Result<()> {
        let mut file = File::open(&self.packet)?;
        let (used, length) = self.frame.packet_len();
        if Some(file.metadata()?.len()) != length {
            return Err(navette_core::Error::InvalidLength.into());
        }
        let first = self.frame.chunks().next();
        let mut position = first.map_or(0, |(start, length)| start.saturating_sub(head_len(length)));
        file.seek(SeekFrom::Start(position))?;
        let mut reader = BufReader::new(file);
        let mut chunk = Vec::new();
        for (start, length) in self.frame.chunks() {
            if is_stopped.load(Ordering::Relaxed) {
                return Err(std::io::Error::from(std::io::ErrorKind::Other).into());
            }
            let head = ItemFrame::chunk_head(length);
            let mut found = vec![0; head.len()];
            reader.read_exact(&mut found)?;
            position = position.saturating_add(to_u64(head.len()));
            if found != head || position != start {
                return Err(navette_core::Error::InvalidContent.into());
            }
            chunk.resize(length, 0);
            reader.read_exact(&mut chunk)?;
            position = position.saturating_add(to_u64(length));
            self.receiver.push(&chunk, output)?;
        }
        check_padding(&mut reader)?;
        debug_assert_eq!(position, used);
        Ok(output.flush()?)
    }

    /// Records the item as accepted, just after `keep`: once it is recorded, it cannot be received again, so `keep`
    /// must have stored whatever a crash must not lose.
    ///
    /// # Errors
    /// If the item must be refused after all, or if the storage fails.
    pub fn finish(
        self,
        membership: &mut Membership,
        now: u64,
        keep: impl FnOnce(&Storage, &AcceptedItem) -> Result<()>,
    ) -> Result<AcceptedItem> {
        membership.accept(|book, replays, storage| {
            let item = self.receiver.finish(book, replays, now)?;
            keep(storage, &item)?;
            Ok(item)
        })
    }
}

/// How much of a packet is enough for [`describe`].
pub const DESCRIBED_FROM: u64 = 128 * 1024;

/// Tells what is being received, before it is complete. The item is known to come from its sender, but its description
/// is only to be shown.
///
/// # Errors
/// If the item will be refused, or if the file cannot be read.
pub fn describe(
    membership: &Membership,
    packet: &Path,
    max_padded_len: u64,
    now: u64,
) -> Result<(SealedItem, Description)> {
    let description = Opening::start(membership, packet, max_padded_len, now)?.describe()?;
    Ok((read_item(packet)?, description))
}

fn check_padding(reader: &mut impl Read) -> Result<()> {
    let mut marker = [0];
    reader.read_exact(&mut marker)?;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if marker != [MARKER] || buffer.iter().take(read).any(|byte| *byte != 0) {
            return Err(navette_core::Error::InvalidContent.into());
        }
        if read == 0 {
            return Ok(());
        }
    }
}

/// Makes the acknowledgement of an accepted item.
#[must_use]
pub fn acknowledge(membership: &Membership, item: &AcceptedItem, outcome: Outcome, now: u64) -> Ack {
    Ack::new(membership.keys().identity(), item, now, outcome)
}

fn head_len(chunk_len: usize) -> u64 {
    to_u64(ItemFrame::chunk_head(chunk_len).len())
}

fn to_u64(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{NOW, pair};
    use navette_core::content::Kind;
    use navette_core::padding::RELAY_MAX_PADDED_LEN;

    fn open_item(recipient: &mut Membership, packet: &Path, output: &mut Vec<u8>) -> Result<AcceptedItem> {
        let mut opening = Opening::start(recipient, packet, RELAY_MAX_PADDED_LEN, NOW)?;
        opening.run(output, &AtomicBool::new(false))?;
        opening.finish(recipient, NOW, |_, _| Ok(()))
    }

    #[test]
    fn an_item_travels_in_pieces_of_any_size() {
        let directory = tempfile::tempdir().unwrap();
        let (body, received) = (directory.path().join("body"), directory.path().join("received"));
        let (sender, mut recipient) = pair(directory.path());
        let (keys, missing) = sender.recipients(&[recipient.keys().device_id()], NOW);
        assert_eq!(missing, []);
        for (length, piece) in [(0, 7), (10, 100), (65_536, 1_000), (300_000, 65_541), (3_000_000, 1024 * 1024)] {
            let bytes: Vec<u8> = (0_u8..=250).cycle().take(length).collect();
            let description = Description::new(Kind::File { name: Some("a.txt".into()) });
            let mut content =
                Content { description: &description, length: to_u64(length), source: &mut bytes.as_slice() };
            let packet = ItemPacket::seal(&Sender::new(&sender, NOW), &keys, &mut content, &body).unwrap();
            assert_eq!(ItemPacket::new(packet.item().clone()).unwrap(), packet);

            let mut file = File::create(&received).unwrap();
            let mut start = 0;
            while start < packet.length() {
                let bytes = packet.read(&body, start, piece).unwrap();
                file.write_all(&bytes).unwrap();
                start += to_u64(bytes.len());
            }
            assert_eq!(start, packet.length());
            drop(file);
            assert_eq!(read_item(&received).unwrap(), *packet.item());

            let mut output = Vec::new();
            if to_u64(length) >= DESCRIBED_FROM {
                let part = directory.path().join("part");
                let start = &std::fs::read(&received).unwrap()[..usize::try_from(DESCRIBED_FROM).unwrap()];
                std::fs::write(&part, start).unwrap();
                let (item, found) = describe(&recipient, &part, RELAY_MAX_PADDED_LEN, NOW).unwrap();
                assert!(item == *packet.item() && found == description);
            }
            let item = open_item(&mut recipient, &received, &mut output).unwrap();
            assert!(output == bytes && *item.description() == description);
            acknowledge(&recipient, &item, Outcome::Kept, NOW).verify(sender.book(), packet.item()).unwrap();
            let again = open_item(&mut recipient, &received, &mut Vec::new());
            assert!(matches!(again, Err(Error::Core(navette_core::Error::Replayed))));
        }
    }

    #[test]
    fn a_changed_packet_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let (body, received) = (directory.path().join("body"), directory.path().join("received"));
        let (sender, mut recipient) = pair(directory.path());
        let (keys, _) = sender.recipients(&[recipient.keys().device_id()], NOW);
        let description = Description::new(Kind::Text);
        let mut content = Content { description: &description, length: 5, source: &mut b"hello".as_slice() };
        let packet = ItemPacket::seal(&Sender::new(&sender, NOW), &keys, &mut content, &body).unwrap();
        let good = packet.read(&body, 0, usize::MAX).unwrap();
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 1;
            std::fs::write(&received, &bad).unwrap();
            let result = open_item(&mut recipient, &received, &mut Vec::new());
            assert!(result.is_err(), "byte {at}");
        }
        for length in [0, 1, good.len() - 1] {
            std::fs::write(&received, &good[..length]).unwrap();
            assert!(open_item(&mut recipient, &received, &mut Vec::new()).is_err());
        }
        std::fs::write(&received, &good).unwrap();
        assert!(open_item(&mut recipient, &received, &mut Vec::new()).is_ok());
    }
}
