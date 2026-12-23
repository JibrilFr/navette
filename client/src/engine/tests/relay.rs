//! A relay in memory, that follows the same rules as the real one (`server/`), and a small world of devices.

use crate::engine::outbox::to_u64;
use crate::engine::{Clock, Engine, Event, LargeItem, Output};
use crate::membership::{Membership, device_keys};
use crate::storage::Storage;
use crate::storage::testing::MemorySecrets;
use navette_core::book::{Book, Operation, Relay as RelaySetting, Signer};
use navette_core::cbor::{MapReader, Reader, Writer};
use navette_core::device::{DeviceKeys, DeviceKind};
use navette_core::id::DeviceId;
use navette_core::lan::{Channel, Frame, Initiator, Responder};
use navette_core::receive_key::EPOCH_MS;
use navette_core::recovery::RecoveryWords;
use navette_core::relay_url::RelayUrl;
use navette_core::rng::system_rng;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use tempfile::TempDir;

const NOW: u64 = 1_000 * EPOCH_MS + 5;

struct Packet {
    sender: DeviceId,
    id: [u8; 16],
    recipients: BTreeSet<DeviceId>,
    count: u64,
    parts: Vec<Vec<u8>>,
    /// The time at which its age was zero, and at which it expires.
    made_at: i128,
    expires_at: u64,
}

#[derive(Default)]
struct Relay {
    sequence: u64,
    allowed: BTreeSet<DeviceId>,
    entries: BTreeMap<([u8; 32], DeviceId), Vec<u8>>,
    announcements: BTreeMap<DeviceId, Vec<Vec<u8>>>,
    packets: Vec<Packet>,
}

pub(super) struct World {
    relay: Relay,
    pub(super) devices: Vec<Device>,
    pub(super) time: u64,
    /// Frames that travel to each connected device.
    down: BTreeMap<usize, VecDeque<Vec<u8>>>,
    sent: BTreeMap<usize, BTreeSet<(DeviceId, [u8; 16])>>,
    caught_up: BTreeSet<usize>,
    /// How many frames still pass before everything is cut.
    pub(super) cut_after: Option<usize>,
    /// The direct connections, and how many frames still pass on them before they are all closed.
    links: BTreeSet<(usize, usize)>,
    pub(super) cut_links_after: Option<usize>,
    /// Where the packets that were interrupted went on from.
    pub(super) resumed_at: Vec<u64>,
    /// The large items to open, and whether [`Self::open_items`] has to be called.
    pub(super) opening: Vec<(usize, Box<LargeItem>)>,
    pub(super) opens_later: bool,
    /// The devices whose storage can fail: the connection is then closed.
    pub(super) fails: BTreeSet<usize>,
    /// The relay has no more room.
    pub(super) is_full: bool,
    /// The relay takes nothing for this device.
    pub(super) skipped: Option<DeviceId>,
    /// Everything that the relay was given.
    seen: Vec<Vec<u8>>,
}

pub(super) struct Device {
    pub(super) engine: Option<Engine>,
    pub(super) id: DeviceId,
    directory: TempDir,
    secrets: MemorySecrets,
    pub(super) events: Vec<Event>,
}

impl Device {
    pub(super) fn engine_directory(&self) -> PathBuf {
        self.directory.path().join("engine")
    }
}

fn frame(kind: u64, fields: usize, write: impl FnOnce(&mut Writer)) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.array(2).uint(kind).map(fields);
    write(&mut writer);
    writer.into_bytes()
}

impl World {
    /// A network with a relay, whose devices never connected. They all have the same book, with a current secret.
    pub(super) fn new(count: usize) -> Self {
        Self::with_relay(count, true)
    }

    /// A network without a relay.
    pub(super) fn local(count: usize) -> Self {
        Self::with_relay(count, false)
    }

