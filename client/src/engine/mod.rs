//! The synchronisation itself, without any network nor clock of its own (`docs/protocol.md` §4.7, §5 to §8): the app
//! gives it what happens, and it says what to send and what to show.
//!
//! Everything it must not forget is stored before it is confirmed to anyone.

mod inbox;
mod latest;
mod links;
mod network;
mod opening;
mod outbox;
mod preparing;
mod receiving;
mod sending;
mod session;
#[cfg(test)]
mod tests;
mod transfers;

use crate::membership::{Membership, next_renewal};
use crate::packets::{self, ItemPacket};
use crate::{Error, Result};
use inbox::{Inbox, Key, KnownHeads, Route};
use latest::CopiedAt;
use links::Link;
use navette_core::ack::Outcome as AckOutcome;
use navette_core::book::{Operation, Signer};
use navette_core::content::{Description, Kind};
use navette_core::id::{DeviceId, EntryId, ItemId};
use navette_core::item::MAX_RECIPIENTS;
use navette_core::message::Message;
use navette_core::packet::Packet;
use navette_core::padding::RELAY_MAX_PADDED_LEN;
use navette_core::pairing::{InviterEnd, InviterReady};
use navette_core::receiving::AcceptedItem;
use navette_core::recovery::RecoveryKeys;
use navette_core::relay_frame::{self, FromRelay};
use navette_core::relay_url::RelayUrl;
use navette_core::rng;
use outbox::{Content, Outbox, Outcome, Purpose, to_u64};
use session::{OrderEnd, Orders, Session};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::File;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use zeroize::Zeroizing;

pub use inbox::ReceivedFile;
pub use opening::LargeItem;
pub use preparing::{Preparation, Prepared};
pub use transfers::Transfer;

const HOUR: u64 = 3_600_000;
/// How long the relay keeps what only matters to connected devices: the others read the stored book when they connect.
const SHORT_LIFETIME: u64 = 5 * 60_000;
/// How long a [`Message`] makes sense.
const MESSAGE_LIFETIME: u64 = 60_000;
/// How many sent messages are remembered: their fate is not told.
const MAX_MESSAGES: usize = 1024;
/// How long to wait before replacing the group secret, when another device should do it.
const RENEWAL_DELAY: u64 = 60_000;
/// How long an item waits for the book of its sender.
const BOOK_WAIT: u64 = 10_000;
/// How many bytes of entries go in one packet.
const ENTRIES_LEN: usize = 512 * 1024;
/// The largest content sent by the relay (`docs/protocol.md` §14).
pub const MAX_CONTENT_LEN: u64 = 100 * 1024 * 1024;
/// The largest file sent directly. It is encrypted on the disk first.
pub const MAX_LOCAL_LEN: u64 = 4 * 1024 * 1024 * 1024;
/// The largest packet that is not an item.
const MAX_SMALL: u64 = 2 * 1024 * 1024;
/// The largest message.
const MAX_SMALL_ITEM: u64 = 8 * 1024 * 1024;

/// The time, as the platform gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    /// Unix time, in milliseconds. It can be wrong or jump.
    pub wall: u64,
    /// Milliseconds since any fixed moment. It never goes backwards and counts the time asleep.
    pub steady: u64,
}

/// What the app must do.
pub enum Output {
    /// Send this frame to the relay.
    Send(Vec<u8>),
    /// Close the direct connection to this device: it is not part of the network anymore.
    CloseLink(DeviceId),
    /// Something happened.
    Event(Event),
    /// Call [`LargeItem::run`] on another thread, then give it to [`Engine::opened`].
    Open(Box<LargeItem>),
}

