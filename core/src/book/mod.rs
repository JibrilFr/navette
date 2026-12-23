//! The device book (`docs/protocol.md` §4): which devices belong to the network.
//!
//! It is a log of signed entries. Each device adds its own, they are exchanged in any order, and every device that knows
//! the same entries computes the same [`State`].

#[cfg(test)]
mod attacks;
mod change;
mod entry;
mod graph;
mod labels;
mod operation;
mod secret;
#[cfg(test)]
mod settling;
mod state;
#[cfg(test)]
mod tests;

pub use change::{Restart, Signer};
pub use entry::{Author, Entry, MAX_ENTRY_LEN};
pub use operation::{Genesis, MAX_DEVICES, Operation, Relay, Reset, Rules, SealedGroupSecret, WrappedSecret};
pub use secret::{GroupSecret, GroupSecrets};
pub use state::{ActiveDevice, Conflict, MoveOffer, Recovery, State};

use crate::device::{DeviceKeys, DeviceRecord};
use crate::id::{BookHead, DeviceId, EntryId, NetworkId};
use crate::recovery::{RecoveryKeys, RecoveryPublicKeys};
use crate::sign::IdentityPublicKey;
use crate::{Error, Result, SUITE_1};
use entry::Body;
use graph::{Graph, Node};
use rand_core::CryptoRng;
use std::collections::VecDeque;

/// How many entries may wait for their parents, and how many bytes. More only come from a faulty or hostile device: the
/// oldest ones make room, and are asked again at the next synchronisation if they were real.
const MAX_WAITING: usize = 1_024;
const MAX_WAITING_LEN: usize = 4 * 1024 * 1024;

/// What became of an entry given to [`Book::insert`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inserted {
    /// It is in the book now, maybe with others that were waiting for it.
    Added,
    /// It was already known.
    Known,
    /// It waits for its parents.
    Waiting,
}

/// The device book of one network.
#[derive(Clone, Debug)]
pub struct Book {
    network_id: NetworkId,
    graph: Graph,
    waiting: VecDeque<Entry>,
    state: State,
}

impl Book {
    /// Creates a network with its first device. With a recovery key, the network can have a relay.
    ///
    /// # Errors
    /// If the name is not valid, or if encryption fails.
    pub fn create(
        rng: &mut impl CryptoRng,
        keys: &DeviceKeys,
        device: DeviceRecord,
        recovery: Option<&RecoveryKeys>,
        now: u64,
    ) -> Result<(Self, GroupSecrets)> {
        if device.device_id() != keys.device_id() || device.name().is_none() {
            return Err(Error::WrongDevice);
        }
        let recovery = recovery.map(RecoveryKeys::public);
        let body = Body {
            network_id: None,
            parents: Vec::new(),
            author: Author::Device(keys.device_id()),
            lamport: 0,
            created_at: now,
            operation: Operation::Genesis(Genesis { recovery, minimum_suite: SUITE_1, device }),
        };
        let mut book = Self::open(Entry::sign(body, keys.identity()))?;
        let mut secrets = GroupSecrets::new();
        secrets.insert(book.genesis_id()?, GroupSecret::generate(rng));
        // The recovery key does not know the first secret.
        if book.state.needs_new_group_secret() {
            book.renew_group_secret(rng, &mut secrets, Signer::Device(keys), now)?;
        }
        Ok((book, secrets))
    }

    /// Starts from a genesis entry received from another device.
    ///
    /// # Errors
    /// If it is not a genesis entry, or not signed by its device.
    pub fn open(genesis: Entry) -> Result<Self> {
        let Operation::Genesis(content) = genesis.operation() else {
            return Err(Error::InvalidEntry("not the beginning of a book"));
        };
        genesis.verify(content.device.identity())?;
        let network_id = entry::network_id(genesis.id());
        let mut graph = Graph::default();
        let node = graph.place(genesis).ok_or(Error::InvalidEntry("not the beginning of a book"))?;
        graph.push(node);
        let state = state::compute(graph.nodes());
        Ok(Self { network_id, graph, waiting: VecDeque::new(), state })
    }

    /// Reads a whole book, whose entries come in any order. All of them must be valid.
    ///
    /// # Errors
    /// If there is not exactly one beginning, or if an entry is not valid.
    pub fn from_entries(entries: &[Entry]) -> Result<Self> {
        let is_genesis = |entry: &&Entry| matches!(entry.operation(), Operation::Genesis(_));
        let genesis = entries.iter().find(is_genesis).ok_or(Error::InvalidEntry("a book without beginning"))?;
        let mut book = Self::open(genesis.clone())?;
        book.insert_all(entries.iter().cloned())?;
        if book.waiting.is_empty() { Ok(book) } else { Err(Error::InvalidEntry("an entry without its parents")) }
    }

