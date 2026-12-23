//! What this device is receiving: the parts of each packet go to a file, then items are opened.

use super::Clock;
use super::outbox::{PacketId, to_u64};
use crate::packets::DESCRIBED_FROM;
use crate::storage::Storage;
use crate::{Error, Result};
use navette_core::cbor::{Reader, Writer};
use navette_core::id::BookHead;
use navette_core::id::{DeviceId, ItemId};
use navette_core::item::SealedItem;
use navette_core::packet::Packet;
use navette_core::relay_frame::{PART_LEN, Part};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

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
/// Without another part for this long, a file does not seem to come anymore.
const STILL_AFTER: u64 = 60_000;
/// The start of a packet is kept from this length when a direct connection is lost, so that it can go on later.
const KEPT_FROM: u64 = 1024 * 1024;
/// How long it is kept. The sender does not keep the packet longer.
const KEPT_FOR: Duration = Duration::from_hours(24);

/// How many of them are kept.
const MAX_KEPT: usize = 16;
/// How long to wait before asking the relay again for a large packet that could not be stored: twice as long each time.
const ASK_AFTER: u64 = 10 * 60_000;
const MAX_DOUBLINGS: u32 = 5;
/// How many of them. The relay sends nothing else while eight packets wait.
const MAX_REFUSED: usize = 4;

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
    /// It is complete, and this item is being opened apart, from this packet or from another one that came first.
    opening: Option<ItemId>,
    /// Its start came from an earlier connection.
    is_resumed: bool,
    description: Described,
}

impl Incoming {
    fn new(count: u64, received: u64, file: Option<File>, age: u64, clock: Clock) -> Self {
        Self {
            count,
            received,
            file,
            copied_at: i128::from(clock.steady) - i128::from(age),
            last_part: clock.steady,
            waiting: None,
            opening: None,
            is_resumed: received > 0,
            description: Described::NotYet,
        }
    }
}

/// What is known of a packet before it is complete.
#[derive(Debug)]
pub(super) enum Described {
    NotYet,
    /// The name of the file, if it has one.
    File(Box<SealedItem>, Option<String>),
    /// It is not a file, or makes no sense.
    Nothing,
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
    /// The disk has no room for a packet of this length: it is asked for later.
    NoSpace(u64),
    /// Nothing.
    Wait,
}

/// A packet of the relay that could not be stored.
#[derive(Debug)]
struct Refused {
    /// What it takes on the disk.
    needed: u64,
    /// When to ask for it again.
    ask_at: u64,
    times: u32,
    /// It was asked for since, and did not come yet.
    is_asked: bool,
}

#[derive(Debug)]
pub(super) struct Inbox {
    incoming: PathBuf,
    received: PathBuf,
    packets: BTreeMap<Key, Incoming>,
    /// The packets whose start is kept, since a direct connection was lost.
    kept: BTreeSet<Key>,
    refused: BTreeMap<Key, Refused>,
    files: Vec<ReceivedFile>,
}