/// Something to show, or to do outside.
#[derive(Clone, PartialEq, Eq)]
pub enum Event {
    /// The relay accepted this device, and the book is synchronised.
    Synchronised,
    /// The devices, their names or the settings may have changed.
    BookChanged,
    /// Other devices connected or left: see [`Engine::connected_devices`].
    ConnectedDevices,
    /// Put this on the clipboard.
    Clipboard {
        /// The item.
        item: ItemId,
        /// The device that sent it.
        sender: DeviceId,
        /// What it is.
        description: Description,
        /// The text or the image.
        content: Zeroizing<Vec<u8>>,
    },
    /// Another device says something.
    Message {
        /// The device that sent it.
        sender: DeviceId,
        /// When it was sent, on the steady clock: a message can overtake an older one.
        created_at: u64,
        /// The message.
        message: Message,
    },
    /// A file was received: save it, then call [`Engine::file_taken`].
    File(ReceivedFile),
    /// The relay has the item: this device can go offline.
    Stored(ItemId),
    /// A device received the item. `is_kept` is false if a later copy had already replaced it.
    Delivered {
        /// The item.
        item: ItemId,
        /// The device.
        device: DeviceId,
        /// It was used.
        is_kept: bool,
    },
    /// The person did not want the item on this device.
    Refused {
        /// The item.
        item: ItemId,
        /// The device.
        device: DeviceId,
    },
    /// The device will never get the item: it was removed, or this one was.
    Lost {
        /// The item.
        item: ItemId,
        /// The device.
        device: DeviceId,
    },
    /// An answer to a notification did not arrive in time, or could not be sent.
    ReplyLost,
    /// The item could not be sent in time.
    Failed(ItemId),
    /// The relay had the item, but at least one device did not come for it in time.
    Expired(ItemId),
    /// A copy did not reach a device that was away. Without a relay this is normal: there is nobody to tell.
    Missed(ItemId),
    /// A later copy replaced this one before it reached every device.
    Replaced(ItemId),
    /// The recovery key of the relay is not the one of this network: the person must check it.
    WrongGeneration,
    /// The relay has no more room for the book, or for more devices.
    RelayFull,
    /// The disk has no room for something that another device sends.
    NoSpace,
    /// The disk has room again.
    SpaceAgain,
}

impl std::fmt::Debug for Output {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Send(frame) => write!(f, "Send({} bytes)", frame.len()),
            Self::CloseLink(device) => write!(f, "CloseLink({device:?})"),
            Self::Event(event) => event.fmt(f),
            Self::Open(item) => item.fmt(f),
        }
    }
}

impl std::fmt::Debug for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Synchronised => f.write_str("Synchronised"),
            Self::BookChanged => f.write_str("BookChanged"),
            Self::ConnectedDevices => f.write_str("ConnectedDevices"),
            Self::Clipboard { item, sender, .. } => write!(f, "Clipboard({item:?}, {sender:?}, <redacted>)"),
            Self::File(file) => write!(f, "File({:?}, {:?}, <redacted>)", file.item, file.sender),
            Self::Message { sender, message, .. } => write!(f, "Message({sender:?}, {message:?})"),
            Self::Stored(item) => write!(f, "Stored({item:?})"),
            Self::Delivered { item, device, is_kept } => write!(f, "Delivered({item:?}, {device:?}, {is_kept})"),
            Self::Refused { item, device } => write!(f, "Refused({item:?}, {device:?})"),
            Self::Lost { item, device } => write!(f, "Lost({item:?}, {device:?})"),
            Self::ReplyLost => f.write_str("ReplyLost"),
            Self::Failed(item) => write!(f, "Failed({item:?})"),
            Self::Expired(item) => write!(f, "Expired({item:?})"),
            Self::Missed(item) => write!(f, "Missed({item:?})"),
            Self::Replaced(item) => write!(f, "Replaced({item:?})"),
            Self::WrongGeneration => f.write_str("WrongGeneration"),
            Self::RelayFull => f.write_str("RelayFull"),
            Self::NoSpace => f.write_str("NoSpace"),
            Self::SpaceAgain => f.write_str("SpaceAgain"),
        }
    }
}

/// What to send.
#[derive(Clone, Copy, Debug)]
pub enum Source<'a> {
    /// These bytes.
    Bytes(&'a [u8]),
    /// The content of this file.
    File(&'a Path),
}

/// The items made from one thing to send: one, unless it has more than 32 recipients.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sent {
    /// The items.
    pub items: Vec<ItemId>,
    /// The devices that cannot receive anything yet: they never connected, or not for a long time.
    pub unreachable: Vec<DeviceId>,
}

