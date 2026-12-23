//! What this device is sending: each packet stays here until the relay has it, and each item until its recipients have
//! confirmed it or it has expired.

use super::Clock;
use crate::packets::ItemPacket;
use crate::storage::Storage;
use crate::{Error, Result};
use navette_core::ack::Ack;
use navette_core::book::Book;
use navette_core::cbor::{Reader, Writer};
use navette_core::id::{DeviceId, ItemId};
use navette_core::item::SealedItem;
use navette_core::relay_frame::{self, PART_LEN, PacketStart, Refusal};
use navette_core::rng;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

pub(super) type PacketId = [u8; 16];

const OUTBOX: &str = "outbox";
/// How many packets are sent at the same time.
const MAX_IN_FLIGHT: usize = 4;
/// How long to wait when the relay is full.
const RETRY_AFTER: u64 = 60_000;
/// How many packets are followed. The oldest ones that the relay already has are forgotten first.
const MAX_PACKETS: usize = 512;

/// What a packet holds.
#[derive(Debug)]
#[expect(clippy::large_enum_variant, reason = "there are only a few packets at a time")]
pub(super) enum Content {
    /// An item, whose chunks are in a file.
    Item {
        packet: ItemPacket,
        /// A later copy replaces it.
        is_clipboard: bool,
        /// Those that confirmed it.
        confirmed: BTreeSet<DeviceId>,
    },
    /// A small packet, already padded.
    Small(Vec<u8>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Progress {
    Waiting,
    /// Not before this time, on the steady clock.
    Later(u64),
    InFlight,
    /// The relay has it all.
    Stored,
}

#[derive(Debug)]
pub(super) struct Packet {
    id: PacketId,
    recipients: Vec<DeviceId>,
    /// When it was made: the steady time is only known until the app restarts.
    created: (u64, Option<u64>),
    lifetime: u64,
    content: Content,
    progress: Progress,
}

impl Packet {
    fn age(&self, clock: Clock) -> u64 {
        match self.created {
            (_, Some(steady)) => clock.steady.saturating_sub(steady),
            (wall, None) => clock.wall.saturating_sub(wall),
        }
    }

    fn length(&self) -> u64 {
        match &self.content {
            Content::Item { packet, .. } => packet.length(),
            Content::Small(bytes) => to_u64(bytes.len()),
        }
    }

    fn part_count(&self) -> u64 {
        self.length().div_ceil(to_u64(PART_LEN))
    }

    fn item(&self) -> Option<&SealedItem> {
        match &self.content {
            Content::Item { packet, .. } => Some(packet.item()),
            Content::Small(_) => None,
        }
    }

    /// Everything a restart must not lose: items, and confirmations. The rest is made again at each connection.
    fn is_kept(&self) -> bool {
        matches!(&self.content, Content::Item { .. }) || self.lifetime > super::SHORT_LIFETIME
    }
}

/// What happened to a packet of the outbox.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    /// Send this frame.
    Send(Vec<u8>),
    /// The relay has the whole item.
    Stored(ItemId),
    /// The item is given up.
    Failed(ItemId),
    /// Nothing to do.
    Nothing,
}

#[derive(Debug)]
pub(super) struct Outbox {
    directory: PathBuf,
    packets: Vec<Packet>,
    /// Packets that the relay must forget.
    withdrawn: Vec<PacketId>,
}

impl Outbox {
    pub(super) fn load(storage: &Storage, directory: PathBuf) -> Result<Self> {
        fs::create_dir_all(&directory)?;
        let mut outbox = Self { directory, packets: Vec::new(), withdrawn: Vec::new() };
        if let Some(stored) = storage.read(OUTBOX)? {
            let mut reader = Reader::new(&stored);
            reader.array_of(2)?;
            for _ in 0..reader.array()? {
                outbox.withdrawn.push(reader.fixed()?);
            }
            for _ in 0..reader.array()? {
                outbox.packets.push(read_packet(&mut reader)?);
            }
        }
        // What a crash left behind.
        for file in fs::read_dir(&outbox.directory)? {
            let path = file?.path();
            if !outbox.packets.iter().any(|packet| outbox.body(packet.id) == path) {
                fs::remove_file(path)?;
            }
        }
        Ok(outbox)
    }

    pub(super) fn save(&self, storage: &Storage) -> Result<()> {
        let mut writer = Writer::new();
        writer.array(2).array(self.withdrawn.len());
        for id in &self.withdrawn {
            writer.bytes(id);
        }
        let kept: Vec<&Packet> = self.packets.iter().filter(|packet| packet.is_kept()).collect();
        writer.array(kept.len());
        for packet in kept {
            write_packet(&mut writer, packet);
        }
        storage.write(OUTBOX, &writer.into_bytes())
    }

    /// Where the chunks of a packet are.
    pub(super) fn body(&self, id: PacketId) -> PathBuf {
        self.directory.join(super::hex(&id))
    }

