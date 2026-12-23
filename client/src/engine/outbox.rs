//! What this device is sending: each packet stays here until the relay has it, and each item until its recipients have
//! confirmed it or it has expired.

use super::Clock;
use crate::packets::ItemPacket;
use crate::storage::Storage;
use crate::{Error, Result};
use navette_core::ack::Ack;
use navette_core::book::{Book, State};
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
/// How long to wait when the relay cannot take a packet: twice as long each time.
const RETRY_AFTER: u64 = 60_000;
const MAX_DOUBLINGS: u32 = 5;
/// How many items are followed. The oldest ones that the relay already has are forgotten first, never the others.
const MAX_ITEMS: usize = 512;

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
    /// The name of the file that holds its chunks.
    body: PacketId,
    recipients: Vec<DeviceId>,
    /// Those that the relay did not take it for yet.
    pending: Vec<DeviceId>,
    /// Those that it said it would not take this packet for. It says it once, at the first part.
    skipped: Vec<DeviceId>,
    /// How many times the relay could not take it.
    refusals: u32,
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

    fn try_later(&mut self, clock: Clock) {
        let wait = RETRY_AFTER.saturating_mul(2_u64.saturating_pow(self.refusals.min(MAX_DOUBLINGS)));
        self.refusals = self.refusals.saturating_add(1);
        self.progress = Progress::Later(clock.steady.saturating_add(wait));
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
            if !outbox
                .packets
                .iter()
                .any(|packet| packet.progress != Progress::Stored && outbox.body(packet.body) == path)
            {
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
        let (pending, progress) = (recipients.clone(), Progress::Waiting);
        self.packets.push(Packet {
            id,
            body: id,
            recipients,
            pending,
            skipped: Vec::new(),
            refusals: 0,
            created,
            lifetime,
            content,
            progress,
        });
    }

    /// Makes room for more items, and tells whether there is enough.
    pub(super) fn has_room_for(&mut self, items: usize) -> bool {
        while self.packets.iter().filter(|packet| packet.item().is_some()).count().saturating_add(items) > MAX_ITEMS {
            let is_stored = |packet: &Packet| packet.item().is_some() && packet.progress == Progress::Stored;
            let Some(oldest) = self.packets.iter().position(is_stored) else { return false };
            self.remove(oldest);
        }
        true
    }

    /// Takes back packets that were just added.
    pub(super) fn cancel(&mut self, ids: &[PacketId]) {
        while let Some(position) = self.packets.iter().position(|packet| ids.contains(&packet.id)) {
            self.remove(position);
        }
    }

    fn remove(&mut self, position: usize) -> Option<Packet> {
        let packet = (position < self.packets.len()).then(|| self.packets.remove(position))?;
        // If this fails, the next start removes the file.
        let _ = fs::remove_file(self.body(packet.body));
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

    /// Forgets the packets that are too old. Returns the items that did not reach every device in time, and whether the
    /// relay had them.
    pub(super) fn expire(&mut self, clock: Clock) -> Vec<(ItemId, bool)> {
        let mut expired = Vec::new();
        while let Some(position) = self.packets.iter().position(|packet| packet.age(clock) >= packet.lifetime) {
            let packet = self.remove(position);
            expired.extend(
                packet.and_then(|packet| Some((packet.item()?.item_id(), packet.progress == Progress::Stored))),
            );
        }
        expired
    }

    /// The frames to send now, and the items given up because they cannot be read.
    pub(super) fn next(&mut self, state: &State, clock: Clock) -> (Vec<Vec<u8>>, Vec<ItemId>) {
        let mut frames: Vec<Vec<u8>> = self.withdrawn.drain(..).map(relay_frame::withdraw).collect();
        let mut failed = Vec::new();
        let mut in_flight = self.packets.iter().filter(|packet| packet.progress == Progress::InFlight).count();
        let mut position = 0;
        while let Some(packet) = self.packets.get_mut(position) {
            let is_ready = match packet.progress {
                Progress::Waiting => true,
                Progress::Later(time) => time <= clock.steady,
                Progress::InFlight | Progress::Stored => false,
            };
            if is_ready && in_flight < MAX_IN_FLIGHT {
                // The relay may still allow a device that was just removed.
                packet.pending.retain(|device| !state.is_removed(*device));
                if packet.pending.is_empty() && packet.pending.len() < packet.recipients.len() {
                    if packet.recipients.iter().any(|device| !state.is_removed(*device)) {
                        packet.progress = Progress::Stored;
                        position += 1;
                    } else {
                        failed.extend(self.remove(position).and_then(|packet| Some(packet.item()?.item_id())));
                    }
                    continue;
                }
                let Some(packet) = self.packets.get(position) else { break };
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
            Content::Item { packet: item, .. } => item.read(&self.body(packet.body), start, PART_LEN)?,
            Content::Small(bytes) => {
                let start = usize::try_from(start).map_err(|_| Error::Damaged)?;
                bytes.iter().skip(start).take(PART_LEN).copied().collect()
            }
        };
        let age = packet.age(clock);
        let start =
            PacketStart { recipients: &packet.pending, age, lifetime: packet.lifetime.saturating_sub(age).max(1) };
        Ok(relay_frame::part(packet.id, index, packet.part_count(), &bytes, start))
    }

    /// The relay has the first `parts` parts of a packet, but not for the devices in `skipped`.
    pub(super) fn stored(&mut self, id: PacketId, parts: u64, skipped: &[DeviceId], clock: Clock) -> Outcome {
        let Some(position) = self.in_flight(id) else { return Outcome::Nothing };
        let Some(packet) = self.packets.get_mut(position) else { return Outcome::Nothing };
        packet.skipped.extend(skipped);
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
        let Some(packet) = self.packets.get_mut(position) else { return Outcome::Nothing };
        let skipped = std::mem::take(&mut packet.skipped);
        packet.pending.retain(|device| skipped.contains(device));
        if !packet.pending.is_empty()
            && let Ok(id) = Self::new_id()
        {
            // They were not allowed yet, or too much is waiting for them: the same item is sent again, to them only.
            packet.id = id;
            packet.try_later(clock);
            return Outcome::Nothing;
        }
        packet.progress = Progress::Stored;
        Outcome::Stored(item)
    }

    /// The chunks of an item that the relay has are not needed anymore, but its confirmations are still expected. To be
    /// called once this is saved: after a crash, the item would seem lost.
    pub(super) fn erase_body(&self, item: ItemId) {
        let is_stored = |packet: &&Packet| {
            packet.progress == Progress::Stored && packet.item().is_some_and(|sealed| sealed.item_id() == item)
        };
        if let Some(packet) = self.packets.iter().find(is_stored) {
            // If this fails, the next start removes the file.
            let _ = fs::remove_file(self.body(packet.body));
        }
    }

    pub(super) fn refused(&mut self, id: PacketId, reason: Refusal, clock: Clock) -> Outcome {
        let Some(position) = self.in_flight(id) else { return Outcome::Nothing };
        let Some(packet) = self.packets.get_mut(position) else { return Outcome::Nothing };
        match reason {
            // A device that was just added may not be allowed yet.
            Refusal::NoRecipient if packet.item().is_none() => return self.give_up(position),
            Refusal::NoRecipient | Refusal::Full => packet.try_later(clock),
            Refusal::Unknown => packet.progress = Progress::Waiting,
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

    /// Whether everything that is not an item was sent.
    pub(super) fn is_settled(&self) -> bool {
        self.packets.iter().all(|packet| packet.item().is_some())
    }

    /// When [`Self::next`] can have something to do, on the steady clock.
    pub(super) fn next_time(&self, clock: Clock) -> Option<u64> {
        let in_flight = self.packets.iter().filter(|packet| packet.progress == Progress::InFlight).count();
        let time = |packet: &Packet| {
            let expiry = clock.steady.saturating_add(packet.lifetime.saturating_sub(packet.age(clock)));
            match packet.progress {
                // Otherwise, the next answer of the relay makes room.
                Progress::Later(time) if in_flight < MAX_IN_FLIGHT => time.min(expiry),
                _ => expiry,
            }
        };
        self.packets.iter().map(time).min()
    }
}

fn write_packet(writer: &mut Writer, packet: &Packet) {
    writer.array(10).bytes(&packet.id).bytes(&packet.body);
    for devices in [&packet.recipients, &packet.pending, &packet.skipped] {
        writer.array(devices.len());
        for device in devices {
            writer.bytes(device.as_bytes());
        }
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
    reader.array_of(10)?;
    let id = reader.fixed()?;
    let body = reader.fixed()?;
    let devices = |reader: &mut Reader<'_>| -> Result<Vec<DeviceId>> {
        (0..reader.array()?).map(|_| Ok(DeviceId(reader.fixed()?))).collect()
    };
    let recipients = devices(reader)?;
    let pending = devices(reader)?;
    let skipped = devices(reader)?;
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
    Ok(Packet { id, body, recipients, pending, skipped, refusals: 0, created, lifetime, content, progress })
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
