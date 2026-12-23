//! The direct connections to other devices on the local network (`docs/protocol.md` §10.3 and §10.4): the app opens
//! them and carries the frames.

use super::inbox::{Key, MAX_FROM_STRANGER, MAX_INCOMING, Route, Start};
use super::outbox::{PacketId, Rank};
use super::{
    Clock, DeviceId, Engine, Error, Event, HOUR, MAX_LOCAL_LEN, MAX_SMALL, Output, Packet, RELAY_MAX_PADDED_LEN,
    Result, SHORT_LIFETIME, to_u64,
};
use navette_core::lan::{Frame, Hello, LanSecret, PIECE_LEN};
use navette_core::padding::padded_len;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// A device that says nothing for this long, while it should, may have left: the relay is used too.
const SILENCE: u64 = 4_000;
/// How long a device that the book does not know has to prove that it was added.
const STRANGER_TIME: u64 = 15_000;
/// How long the clipboard waits for the copies that another device has kept.
pub(super) const CATCH_UP_TIME: u64 = 5_000;
/// How many devices that the book does not know can be connected.
const MAX_STRANGERS: usize = 2;
/// How many packets of such a device wait until it is known.
const MAX_HELD: usize = 128;
/// How long a device that was removed can still tell what it knows of the book.
const REMOVED_FOR: u64 = 7 * 24 * HOUR;
/// Answers that the other device does not read.
const MAX_ANSWERS: usize = 4_096;
/// How long before sending again a packet that the other device had no room for.
const POSTPONED_FOR: u64 = 60_000;
/// How long the other device can take to verify a file. If its connection is lost meanwhile, this is known sooner.
const VERIFICATION_TIME: u64 = 10 * 60_000;

/// A packet that is leaving.
#[derive(Debug)]
struct Leaving {
    packet: PacketId,
    position: u64,
}

/// A direct connection to a device.
#[derive(Debug)]
pub(super) struct Link {
    hello: Hello,
    /// The book knows it.
    is_active: bool,
    opened: u64,
    /// When it last said something, and when it last took something.
    heard: u64,
    moved: u64,
    control: VecDeque<Frame>,
    leaving: Vec<Leaving>,
    /// Sent, but not confirmed.
    awaiting: BTreeSet<PacketId>,
    /// Those of them that the other device is verifying, and until when it can be busy.
    verifying: BTreeMap<PacketId, u64>,
    /// The other device had no room for them, until this time.
    postponed: BTreeMap<PacketId, u64>,
    /// How many bytes of these packets the other device has, from an earlier connection.
    had: BTreeMap<PacketId, u64>,
    said_caught_up: bool,
    has_caught_up: bool,
    /// Packets that came before it was known.
    held: Vec<Key>,
}

impl Link {
    /// When it is considered silent, if it should answer.
    fn silent_at(&self) -> Option<u64> {
        let soon = self.heard.max(self.moved).saturating_add(SILENCE);
        let answers = self.awaiting.iter().map(|packet| self.verifying.get(packet).map_or(soon, |at| soon.max(*at)));
        answers.chain((!self.leaving.is_empty()).then_some(soon)).min()
    }

    fn answers(&self, clock: Clock) -> bool {
        self.is_active && self.silent_at().is_none_or(|time| clock.steady < time)
    }

    pub(super) fn is_catching_up(&self, clock: Clock) -> bool {
        self.is_active && !self.has_caught_up && clock.steady < self.opened.saturating_add(CATCH_UP_TIME)
    }

    /// How many bytes of this packet were sent, or that the other device had.
    fn position(&self, packet: PacketId) -> u64 {
        let leaving = self.leaving.iter().find(|leaving| leaving.packet == packet);
        leaving.map_or_else(|| self.had.get(&packet).copied().unwrap_or(0), |leaving| leaving.position)
    }

    /// The same, for a packet that is on its way now.
    pub(super) fn sent(&self, packet: PacketId, length: u64) -> Option<u64> {
        let is_leaving = self.leaving.iter().any(|leaving| leaving.packet == packet);
        if self.awaiting.contains(&packet) { Some(length) } else { is_leaving.then(|| self.position(packet)) }
    }

    fn next_time(&self, clock: Clock) -> Option<u64> {
        let stranger = (!self.is_active).then(|| self.opened.saturating_add(STRANGER_TIME));
        let catch_up = self.is_catching_up(clock).then(|| self.opened.saturating_add(CATCH_UP_TIME));
        let silent = self.silent_at().filter(|time| *time > clock.steady);
        let postponed = self.postponed.values().copied().filter(|time| *time > clock.steady).min();
        [stranger, catch_up, silent, postponed].into_iter().flatten().min()
    }
}

