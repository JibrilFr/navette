//! What the device book says once every entry is taken into account (`docs/protocol.md` §4.5).

use super::Book;
use super::entry::Author;
use super::graph::Node;
use super::labels::{Label, label, lists, removed_device};
use super::operation::{Genesis, MAX_DEVICES, Operation, Relay, Reset, Rules, SealedGroupSecret};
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
    removed: BTreeSet<DeviceId>,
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

    /// Tells whether a device was removed.
    #[must_use]
    pub fn is_removed(&self, device: DeviceId) -> bool {
        self.removed.contains(&device)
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

    fn is_member(&self, device: DeviceId) -> bool {
        self.active.contains_key(&device)
    }

    fn start(&mut self, node: &Node) {
        let (devices, minimum_suite) = match node.entry.operation() {
            Operation::Genesis(Genesis { recovery, minimum_suite, device }) => {
                self.recovery = recovery.map(|keys| Recovery { generation: 0, keys });
                (std::slice::from_ref(device), *minimum_suite)
            }
            Operation::Reset(Reset { generation, recovery, devices, relay, rules, minimum_suite, .. }) => {
                self.recovery = Some(Recovery { generation: *generation, keys: *recovery });
                self.relay.clone_from(relay);
                self.rules.clone_from(rules);
                (devices.as_slice(), *minimum_suite)
            }
            _ => return,
        };
        self.active =
            devices.iter().map(|record| (record.device_id(), ActiveDevice { record: record.clone() })).collect();
        self.minimum_suite = minimum_suite;
        self.needs_update |= !is_defined_suite(minimum_suite);
        self.group_secret = Some(node.entry.id());
    }

    /// Step 5, for one entry that stands.
    fn apply(&mut self, node: &Node) {
        let author = node.entry.author();
        if let Author::Device(device) = author
            && !self.is_member(device)
        {
            return;
        }
        let is_recovery = author == Author::Recovery;
        match node.entry.operation() {
            Operation::Add(record) => {
                let device = record.device_id();
                let may_come = is_recovery || !self.removed.contains(&device);
                if may_come && !self.is_member(device) && self.active.len() < MAX_DEVICES {
                    self.removed.remove(&device);
                    self.active.insert(device, ActiveDevice { record: record.clone() });
                }
            }
            Operation::Remove(device) => {
                self.active.remove(device);
                self.removed.insert(*device);
            }
            Operation::Rename(device, name) => {
                if let Some(device) = self.active.get_mut(device) {
                    device.record.name = Some(name.clone());
                }
            }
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
            Operation::Move(entries) => {
                if let Author::Device(author) = author
                    && self.move_offer.is_none()
                    && self.recovery.is_none()
                    && Book::from_entries(entries).is_ok_and(|book| self.may_become(book.state(), author))
                {
                    self.move_offer = Some(MoveOffer { entry: node.entry.id(), author });
                }
            }
            Operation::Unknown { .. } => self.needs_update = true,
            // Neither can come after the first considered entry.
            Operation::Genesis(_) | Operation::Reset(_) => {}
        }
    }

    /// Checks the network that a move offers (§11.1).
    fn may_become(&self, next: &Self, author: DeviceId) -> bool {
        next.recovery.is_some()
            && next.relay.is_some()
            && next.is_member(author)
            && next
                .active()
                .all(|device| self.active_device(device.device_id()).is_some_and(|current| current.same_keys(device)))
    }
}

/// Computes the state of the book. It only depends on which entries are known, not on how they arrived.
pub(crate) fn compute(nodes: &[Node]) -> State {
    if has_equivocation(nodes) {
        return State { frozen: true, ..State::default() };
    }
    let considered = considered(nodes);
    let labels = label(&considered);
    let mut entries = considered.iter().copied().zip(labels);
    let mut state = State::default();
    let Some((first, _)) = entries.next() else {
        return state;
    };
    state.start(first);

    for (node, label) in entries {
        match label {
            Label::In => state.apply(node),
            Label::Undecided => {
                if let (Some(target), Author::Device(author)) = (removed_device(node), node.entry.author()) {
                    state.conflicts.insert(Conflict { author, target });
                }
            }
            Label::Out => {}
        }
    }
    // Step 6: both sides of a conflict are paused.
    let disputed: Vec<_> = state.conflicts.iter().flat_map(|conflict| [conflict.author, conflict.target]).collect();
    for device in disputed {
        if let Some(device) = state.active.remove(&device) {
            state.paused.insert(device.device_id(), device.record);
        }
    }
    state.group_secret_is_stale = is_group_secret_stale(&state, &considered);
    state
}

/// Step 2: tells whether the recovery key introduced two different keys for the same generation.
fn has_equivocation(nodes: &[Node]) -> bool {
    let mut generations = BTreeMap::new();
    resets(nodes).any(|(_, reset)| *generations.entry(reset.generation).or_insert(reset.recovery) != reset.recovery)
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
    let sealed: Option<&SealedGroupSecret> = node.entry.operation().sealed_group_secret();
    let recipients: BTreeSet<DeviceId> = match sealed {
        Some(secret) => secret.devices.iter().map(|(device, _)| *device).collect(),
        // The genesis entry: only its author knows the secret.
        None => node.entry.operation().listed_devices().iter().map(DeviceRecord::device_id).collect(),
    };
    // A device added afterwards received the secret from the device that added it.
    let received_it = |device: DeviceId| considered.iter().any(|added| node.precedes(added) && lists(added, device));
    let is_known_to_a_stranger = recipients.iter().any(|device| !state.is_member(*device))
        || state.removed.iter().chain(state.paused.keys()).any(|device| received_it(*device));
    let is_missing = state.active.keys().any(|device| !recipients.contains(device) && !received_it(*device));
    let recovery_is_missing = state.recovery.is_some() && sealed.is_none_or(|secret| secret.recovery.is_none());
    is_known_to_a_stranger || is_missing || recovery_is_missing
}
