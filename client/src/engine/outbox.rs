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
use navette_core::padding::RELAY_MAX_PADDED_LEN;
use navette_core::relay_frame::{self, PART_LEN, PacketStart, Refusal};
use navette_core::rng;
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

pub(super) type PacketId = [u8; 16];

const OUTBOX: &str = "outbox";
/// How many packets are sent at the same time.
const MAX_IN_FLIGHT: usize = 4;
/// How long to wait when the relay cannot take a packet: twice as long each time.
const RETRY_AFTER: u64 = 60_000;
const MAX_DOUBLINGS: u32 = 5;
/// How many items are followed. The oldest ones that the relay already has are forgotten first, never the others.
const MAX_ITEMS: usize = 512;

/// Why an item is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Purpose {
    /// It was copied. A later copy replaces it.
    Clipboard,
    /// The person sent it to some devices.
    Direct,
    /// The person answers a notification: it is a message, but they must know if it does not arrive.
    Reply,
    /// It only makes sense for a moment: a restart forgets it, and nobody is told if it does not arrive.
    Message,
}

/// What a packet holds.
#[derive(Debug)]
#[expect(clippy::large_enum_variant, reason = "there are only a few packets at a time")]
pub(super) enum Content {
    /// An item, whose chunks are in a file.
    Item {
        packet: ItemPacket,
        purpose: Purpose,
        /// Those that confirmed it.
        confirmed: BTreeSet<DeviceId>,
    },
    /// A small packet, already padded.
    Small {
        bytes: Vec<u8>,
        /// The relay must not see it: it only goes on a direct connection, which is encrypted.
        is_direct: bool,
    },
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
    /// The identifiers it had when the relay took it for some of its recipients only.
    former: Vec<PacketId>,
    /// The name of the file that holds its chunks.
    body: PacketId,
    recipients: Vec<DeviceId>,
    /// Those that did not take it yet, and that the relay did not take it for.
    pending: Vec<DeviceId>,
    /// Those that the relay was last asked to take it for.
    asked: Vec<DeviceId>,
    /// Those that it said it would not take this packet for. It says it once, at the first part.
    skipped: Vec<DeviceId>,
    /// How many times the relay could not take it.
    refusals: u32,
    /// When it was made: the steady time is only known until the app restarts.
    created: (u64, Option<u64>),
    lifetime: u64,
    content: Content,
    progress: Progress,
    /// How many parts the relay has, while it is in flight.
    parts: u64,
}

/// What goes first on a direct connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Rank {
    /// The others may only make sense after it.
    Book,
    Small,
    Copy,
    File,
}

impl Packet {
    fn rank(&self) -> Rank {
        match &self.content {
            Content::Small { bytes, .. } if navette_core::packet::Packet::is_about_book(bytes) => Rank::Book,
            Content::Small { .. } => Rank::Small,
            Content::Item { purpose: Purpose::Clipboard | Purpose::Reply | Purpose::Message, .. } => Rank::Copy,
            Content::Item { .. } => Rank::File,
        }
    }

    fn age(&self, clock: Clock) -> u64 {
        match self.created {
            (_, Some(steady)) => clock.steady.saturating_sub(steady),
            (wall, None) => clock.wall.saturating_sub(wall),
        }
    }

    fn length(&self) -> u64 {
        match &self.content {
            Content::Item { packet, .. } => packet.length(),
            Content::Small { bytes, .. } => to_u64(bytes.len()),
        }
    }

    fn part_count(&self) -> u64 {
        self.length().div_ceil(to_u64(PART_LEN))
    }

    fn item(&self) -> Option<&SealedItem> {
        match &self.content {
            Content::Item { packet, .. } => Some(packet.item()),
            Content::Small { .. } => None,
        }
    }

    /// Every identifier that the relay knows it by.
    fn ids(&self) -> impl Iterator<Item = PacketId> {
        self.former.iter().copied().chain([self.id])
    }

    /// Those of these recipients that did not confirm the item.
    fn unconfirmed(&self) -> Vec<DeviceId> {
        let Content::Item { confirmed, .. } = &self.content else { return Vec::new() };
        self.recipients.iter().copied().filter(|device| !confirmed.contains(device)).collect()
    }

    fn is_direct(&self) -> bool {
        matches!(self.content, Content::Small { is_direct: true, .. })
    }

    fn try_later(&mut self, clock: Clock) {
        let wait = RETRY_AFTER.saturating_mul(2_u64.saturating_pow(self.refusals.min(MAX_DOUBLINGS)));
        self.refusals = self.refusals.saturating_add(1);
        self.progress = Progress::Later(clock.steady.saturating_add(wait));
    }