/// A copy received while the older ones may still arrive.
struct Candidate {
    received_at: u64,
    copied_at: CopiedAt,
    item: AcceptedItem,
    content: Zeroizing<Vec<u8>>,
}

/// The synchronisation of a device with its network.
pub struct Engine {
    membership: Membership,
    outbox: Outbox,
    inbox: Inbox,
    orders: Orders,
    session: Option<Session>,
    links: BTreeMap<DeviceId, Link>,
    /// How many times the stored book was read, in all the connections.
    synchronisations: u64,
    heads: KnownHeads,
    candidate: Option<Candidate>,
    /// The shortest packet that the disk had no room for.
    refused_len: Option<u64>,
    /// The last messages sent, and the last answers to notifications.
    messages: VecDeque<ItemId>,
    replies: VecDeque<ItemId>,
    /// It has stopped what must stop when this device is removed.
    was_removed: bool,
    /// When the clipboard last changed.
    clipboard_at: CopiedAt,
    /// When to replace a stale group secret, if nobody else did.
    renew_at: Option<u64>,
    /// Tells the items that are being opened to stop.
    is_stopped: Arc<AtomicBool>,
    output: VecDeque<Output>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").field("is_connected", &self.session.is_some()).finish_non_exhaustive()
    }
}

impl Engine {
    /// Starts from what is stored. `directory` belongs to the engine only.
    ///
    /// # Errors
    /// If the storage fails.
    pub fn new(membership: Membership, directory: &Path, clock: Clock) -> Result<Self> {
        let storage = membership.storage();
        let outbox = Outbox::load(storage, directory.join("outgoing"))?;
        let inbox = Inbox::load(storage, directory.join("incoming"), directory.join("received"))?;
        let orders = Orders::load(storage)?;
        let replies = outbox.replies().collect();
        let mut engine = Self {
            membership,
            replies,
            was_removed: false,
            outbox,
            inbox,
            orders,
            session: None,
            links: BTreeMap::new(),
            synchronisations: 0,
            heads: KnownHeads::default(),
            candidate: None,
            refused_len: None,
            messages: VecDeque::new(),
            clipboard_at: CopiedAt::NEVER,
            renew_at: None,
            is_stopped: Arc::default(),
            output: VecDeque::new(),
        };
        engine.membership.renew_receive_keys(clock.wall)?;
        Ok(engine)
    }

    /// What is known of the network.
    #[must_use]
    pub fn membership(&self) -> &Membership {
        &self.membership
    }

    /// The relay to connect to, if the network has one.
    #[must_use]
    pub fn relay(&self) -> Option<&RelayUrl> {
        self.membership.book().state().relay().map(|relay| &relay.url)
    }