    fn with_relay(count: usize, has_relay: bool) -> Self {
        let mut rng = system_rng().unwrap();
        let recovery = RecoveryWords::from_entropy([7; 16]).keys().unwrap();
        let devices: Vec<_> = (0..count).map(|_| (tempfile::tempdir().unwrap(), MemorySecrets::default())).collect();
        let open = |(directory, secrets): &(TempDir, MemorySecrets)| {
            Storage::open(Box::new(secrets.clone()), directory.path().join("state")).unwrap()
        };
        let keys: Vec<_> = devices.iter().map(|device| device_keys(&open(device)).unwrap()).collect();
        let record = |number: usize| keys[number].record(DeviceKind::Laptop, &format!("device {number}")).unwrap();
        let (mut book, mut secrets) =
            Book::create(&mut rng, &keys[0], record(0), has_relay.then_some(&recovery), NOW).unwrap();
        let signer = Signer::Device(&keys[0]);
        for number in 1..count {
            book.append(signer, Operation::Add(record(number)), NOW).unwrap();
        }
        if has_relay {
            let url = RelayUrl::parse("relay.example").unwrap();
            book.append(signer, Operation::SetRelay(Some(RelaySetting { url, retention_hours: 24 })), NOW).unwrap();
        }
        book.renew_group_secret(&mut rng, &mut secrets, signer, NOW).unwrap();
        let devices: Vec<Device> = devices
            .into_iter()
            .map(|device| {
                let membership = Membership::join(open(&device), book.clone(), secrets.clone(), NOW).unwrap();
                let id = membership.keys().device_id();
                let engine = Engine::new(membership, &device.0.path().join("engine"), clock(0)).unwrap();
                let (directory, secrets) = device;
                Device { engine: Some(engine), id, directory, secrets, events: Vec::new() }
            })
            .collect();
        let relay = Relay { allowed: [devices[0].id].into(), ..Relay::default() };
        let (down, sent, caught_up) = (BTreeMap::new(), BTreeMap::new(), BTreeSet::new());
        Self {
            relay,
            devices,
            time: 0,
            down,
            sent,
            caught_up,
            cut_after: None,
            links: BTreeSet::new(),
            cut_links_after: None,
            resumed_at: Vec::new(),
            opening: Vec::new(),
            opens_later: false,
            fails: BTreeSet::new(),
            is_full: false,
            skipped: None,
            seen: Vec::new(),
        }
    }

    pub(super) fn clock(&self) -> Clock {
        clock(self.time)
    }

    pub(super) fn engine(&mut self, number: usize) -> &mut Engine {
        self.devices[number].engine.as_mut().unwrap()
    }

    pub(super) fn is_connected(&self, number: usize) -> bool {
        self.down.contains_key(&number)
    }

    /// Connects a device, which skips the signature: the real relay checks it. Returns false if it is refused.
    pub(super) fn connect(&mut self, number: usize) -> bool {
        if !self.relay.allowed.contains(&self.devices[number].id) {
            return false;
        }
        self.disconnect(number);
        let welcome = frame(3, 2, |writer| {
            writer.uint(1).uint(self.relay.sequence).uint(2).uint(0);
        });
        self.down.insert(number, [welcome].into());
        self.sent.insert(number, BTreeSet::new());
        self.send_waiting(number);
        true
    }

    pub(super) fn disconnect(&mut self, number: usize) {
        if self.down.remove(&number).is_some() {
            self.engine(number).disconnected();
        }
        self.caught_up.remove(&number);
    }

    /// The app stops at once and starts again.
    pub(super) fn restart(&mut self, number: usize) {
        self.down.remove(&number);
        self.caught_up.remove(&number);
        self.unlink(number);
        self.collect(number);
        let clock = self.clock();
        let device = &mut self.devices[number];
        device.engine = None;
        let storage = Storage::open(Box::new(device.secrets.clone()), device.directory.path().join("state")).unwrap();
        let membership = Membership::load(storage).unwrap().unwrap();
        device.engine = Some(Engine::new(membership, &device.directory.path().join("engine"), clock).unwrap());
    }

    pub(super) fn wait(&mut self, milliseconds: u64) {
        // What was already sent does not wait for the time to pass.
        self.run();
        self.time += milliseconds;
        let clock = self.clock();
        for number in 0..self.devices.len() {
            if let Some(engine) = &mut self.devices[number].engine {
                engine.tick(clock).unwrap();
            }
        }
        self.run();
    }

    fn collect(&mut self, number: usize) -> Vec<Vec<u8>> {
        let mut frames = Vec::new();
        while let Some(output) = self.engine(number).next_output() {
            match output {
                Output::Send(frame) => frames.push(frame),
                Output::Event(event) => self.devices[number].events.push(event),
                Output::Open(item) => {
                    self.opening.push((number, item));
                    if !self.opens_later {
                        self.open_items();
                    }
                }
                Output::CloseLink(device) => {
                    let other = self.number(device).unwrap();
                    self.unlink_pair(number, other);
                }
            }
        }
        frames
    }