    /// The identifier of the network.
    #[must_use]
    pub fn network_id(&self) -> NetworkId {
        self.network_id
    }

    /// What the book says now.
    #[must_use]
    pub fn state(&self) -> &State {
        &self.state
    }

    /// Returns a device if it belongs to the network now.
    ///
    /// # Errors
    /// If it is unknown, removed or paused, or if the network is frozen.
    pub fn active_device(&self, device: DeviceId) -> Result<&ActiveDevice> {
        self.state.active_device(device).ok_or(Error::NotActive)
    }

    /// Every entry, parents first.
    pub fn entries(&self) -> impl ExactSizeIterator<Item = &Entry> {
        self.graph.nodes().iter().map(|node| &node.entry)
    }

    /// When another device, or the recovery key, last removed this one, according to its clock.
    #[must_use]
    pub fn removed_at(&self, device: DeviceId) -> Option<u64> {
        let removals = self.entries().filter(|entry| {
            matches!(entry.operation(), Operation::Remove(target) if *target == device)
                && entry.author() != Author::Device(device)
        });
        removals.map(Entry::created_at).max()
    }

    /// Returns an entry of the book.
    #[must_use]
    pub fn entry(&self, id: EntryId) -> Option<&Entry> {
        self.graph.get(id).map(|node| &node.entry)
    }

    /// The latest entries, sorted: enough to tell another device what this one knows.
    #[must_use]
    pub fn heads(&self) -> Vec<EntryId> {
        self.graph.heads()
    }

    /// The fingerprint of what this device knows of the book.
    #[must_use]
    pub fn head(&self) -> BookHead {
        entry::book_head(&self.graph.heads())
    }

    /// The entries that a device with these heads does not have, parents first. Heads unknown here are ignored.
    #[must_use]
    pub fn missing_for(&self, heads: &[EntryId]) -> Vec<&Entry> {
        let known: Vec<&Node> = heads.iter().filter_map(|head| self.graph.get(*head)).collect();
        let is_known = |node: &Node| known.iter().any(|head| head.entry.id() == node.entry.id() || node.precedes(head));
        self.graph.nodes().iter().filter(|node| !is_known(node)).map(|node| &node.entry).collect()
    }

    /// What a device that was removed needs to know it: the entries by which others removed it and those that precede
    /// them, parents first, without what a device with these heads already has.
    #[must_use]
    pub fn removals_for(&self, device: DeviceId, heads: &[EntryId]) -> Vec<&Entry> {
        let is_removal = |node: &&Node| {
            matches!(node.entry.operation(), Operation::Remove(target) if *target == device)
                && node.entry.author() != Author::Device(device)
        };
        let removals: Vec<&Node> = self.graph.nodes().iter().filter(is_removal).collect();
        let is_needed = |id: EntryId| {
            let node = self.graph.get(id);
            node.is_some_and(|node| removals.iter().any(|removal| removal.entry.id() == id || node.precedes(removal)))
        };
        self.missing_for(heads).into_iter().filter(|entry| is_needed(entry.id())).collect()
    }

    /// Verifies an entry (§4.3) and adds it to the book.
    ///
    /// # Errors
    /// If the entry must be dropped.
    pub fn insert(&mut self, entry: Entry) -> Result<Inserted> {
        let inserted = self.insert_one(entry)?;
        if inserted == Inserted::Added {
            self.state = state::compute(self.graph.nodes());
        }
        Ok(inserted)
    }

    /// Adds many entries, and computes the state only once.
    ///
    /// # Errors
    /// The first error, if some entries must be dropped. All the others are in the book anyway.
    pub fn insert_all(&mut self, entries: impl IntoIterator<Item = Entry>) -> Result<()> {
        let mut result = Ok(());
        for entry in entries {
            result = result.and(self.insert_one(entry).map(|_| ()));
        }
        self.state = state::compute(self.graph.nodes());
        result
    }

