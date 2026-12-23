//! What this device is receiving: the parts of each packet go to a file, then items are opened.

use super::Clock;
use super::outbox::{PacketId, empty, to_u64};
use crate::storage::Storage;
use crate::{Error, Result};
use navette_core::cbor::{Reader, Writer};
use navette_core::id::BookHead;
use navette_core::id::{DeviceId, ItemId};
use navette_core::packet::Packet;
use navette_core::relay_frame::{PART_LEN, Part};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::PathBuf;

const RECEIVED: &str = "received";
/// The largest packet has this many parts (`docs/protocol.md` §8.5).
const MAX_PARTS: u64 = 128;
/// The relay has at most 8 packets waiting for a confirmation: more only come from a hostile one. This is also the limit
/// of each direct connection.
pub(super) const MAX_INCOMING: usize = 64;
/// The limit of a device that the book does not know.
pub(super) const MAX_FROM_STRANGER: usize = 16;
/// What must stay free on the disk.
const FREE_SPACE: u64 = 64 * 1024 * 1024;
/// A packet whose parts stop coming is forgotten after this time.
const STALLED_AFTER: u64 = 3_600_000;

/// How a packet comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Route {
    Relay,
    Local,
}

/// A packet that comes. The sender is the one that the relay says, or the device at the other end of the link.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Key {
    pub(super) sender: DeviceId,
    pub(super) packet: PacketId,
    pub(super) route: Route,
}

/// Why a complete packet waits.
#[derive(Clone, Copy, Debug)]
pub(super) struct Waiting {
    /// The book that its sender had.
    pub(super) head: BookHead,
    /// How many synchronisations must be over.
    pub(super) synchronisations: u64,
    /// When to stop waiting.
    pub(super) deadline: u64,
}

/// A file received and accepted, that the app has not taken yet.
#[derive(Clone, PartialEq, Eq)]
pub struct ReceivedFile {
    /// The item.
    pub item: ItemId,
    /// The device that sent it.
    pub sender: DeviceId,
    /// Its name. It comes from outside: see [`navette_core::content::Kind::File`].
    pub name: Option<String>,
    /// The type given by the sender, if any.
    pub mime_type: Option<String>,
    /// Where its content is, until [`super::Engine::file_taken`].
    pub path: PathBuf,
}

impl std::fmt::Debug for ReceivedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ReceivedFile({:?}, {:?}, <redacted>)", self.item, self.sender)
    }
}

#[derive(Debug)]
struct Incoming {
    /// How many parts it has, or bytes on a direct connection.
    count: u64,
    /// How many of them are in the file.
    received: u64,
    /// Kept open on a direct connection, whose pieces are small.
    file: Option<File>,
    /// When the item was made, on the steady clock of this device: it can be before it started.
    copied_at: i128,
    last_part: u64,
    /// It is complete, but the book has to be synchronised first.
    waiting: Option<Waiting>,
}

/// What happened to a packet that starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Start {
    Done,
    /// This device already sends too many of them.
    TooMany,
    /// The disk is almost full.
    NoSpace,
}

/// What to do after a part.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// Ask for this part.
    Request(u64),
    /// The packet is complete.
    Complete,
    /// The packet makes no sense: confirm it, so that it does not come again.
    Drop,
    /// Nothing.
    Wait,
}

#[derive(Debug)]
pub(super) struct Inbox {
    incoming: PathBuf,
    received: PathBuf,
    packets: BTreeMap<Key, Incoming>,
    files: Vec<ReceivedFile>,
}

impl Inbox {
    pub(super) fn load(storage: &Storage, incoming: PathBuf, received: PathBuf) -> Result<Self> {
        // The relay sends again what was not confirmed.
        empty(&incoming)?;
        fs::create_dir_all(&received)?;
        let mut inbox = Self { incoming, received, packets: BTreeMap::new(), files: Vec::new() };
        if let Some(stored) = storage.read(RECEIVED)? {
            let mut reader = Reader::new(&stored);
            for _ in 0..reader.array()? {
                let file = inbox.read_file(&mut reader)?;
                if file.path.exists() {
                    inbox.files.push(file);
                }
            }
        }
        for file in fs::read_dir(&inbox.received)? {
            let path = file?.path();
            if !inbox.files.iter().any(|file| file.path == path) {
                fs::remove_file(path)?;
            }
        }
        Ok(inbox)
    }