    /// Opens the large items that were received.
    pub(super) fn open_items(&mut self) {
        for (number, mut item) in std::mem::take(&mut self.opening) {
            item.run();
            let clock = self.clock();
            self.engine(number).opened(*item, clock).unwrap();
        }
    }

    /// Lets every frame travel until nothing moves.
    pub(super) fn run(&mut self) {
        for _ in 0..100_000 {
            if !self.step() {
                return;
            }
        }
        panic!("it never ends");
    }

    /// Lets a few frames travel. Returns whether there were some.
    pub(super) fn step(&mut self) -> bool {
        let mut has_moved = false;
        for number in 0..self.devices.len() {
            for frame in self.collect(number) {
                has_moved = true;
                if self.passes() && self.is_connected(number) {
                    self.receive(number, &frame);
                }
            }
            has_moved |= self.run_links(number);
            let next = self.down.get_mut(&number).and_then(VecDeque::pop_front);
            if let Some(frame) = next {
                has_moved = true;
                if self.passes() {
                    let clock = self.clock();
                    if let Err(error) = self.engine(number).receive(&frame, clock) {
                        assert!(self.fails.contains(&number), "{error}");
                        self.disconnect(number);
                    }
                }
            }
        }
        has_moved
    }

    /// Two devices meet on the local network, with a real handshake. Returns false if one of them refuses.
    pub(super) fn link(&mut self, one: usize, two: usize) -> bool {
        self.unlink_pair(one, two);
        let clock = self.clock();
        let secrets = [one, two].map(|number| self.engine(number).lan_secrets(clock).unwrap());
        let keys = |this: &Self, number: usize| {
            device_keys(this.devices[number].engine.as_ref().unwrap().membership().storage()).unwrap()
        };
        let keys = [keys(self, one), keys(self, two)];
        let met = secrets[0].iter().find_map(|secret| {
            let (initiator, first) = Initiator::new(secret, &keys[0]).unwrap();
            Some((initiator, Responder::answer(&secrets[1], &keys[1], &first).ok()?))
        });
        let Some((initiator, (responder, answer))) = met else { return false };
        let (channel_one, last) = initiator.finish(&answer).unwrap();
        let channel_two = responder.finish(&last).unwrap();
        let hello = |channel: &Channel, keys: &DeviceKeys, book: &Book| channel.hello(keys, book);
        let hellos = [
            hello(&channel_two, &keys[1], self.engine(two).membership().book()),
            hello(&channel_one, &keys[0], self.engine(one).membership().book()),
        ];
        let network = self.engine(one).membership().book().network_id();
        self.links.insert((one.min(two), one.max(two)));
        for (number, channel, hello) in [(one, &channel_one, &hellos[0]), (two, &channel_two, &hellos[1])] {
            let hello = channel.read_hello(hello, network).unwrap();
            if self.engine(number).link_opened(hello, clock).is_err() {
                self.unlink_pair(one, two);
                return false;
            }
        }
        true
    }

    pub(super) fn unlink_pair(&mut self, one: usize, two: usize) {
        if self.links.remove(&(one.min(two), one.max(two))) {
            let clock = self.clock();
            for (number, other) in [(one, two), (two, one)] {
                let other = self.devices[other].id;
                self.engine(number).link_closed(other, clock).unwrap();
            }
        }
    }

    pub(super) fn unlink(&mut self, number: usize) {
        for (one, two) in self.links.clone() {
            if one == number || two == number {
                self.unlink_pair(one, two);
            }
        }
    }

    pub(super) fn is_linked(&self, one: usize, two: usize) -> bool {
        self.links.contains(&(one.min(two), one.max(two)))
    }

    /// Lets one frame go from this device to each device it is connected to.
    fn run_links(&mut self, number: usize) -> bool {
        let clock = self.clock();
        let mut has_moved = false;
        for other in 0..self.devices.len() {
            if number == other || !self.is_linked(number, other) {
                continue;
            }
            let (own_id, other_id) = (self.devices[number].id, self.devices[other].id);
            let Some(frame) = self.engine(number).link_next(other_id, clock).unwrap() else { continue };
            has_moved = true;
            if self.cut_links_after == Some(0) {
                self.cut_links_after = None;
                (0..self.devices.len()).for_each(|number| self.unlink(number));
                continue;
            }
            self.cut_links_after = self.cut_links_after.map(|left| left - 1);
            let frame = Frame::decode(&frame).unwrap().unwrap();
            if let Frame::Continue { position, .. } = &frame {
                self.resumed_at.push(*position);
            }
            if self.engine(other).link_received(own_id, frame, clock).is_err() {
                self.unlink_pair(number, other);
            }
        }
        has_moved
    }