    fn insert_one(&mut self, entry: Entry) -> Result<Inserted> {
        let id = entry.id();
        if self.graph.get(id).is_some() || self.waiting.iter().any(|waiting| waiting.id() == id) {
            return Ok(Inserted::Known);
        }
        if entry.body.network_id != Some(self.network_id) {
            return Err(Error::WrongNetwork);
        }
        if entry.body.parents.iter().any(|parent| self.graph.get(*parent).is_none()) {
            self.waiting.push_back(entry);
            let is_too_much = |waiting: &VecDeque<Entry>| {
                let bytes: usize = waiting.iter().map(|entry| entry.encoded().len()).sum();
                waiting.len() > MAX_WAITING || bytes > MAX_WAITING_LEN
            };
            while is_too_much(&self.waiting) {
                self.waiting.pop_front();
            }
            return Ok(Inserted::Waiting);
        }
        self.add(entry)?;
        self.add_waiting();
        Ok(Inserted::Added)
    }

    /// Adds the waiting entries whose parents have arrived. The invalid ones are dropped.
    fn add_waiting(&mut self) {
        loop {
            let is_ready = |entry: &&Entry| entry.body.parents.iter().all(|parent| self.graph.get(*parent).is_some());
            let Some(position) = self.waiting.iter().position(|entry| is_ready(&entry)) else { return };
            if let Some(entry) = self.waiting.remove(position) {
                // An entry that breaks a rule is dropped, and nothing else depends on it.
                drop(self.add(entry));
            }
        }
    }

    fn add(&mut self, entry: Entry) -> Result<()> {
        let mut node = self.graph.place(entry).ok_or(Error::InvalidEntry("unknown parent"))?;
        let lamports = node.entry.body.parents.iter().filter_map(|parent| self.graph.get(*parent));
        let highest = lamports.map(|parent| parent.entry.body.lamport).max().unwrap_or_default();
        if Some(node.entry.body.lamport) != highest.checked_add(1) {
            return Err(Error::InvalidEntry("wrong lamport number"));
        }
        self.check_author(&node)?;
        if let Operation::Move(entries) = node.entry.operation() {
            node.offer = Self::from_entries(entries).ok().map(|book| Box::new(book.state));
        }
        self.graph.push(node);
        Ok(())
    }

    /// Verifies the signature with a key found among the ancestors, so that the result never depends on what else is
    /// known.
    fn check_author(&self, node: &Node) -> Result<()> {
        let ancestors = || self.graph.nodes().iter().filter(|other| other.precedes(node)).map(|other| &other.entry);
        match node.entry.author() {
            Author::Device(device) => {
                if matches!(node.entry.operation(), Operation::Reset(_)) {
                    return Err(Error::InvalidEntry("a reset without the recovery key"));
                }
                let keys = ancestors().filter_map(|entry| {
                    let record = entry.operation().listed_devices().iter().find(|record| record.device_id() == device);
                    record.map(|record| (entry.order(), record.identity()))
                });
                let (_, key) = keys.max_by_key(|(order, _)| *order).ok_or(Error::InvalidEntry("unknown author"))?;
                node.entry.verify(key)
            }
            Author::Recovery => {
                if matches!(node.entry.operation(), Operation::Move(_)) {
                    return Err(Error::InvalidEntry("a move in a network with a recovery key"));
                }
                let (generation, keys) = recovery_among(ancestors())?;
                if let Operation::Reset(reset) = node.entry.operation() {
                    let is_same = reset.generation == generation && reset.recovery == keys;
                    if !is_same && Some(reset.generation) != generation.checked_add(1) {
                        return Err(Error::InvalidEntry("wrong recovery generation"));
                    }
                }
                node.entry.verify(IdentityPublicKey::from_bytes(&keys.sign)?)
            }
        }
    }

    fn genesis_id(&self) -> Result<EntryId> {
        self.entries().next().map(Entry::id).ok_or(Error::InvalidEntry("an empty book"))
    }
}

/// The recovery key known among some entries: that of the highest generation, which must be unique.
fn recovery_among<'a>(entries: impl Iterator<Item = &'a Entry>) -> Result<(u64, RecoveryPublicKeys)> {
    let mut found: Option<(u64, RecoveryPublicKeys)> = None;
    let mut is_ambiguous = false;
    for entry in entries {
        let (generation, keys) = match entry.operation() {
            Operation::Genesis(Genesis { recovery: Some(keys), .. }) => (0, *keys),
            Operation::Reset(reset) => (reset.generation, reset.recovery),
            _ => continue,
        };
        match found {
            Some((highest, _)) if generation < highest => {}
            Some((highest, known)) if generation == highest => is_ambiguous |= known != keys,
            _ => {
                found = Some((generation, keys));
                is_ambiguous = false;
            }
        }
    }
    match found {
        Some(found) if !is_ambiguous => Ok(found),
        Some(_) => Err(Error::Frozen),
        None => Err(Error::InvalidEntry("a network without recovery key")),
    }
}
