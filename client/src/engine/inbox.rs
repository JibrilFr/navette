//! What this device is receiving: the parts of each packet go to a file, then items are opened.

use super::Clock;
use super::outbox::{PacketId, empty, to_u64};
use crate::storage::Storage;
use crate::{Error, Result};
use navette_core::cbor::{Reader, Writer};
use navette_core::id::BookHead;
use navette_core::id::{DeviceId, ItemId};
use navette_core::relay_frame::{PART_LEN, Part};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::PathBuf;

const RECEIVED: &str = "received";
/// The largest packet has this many parts (`docs/protocol.md` §8.5).
const MAX_PARTS: u64 = 128;
/// The relay has at most 8 packets waiting for a confirmation: more only come from a hostile one.
const MAX_INCOMING: usize = 64;
/// A packet whose parts stop coming is forgotten after this time.
const STALLED_AFTER: u64 = 3_600_000;

/// The sender according to the relay, and the packet.
pub(super) type Key = (DeviceId, PacketId);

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
    count: u64,
    /// How many parts are in the file.
    received: u64,
    /// When the item was made, on the steady clock of this device: it can be before it started.
    copied_at: i128,
    last_part: u64,
    /// It is complete, but the book has to be synchronised first: how many synchronisations must be over, or when to
    /// stop waiting.
    waiting: Option<(u64, u64)>,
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
        self.incoming.join(format!("{}-{}", super::hex(key.0.as_bytes()), super::hex(&key.1)))
    }

    /// Stores a part.
    pub(super) fn part(&mut self, part: &Part, clock: Clock) -> Result<Next> {
        let key = (part.sender, part.packet_id);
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
            if self.packets.len() >= MAX_INCOMING {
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
            copied_at: i128::from(clock.steady) - i128::from(part.age),
            last_part: clock.steady,
            waiting: None,
        });
        packet.received += 1;
        packet.last_part = clock.steady;
        Ok(if packet.received == packet.count { Next::Complete } else { Next::Request(packet.received) })
    }

    pub(super) fn copied_at(&self, key: Key) -> i128 {
        self.packets.get(&key).map_or(i128::MIN, |packet| packet.copied_at)
    }

    pub(super) fn length(&self, key: Key) -> Result<u64> {
        let length = fs::metadata(self.path(key))?.len();
        if length > MAX_PARTS * to_u64(PART_LEN) { Err(Error::Damaged) } else { Ok(length) }
    }

    /// Keeps a complete packet until the book is synchronised.
    pub(super) fn wait(&mut self, key: Key, synchronisation: u64, deadline: u64) {
        if let Some(packet) = self.packets.get_mut(&key) {
            packet.waiting = Some((synchronisation, deadline));
        }
    }

    pub(super) fn is_waiting(&self) -> bool {
        self.packets.values().any(|packet| packet.waiting.is_some())
    }

    /// The packets that do not have to wait anymore.
    pub(super) fn ready(&self, synchronisations: u64, clock: Clock) -> Vec<Key> {
        let is_ready = |packet: &Incoming| {
            packet.waiting.is_some_and(|(needed, deadline)| synchronisations >= needed || clock.steady >= deadline)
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
            packet.waiting.map_or(packet.last_part.saturating_add(STALLED_AFTER), |(_, deadline)| deadline)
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
