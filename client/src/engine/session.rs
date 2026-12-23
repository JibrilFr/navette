//! The connection to the relay: the book it stores, the devices it allows (`docs/protocol.md` §8.3 to §8.5).

use crate::Result;
use crate::membership::Membership;
use crate::storage::Storage;
use navette_core::book::{Entry, GroupSecrets, State};
use navette_core::cbor::{Reader, Writer};
use navette_core::device::DeviceRecord;
use navette_core::id::{DeviceId, EntryId};
use navette_core::relay_frame::{self, MAX_ENTRIES_LEN, Order};
use navette_core::rng;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

const ORDERS: &str = "relay-orders";
/// Room for the heads of the entries in a frame.
const ENTRY_OVERHEAD: usize = 64;
const MAX_ENTRIES: usize = 4_096;

/// How an entry is stored: sealed with a group secret, or not sealed.
type Version = Option<EntryId>;

/// The devices that the relay is known to allow or refuse. This is kept, to send each order only once.
#[derive(Debug, Default)]
pub(super) struct Orders {
    generation: u64,
    confirmed: BTreeMap<DeviceId, bool>,
}

impl Orders {
    pub(super) fn load(storage: &Storage) -> Result<Self> {
        let Some(stored) = storage.read(ORDERS)? else { return Ok(Self::default()) };
        let mut reader = Reader::new(&stored);
        reader.array_of(2)?;
        let generation = reader.uint()?;
        let mut confirmed = BTreeMap::new();
        for _ in 0..reader.array()? {
            reader.array_of(2)?;
            confirmed.insert(DeviceId(reader.fixed()?), reader.uint()? == 1);
        }
        Ok(Self { generation, confirmed })
    }

    fn save(&self, storage: &Storage) -> Result<()> {
        let mut writer = Writer::new();
        writer.array(2).uint(self.generation).array(self.confirmed.len());
        for (device, is_allowed) in &self.confirmed {
            writer.array(2).bytes(device.as_bytes()).uint(u64::from(*is_allowed));
        }
        storage.write(ORDERS, &writer.into_bytes())
    }

    /// A recovery replaces the whole list.
    pub(super) fn check_generation(&mut self, generation: u64) {
        if self.generation != generation {
            *self = Self { generation, confirmed: BTreeMap::new() };
        }
    }

    pub(super) fn confirm(&mut self, storage: &Storage, device: DeviceId, is_allowed: bool) -> Result<()> {
        self.confirmed.insert(device, is_allowed);
        self.save(storage)
    }

    /// The next order to send, if the relay does not follow the book.
    fn next(&self, state: &State, own: DeviceId) -> Option<(DeviceId, Order)> {
        // Paused devices must still be able to settle the conflict.
        let active = state.active().map(|device| device.identity());
        let allowed = active.chain(state.paused().map(DeviceRecord::identity));
        let mut allow = allowed.map(|key| (key.device_id(), Order::Allow(key), true));
        let mut revoke = state.removed().map(|device| (device, Order::Revoke(device), false));
        let is_missing = |(device, _, is_allowed): &(DeviceId, Order, bool)| {
            *device != own && self.confirmed.get(device) != Some(is_allowed)
        };
        // Revocations first: they protect, and they make room.
        let next = revoke.find(is_missing).or_else(|| allow.find(is_missing));
        next.map(|(device, order, _)| (device, order))
    }
}

/// What is known of the relay during a connection.
#[expect(clippy::struct_excessive_bools, reason = "each one is a separate fact about the connection")]
#[derive(Debug)]
pub(super) struct Session {
    /// The sequence of its last order.
    sequence: u64,
    /// The versions it has of each entry.
    stored: HashMap<EntryId, BTreeSet<Version>>,
    /// The entries of the frames that are not confirmed.
    storing: VecDeque<Vec<(EntryId, Version)>>,
    /// The order that is not confirmed.
    order: Option<(DeviceId, bool)>,
    /// Orders are not sent anymore: the list is full, or something is wrong.
    pub(super) no_more_orders: bool,
    refused_orders: u32,
    /// The relay has no more room for the book.
    is_full: bool,
    /// The entries received so far, if they were asked for.
    fetched: Option<Vec<(EntryId, Vec<u8>)>>,
    /// They must be asked for again.
    fetch_again: bool,
    /// How many times the book was read entirely during this connection.
    pub(super) synchronisations: u64,
    /// The waiting packets have all been sent.
    pub(super) caught_up: bool,
}

/// How an order ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum OrderEnd {
    Done(DeviceId, bool),
    Full,
    Nothing,
}

impl Session {
    pub(super) fn new(sequence: u64) -> Self {
        Self {
            sequence,
            stored: HashMap::new(),
            storing: VecDeque::new(),
            order: None,
            no_more_orders: false,
            refused_orders: 0,
            is_full: false,
            fetched: None,
            fetch_again: false,
            synchronisations: 0,
            caught_up: false,
        }
    }

    /// Asks for the whole book. Returns the frame to send, if it is not on its way already.
    pub(super) fn fetch(&mut self) -> Option<Vec<u8>> {
        if self.fetched.is_some() {
            self.fetch_again = true;
            return None;
        }
        self.fetched = Some(Vec::new());
        Some(relay_frame::fetch_entries())
    }

    /// How many times the book will be read before it includes everything the relay has now.
    pub(super) fn remaining_synchronisations(&self) -> u64 {
        if self.fetch_again { 2 } else { 1 }
    }