impl Engine {
    /// The secrets that open the direct connections, the current one first.
    ///
    /// # Errors
    /// Never in practice.
    pub fn lan_secrets(&self, clock: Clock) -> Result<Vec<LanSecret>> {
        Ok(LanSecret::of(self.membership.book(), self.membership.secrets(), clock.wall)?)
    }

    /// Whether to use a direct connection with this device.
    #[must_use]
    pub fn can_link(&self, hello: &Hello, clock: Clock) -> bool {
        let (book, device) = (self.membership.book(), hello.device());
        let Ok(is_active) = hello.verify(book) else { return false };
        if device == self.own_id() || is_active {
            return is_active && device != self.own_id();
        }
        let state = book.state();
        let is_old = book.removed_at(device).is_none_or(|time| clock.wall > time.saturating_add(REMOVED_FOR));
        if state.is_removed(device) && is_old {
            return false;
        }
        // Someone who was removed can still come with many new names: this must not keep out those that the book knows.
        let is_known =
            |device: DeviceId| state.is_removed(device) || state.paused().any(|other| other.device_id() == device);
        let is_like_it =
            |other: DeviceId, link: &Link| !link.is_active && other != device && is_known(other) == is_known(device);
        self.links.iter().filter(|(other, link)| is_like_it(**other, link)).count() < MAX_STRANGERS
    }

    /// The devices that are connected directly.
    #[must_use]
    pub fn linked_devices(&self) -> Vec<DeviceId> {
        self.links.iter().filter(|(_, link)| link.is_active).map(|(device, _)| *device).collect()
    }

    /// Those that answer: nothing for them has to go through the relay.
    pub(super) fn answering(&self, clock: Clock) -> BTreeSet<DeviceId> {
        self.links.iter().filter(|(_, link)| link.answers(clock)).map(|(device, _)| *device).collect()
    }

    pub(super) fn next_link_time(&self, clock: Clock) -> Option<u64> {
        self.links.values().filter_map(|link| link.next_time(clock)).min()
    }

    /// A direct connection is open, and the other device said who it is. It replaces the previous one.
    ///
    /// # Errors
    /// If it is not one of the devices of the network, or if the storage fails: the connection must be closed.
    pub fn link_opened(&mut self, hello: Hello, clock: Clock) -> Result<()> {
        let device = hello.device();
        if !self.can_link(&hello, clock) {
            return Err(navette_core::Error::WrongDevice.into());
        }
        self.link_closed(device, clock)?;
        self.membership.renew_receive_keys(clock.wall)?;
        let link = Link {
            hello,
            is_active: false,
            opened: clock.steady,
            heard: clock.steady,
            moved: clock.steady,
            control: VecDeque::new(),
            leaving: Vec::new(),
            awaiting: BTreeSet::new(),
            verifying: BTreeMap::new(),
            postponed: BTreeMap::new(),
            had: BTreeMap::new(),
            said_caught_up: false,
            has_caught_up: false,
            held: Vec::new(),
        };
        self.links.insert(device, link);
        let heads = Packet::BookSync(self.membership.book().heads());
        self.send_packet(&heads, &[device], SHORT_LIFETIME, clock)?;
        self.check_links(clock)
    }

    /// The direct connection to this device is closed.
    ///
    /// # Errors
    /// If the storage fails.
    pub fn link_closed(&mut self, device: DeviceId, clock: Clock) -> Result<()> {
        let Some(link) = self.links.remove(&device) else { return Ok(()) };
        self.inbox.forget_link(device, link.is_active);
        self.forget_passing();
        if link.is_active {
            self.event(Event::ConnectedDevices);
        }
        self.place_candidate(clock)?;
        self.flush(clock)
    }

    /// Packets that are made again at each connection make no sense when there is none.
    pub(super) fn forget_passing(&mut self) {
        if self.session.is_none() {
            self.outbox.forget_passing(&self.links.keys().copied().collect());
        }
    }

    /// Looks at the devices again, after a change of the book.
    pub(super) fn check_links(&mut self, clock: Clock) -> Result<()> {
        for device in self.links.keys().copied().collect::<Vec<_>>() {
            let Some(link) = self.links.get_mut(&device) else { continue };
            match link.hello.verify(self.membership.book()) {
                Ok(false) if link.is_active => {}
                Ok(false) if clock.steady < link.opened.saturating_add(STRANGER_TIME) => continue,
                Ok(true) if link.is_active => continue,
                Ok(true) => {
                    link.is_active = true;
                    for (packet, position) in self.inbox.kept_from(device) {
                        link.control.push_back(Frame::Have { packet, position });
                    }
                    let held = std::mem::take(&mut link.held);
                    let keys = Packet::Announcements(self.membership.own_announcements()?);
                    self.send_packet(&keys, &[device], SHORT_LIFETIME, clock)?;
                    self.event(Event::ConnectedDevices);
                    for key in held {
                        self.open_packet(key, false, clock)?;
                    }
                    continue;
                }
                Ok(false) | Err(_) => {}
            }
            self.output.push_back(Output::CloseLink(device));
        }
        Ok(())
    }