    fn is_message(&self) -> bool {
        matches!(self.content, Content::Item { purpose: Purpose::Message, .. })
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
    withdrawn: Vec<Withdrawn>,
}

/// A packet that the relay must forget. It does not answer, so it is told again at each connection for a while: what
/// was sent just before a cut may not have arrived.
#[derive(Debug)]
struct Withdrawn {
    id: PacketId,
    /// When the relay was first told, on the steady clock.
    told_at: Option<u64>,
    /// It was told on this connection.
    is_told: bool,
}

/// How long to tell the relay again.
const TOLD_FOR: u64 = super::HOUR;
/// How many packets it is told about: without a relay, nothing else forgets them.
const MAX_WITHDRAWN: usize = 256;

impl Outbox {
    pub(super) fn load(storage: &Storage, directory: PathBuf) -> Result<Self> {
        fs::create_dir_all(&directory)?;
        let mut outbox = Self { directory, packets: Vec::new(), withdrawn: Vec::new() };
        if let Some(stored) = storage.read(OUTBOX)? {
            let mut reader = Reader::new(&stored);
            reader.array_of(2)?;
            for _ in 0..reader.array()? {
                outbox.withdraw_ids([reader.fixed()?]);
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
        for withdrawn in &self.withdrawn {
            writer.bytes(&withdrawn.id);
        }
        let kept: Vec<&Packet> =
            self.packets.iter().filter(|packet| packet.is_kept() && !packet.is_message()).collect();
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
            former: Vec::new(),
            body: id,
            recipients,
            pending,
            asked: Vec::new(),
            skipped: Vec::new(),
            refusals: 0,
            created,
            lifetime,
            content,
            progress,
            parts: 0,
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

    /// The person does not want to send this item anymore.
    pub(super) fn withdraw(&mut self, item: ItemId) {
        let is_it = |packet: &Packet| packet.item().is_some_and(|sealed| sealed.item_id() == item);
        while let Some(position) = self.packets.iter().position(is_it) {
            let packet = self.remove(position);
            self.withdraw_ids(packet.iter().flat_map(Packet::ids));
        }
    }

    fn withdraw_ids(&mut self, ids: impl IntoIterator<Item = PacketId>) {
        self.withdrawn.extend(ids.into_iter().map(|id| Withdrawn { id, told_at: None, is_told: false }));
        let excess = self.withdrawn.len().saturating_sub(MAX_WITHDRAWN);
        self.withdrawn.drain(..excess);
    }

    /// Takes back everything that was sent by the person, since this device was removed. Returns the items, and the
    /// devices that did not get them.
    pub(super) fn withdraw_all(&mut self) -> Vec<(ItemId, DeviceId)> {
        let mut lost = Vec::new();
        while let Some(position) = self.packets.iter().position(|packet| packet.item().is_some()) {
            let Some(packet) = self.remove(position) else { break };
            self.withdraw_ids(packet.ids());
            let Some(item) = packet.item().map(SealedItem::item_id) else { continue };
            lost.extend(packet.unconfirmed().into_iter().map(|device| (item, device)));
        }
        lost
    }

    /// The answers to notifications that did not arrive yet.
    pub(super) fn replies(&self) -> impl Iterator<Item = ItemId> {
        let is_reply = |packet: &&Packet| matches!(packet.content, Content::Item { purpose: Purpose::Reply, .. });
        self.packets.iter().filter(is_reply).filter_map(|packet| Some(packet.item()?.item_id()))
    }

    /// The items from this length that did not reach every device: their packet, their length, and how many bytes the
    /// relay has if they go there now.
    pub(super) fn leaving(&self, min_length: u64) -> impl Iterator<Item = (ItemId, PacketId, u64, Option<u64>)> {
        let packets = self.packets.iter().filter(move |packet| packet.length() >= min_length);
        packets.filter(|packet| packet.progress != Progress::Stored).filter_map(|packet| {
            let at_relay = packet.parts.saturating_mul(to_u64(PART_LEN)).min(packet.length());
            let at_relay = (packet.progress == Progress::InFlight).then_some(at_relay);
            Some((packet.item()?.item_id(), packet.body, packet.length(), at_relay))
        })
    }

    fn remove(&mut self, position: usize) -> Option<Packet> {
        let packet = (position < self.packets.len()).then(|| self.packets.remove(position))?;
        // If this fails, the next start removes the file.
        let _ = fs::remove_file(self.body(packet.body));
        Some(packet)
    }

    /// The recipients of an item that did not confirm it yet.
    pub(super) fn awaited(&self, item: ItemId) -> Vec<DeviceId> {
        let is_it = |packet: &&Packet| packet.item().is_some_and(|sealed| sealed.item_id() == item);
        self.packets.iter().filter(is_it).flat_map(Packet::unconfirmed).collect()
    }

    /// Forgets the previous copies, now that `recipients` get a later one. Returns them.
    pub(super) fn replace_clipboard(&mut self, recipients: &[DeviceId]) -> Vec<ItemId> {
        let mut replaced = Vec::new();
        while let Some(position) = self.packets.iter().position(|packet| {
            matches!(&packet.content, Content::Item { purpose: Purpose::Clipboard, .. })
                && packet.recipients.iter().all(|recipient| recipients.contains(recipient))
        }) {
            if let Some(packet) = self.remove(position) {
                self.withdraw_ids(packet.ids());
                replaced.extend(packet.item().map(SealedItem::item_id));
            }
        }
        replaced
    }

    /// The connection is lost: what was in flight starts again at the next one.
    pub(super) fn disconnected(&mut self) {
        for withdrawn in &mut self.withdrawn {
            withdrawn.is_told = false;
        }
        for packet in &mut self.packets {
            if packet.progress != Progress::Stored {
                packet.progress = Progress::Waiting;
            }
        }
    }

    /// Forgets the packets that are made again at each connection, unless one of these devices waits for it.
    pub(super) fn forget_passing(&mut self, linked: &BTreeSet<DeviceId>) {
        self.packets.retain(|packet| packet.is_kept() || packet.pending.iter().any(|device| linked.contains(device)));
    }

    /// Forgets the devices that were removed. Returns the items that they will never get.
    /// Those in `linked` still learn what this device knows of the book.
    pub(super) fn forget_removed(&mut self, state: &State, linked: &BTreeSet<DeviceId>) -> Vec<(ItemId, DeviceId)> {
        let mut lost = Vec::new();
        let mut position = 0;
        while let Some(packet) = self.packets.get_mut(position) {
            let item = packet.item().map(SealedItem::item_id);
            packet.pending.retain(|device| !state.is_removed(*device) || (item.is_none() && linked.contains(device)));
            if let Some(item) = item {
                let removed = packet.unconfirmed().into_iter().filter(|device| state.is_removed(*device));
                lost.extend(removed.map(|device| (item, device)));
                packet.recipients.retain(|device| !state.is_removed(*device));
            }
            let is_awaited = item.is_some() && !packet.unconfirmed().is_empty();
            // What is in flight ends with the answer of the relay.
            if !packet.pending.is_empty() || packet.progress == Progress::InFlight {
                position += 1;
            } else if is_awaited {
                packet.progress = Progress::Stored;
                position += 1;
            } else {
                self.remove(position);
            }
        }
        lost
    }

    /// Forgets the packets that are too old. Returns the items that did not reach every device in time, whether the
    /// relay had them, and whether they were copies.
    pub(super) fn expire(&mut self, clock: Clock) -> Vec<(ItemId, bool, bool)> {
        let mut expired = Vec::new();
        while let Some(position) = self.packets.iter().position(|packet| packet.age(clock) >= packet.lifetime) {
            let packet = self.remove(position);
            expired.extend(packet.and_then(|packet| {
                let is_clipboard = matches!(packet.content, Content::Item { purpose: Purpose::Clipboard, .. });
                Some((packet.item()?.item_id(), packet.progress == Progress::Stored, is_clipboard))
            }));
        }
        expired
    }

    /// The frames to send now, and the items given up because they cannot be read. The devices in `linked` do not need
    /// the relay.
    pub(super) fn next(&mut self, linked: &BTreeSet<DeviceId>, clock: Clock) -> (Vec<Vec<u8>>, Vec<ItemId>) {
        let mut frames = Vec::new();
        self.withdrawn
            .retain(|withdrawn| withdrawn.told_at.is_none_or(|at| clock.steady < at.saturating_add(TOLD_FOR)));
        for withdrawn in self.withdrawn.iter_mut().filter(|withdrawn| !withdrawn.is_told) {
            withdrawn.is_told = true;
            withdrawn.told_at.get_or_insert(clock.steady);
            frames.push(relay_frame::withdraw(withdrawn.id));
        }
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
                packet.asked = packet.pending.iter().copied().filter(|device| !linked.contains(device)).collect();
                if packet.asked.is_empty() || packet.length() > RELAY_MAX_PADDED_LEN || packet.is_direct() {
                    // Nothing for the relay: no time to wait for.
                    packet.progress = Progress::Waiting;
                    position += 1;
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
                    packet.parts = 0;
                }
            }
            position += 1;
        }
        (frames, failed)
    }

    fn piece(&self, packet: &Packet, start: u64, length: usize) -> Result<Vec<u8>> {
        match &packet.content {
            Content::Item { packet: item, .. } => item.read(&self.body(packet.body), start, length),
            Content::Small { bytes, .. } => {
                let start = usize::try_from(start).map_err(|_| Error::Damaged)?;
                Ok(bytes.iter().skip(start).take(length).copied().collect())
            }
        }
    }

    fn part(&self, packet: &Packet, index: u64, clock: Clock) -> Result<Vec<u8>> {
        let bytes = self.piece(packet, index.saturating_mul(to_u64(PART_LEN)), PART_LEN)?;
        let age = packet.age(clock);
        let start =
            PacketStart { recipients: &packet.asked, age, lifetime: packet.lifetime.saturating_sub(age).max(1) };
        Ok(relay_frame::part(packet.id, index, packet.part_count(), &bytes, start))
    }

    /// The relay has the first `parts` parts of a packet, but not for the devices in `skipped`.
    pub(super) fn stored(&mut self, id: PacketId, parts: u64, skipped: &[DeviceId], clock: Clock) -> Outcome {
        let Some(position) = self.in_flight(id) else { return Outcome::Nothing };
        let Some(packet) = self.packets.get_mut(position) else { return Outcome::Nothing };
        packet.skipped.extend(skipped);
        packet.parts = parts;
        let Some(packet) = self.packets.get(position) else { return Outcome::Nothing };
        if parts < packet.part_count() {
            return match self.part(packet, parts, clock) {
                Ok(frame) => Outcome::Send(frame),
                Err(_) => self.give_up(position),
            };
        }
        let is_item = packet.item().is_some();
        let Some(packet) = self.packets.get_mut(position) else { return Outcome::Nothing };
        let skipped = std::mem::take(&mut packet.skipped);
        let asked = std::mem::take(&mut packet.asked);
        packet.pending.retain(|device| !asked.contains(device) || (is_item && skipped.contains(device)));
        if !packet.pending.is_empty()
            && let Ok(id) = Self::new_id()
        {
            packet.former.push(std::mem::replace(&mut packet.id, id));
            if packet.pending.iter().any(|device| skipped.contains(device)) {
                // They were not allowed yet, or too much is waiting for them: it is sent again, to them only.
                packet.try_later(clock);
            } else {
                // The others are connected directly.
                packet.progress = Progress::Waiting;
            }
            return Outcome::Nothing;
        }
        self.arrived(position)
    }

    /// Nobody waits for the packet anymore.
    fn arrived(&mut self, position: usize) -> Outcome {
        let Some(packet) = self.packets.get_mut(position) else { return Outcome::Nothing };
        let Some(item) = packet.item().map(SealedItem::item_id) else {
            self.remove(position);
            return Outcome::Nothing;
        };
        packet.progress = Progress::Stored;
        Outcome::Stored(item)
    }

    /// On a direct connection, a packet has the name of its file, which never changes.
    fn find(&self, body: PacketId) -> Option<(usize, &Packet)> {
        self.packets.iter().enumerate().find(|(_, packet)| packet.body == body)
    }

    /// Whether this device still waits for the packet.
    pub(super) fn is_for(&self, body: PacketId, device: DeviceId) -> bool {
        self.find(body).is_some_and(|(_, packet)| packet.pending.contains(&device))
    }

    /// The packet to send now on a direct connection: the first small one, then the shortest item, copies first.
    /// `position` says how much of it was sent.
    pub(super) fn next_for(
        &self,
        device: DeviceId,
        is_wanted: impl Fn(PacketId) -> bool,
        position: impl Fn(PacketId) -> u64,
    ) -> Option<(PacketId, Rank)> {
        let is_leaving = |packet: &&Packet| {
            // The relay is about to have the whole file: sending it twice would be a waste.
            let is_taken = packet.rank() == Rank::File && packet.progress == Progress::InFlight;
            packet.pending.contains(&device)
                && is_wanted(packet.body)
                && !(is_taken && packet.asked.contains(&device) && position(packet.body) == 0)
        };
        let left = |packet: &Packet| match packet.rank() {
            Rank::Book | Rank::Small => 0,
            Rank::Copy | Rank::File => packet.length().saturating_sub(position(packet.body)),
        };
        let packets = self.packets.iter().filter(is_leaving);
        packets.min_by_key(|packet| (packet.rank(), left(packet))).map(|packet| (packet.body, packet.rank()))
    }

    /// The age of a packet, and its length.
    pub(super) fn describe(&self, body: PacketId, clock: Clock) -> Option<(u64, u64)> {
        self.find(body).map(|(_, packet)| (packet.age(clock), packet.length()))
    }

    /// Reads a piece of a packet, and tells whether it is the last one.
    pub(super) fn read(&self, body: PacketId, start: u64, length: usize) -> Result<(Vec<u8>, bool)> {
        let (_, packet) = self.find(body).ok_or(Error::Damaged)?;
        let bytes = self.piece(packet, start, length)?;
        let end = start.saturating_add(to_u64(bytes.len()));
        if bytes.is_empty() { Err(Error::Damaged) } else { Ok((bytes, end >= packet.length())) }
    }

    /// Gives up a packet that cannot be read.
    pub(super) fn fail(&mut self, body: PacketId) -> Outcome {
        self.find(body).map(|(position, _)| position).map_or(Outcome::Nothing, |position| self.give_up(position))
    }

    /// A device connected directly has the packet.
    pub(super) fn taken(&mut self, body: PacketId, device: DeviceId) -> Outcome {
        let Some((position, _)) = self.find(body) else { return Outcome::Nothing };
        let Some(packet) = self.packets.get_mut(position) else { return Outcome::Nothing };
        packet.pending.retain(|other| *other != device);
        // What is in flight ends with the answer of the relay.
        if packet.pending.is_empty() && packet.progress != Progress::InFlight {
            self.arrived(position)
        } else {
            Outcome::Nothing
        }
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
        let Some(Packet { content: Content::Item { confirmed, .. }, recipients, pending, progress, .. }) =
            self.packets.get_mut(position)
        else {
            return false;
        };
        pending.retain(|device| *device != ack.recipient());
        let is_new = confirmed.insert(ack.recipient());
        if recipients.iter().all(|recipient| confirmed.contains(recipient)) {
            let was_stored = *progress == Progress::Stored;
            let packet = self.remove(position);
            // After a cut, it was being sent again.
            self.withdraw_ids(packet.filter(|_| !was_stored).map(|packet| packet.id));
        }
        is_new
    }

    /// Whether the relay has everything that is not an item.
    pub(super) fn is_settled(&self) -> bool {
        self.packets.iter().all(|packet| packet.item().is_some() || packet.is_direct())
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
    writer.array(11).bytes(&packet.id).bytes(&packet.body);
    for devices in [&packet.recipients, &packet.pending, &packet.skipped] {
        writer.array(devices.len());
        for device in devices {
            writer.bytes(device.as_bytes());
        }
    }
    writer.uint(packet.created.0).uint(packet.lifetime).uint(u64::from(packet.progress == Progress::Stored));
    match &packet.content {
        Content::Small { bytes, .. } => {
            writer.uint(0).bytes(bytes);
        }
        Content::Item { packet, purpose, confirmed } => {
            writer.uint(match purpose {
                Purpose::Clipboard => 1,
                Purpose::Direct | Purpose::Message => 2,
                Purpose::Reply => 3,
            });
            writer.array(2).bytes(&packet.item().encode());
            writer.array(confirmed.len());
            for device in confirmed {
                writer.bytes(device.as_bytes());
            }
        }
    }
    writer.array(packet.former.len());
    for id in &packet.former {
        writer.bytes(id);
    }
}

fn read_packet(reader: &mut Reader<'_>) -> Result<Packet> {
    let fields = reader.array()?;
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
        0 => Content::Small { bytes: reader.bytes()?.to_vec(), is_direct: false },
        kind => {
            reader.array_of(2)?;
            let packet = ItemPacket::new(SealedItem::decode(reader.bytes()?)?)?;
            let purpose = match kind {
                1 => Purpose::Clipboard,
                3 => Purpose::Reply,
                _ => Purpose::Direct,
            };
            Content::Item { packet, purpose, confirmed: devices(reader)?.into_iter().collect() }
        }
    };
    // An earlier version did not keep them.
    let former = if fields > 10 { reader.array()? } else { 0 };
    let former = (0..former).map(|_| Ok(reader.fixed()?)).collect::<Result<_>>()?;
    Ok(Packet {
        id,
        former,
        body,
        recipients,
        pending,
        asked: Vec::new(),
        skipped,
        refusals: 0,
        created,
        lifetime,
        content,
        progress,
        parts: 0,
    })
}

pub(super) fn to_u64(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}