    fn passes(&mut self) -> bool {
        match &mut self.cut_after {
            Some(0) => {
                self.cut_after = None;
                for number in 0..self.devices.len() {
                    self.disconnect(number);
                }
                false
            }
            Some(left) => {
                *left -= 1;
                true
            }
            None => true,
        }
    }

    fn down(&mut self, number: usize, frame: Vec<u8>) {
        if let Some(down) = self.down.get_mut(&number) {
            down.push_back(frame);
        }
    }

    fn number(&self, id: DeviceId) -> Option<usize> {
        self.devices.iter().position(|device| device.id == id)
    }

    fn send_waiting(&mut self, number: usize) {
        if !self.is_connected(number) {
            return;
        }
        let device = self.devices[number].id;
        let time = self.time;
        self.relay.packets.retain(|packet| packet.expires_at > time);
        let waiting: Vec<(DeviceId, [u8; 16])> = self
            .relay
            .packets
            .iter()
            .filter(|packet| packet.recipients.contains(&device) && to_u64(packet.parts.len()) == packet.count)
            .map(|packet| (packet.sender, packet.id))
            .collect();
        let sent = self.sent.get_mut(&number).unwrap();
        sent.retain(|packet| waiting.contains(packet));
        let room = 8 - sent.len();
        let next: Vec<_> = waiting.into_iter().filter(|packet| !sent.contains(packet)).take(room).collect();
        sent.extend(next.iter().copied());
        let has_room = sent.len() < 8;
        for (sender, id) in next {
            self.send_part(number, sender, id, 0);
        }
        if has_room && self.caught_up.insert(number) {
            self.down(number, frame(23, 0, |_| {}));
        }
    }

    fn send_part(&mut self, number: usize, sender: DeviceId, id: [u8; 16], index: u64) {
        let device = self.devices[number].id;
        let is_it =
            |packet: &&Packet| packet.sender == sender && packet.id == id && packet.recipients.contains(&device);
        let Some(packet) = self.relay.packets.iter().find(is_it) else { return };
        let age = u64::try_from(i128::from(self.time) - packet.made_at).unwrap();
        let part = frame(21, 6, |writer| {
            writer.uint(1).bytes(sender.as_bytes()).uint(2).bytes(&id).uint(3).uint(index);
            writer.uint(4).uint(packet.count).uint(5).bytes(&packet.parts[usize::try_from(index).unwrap()]);
            writer.uint(6).uint(age);
        });
        self.down(number, part);
    }

    fn receive(&mut self, number: usize, bytes: &[u8]) {
        self.seen.push(bytes.to_vec());
        let device = self.devices[number].id;
        let mut reader = Reader::new(bytes);
        reader.array_of(2).unwrap();
        let kind = reader.uint().unwrap();
        if kind == 10 {
            return self.order(number, &mut reader);
        }
        let mut map = reader.map().unwrap();
        let mut field = |reader: &mut Reader<'_>, key| reader.key(&mut map, key).unwrap();
        match kind {
            20 => self.receive_part(number, &mut reader, &mut map),
            22 | 26 => {
                field(&mut reader, 1);
                let sender = DeviceId(reader.fixed().unwrap());
                field(&mut reader, 2);
                let id = reader.fixed().unwrap();
                if kind == 26 {
                    field(&mut reader, 3);
                    let index = reader.uint().unwrap();
                    return self.send_part(number, sender, id, index);
                }
                for packet in &mut self.relay.packets {
                    if packet.sender == sender && packet.id == id {
                        packet.recipients.remove(&device);
                    }
                }
                self.relay.packets.retain(|packet| !packet.recipients.is_empty());
                self.send_waiting(number);
            }
            27 => {
                field(&mut reader, 1);
                let id: [u8; 16] = reader.fixed().unwrap();
                self.relay.packets.retain(|packet| packet.sender != device || packet.id != id);
            }
            30 => {
                field(&mut reader, 1);
                let count = reader.array().unwrap();
                for _ in 0..count {
                    reader.array_of(2).unwrap();
                    let id = reader.fixed().unwrap();
                    self.relay.entries.insert((id, device), reader.bytes().unwrap().to_vec());
                }
                let stored = frame(34, 1, |writer| {
                    writer.uint(1).uint(to_u64(count));
                });
                self.down(number, stored);
            }
            31 => {
                let entries = frame(35, 2, |writer| {
                    writer.uint(1).array(self.relay.entries.len());
                    for ((id, _), bytes) in &self.relay.entries {
                        writer.array(2).bytes(id).bytes(bytes);
                    }
                    writer.uint(2).uint(1);
                });
                self.down(number, entries);
            }
            32 => {
                field(&mut reader, 1);
                let count = reader.array().unwrap();
                let all = (0..count).map(|_| reader.bytes().unwrap().to_vec()).collect();
                self.relay.announcements.insert(device, all);
            }
            33 => {
                let all = frame(36, 1, |writer| {
                    writer.uint(1).array(self.relay.announcements.len());
                    for (device, announcements) in &self.relay.announcements {
                        let mut list = Writer::new();
                        list.array(announcements.len());
                        for announcement in announcements {
                            list.bytes(announcement);
                        }
                        writer.array(2).bytes(device.as_bytes()).bytes(&list.into_bytes());
                    }
                });
                self.down(number, all);
            }
            _ => panic!("frame {kind}"),
        }
    }

