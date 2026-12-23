//! What the device book says once every entry is taken into account (`docs/protocol.md` §4.5).

use super::entry::Author;
use super::graph::Node;
use super::labels::{Label, label, removed_device};
use super::operation::{Genesis, Operation, Relay, Reset, Rules};
use crate::device::DeviceRecord;
use crate::id::{DeviceId, EntryId};
use crate::is_defined_suite;
use crate::recovery::RecoveryPublicKeys;
use std::collections::{BTreeMap, BTreeSet};

/// A device that belongs to the network now. It can only come from a [`State`]: having one proves that the device was
/// active in the device book.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveDevice {
    record: DeviceRecord,
}

impl std::ops::Deref for ActiveDevice {
    type Target = DeviceRecord;

    fn deref(&self) -> &DeviceRecord {
        &self.record
    }
}

/// The recovery key of the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recovery {
    /// How many times it was replaced.
    pub generation: u64,
    /// Its public keys.
    pub keys: RecoveryPublicKeys,
}

/// Two devices contradict each other: both are paused until a third one, or the recovery key, removes one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Conflict {
    /// The device that made the removal.
    pub author: DeviceId,
    /// The device it wants to remove.
    pub target: DeviceId,
}

/// The entry that offers to move to another network (§11.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoveOffer {
    /// The entry that carries the new book.
    pub entry: EntryId,
    /// The device that made it.
    pub author: DeviceId,
}

/// The state of the network according to the device book.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    frozen: bool,
    active: BTreeMap<DeviceId, ActiveDevice>,
    paused: BTreeMap<DeviceId, DeviceRecord>,
    removed: BTreeMap<DeviceId, DeviceRecord>,
    unrelated: BTreeMap<DeviceId, DeviceRecord>,
    conflicts: BTreeSet<Conflict>,
    rules: Rules,
    relay: Option<Relay>,
    minimum_suite: u64,
    recovery: Option<Recovery>,
    group_secret: Option<EntryId>,
    group_secret_is_stale: bool,
    move_offer: Option<MoveOffer>,
    needs_update: bool,
}

impl State {
    /// Tells whether the recovery key was misused. Nothing may be sent nor accepted anymore: the network must be
    /// started over.
    #[must_use]
    pub fn is_frozen(&self) -> bool {
        self.frozen
    }

    /// The devices that belong to the network now.
    pub fn active(&self) -> impl ExactSizeIterator<Item = &ActiveDevice> {
        self.active.values()
    }

    /// Returns a device if it belongs to the network now.
    #[must_use]
    pub fn active_device(&self, device: DeviceId) -> Option<&ActiveDevice> {
        self.active.get(&device)
    }

    /// The devices set aside because of a [`Conflict`]. They receive nothing.
    pub fn paused(&self) -> impl ExactSizeIterator<Item = &DeviceRecord> {
        self.paused.values()
    }

    /// What the book says of a device, even if it is not active anymore.
    pub(crate) fn record(&self, device: DeviceId) -> Option<&DeviceRecord> {
        let active = self.active.get(&device).map(|device| &device.record);
        let others = [&self.paused, &self.removed, &self.unrelated];
        active.or_else(|| others.into_iter().find_map(|devices| devices.get(&device)))
    }

    /// Tells whether a device was removed.
    #[must_use]
    pub fn is_removed(&self, device: DeviceId) -> bool {
        self.removed.contains_key(&device)
    }

    /// The devices that were removed.
    pub fn removed(&self) -> impl ExactSizeIterator<Item = DeviceId> {
        self.removed.keys().copied()
    }

    /// The devices that lost their place although nobody removed them, because the device that had added them was
    /// removed: the person can add them again. The app must show them, since they may be honest.
    pub fn unrelated(&self) -> impl ExactSizeIterator<Item = &DeviceRecord> {
        self.unrelated.values()
    }

    /// The conflicts to show to the person.
    pub fn conflicts(&self) -> impl ExactSizeIterator<Item = Conflict> {
        self.conflicts.iter().copied()
    }

    /// The pairs of devices whose automatic clipboard is off.
    #[must_use]
    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    /// Tells whether what is copied on `from` goes to `to` by itself.
    #[must_use]
    pub fn shares_clipboard(&self, from: DeviceId, to: DeviceId) -> bool {
        from != to
            && self.active.contains_key(&from)
            && self.active.contains_key(&to)
            && !self.rules.contains(&(from, to))
    }

    /// The relay of the network, if it has one.
    #[must_use]
    pub fn relay(&self) -> Option<&Relay> {
        self.relay.as_ref()
    }