    pub(super) fn new_id() -> Result<PacketId> {
        Ok(rng::random(&mut rng::system_rng()?))
    }

    pub(super) fn add(
        &mut self,
        id: PacketId,
        recipients: Vec<DeviceId>,
        content: Content,
        lifetime: u64,
        clock: Clock,
    ) {
        let created = (clock.wall, Some(clock.steady));
        self.packets.push(Packet { id, recipients, created, lifetime, content, progress: Progress::Waiting });
        while self.packets.len() > MAX_PACKETS {
            let oldest = self.packets.iter().position(|packet| packet.progress == Progress::Stored).unwrap_or(0);
            self.remove(oldest);
        }
    }

    fn remove(&mut self, position: usize) -> Option<Packet> {
        let packet = (position < self.packets.len()).then(|| self.packets.remove(position))?;
        // If this fails, the next start removes the file.
        let _ = fs::remove_file(self.body(packet.id));
        Some(packet)
    }

    /// Forgets the previous copies, now that `recipients` get a later one.
    pub(super) fn replace_clipboard(&mut self, recipients: &[DeviceId]) {
        while let Some(position) = self.packets.iter().position(|packet| {
            matches!(&packet.content, Content::Item { is_clipboard: true, .. })
                && packet.recipients.iter().all(|recipient| recipients.contains(recipient))
        }) {
            if let Some(packet) = self.remove(position) {
                self.withdrawn.push(packet.id);
            }
        }
    }

    /// The connection is lost: what was in flight starts again at the next one.
    pub(super) fn disconnected(&mut self) {
        self.packets.retain(Packet::is_kept);
        for packet in &mut self.packets {
            if packet.progress != Progress::Stored {
                packet.progress = Progress::Waiting;
            }
        }
    }

    /// Forgets the packets that are too old. Returns the items that the relay did not get in time.
    pub(super) fn expire(&mut self, clock: Clock) -> Vec<ItemId> {
        let mut failed = Vec::new();
        while let Some(position) = self.packets.iter().position(|packet| packet.age(clock) >= packet.lifetime) {
            let packet = self.remove(position).filter(|packet| packet.progress != Progress::Stored);
            failed.extend(packet.and_then(|packet| Some(packet.item()?.item_id())));
        }
        failed
    }

    /// The frames to send now, and the items given up because they cannot be read.
    pub(super) fn next(&mut self, clock: Clock) -> (Vec<Vec<u8>>, Vec<ItemId>) {
        let mut frames: Vec<Vec<u8>> = self.withdrawn.drain(..).map(relay_frame::withdraw).collect();
        let mut failed = Vec::new();
        let mut in_flight = self.packets.iter().filter(|packet| packet.progress == Progress::InFlight).count();
        let mut position = 0;
        while let Some(packet) = self.packets.get(position) {
            let is_ready = match packet.progress {
                Progress::Waiting => true,
                Progress::Later(time) => time <= clock.steady,
                Progress::InFlight | Progress::Stored => false,
            };
            if is_ready && in_flight < MAX_IN_FLIGHT {
                let Ok(frame) = self.part(packet, 0, clock) else {
                    failed.extend(self.remove(position).and_then(|packet| Some(packet.item()?.item_id())));
                    continue;
                };
                frames.push(frame);
                in_flight += 1;
                if let Some(packet) = self.packets.get_mut(position) {
                    packet.progress = Progress::InFlight;
                }
            }
            position += 1;
        }
        (frames, failed)
    }

    fn part(&self, packet: &Packet, index: u64, clock: Clock) -> Result<Vec<u8>> {
        let start = index.saturating_mul(to_u64(PART_LEN));
        let bytes = match &packet.content {
            Content::Item { packet: item, .. } => item.read(&self.body(packet.id), start, PART_LEN)?,
            Content::Small(bytes) => {
                let start = usize::try_from(start).map_err(|_| Error::Damaged)?;
                bytes.iter().skip(start).take(PART_LEN).copied().collect()
            }
        };
        let age = packet.age(clock);
        let start =
            PacketStart { recipients: &packet.recipients, age, lifetime: packet.lifetime.saturating_sub(age).max(1) };
        Ok(relay_frame::part(packet.id, index, packet.part_count(), &bytes, start))
    }

    /// The relay has the first `parts` parts of a packet.
    pub(super) fn stored(&mut self, id: PacketId, parts: u64, clock: Clock) -> Outcome {
        let Some(position) = self.in_flight(id) else { return Outcome::Nothing };
        let Some(packet) = self.packets.get(position) else { return Outcome::Nothing };
        if parts < packet.part_count() {
            return match self.part(packet, parts, clock) {
                Ok(frame) => Outcome::Send(frame),
                Err(_) => self.give_up(position),
            };
        }
        let Some(item) = packet.item().map(SealedItem::item_id) else {
            self.remove(position);
            return Outcome::Nothing;
        };
        // Its chunks are not needed anymore, but its confirmations are still expected.
        let _ = fs::remove_file(self.body(id));
        if let Some(packet) = self.packets.get_mut(position) {
            packet.progress = Progress::Stored;
        }
        Outcome::Stored(item)
    }