    fn receive_part(&mut self, number: usize, reader: &mut Reader<'_>, map: &mut MapReader) {
        let device = self.devices[number].id;
        let mut field = |reader: &mut Reader<'_>, key| reader.key(map, key).unwrap();
        let mut bytes = reader.clone();
        let has_start = bytes.uint().unwrap() == 1;
        let mut recipients = BTreeSet::new();
        let mut skipped = false;
        if has_start {
            field(reader, 1);
            for _ in 0..reader.array().unwrap() {
                recipients.insert(DeviceId(reader.fixed().unwrap()));
            }
        }
        field(reader, 2);
        let id = reader.fixed().unwrap();
        field(reader, 3);
        let index = reader.uint().unwrap();
        field(reader, 4);
        let count = reader.uint().unwrap();
        field(reader, 5);
        let part = reader.bytes().unwrap().to_vec();
        assert!(part.len() <= 1024 * 1024 && index < count && has_start == (index == 0));
        if has_start {
            field(reader, 6);
            let age = reader.uint().unwrap();
            field(reader, 7);
            let lifetime = reader.uint().unwrap();
            if self.is_full {
                return self.down(number, answer(25, &id, 1));
            }
            let is_known = self.relay.packets.iter().any(|packet| packet.sender == device && packet.id == id);
            recipients.retain(|recipient| self.relay.allowed.contains(recipient));
            if let Some(device) = self.skipped {
                skipped = recipients.remove(&device) && !is_known;
            }
            if recipients.is_empty() {
                return self.down(number, answer(25, &id, 0));
            }
            if !is_known {
                let made_at = i128::from(self.time) - i128::from(age);
                let expires_at = self.time + lifetime;
                let parts = Vec::new();
                let packet = Packet { sender: device, id, recipients, count, parts, made_at, expires_at };
                self.relay.packets.push(packet);
            }
        }
        let packet = self.relay.packets.iter_mut().find(|packet| packet.sender == device && packet.id == id);
        let Some(packet) = packet else { return self.down(number, answer(25, &id, 2)) };
        if to_u64(packet.parts.len()) == index {
            packet.parts.push(part);
        }
        let (stored, recipients) = (to_u64(packet.parts.len()), packet.recipients.clone());
        let answer = frame(24, if skipped { 3 } else { 2 }, |writer| {
            writer.uint(1).bytes(&id).uint(2).uint(stored);
            if let Some(device) = self.skipped.filter(|_| skipped) {
                writer.uint(3).array(1).bytes(device.as_bytes());
            }
        });
        self.down(number, answer);
        if stored == count {
            for recipient in recipients {
                if let Some(recipient) = self.number(recipient) {
                    self.send_waiting(recipient);
                }
            }
        }
    }