    /// How long an item stays available, in hours: the relay's retention, or 24 hours without a relay.
    #[must_use]
    pub fn retention_hours(&self) -> u64 {
        self.relay.as_ref().map_or(24, |relay| relay.retention_hours)
    }

    /// The weakest cipher suite accepted.
    #[must_use]
    pub fn minimum_suite(&self) -> u64 {
        self.minimum_suite
    }

    /// The recovery key, in a network that has one.
    #[must_use]
    pub fn recovery(&self) -> Option<Recovery> {
        self.recovery
    }

    /// The entry that introduced the current group secret.
    #[must_use]
    pub fn group_secret(&self) -> Option<EntryId> {
        self.group_secret
    }

    /// Tells whether a device that notices it should publish a new group secret: a device that is not active anymore
    /// knows the current one, or an active device or the recovery key does not (§4.6).
    #[must_use]
    pub fn needs_new_group_secret(&self) -> bool {
        self.group_secret_is_stale
    }

    /// The offer to move to a network that has a relay.
    #[must_use]
    pub fn move_offer(&self) -> Option<MoveOffer> {
        self.move_offer
    }

    /// Tells whether the book contains something this version does not understand.
    #[must_use]
    pub fn needs_update(&self) -> bool {
        self.needs_update
    }

    /// The state given by the genesis entry or by the checkpoint, except for its devices.
    fn start(node: &Node) -> Self {
        let mut state = Self { group_secret: Some(node.entry.id()), ..Self::default() };
        match node.entry.operation() {
            Operation::Genesis(Genesis { recovery, minimum_suite, .. }) => {
                state.recovery = recovery.map(|keys| Recovery { generation: 0, keys });
                state.minimum_suite = *minimum_suite;
            }
            Operation::Reset(Reset { generation, recovery, relay, rules, minimum_suite, .. }) => {
                state.recovery = Some(Recovery { generation: *generation, keys: *recovery });
                state.relay.clone_from(relay);
                state.rules.clone_from(rules);
                state.minimum_suite = *minimum_suite;
            }
            _ => {}
        }
        state.needs_update = !is_defined_suite(state.minimum_suite);
        state
    }

    /// Step 6, for one entry that stands. What it says about devices is applied separately.
    fn apply(&mut self, node: &Node) {
        let is_recovery = node.entry.author() == Author::Recovery;
        match node.entry.operation() {
            Operation::SetRules(rules) => self.rules.clone_from(rules),
            Operation::SetRelay(relay) => {
                if relay.is_none() || self.recovery.is_some() {
                    self.relay.clone_from(relay);
                }
            }
            Operation::SetMinimumSuite(suite) => {
                if !is_defined_suite(*suite) {
                    self.needs_update = true;
                } else if is_recovery || *suite > self.minimum_suite {
                    self.minimum_suite = *suite;
                }
            }
            Operation::NewGroupSecret(secret) => {
                if self.recovery.is_none() || secret.recovery.is_some() {
                    self.group_secret = Some(node.entry.id());
                }
            }
            Operation::Unknown { .. } => self.needs_update = true,
            Operation::Add(_)
            | Operation::Remove(_)
            | Operation::Rename(..)
            | Operation::Merge
            | Operation::Move(_)
            | Operation::Genesis(_)
            | Operation::Reset(_) => {}
        }
    }

    /// Checks the network that a move offers (§11.1).
    fn may_become(&self, next: &Self, author: DeviceId) -> bool {
        next.recovery.is_some()
            && next.relay.is_some()
            && next.active_device(author).is_some()
            && next
                .active()
                .all(|device| self.active_device(device.device_id()).is_some_and(|current| current.same_keys(device)))
    }

    /// Finds the first offer that is valid now.
    fn find_offer(&self, standing: &[&Node]) -> Option<MoveOffer> {
        if self.recovery.is_some() {
            return None;
        }
        standing.iter().find_map(|node| {
            let (Some(next), Author::Device(author)) = (&node.offer, node.entry.author()) else { return None };
            let is_valid = self.active_device(author).is_some() && self.may_become(next, author);
            is_valid.then(|| MoveOffer { entry: node.entry.id(), author })
        })
    }
}