    fn read_file(&self, reader: &mut Reader<'_>) -> Result<ReceivedFile> {
        reader.array_of(4)?;
        let item = ItemId(reader.fixed()?);
        let sender = DeviceId(reader.fixed()?);
        let text = |reader: &mut Reader<'_>| -> Result<Option<String>> {
            Ok(if reader.take_null() { None } else { Some(reader.text()?.to_owned()) })
        };
        Ok(ReceivedFile { item, sender, name: text(reader)?, mime_type: text(reader)?, path: self.file_path(item) })
    }

    pub(super) fn file_path(&self, item: ItemId) -> PathBuf {
        self.received.join(super::hex(item.as_bytes()))
    }

    pub(super) fn files(&self) -> &[ReceivedFile] {
        &self.files
    }

    /// Records a file. It is stored at once: the item can never be received again.
    pub(super) fn add_file(&mut self, storage: &Storage, file: ReceivedFile) -> Result<()> {
        self.files.push(file);
        self.save_files(storage)
    }

    pub(super) fn remove_file(&mut self, storage: &Storage, item: ItemId) -> Result<()> {
        self.files.retain(|file| file.item != item);
        self.save_files(storage)?;
        match fs::remove_file(self.file_path(item)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    fn save_files(&self, storage: &Storage) -> Result<()> {
        let mut writer = Writer::new();
        writer.array(self.files.len());
        for file in &self.files {
            writer.array(4).bytes(file.item.as_bytes()).bytes(file.sender.as_bytes());
            for text in [&file.name, &file.mime_type] {
                match text {
                    Some(text) => writer.text(text),
                    None => writer.null(),
                };
            }
        }
        storage.write(RECEIVED, &writer.into_bytes())
    }

    /// Where the packet is.
    pub(super) fn path(&self, key: Key) -> PathBuf {
        let end = if key.route == Route::Local { "-local" } else { "" };
        self.incoming.join(format!("{}-{}{end}", super::hex(key.sender.as_bytes()), super::hex(&key.packet)))
    }

    /// Stores a part.
    pub(super) fn part(&mut self, part: &Part, clock: Clock) -> Result<Next> {
        let key = Key { sender: part.sender, packet: part.packet_id, route: Route::Relay };
        let is_last = part.index.checked_add(1) == Some(part.count);
        let is_right_length =
            if is_last { (1..=PART_LEN).contains(&part.bytes.len()) } else { part.bytes.len() == PART_LEN };
        if part.index >= part.count || part.count > MAX_PARTS || !is_right_length {
            self.remove(key);
            return Ok(Next::Drop);
        }
        if part.index == 0 {
            if let Some(known) = self.packets.get(&key).filter(|known| known.count == part.count) {
                // After a cut, it goes on from where it was.
                return Ok(if known.waiting.is_some() { Next::Wait } else { Next::Request(known.received) });
            }
            if self.packets.keys().filter(|key| key.route == Route::Relay).count() >= MAX_INCOMING {
                return Ok(Next::Wait);
            }
        }
        let path = self.path(key);
        let received = self.packets.get(&key).map_or(0, |known| known.received);
        if part.index != received {
            return Ok(Next::Wait);
        }
        let mut file = if received == 0 { File::create(path)? } else { OpenOptions::new().append(true).open(path)? };
        if let Err(error) = file.write_all(&part.bytes) {
            // The file is not known to be right anymore: the relay sends it all again at the next connection.
            drop(file);
            self.remove(key);
            return Err(error.into());
        }
        let packet = self.packets.entry(key).or_insert_with(|| Incoming {
            count: part.count,
            received: 0,
            file: None,
            copied_at: i128::from(clock.steady) - i128::from(part.age),
            last_part: clock.steady,
            waiting: None,
        });
        packet.received += 1;
        packet.last_part = clock.steady;
        Ok(if packet.received == packet.count { Next::Complete } else { Next::Request(packet.received) })
    }

    /// A packet starts on a direct connection.
    pub(super) fn start(&mut self, key: Key, age: u64, length: u64, max_count: usize, clock: Clock) -> Result<Start> {
        if self.packets.contains_key(&key) {
            return Err(navette_core::Error::InvalidContent.into());
        }
        let is_same_link = |other: &&Key| other.route == Route::Local && other.sender == key.sender;
        if self.packets.keys().filter(is_same_link).count() >= max_count {
            return Ok(Start::TooMany);
        }
        // Its content is written next to it once it is verified. Small packets make room rather than take it: they say
        // what was received or removed.
        let kept = if length > super::MAX_SMALL { FREE_SPACE } else { 0 };
        let needed = length.saturating_mul(2).saturating_add(kept);
        if fs4::available_space(&self.incoming).is_ok_and(|available| available < needed) {
            return Ok(Start::NoSpace);
        }
        let packet = Incoming {
            count: length,
            received: 0,
            file: Some(File::create(self.path(key))?),
            copied_at: i128::from(clock.steady) - i128::from(age),
            last_part: clock.steady,
            waiting: None,
        };
        self.packets.insert(key, packet);
        Ok(Start::Done)
    }

    /// Stores a piece of it. Returns whether it is complete.
    pub(super) fn piece(&mut self, key: Key, bytes: &[u8], clock: Clock) -> Result<bool> {
        // It may have been forgotten.
        let Some(packet) = self.packets.get_mut(&key) else { return Ok(false) };
        packet.received = packet.received.saturating_add(to_u64(bytes.len()));
        packet.last_part = clock.steady;
        let Some(file) = packet.file.as_mut().filter(|_| !bytes.is_empty() && packet.received <= packet.count) else {
            return Err(navette_core::Error::InvalidLength.into());
        };
        file.write_all(bytes)?;
        let is_complete = packet.received == packet.count;
        if is_complete {
            packet.file = None;
        }
        Ok(is_complete)
    }

    /// Whether a complete packet is about the book: a device may have to send it before it is known.
    pub(super) fn is_about_book(&self, key: Key) -> Result<bool> {
        if self.length(key)? > super::MAX_SMALL {
            return Ok(false);
        }
        let packet = Packet::decode(&fs::read(self.path(key))?);
        Ok(matches!(packet, Ok(Packet::BookSync(_) | Packet::ClearEntries(_) | Packet::SealedEntries(_))))
    }

    /// The direct connection is closed: the other device sends again what was not confirmed.
    pub(super) fn forget_link(&mut self, device: DeviceId) {
        let is_gone = |key: &Key| key.sender == device && key.route == Route::Local;
        for key in self.packets.keys().copied().filter(is_gone).collect::<Vec<_>>() {
            self.remove(key);
        }
    }

    pub(super) fn copied_at(&self, key: Key) -> i128 {
        self.packets.get(&key).map_or(i128::MIN, |packet| packet.copied_at)
    }

    pub(super) fn length(&self, key: Key) -> Result<u64> {
        let length = fs::metadata(self.path(key))?.len();
        if key.route == Route::Relay && length > MAX_PARTS * to_u64(PART_LEN) {
            Err(Error::Damaged)
        } else {
            Ok(length)
        }
    }

    /// Keeps a complete packet until the book is synchronised.
    pub(super) fn wait(&mut self, key: Key, waiting: Waiting) {
        if let Some(packet) = self.packets.get_mut(&key) {
            packet.waiting = Some(waiting);
        }
    }

    pub(super) fn is_waiting(&self) -> bool {
        self.packets.values().any(|packet| packet.waiting.is_some())
    }

    /// The packets that do not have to wait anymore.
    pub(super) fn ready(&self, synchronisations: u64, heads: &KnownHeads, clock: Clock) -> Vec<Key> {
        let is_ready = |packet: &Incoming| {
            packet.waiting.is_some_and(|waiting| {
                synchronisations >= waiting.synchronisations
                    || clock.steady >= waiting.deadline
                    || heads.contains(waiting.head)
            })
        };
        self.packets.iter().filter(|(_, packet)| is_ready(packet)).map(|(key, _)| *key).collect()
    }

    pub(super) fn remove(&mut self, key: Key) {
        self.packets.remove(&key);
        // If this fails, the next start removes the file.
        let _ = fs::remove_file(self.path(key));
    }

    /// Forgets the packets whose parts stopped coming.
    pub(super) fn forget_stalled(&mut self, clock: Clock) {
        let is_stalled = |packet: &Incoming| {
            packet.waiting.is_none() && clock.steady >= packet.last_part.saturating_add(STALLED_AFTER)
        };
        let stalled: Vec<Key> =
            self.packets.iter().filter(|(_, packet)| is_stalled(packet)).map(|(key, _)| *key).collect();
        for key in stalled {
            self.remove(key);
        }
    }

    pub(super) fn next_time(&self) -> Option<u64> {
        let time = |packet: &Incoming| {
            packet.waiting.map_or(packet.last_part.saturating_add(STALLED_AFTER), |waiting| waiting.deadline)
        };
        self.packets.values().map(time).min()
    }
}

/// The heads of other devices that were already checked: asking the relay again would teach nothing.
#[derive(Debug, Default)]
pub(super) struct KnownHeads(Vec<BookHead>);

impl KnownHeads {
    pub(super) fn contains(&self, head: BookHead) -> bool {
        self.0.contains(&head)
    }

    pub(super) fn insert(&mut self, head: BookHead) {
        if !self.contains(head) {
            self.0.push(head);
            if self.0.len() > 256 {
                self.0.remove(0);
            }
        }
    }
}