    /// Whether the relay has accepted this device.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.session.is_some()
    }

    /// The other devices of the network that are connected now, directly or to the relay, as it says.
    #[must_use]
    pub fn connected_devices(&self) -> Vec<DeviceId> {
        let connected = self.session.iter().flat_map(|session| &session.connected).copied();
        let all: BTreeSet<_> = connected.chain(self.linked_devices()).collect();
        let is_active = |device: &DeviceId| self.membership.book().active_device(*device).is_ok();
        if self.is_removed() { Vec::new() } else { all.into_iter().filter(is_active).collect() }
    }

    /// The devices that did not confirm this item yet, while it is followed.
    #[must_use]
    pub fn awaited(&self, item: ItemId) -> Vec<DeviceId> {
        self.outbox.awaited(item)
    }

    /// Whether the relay has every change made on this device: nothing is lost by leaving it.
    pub(crate) fn is_settled(&self) -> bool {
        self.session.as_ref().is_some_and(Session::is_settled) && self.outbox.is_settled()
    }

    /// The next thing to do, in order.
    pub fn next_output(&mut self) -> Option<Output> {
        self.output.pop_front()
    }

    /// The files received that [`Self::file_taken`] was not called for.
    #[must_use]
    pub fn files(&self) -> &[ReceivedFile] {
        self.inbox.files()
    }

    /// The app has saved a received file: its content is erased here.
    ///
    /// # Errors
    /// If the storage fails.
    pub fn file_taken(&mut self, item: ItemId) -> Result<()> {
        self.inbox.remove_file(self.membership.storage(), item)
    }

    fn event(&mut self, event: Event) {
        let item = match &event {
            Event::Stored(item)
            | Event::Failed(item)
            | Event::Expired(item)
            | Event::Missed(item)
            | Event::Delivered { item, .. }
            | Event::Refused { item, .. }
            | Event::Lost { item, .. } => Some(item),
            _ => None,
        };
        if item.is_some_and(|item| self.messages.contains(item)) {
            return;
        }
        let is_lost = !matches!(event, Event::Stored(_) | Event::Delivered { .. });
        if let Some(position) = self.replies.iter().position(|reply| is_lost && Some(reply) == item) {
            // It is told once.
            self.replies.remove(position);
            return self.output.push_back(Output::Event(Event::ReplyLost));
        }
        self.output.push_back(Output::Event(event));
    }

    fn send(&mut self, frame: Vec<u8>) {
        if self.session.is_some() {
            self.output.push_back(Output::Send(frame));
        }
    }

    fn own_id(&self) -> DeviceId {
        self.membership.keys().device_id()
    }

    /// Does what depends on time. To be called when [`Self::next_time`] comes, or after the device was asleep.
    ///
    /// # Errors
    /// If the storage fails.
    pub fn tick(&mut self, clock: Clock) -> Result<()> {
        if self.membership.renew_receive_keys(clock.wall)? {
            let announcements = self.membership.own_announcements()?;
            self.send(relay_frame::store_announcements(&announcements));
            self.send_packet(&Packet::Announcements(announcements), &self.others(), SHORT_LIFETIME, clock)?;
        }
        self.inbox.forget_stalled(clock);
        for key in self.inbox.wanted_again(clock) {
            self.send(relay_frame::request_part(key.sender, key.packet, 0));
        }
        self.open_waiting(clock)?;
        self.settle(clock)?;
        self.flush(clock)
    }

    /// Whether the devices only talk directly.
    fn is_local_only(&self) -> bool {
        self.relay().is_none()
    }

    /// When to call [`Self::tick`] at the latest, on the steady clock.
    #[must_use]
    pub fn next_time(&self, clock: Clock) -> u64 {
        let renewal = clock.steady.saturating_add(next_renewal(clock.wall).saturating_sub(clock.wall));
        let times = [self.outbox.next_time(clock), self.inbox.next_time(), self.renew_at, self.next_link_time(clock)];
        let times = times.into_iter().chain([self.candidate_time(clock)]);
        times.flatten().fold(renewal, u64::min)
    }

    /// The connection to the relay is closed.
    pub fn disconnected(&mut self) {
        self.session = None;
        self.renew_at = None;
        self.outbox.disconnected();
        self.forget_passing();
        // Frames that were not sent make no sense on another connection.
        self.output.retain(|output| !matches!(output, Output::Send(_)));
    }

    /// Receives a frame of the relay.
    ///
    /// # Errors
    /// If the relay does not respect the protocol, or if the storage fails: the connection must be closed.
    pub fn receive(&mut self, frame: &[u8], clock: Clock) -> Result<()> {
        let frame = FromRelay::decode(frame)?;
        if let FromRelay::Challenge(challenge) = &frame {
            let url = self.relay().ok_or(navette_core::Error::NotAllowed)?;
            let answer = relay_frame::authenticate(&mut rng::system_rng()?, url, challenge, self.membership.keys());
            self.output.push_back(Output::Send(answer));
            return Ok(());
        }
        if let FromRelay::Welcome { sequence, generation } = frame {
            return self.connected(sequence, generation, clock);
        }
        let Some(session) = &mut self.session else { return Err(navette_core::Error::NotAllowed.into()) };
        match frame {
            FromRelay::OrderAccepted(sequence) => {
                if let OrderEnd::Done(device, is_allowed) = session.order_accepted(sequence) {
                    self.orders.confirm(self.membership.storage(), device, is_allowed, sequence)?;
                }
                self.settle(clock)
            }
            FromRelay::OrderRefused { sequence, is_full } => {
                if session.order_refused(sequence, is_full) == OrderEnd::Full {
                    self.event(Event::RelayFull);
                }
                self.settle(clock)
            }
            FromRelay::EntriesStored(count) => {
                if session.entries_stored(count) {
                    self.event(Event::RelayFull);
                }
                Ok(())
            }
            FromRelay::Entries { entries, is_last } => match session.entries(entries, is_last)? {
                Some(all) => self.synchronised(&all, clock),
                None => Ok(()),
            },
            FromRelay::Announcements(announcements) => self.membership.receive_announcements(announcements),
            FromRelay::Part(part) => self.receive_part(&part, clock),
            FromRelay::CaughtUp => {
                session.caught_up = true;
                self.place_candidate(clock)
            }
            FromRelay::Connected(devices) => {
                if session.connected != devices {
                    session.connected = devices;
                    self.event(Event::ConnectedDevices);
                }
                Ok(())
            }
            FromRelay::Stored { packet_id, parts, skipped } => {
                let outcome = self.outbox.stored(packet_id, parts, &skipped, clock);
                self.sent(outcome, clock)
            }
            FromRelay::Refused { packet_id, reason } => {
                let outcome = self.outbox.refused(packet_id, reason, clock);
                self.sent(outcome, clock)
            }
            FromRelay::Challenge(_) | FromRelay::Welcome { .. } | FromRelay::Pairing(_) => {
                Err(navette_core::Error::InvalidContent.into())
            }
        }
    }

    fn connected(&mut self, sequence: u64, generation: u64, clock: Clock) -> Result<()> {
        self.membership.renew_receive_keys(clock.wall)?;
        let relay = self.relay().ok_or(navette_core::Error::NotAllowed)?.clone();
        self.orders.connected(&relay, generation, sequence);
        let mut session = Session::new(relay, sequence);
        let fetch = session.fetch();
        self.session = Some(session);
        let known = self.membership.book().state().recovery().map(|recovery| recovery.generation);
        if known.is_some_and(|known| known != generation) {
            self.event(Event::WrongGeneration);
        }
        // Its own keys first: the others may be waiting for them.
        self.send(relay_frame::store_announcements(&self.membership.own_announcements()?));
        self.send(relay_frame::fetch_announcements());
        if let Some(fetch) = fetch {
            self.send(fetch);
        }
        Ok(())
    }

    /// The stored book has been read entirely.
    fn synchronised(&mut self, entries: &[(EntryId, Vec<u8>)], clock: Clock) -> Result<()> {
        let Some(session) = &mut self.session else { return Ok(()) };
        let has_changed = session::read_entries(&mut self.membership, session, entries)?;
        let is_first = session.synchronisations == 1;
        self.synchronisations = self.synchronisations.saturating_add(1);
        let fetch = if session.takes_fetch_again() { session.fetch() } else { None };
        if let Some(fetch) = fetch {
            self.send(fetch);
        }
        if has_changed {
            self.event(Event::BookChanged);
        }
        if is_first {
            // Those that are connected already do not know the keys of this device, and the relay may hide entries.
            let keys = Packet::Announcements(self.membership.own_announcements()?);
            let heads = Packet::BookSync(self.membership.book().heads());
            for packet in [keys, heads] {
                self.send_packet(&packet, &self.others(), SHORT_LIFETIME, clock)?;
            }
            self.event(Event::Synchronised);
        }
        self.open_waiting(clock)?;
        self.settle(clock)
    }

    /// Reads the stored book again.
    fn fetch_book(&mut self) {
        if let Some(fetch) = self.session.as_mut().and_then(Session::fetch) {
            self.send(fetch);
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}