impl Inbox {
    pub(super) fn load(storage: &Storage, incoming: PathBuf, received: PathBuf) -> Result<Self> {
        fs::create_dir_all(&received)?;
        fs::create_dir_all(&incoming)?;
        let (packets, kept, refused) = (BTreeMap::new(), BTreeSet::new(), BTreeMap::new());
        let mut inbox = Self { incoming, received, packets, kept, refused, files: Vec::new() };
        inbox.find_kept()?;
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

    /// Finds the packets whose start was kept. The others are erased: the relay sends again what was not confirmed.
    fn find_kept(&mut self) -> Result<()> {
        for file in fs::read_dir(&self.incoming)? {
            let file = file?;
            let is_large = file.metadata()?.len() >= KEPT_FROM;
            let key = file.file_name().to_str().and_then(kept_key);
            match key.filter(|_| is_large && is_recent(&file.path()) && self.kept.len() < MAX_KEPT) {
                Some(key) => _ = self.kept.insert(key),
                None => fs::remove_file(file.path())?,
            }
        }
        Ok(())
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
        if self.packets.get(&key).is_some_and(|known| known.opening.is_some()) {
            return Ok(Next::Wait);
        }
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
        file.write_all(&part.bytes)?;
        let packet = self.packets.entry(key).or_insert_with(|| Incoming::new(part.count, 0, None, part.age, clock));
        packet.received += 1;
        packet.last_part = clock.steady;
        let next = if packet.received == packet.count { Next::Complete } else { Next::Request(packet.received) };
        let length = part.count.saturating_mul(to_u64(PART_LEN));
        let is_refused = part.index == 0 && is_large(part.count) && !self.has_room(needed(length), None);
        Ok(if is_refused { Next::NoSpace(length) } else { next })
    }

    /// How many parts a packet of the relay has, if it is large.
    pub(super) fn large_count(&self, key: Key) -> Option<u64> {
        let packet = self.packets.get(&key).filter(|_| key.route == Route::Relay)?;
        is_large(packet.count).then_some(packet.count)
    }

    /// Asks the relay again later for a large packet that could not be stored. Returns false if too many of them wait.
    pub(super) fn ask_later(&mut self, key: Key, count: u64, clock: Clock) -> bool {
        if self.refused.len() >= MAX_REFUSED && !self.refused.contains_key(&key) {
            return false;
        }
        let needed = needed(count.saturating_mul(to_u64(PART_LEN)));
        let refused = self.refused.entry(key).or_insert(Refused { needed, ask_at: 0, times: 0, is_asked: false });
        let wait = ASK_AFTER.saturating_mul(2_u64.saturating_pow(refused.times.min(MAX_DOUBLINGS)));
        refused.times = refused.times.saturating_add(1);
        refused.is_asked = false;
        refused.ask_at = clock.steady.saturating_add(wait);
        true
    }

    /// The packets to ask the relay for again now, since the disk has room for them.
    pub(super) fn wanted_again(&mut self, clock: Clock) -> Vec<Key> {
        let mut wanted = Vec::new();
        // Those that did not come although they were asked for are not at the relay anymore, or are coming.
        self.refused.retain(|_, refused| !refused.is_asked || refused.ask_at > clock.steady);
        let due = self.refused.values().filter(|refused| refused.ask_at <= clock.steady);
        let Some(needed) = due.map(|refused| refused.needed).min() else { return wanted };
        self.has_room(needed, None);
        let available = fs4::available_space(&self.incoming).unwrap_or(u64::MAX);
        for (key, refused) in self.refused.iter_mut().filter(|(_, refused)| refused.ask_at <= clock.steady) {
            refused.ask_at = clock.steady.saturating_add(ASK_AFTER);
            refused.is_asked = refused.needed <= available;
            if refused.is_asked {
                wanted.push(*key);
            }
        }
        wanted
    }

    /// The packet does not have to come again.
    pub(super) fn has_taken(&mut self, key: Key) {
        self.refused.remove(&key);
    }

    /// Whether the disk has this many bytes. If not, the starts that were kept make room, except this one.
    fn has_room(&mut self, needed: u64, spared: Option<Key>) -> bool {
        let is_full = |inbox: &Self| fs4::available_space(&inbox.incoming).is_ok_and(|available| available < needed);
        if is_full(self) {
            for other in self.kept.clone() {
                if Some(other) != spared {
                    self.remove(other);
                }
            }
        }
        !is_full(self)
    }

    /// A packet starts on a direct connection.
    pub(super) fn start(&mut self, key: Key, age: u64, length: u64, max_count: usize, clock: Clock) -> Result<Start> {
        if let Some(refusal) = self.cannot_start(key, length.saturating_mul(2), length, max_count)? {
            return Ok(refusal);
        }
        self.kept.remove(&key);
        let file = File::create(self.path(key))?;
        self.packets.insert(key, Incoming::new(length, 0, Some(file), age, clock));
        Ok(Start::Done)
    }

    /// A packet goes on from this position, on another direct connection than the one that started it.
    pub(super) fn go_on(
        &mut self,
        key: Key,
        age: u64,
        (position, length): (u64, u64),
        max_count: usize,
        clock: Clock,
    ) -> Result<Start> {
        let needed = length.saturating_mul(2).saturating_sub(position);
        if let Some(refusal) = self.cannot_start(key, needed, length, max_count)? {
            return Ok(refusal);
        }
        if !self.kept.remove(&key) || position == 0 || position >= length || self.length(key).ok() != Some(position) {
            // It starts again from the beginning later.
            self.remove(key);
            return Ok(Start::TooMany);
        }
        let file = OpenOptions::new().append(true).open(self.path(key))?;
        self.packets.insert(key, Incoming::new(length, position, Some(file), age, clock));
        Ok(Start::Done)
    }

    /// Why a packet of this length cannot start on a direct connection.
    fn cannot_start(&mut self, key: Key, needed: u64, length: u64, max_count: usize) -> Result<Option<Start>> {
        if let Some(known) = self.packets.get(&key) {
            // While it is opened, the connection can be lost and come back.
            let is_opening = known.opening.is_some();
            return if is_opening { Ok(Some(Start::TooMany)) } else { Err(navette_core::Error::InvalidContent.into()) };
        }
        let is_same_link = |other: &&Key| other.route == Route::Local && other.sender == key.sender;
        if self.packets.keys().filter(is_same_link).count() >= max_count {
            return Ok(Some(Start::TooMany));
        }
        // Its content is written next to it once it is verified. Small packets make room rather than take it: they say
        // what was received or removed.
        let free = if length > super::MAX_SMALL { FREE_SPACE } else { 0 };
        Ok((!self.has_room(needed.saturating_add(free), Some(key))).then_some(Start::NoSpace))
    }

    /// The packets of this device whose start is here, and how many bytes of them.
    pub(super) fn kept_from(&self, sender: DeviceId) -> Vec<(PacketId, u64)> {
        let keys = self.kept.iter().filter(|key| key.sender == sender);
        keys.filter_map(|key| Some((key.packet, self.length(*key).ok()?))).collect()
    }

    /// Stores a piece of it. Returns whether it is complete.
    pub(super) fn piece(&mut self, key: Key, bytes: &[u8], clock: Clock) -> Result<bool> {
        // It may have been forgotten.
        let Some(packet) = self.packets.get_mut(&key) else { return Ok(false) };
        if packet.opening.is_some() {
            // The connection came back meanwhile, and the other device does not know yet that all of it is here.
            return Ok(false);
        }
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

    /// The direct connection is closed: the other device sends again what was not confirmed. The start of a large packet
    /// is kept if the device is known, and what is being opened goes on.
    pub(super) fn forget_link(&mut self, device: DeviceId, is_known: bool) {
        let is_gone = |(key, packet): &(&Key, &Incoming)| {
            key.sender == device && key.route == Route::Local && packet.opening.is_none()
        };
        let is_kept = |packet: &Incoming| packet.received >= KEPT_FROM && packet.received < packet.count;
        let gone: Vec<_> = self.packets.iter().filter(is_gone).map(|(key, packet)| (*key, is_kept(packet))).collect();
        for (key, is_kept) in gone {
            if is_kept && is_known && self.kept.len() < MAX_KEPT {
                self.packets.remove(&key);
                self.kept.insert(key);
            } else {
                self.remove(key);
            }
        }
    }

    /// Whether the start of a packet came from an earlier connection.
    pub(super) fn is_resumed(&self, key: Key) -> bool {
        self.packets.get(&key).is_some_and(|packet| packet.is_resumed)
    }

    /// This item of a complete packet is being opened. From now on, only [`Self::opened`] can free the packet.
    pub(super) fn set_opening(&mut self, key: Key, item: ItemId) {
        if let Some(packet) = self.packets.get_mut(&key) {
            (packet.opening, packet.waiting) = (Some(item), None);
        }
    }

    pub(super) fn is_item_opening(&self, item: ItemId) -> bool {
        self.packets.values().any(|packet| packet.opening == Some(item))
    }

    /// The item of this packet was opened, or could not be. Returns the other packets of the same item.
    pub(super) fn opened(&mut self, key: Key, item: ItemId) -> Vec<Key> {
        let mut others = Vec::new();
        for (other, packet) in self.packets.iter_mut().filter(|(_, packet)| packet.opening == Some(item)) {
            packet.opening = None;
            if *other != key {
                others.push(*other);
            }
        }
        others
    }

    pub(super) fn forget_opening(&mut self) {
        let is_opening = |(_, packet): &(&Key, &Incoming)| packet.opening.is_some();
        for key in self.packets.iter().filter(is_opening).map(|(key, _)| *key).collect::<Vec<_>>() {
            self.packets.remove(&key);
            self.remove(key);
        }
    }

    /// How many bytes came of a packet that nothing is known of yet, if there are enough to describe it.
    pub(super) fn can_describe(&self, key: Key) -> bool {
        self.packets.get(&key).is_some_and(|packet| {
            let unit = if key.route == Route::Local { 1 } else { to_u64(PART_LEN) };
            let is_large = packet.count.saturating_mul(unit) > super::MAX_SMALL;
            let is_enough = packet.received.saturating_mul(unit) >= DESCRIBED_FROM;
            matches!(packet.description, Described::NotYet) && is_large && is_enough
        })
    }

    pub(super) fn set_description(&mut self, key: Key, description: Described) {
        if let Some(packet) = self.packets.get_mut(&key) {
            packet.description = description;
        }
    }

    /// Whether the relay stopped sending this packet: its sender may have withdrawn it.
    pub(super) fn is_still(&self, key: Key, clock: Clock) -> bool {
        self.packets.get(&key).is_none_or(|packet| clock.steady >= packet.last_part.saturating_add(STILL_AFTER))
    }

    /// The files that are coming: where from, what they are, how many bytes came and how many there are.
    pub(super) fn coming(&self) -> impl Iterator<Item = (Key, &SealedItem, Option<&str>, u64, u64)> {
        self.packets.iter().filter_map(|(key, packet)| {
            let Described::File(item, name) = &packet.description else { return None };
            let unit = if key.route == Route::Local { 1 } else { to_u64(PART_LEN) };
            let (received, count) = (packet.received.saturating_mul(unit), packet.count.saturating_mul(unit));
            Some((*key, &**item, name.as_deref(), received, count))
        })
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

    /// Forgets a packet, unless it is being opened: another thread reads its file then.
    pub(super) fn remove(&mut self, key: Key) {
        if self.packets.get(&key).is_some_and(|packet| packet.opening.is_some()) {
            return;
        }
        self.packets.remove(&key);
        self.kept.remove(&key);
        // If this fails, the next start removes the file.
        let _ = fs::remove_file(self.path(key));
    }

    /// Forgets the packets whose parts stopped coming.
    pub(super) fn forget_stalled(&mut self, clock: Clock) {
        for key in self.kept.clone() {
            if !is_recent(&self.path(key)) {
                self.remove(key);
            }
        }
        let is_stalled = |packet: &Incoming| {
            let is_expected = packet.waiting.is_none() && packet.opening.is_none();
            is_expected && clock.steady >= packet.last_part.saturating_add(STALLED_AFTER)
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
        let refused = self.refused.values().map(|refused| refused.ask_at);
        self.packets.values().filter(|packet| packet.opening.is_none()).map(time).chain(refused).min()
    }
}

/// Whether a packet of the relay with this many parts is large.
pub(super) fn is_large(count: u64) -> bool {
    count.saturating_mul(to_u64(PART_LEN)) > super::MAX_SMALL
}

/// What a large packet takes on the disk: its content is written next to it once it is verified.
fn needed(length: u64) -> u64 {
    length.saturating_mul(2).saturating_add(FREE_SPACE)
}

/// Whether the start of a packet can still be useful.
fn is_recent(path: &Path) -> bool {
    let written = fs::metadata(path).and_then(|metadata| metadata.modified());
    // The clock may have been changed since.
    written.is_ok_and(|time| time.elapsed().unwrap_or_default() < KEPT_FOR)
}

/// Reads the name that [`Inbox::path`] gives to the packets of direct connections.
fn kept_key(name: &str) -> Option<Key> {
    let (sender, packet) = name.strip_suffix("-local")?.split_once('-')?;
    let bytes = |text: &str| crate::app::from_hex(text).ok();
    Some(Key { sender: DeviceId(bytes(sender)?), packet: bytes(packet)?, route: Route::Local })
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