    /// The next frame to send to this device, if there is one. To be called again after anything happened.
    ///
    /// # Errors
    /// If the storage fails.
    pub fn link_next(&mut self, device: DeviceId, clock: Clock) -> Result<Option<Vec<u8>>> {
        let Some(link) = self.links.get_mut(&device) else { return Ok(None) };
        if let Some(frame) = link.control.pop_front() {
            return Ok(Some(frame.encode()));
        }
        if let Some(gone) = link.leaving.iter().position(|leaving| !self.outbox.is_for(leaving.packet, device)) {
            return Ok(Some(Frame::Cancelled(link.leaving.remove(gone).packet).encode()));
        }
        // What the relay confirmed meanwhile is not expected anymore.
        link.awaiting.retain(|packet| self.outbox.is_for(*packet, device));
        link.verifying.retain(|packet, _| link.awaiting.contains(packet));
        link.postponed.retain(|_, time| clock.steady < *time);
        let is_wanted = |packet| !link.awaiting.contains(&packet) && !link.postponed.contains_key(&packet);
        let next = self.outbox.next_for(device, is_wanted, |packet| link.position(packet));
        if link.is_active && !link.said_caught_up && next.is_none_or(|(_, rank)| rank == Rank::File) {
            link.said_caught_up = true;
            return Ok(Some(Frame::CaughtUp.encode()));
        }
        let Some((packet, rank)) = next else { return Ok(None) };
        if rank == Rank::File && !link.has_caught_up && clock.steady < link.opened.saturating_add(CATCH_UP_TIME) {
            // The other device is about to tell what it already has.
            return Ok(None);
        }
        link.moved = clock.steady;
        let Some(at) = link.leaving.iter().position(|leaving| leaving.packet == packet) else {
            let (age, length) = self.outbox.describe(packet, clock).unwrap_or_default();
            let position = link.had.remove(&packet).filter(|position| *position < length).unwrap_or(0);
            link.leaving.push(Leaving { packet, position });
            let start = Frame::Start { packet, age, length };
            let frame = if position == 0 { start } else { Frame::Continue { packet, age, length, position } };
            return Ok(Some(frame.encode()));
        };
        let Some(leaving) = link.leaving.get_mut(at) else { return Ok(None) };
        let Ok((bytes, is_last)) = self.outbox.read(packet, leaving.position, PIECE_LEN) else {
            // Its file cannot be read anymore.
            link.leaving.remove(at);
            let outcome = self.outbox.fail(packet);
            self.sent(outcome, clock)?;
            return Ok(Some(Frame::Cancelled(packet).encode()));
        };
        leaving.position = leaving.position.saturating_add(to_u64(bytes.len()));
        if is_last {
            link.leaving.remove(at);
            link.awaiting.insert(packet);
        }
        Ok(Some(Frame::Piece { packet, bytes }.encode()))
    }

    /// Receives a frame of this device.
    ///
    /// # Errors
    /// If it does not respect the protocol, or if the storage fails: the connection must be closed.
    pub fn link_received(&mut self, device: DeviceId, frame: Frame, clock: Clock) -> Result<()> {
        let Some(link) = self.links.get_mut(&device) else { return Ok(()) };
        link.heard = clock.steady;
        if link.control.len() > MAX_ANSWERS {
            return Err(navette_core::Error::TooLarge.into());
        }
        match frame {
            Frame::Start { packet, age, length } => self.packet_starts(device, packet, age, (0, length), clock),
            Frame::Continue { packet, age, length, position } => {
                self.packet_starts(device, packet, age, (position, length), clock)
            }
            Frame::Have { packet, position } => {
                if !self.outbox.is_for(packet, device) {
                    link.control.push_back(Frame::Cancelled(packet));
                } else if link.awaiting.contains(&packet) {
                    if self.outbox.describe(packet, clock).is_some_and(|(_, length)| length == position) {
                        link.verifying.insert(packet, clock.steady.saturating_add(VERIFICATION_TIME));
                    }
                } else if link.sent(packet, 0).is_none() {
                    link.had.insert(packet, position);
                }
                Ok(())
            }
            Frame::Piece { packet, bytes } => {
                let key = Key { sender: device, packet, route: Route::Local };
                match self.inbox.piece(key, &bytes, clock) {
                    Ok(true) => {}
                    Ok(false) => {
                        self.describe(key, clock);
                        return Ok(());
                    }
                    Err(Error::Io(_)) => {
                        self.inbox.remove(key);
                        self.no_space(key, 0);
                        return Ok(());
                    }
                    Err(error) => return Err(error),
                }
                if !link.is_active && !self.inbox.is_about_book(key)? {
                    if link.held.len() < MAX_HELD {
                        link.held.push(key);
                    } else {
                        self.inbox.remove(key);
                        link.control.push_back(Frame::Postponed(packet));
                    }
                    return Ok(());
                }
                self.open_packet(key, false, clock)
            }
            // They are for the connection itself.
            Frame::Ping | Frame::Pong => Ok(()),
            frame => self.answered(device, &frame, clock),
        }
    }