    fn order(&mut self, number: usize, reader: &mut Reader<'_>) {
        reader.array_of(2).unwrap();
        let mut map = reader.map().unwrap();
        reader.key(&mut map, 1).unwrap();
        reader.fixed::<16>().unwrap();
        reader.key(&mut map, 2).unwrap();
        let sequence = reader.uint().unwrap();
        reader.key(&mut map, 3).unwrap();
        let is_revocation = reader.uint().unwrap() == 1;
        reader.key(&mut map, 4).unwrap();
        let target = DeviceId(reader.fixed().unwrap());
        if sequence != self.relay.sequence + 1 {
            let refused = frame(12, 2, |writer| {
                writer.uint(1).uint(self.relay.sequence).uint(2).uint(0);
            });
            return self.down(number, refused);
        }
        let accepted = |sequence| {
            frame(11, 1, |writer| {
                writer.uint(1).uint(sequence);
            })
        };
        if is_revocation != self.relay.allowed.contains(&target) {
            return self.down(number, accepted(self.relay.sequence));
        }
        self.relay.sequence = sequence;
        if is_revocation {
            self.relay.allowed.remove(&target);
            self.relay.announcements.remove(&target);
            if let Some(target) = self.number(target) {
                self.disconnect(target);
            }
        } else {
            self.relay.allowed.insert(target);
        }
        self.down(number, accepted(sequence));
    }

    /// How many packets with something in them wait for this device.
    pub(super) fn waiting(&self, number: usize) -> usize {
        self.relay.packets.iter().filter(|packet| packet.recipients.contains(&self.devices[number].id)).count()
    }

    pub(super) fn describe_waiting(&self, number: usize) -> Vec<String> {
        let id = self.devices[number].id;
        let packets = self.relay.packets.iter().filter(|packet| packet.recipients.contains(&id));
        packets
            .map(|packet| {
                format!(
                    "{:?} from {:?}: {} of {}",
                    packet.id,
                    self.number(packet.sender),
                    packet.parts.len(),
                    packet.count
                )
            })
            .collect()
    }

    /// Whether the relay could read this.
    pub(super) fn has_seen(&self, text: &str) -> bool {
        self.seen.iter().any(|frame| frame.windows(text.len()).any(|bytes| bytes == text.as_bytes()))
    }

    /// The parts of the first packet that waits for this device, as the relay sends them, after one that makes no sense.
    pub(super) fn parts_after_nonsense(&self, number: usize) -> Vec<Vec<u8>> {
        let id = self.devices[number].id;
        let packet = self.relay.packets.iter().find(|packet| packet.recipients.contains(&id)).unwrap();
        let part = |(index, bytes): (usize, &[u8])| {
            frame(21, 6, |writer| {
                writer.uint(1).bytes(packet.sender.as_bytes()).uint(2).bytes(&packet.id).uint(3).uint(to_u64(index));
                writer.uint(4).uint(packet.count).uint(5).bytes(bytes).uint(6).uint(0);
            })
        };
        let parts = packet.parts.iter().map(Vec::as_slice).enumerate();
        [(0, &b"x"[..])].into_iter().chain(parts).map(part).collect()
    }

    pub(super) fn is_allowed(&self, number: usize) -> bool {
        self.relay.allowed.contains(&self.devices[number].id)
    }

    pub(super) fn state_directory(&self, number: usize) -> PathBuf {
        self.devices[number].directory.path().join("state")
    }

    /// The network goes to a relay that only knows its first device.
    pub(super) fn new_relay(&mut self) {
        self.relay = Relay { allowed: [self.devices[0].id].into(), ..Relay::default() };
    }

    /// Someone else allows a device again.
    pub(super) fn allow_again(&mut self, number: usize) {
        self.relay.allowed.insert(self.devices[number].id);
        self.relay.sequence += 1;
    }

    /// The relay loses the stored book, or hides it.
    pub(super) fn forget_book(&mut self) {
        self.relay.entries.clear();
    }

    /// What was put on the clipboard of a device, since the last call.
    pub(super) fn pasted(&mut self, number: usize) -> Vec<String> {
        let mut texts = Vec::new();
        self.devices[number].events.retain(|event| {
            let Event::Clipboard { content, .. } = event else { return true };
            texts.push(String::from_utf8(content.to_vec()).unwrap());
            false
        });
        texts
    }
}

fn answer(kind: u64, id: &[u8; 16], value: u64) -> Vec<u8> {
    frame(kind, 2, |writer| {
        writer.uint(1).bytes(id).uint(2).uint(value);
    })
}

pub(super) fn clock(time: u64) -> Clock {
    // The steady clock starts late: a device can receive things made before it started.
    Clock { wall: NOW + time, steady: 1_000 + time }
}