    /// Receives some entries of the relay. Returns them all once they are there.
    pub(super) fn entries(
        &mut self,
        entries: Vec<(EntryId, Vec<u8>)>,
        is_last: bool,
    ) -> Option<Vec<(EntryId, Vec<u8>)>> {
        let fetched = self.fetched.as_mut()?;
        fetched.extend(entries);
        if !is_last {
            return None;
        }
        self.synchronisations += 1;
        self.fetched.take()
    }

    pub(super) fn takes_fetch_again(&mut self) -> bool {
        std::mem::take(&mut self.fetch_again)
    }

    pub(super) fn has(&mut self, entry: EntryId, version: Version) {
        self.stored.entry(entry).or_default().insert(version);
    }

    /// The frames that store what the relay lacks: every entry, sealed with the current secret or not sealed at all.
    pub(super) fn store_missing(&mut self, membership: &Membership) -> Result<Vec<Vec<u8>>> {
        let (book, secrets) = (membership.book(), membership.secrets());
        if self.is_full || book.state().is_frozen() || book.state().needs_new_group_secret() {
            return Ok(Vec::new());
        }
        let Some((current, _)) = secrets.current(book.state()) else { return Ok(Vec::new()) };
        let mut frames = Vec::new();
        let mut batch: Vec<(EntryId, Vec<u8>)> = Vec::new();
        let mut versions = Vec::new();
        let mut length = 0;
        let mut rng = rng::system_rng()?;
        for entry in book.entries() {
            let version = if entry.travels_in_clear() { None } else { Some(current) };
            let is_there = self.stored.get(&entry.id()).is_some_and(|versions| versions.contains(&version))
                || self.storing.iter().flatten().any(|stored| *stored == (entry.id(), version));
            if is_there {
                continue;
            }
            let bytes =
                if version.is_none() { entry.encoded().to_vec() } else { secrets.seal_entry(&mut rng, book, entry)? };
            if length + bytes.len() + ENTRY_OVERHEAD > MAX_ENTRIES_LEN || batch.len() >= MAX_ENTRIES {
                frames.push(relay_frame::store_entries(&batch));
                self.storing.push_back(std::mem::take(&mut versions));
                batch.clear();
                length = 0;
            }
            length += bytes.len() + ENTRY_OVERHEAD;
            versions.push((entry.id(), version));
            batch.push((entry.id(), bytes));
        }
        if !batch.is_empty() {
            frames.push(relay_frame::store_entries(&batch));
            self.storing.push_back(versions);
        }
        Ok(frames)
    }

    /// The relay stored the first `count` entries of a frame. Returns whether it has become full.
    pub(super) fn entries_stored(&mut self, count: u64) -> bool {
        let Some(batch) = self.storing.pop_front() else { return false };
        let count = usize::try_from(count).unwrap_or(usize::MAX);
        let is_full = count < batch.len() && !std::mem::replace(&mut self.is_full, count < batch.len());
        for (entry, version) in batch.into_iter().take(count) {
            self.has(entry, version);
        }
        is_full
    }

    /// The next order to send, if any.
    pub(super) fn next_order(&mut self, orders: &Orders, membership: &Membership) -> Option<Vec<u8>> {
        let (book, keys) = (membership.book(), membership.keys());
        let relay = book.state().relay()?;
        if self.order.is_some() || self.no_more_orders || book.active_device(keys.device_id()).is_err() {
            return None;
        }
        let (device, order) = orders.next(book.state(), keys.device_id())?;
        self.order = Some((device, matches!(order, Order::Allow(_))));
        Some(relay_frame::order(&relay.url, book.network_id(), self.sequence + 1, order, keys))
    }

    pub(super) fn order_accepted(&mut self, sequence: u64) -> OrderEnd {
        self.sequence = sequence;
        self.order.take().map_or(OrderEnd::Nothing, |(device, is_allowed)| OrderEnd::Done(device, is_allowed))
    }

    pub(super) fn order_refused(&mut self, sequence: u64, is_full: bool) -> OrderEnd {
        self.sequence = sequence;
        self.order = None;
        self.refused_orders += 1;
        // Another device can send orders at the same moment, but not for ever.
        self.no_more_orders = is_full || self.refused_orders > 100;
        if is_full { OrderEnd::Full } else { OrderEnd::Nothing }
    }
}

/// Reads entries stored on the relay, in any order: learning a secret from one can make others readable. Returns
/// whether the book changed.
pub(super) fn read_entries(
    membership: &mut Membership,
    session: &mut Session,
    fetched: &[(EntryId, Vec<u8>)],
) -> Result<bool> {
    let mut left: Vec<&(EntryId, Vec<u8>)> = Vec::new();
    let mut clear = Vec::new();
    for stored in fetched {
        match GroupSecrets::sealed_with(&stored.1) {
            Some(_) => left.push(stored),
            // A version that is not the entry it claims to be is ignored: any device can store anything.
            None => clear.extend(Entry::decode(&stored.1).ok().filter(|entry| entry.id() == stored.0)),
        }
    }
    for entry in &clear {
        session.has(entry.id(), None);
    }
    let mut has_changed = membership.receive_entries(clear)?;
    loop {
        let network = membership.book().network_id();
        let secrets = membership.reading_secrets();
        let mut opened = Vec::new();
        left.retain(|(id, bytes)| match secrets.open_entry(network, bytes) {
            Ok(entry) if entry.id() == *id => {
                session.has(*id, GroupSecrets::sealed_with(bytes));
                opened.push(entry);
                false
            }
            // Its secret may come from another entry.
            _ => true,
        });
        if opened.is_empty() {
            return Ok(has_changed);
        }
        has_changed |= membership.receive_entries(opened)?;
    }
}