/// Computes the state of the book. It only depends on which entries are known, not on how they arrived.
pub(crate) fn compute(nodes: &[Node]) -> State {
    if has_equivocation(nodes) {
        return State { frozen: true, ..State::default() };
    }
    let considered = considered(nodes);
    let Some(first) = considered.first() else {
        return State::default();
    };
    let labels = label(&considered);
    let with_label = |wanted| {
        let entries = considered.iter().zip(&labels.entries);
        entries.filter(move |(_, label)| **label == wanted).map(|(node, _)| *node).collect::<Vec<_>>()
    };
    let standing = with_label(Label::In);
    let mut state = State::start(first);
    for node in &standing {
        state.apply(node);
    }

    let mut records = records(&considered, &standing);
    for (device, label) in &labels.devices {
        let Some(record) = records.remove(device) else { continue };
        match label {
            Label::In => drop(state.active.insert(*device, ActiveDevice { record })),
            Label::Undecided => drop(state.paused.insert(*device, record)),
            Label::Out if labels.removed.contains(device) => drop(state.removed.insert(*device, record)),
            Label::Out => drop(state.unrelated.insert(*device, record)),
        }
    }
    for node in with_label(Label::Undecided) {
        if let (Some(target), Author::Device(author)) = (removed_device(node), node.entry.author())
            && state.paused.contains_key(&target)
        {
            state.conflicts.insert(Conflict { author, target });
        }
    }
    state.move_offer = state.find_offer(&standing);
    state.group_secret_is_stale = is_group_secret_stale(&state, &considered);
    state
}

/// The record of every device: from the first entry that stands and adds it, or from the last one of the recovery key,
/// with the last name given to it. The record of a device that does not stand comes from any entry.
fn records(considered: &[&Node], standing: &[&Node]) -> BTreeMap<DeviceId, DeviceRecord> {
    let mut records: BTreeMap<DeviceId, DeviceRecord> = BTreeMap::new();
    for node in standing {
        if let Operation::Rename(device, name) = node.entry.operation()
            && let Some(record) = records.get_mut(device)
        {
            record.name = Some(name.clone());
        }
        for record in node.entry.operation().listed_devices() {
            let is_new = !records.contains_key(&record.device_id());
            if is_new || node.entry.author() == Author::Recovery {
                records.insert(record.device_id(), record.clone());
            }
        }
    }
    for record in considered.iter().flat_map(|node| node.entry.operation().listed_devices()) {
        records.entry(record.device_id()).or_insert_with(|| record.clone());
    }
    records
}

/// Step 2: tells whether the recovery key was replaced twice at the same generation. A reset that repeats a generation
/// descends from the one that introduced it; so if two of them do not, someone used the old words again.
fn has_equivocation(nodes: &[Node]) -> bool {
    let mut introduced = BTreeSet::new();
    resets(nodes).any(|(node, reset)| {
        let is_repeated =
            resets(nodes).any(|(other, before)| before.generation == reset.generation && other.precedes(node));
        reset.generation > 0 && !is_repeated && !introduced.insert(reset.generation)
    })
}

fn resets(nodes: &[Node]) -> impl Iterator<Item = (&Node, &Reset)> {
    nodes.iter().filter_map(|node| match node.entry.operation() {
        Operation::Reset(reset) => Some((node, reset)),
        _ => None,
    })
}

/// Steps 1 and 2: the checkpoint, if any, and what descends from it, in the common order.
fn considered(nodes: &[Node]) -> Vec<&Node> {
    let checkpoint =
        resets(nodes).max_by_key(|(node, reset)| (reset.generation, node.entry.order())).map(|(node, _)| node);
    let mut considered: Vec<&Node> = match checkpoint {
        Some(checkpoint) => {
            let after = nodes.iter().filter(|node| checkpoint.precedes(node));
            std::iter::once(checkpoint).chain(after).collect()
        }
        None => nodes.iter().collect(),
    };
    considered.sort_unstable_by_key(|node| node.entry.order());
    considered
}

/// §4.6: tells whether the devices that know the current group secret are not exactly the active ones.
fn is_group_secret_stale(state: &State, considered: &[&Node]) -> bool {
    let Some(node) = considered.iter().find(|node| Some(node.entry.id()) == state.group_secret) else {
        return false;
    };
    // Whoever made the secret knows it, even if it did not say so. Only the author of the genesis entry knows that of
    // the genesis entry. A device added later may have received it while pairing, but nothing proves it.
    let mut knowers: BTreeSet<Author> = BTreeSet::from([node.entry.author()]);
    if let Some(secret) = node.entry.operation().sealed_group_secret() {
        knowers.extend(secret.devices.iter().map(|(device, _)| Author::Device(*device)));
        if secret.recovery.is_none() {
            knowers.remove(&Author::Recovery);
        } else {
            knowers.insert(Author::Recovery);
        }
    }
    let must_know = state.active.keys().map(|device| Author::Device(*device));
    must_know.chain(state.recovery.map(|_| Author::Recovery)).collect::<BTreeSet<_>>() != knowers
}