    /// Another device answers what this one sent.
    fn answered(&mut self, device: DeviceId, frame: &Frame, clock: Clock) -> Result<()> {
        let Some(link) = self.links.get_mut(&device) else { return Ok(()) };
        match *frame {
            Frame::Taken(packet) => {
                link.awaiting.remove(&packet);
                link.leaving.retain(|leaving| leaving.packet != packet);
                let outcome = self.outbox.taken(packet, device);
                self.sent(outcome, clock)
            }
            Frame::Postponed(packet) => {
                let was_leaving = link.leaving.iter().any(|leaving| leaving.packet == packet);
                if link.awaiting.remove(&packet) || was_leaving {
                    link.leaving.retain(|leaving| leaving.packet != packet);
                    link.postponed.insert(packet, clock.steady.saturating_add(POSTPONED_FOR));
                }
                Ok(())
            }
            Frame::Cancelled(packet) => {
                self.inbox.remove(Key { sender: device, packet, route: Route::Local });
                Ok(())
            }
            Frame::CaughtUp => {
                link.has_caught_up = true;
                self.place_candidate(clock)
            }
            _ => Ok(()),
        }
    }

    /// A packet comes from this position.
    fn packet_starts(
        &mut self,
        device: DeviceId,
        packet: PacketId,
        age: u64,
        (position, length): (u64, u64),
        clock: Clock,
    ) -> Result<()> {
        let Some(link) = self.links.get_mut(&device) else { return Ok(()) };
        let max = if link.is_active {
            padded_len(MAX_LOCAL_LEN.saturating_add(4096)).unwrap_or(RELAY_MAX_PADDED_LEN)
        } else {
            MAX_SMALL
        };
        if length == 0 || length > max {
            return Err(navette_core::Error::TooLarge.into());
        }
        let max_count = match (link.is_active, length <= MAX_SMALL) {
            (true, false) => MAX_INCOMING,
            // Items that wait for an entry of the book must not keep it out.
            (true, true) => 2 * MAX_INCOMING,
            (false, _) => MAX_FROM_STRANGER + link.held.len(),
        };
        let key = Key { sender: device, packet, route: Route::Local };
        let started = if position == 0 {
            self.inbox.start(key, age, length, max_count, clock)?
        } else {
            self.inbox.go_on(key, age, (position, length), max_count, clock)?
        };
        match started {
            Start::Done => self.has_space(length),
            Start::TooMany => link.control.push_back(Frame::Postponed(packet)),
            Start::NoSpace => self.no_space(key, length),
        }
        Ok(())
    }

    /// The disk has room for a packet of this length.
    pub(super) fn has_space(&mut self, length: u64) {
        if self.refused_len.is_some_and(|refused| length >= refused) {
            self.refused_len = None;
            self.event(Event::SpaceAgain);
        }
    }

    /// Tells the other device that this packet is complete, but takes time to verify.
    pub(super) fn say_verifying(&mut self, key: Key, length: u64) {
        if let Some(link) = self.links.get_mut(&key.sender).filter(|_| key.route == Route::Local) {
            link.control.push_back(Frame::Have { packet: key.packet, position: length });
        }
    }

    /// Asks the other device to send this packet again later.
    pub(super) fn postpone(&mut self, key: Key) {
        if let Some(link) = self.links.get_mut(&key.sender).filter(|_| key.route == Route::Local) {
            link.control.push_back(Frame::Postponed(key.packet));
        }
    }

    /// The disk has no room for this packet: it comes again later.
    pub(super) fn no_space(&mut self, key: Key, length: u64) {
        self.refused_len = Some(self.refused_len.map_or(length, |other| other.min(length)));
        self.postpone(key);
        self.event(Event::NoSpace);
    }

    /// Confirms to this device that its packet does not have to come again.
    pub(super) fn say_taken(&mut self, device: DeviceId, packet: PacketId) {
        if let Some(link) = self.links.get_mut(&device) {
            link.control.push_back(Frame::Taken(packet));
        }
    }
}