    pub(super) fn refused(&mut self, id: PacketId, reason: Refusal, clock: Clock) -> Outcome {
        let Some(position) = self.in_flight(id) else { return Outcome::Nothing };
        let progress = match reason {
            Refusal::NoRecipient => return self.give_up(position),
            Refusal::Full => Progress::Later(clock.steady.saturating_add(RETRY_AFTER)),
            Refusal::Unknown => Progress::Waiting,
        };
        if let Some(packet) = self.packets.get_mut(position) {
            packet.progress = progress;
        }
        Outcome::Nothing
    }

    fn in_flight(&self, id: PacketId) -> Option<usize> {
        self.packets.iter().position(|packet| packet.id == id && packet.progress == Progress::InFlight)
    }

    fn give_up(&mut self, position: usize) -> Outcome {
        let item = self.remove(position).and_then(|packet| Some(packet.item()?.item_id()));
        item.map_or(Outcome::Nothing, Outcome::Failed)
    }

    /// Records the confirmation of an item, and tells whether it is genuine and new. An item that everybody has
    /// confirmed is forgotten.
    pub(super) fn confirm(&mut self, ack: &Ack, book: &Book) -> bool {
        let is_acked = |packet: &Packet| packet.item().is_some_and(|item| ack.verify(book, item).is_ok());
        let Some(position) = self.packets.iter().position(is_acked) else { return false };
        let Some(Packet { content: Content::Item { confirmed, .. }, recipients, progress, .. }) =
            self.packets.get_mut(position)
        else {
            return false;
        };
        let is_new = confirmed.insert(ack.recipient());
        if recipients.iter().all(|recipient| confirmed.contains(recipient)) {
            let was_stored = *progress == Progress::Stored;
            let packet = self.remove(position);
            // After a cut, it was being sent again.
            self.withdrawn.extend(packet.filter(|_| !was_stored).map(|packet| packet.id));
        }
        is_new
    }

    /// When [`Self::next`] can have something to do, on the steady clock.
    pub(super) fn next_time(&self, clock: Clock) -> Option<u64> {
        let time = |packet: &Packet| {
            let expiry = clock.steady.saturating_add(packet.lifetime.saturating_sub(packet.age(clock)));
            match packet.progress {
                Progress::Later(time) => time.min(expiry),
                _ => expiry,
            }
        };
        self.packets.iter().map(time).min()
    }
}

fn write_packet(writer: &mut Writer, packet: &Packet) {
    writer.array(7).bytes(&packet.id).array(packet.recipients.len());
    for recipient in &packet.recipients {
        writer.bytes(recipient.as_bytes());
    }
    writer.uint(packet.created.0).uint(packet.lifetime).uint(u64::from(packet.progress == Progress::Stored));
    match &packet.content {
        Content::Small(bytes) => {
            writer.uint(0).bytes(bytes);
        }
        Content::Item { packet, is_clipboard, confirmed } => {
            writer.uint(if *is_clipboard { 1 } else { 2 }).array(2).bytes(&packet.item().encode());
            writer.array(confirmed.len());
            for device in confirmed {
                writer.bytes(device.as_bytes());
            }
        }
    }
}

fn read_packet(reader: &mut Reader<'_>) -> Result<Packet> {
    reader.array_of(7)?;
    let id = reader.fixed()?;
    let devices = |reader: &mut Reader<'_>| -> Result<Vec<DeviceId>> {
        (0..reader.array()?).map(|_| Ok(DeviceId(reader.fixed()?))).collect()
    };
    let recipients = devices(reader)?;
    let created = (reader.uint()?, None);
    let lifetime = reader.uint()?;
    let progress = if reader.uint()? == 1 { Progress::Stored } else { Progress::Waiting };
    let content = match reader.uint()? {
        0 => Content::Small(reader.bytes()?.to_vec()),
        kind => {
            reader.array_of(2)?;
            let packet = ItemPacket::new(SealedItem::decode(reader.bytes()?)?)?;
            Content::Item { packet, is_clipboard: kind == 1, confirmed: devices(reader)?.into_iter().collect() }
        }
    };
    Ok(Packet { id, recipients, created, lifetime, content, progress })
}

pub(super) fn to_u64(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}

/// Removes everything in a directory, and creates it if needed.
pub(super) fn empty(directory: &Path) -> Result<()> {
    if directory.exists() {
        fs::remove_dir_all(directory)?;
    }
    Ok(fs::create_dir_all(directory)?)
}
