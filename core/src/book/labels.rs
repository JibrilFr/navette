//! Which entries and which devices stand when devices remove each other (`docs/protocol.md` §4.5, steps 3 to 5).
//!
//! A removal attacks what the removed device did in parallel or afterwards. The labels are the "grounded" solution of
//! that attack relation: it is unique, so every device finds the same one whatever the order in which it received the
//! entries.
//!
//! A device is labelled like the next entry it would make, knowing everything. So the devices that are members are
//! exactly those whose actions count: nobody can act without being visible, and nobody visible is silenced.

use super::entry::Author;
use super::graph::{Node, Numbers};
use super::operation::Operation;
use crate::id::DeviceId;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What becomes of an entry or of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Label {
    /// It stands.
    In,
    /// It is cancelled.
    Out,
    /// Devices contradict each other, and nobody has settled it yet.
    Undecided,
}

/// The labels of the considered entries, in the same order, and of every device they add.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Labels {
    pub(crate) entries: Vec<Label>,
    pub(crate) devices: BTreeMap<DeviceId, Label>,
    /// The devices that a removal keeps out.
    pub(crate) removed: BTreeSet<DeviceId>,
}

/// An entry that makes a device a member, and the item whose label tells whether it does.
#[derive(Clone, Copy)]
struct Membership<'a> {
    item: usize,
    node: &'a Node,
}

/// What the considered entries say about one device.
#[derive(Default)]
struct About<'a> {
    /// The entries that list it, and so make it a member if they stand.
    memberships: Vec<Membership<'a>>,
    /// Those made by the recovery key, which put an end to earlier removals.
    returns: Vec<&'a Node>,
    /// The removals of this device that can cancel something.
    removals: Vec<&'a Node>,
}

/// Labels the considered entries, given in the common order: the first one is the genesis entry or the checkpoint, and
/// all the others descend from it.
pub(crate) fn label(considered: &[&Node]) -> Labels {
    let mut about = collect(considered);
    let mut relations = Relations::new(considered);
    for about in about.values_mut() {
        relations.cancel_memberships(about);
    }
    for &node in considered.iter().skip(1) {
        let Author::Device(author) = node.entry.author() else { continue };
        relations.item(node.number()).needs_membership = true;
        let Some(author) = about.get(&author) else { continue };
        for membership in author.memberships.iter().filter(|membership| membership.node.precedes(node)) {
            relations.support(membership.item, node.number());
        }
        for removal in author.removals.iter().filter(|removal| author.is_challenged_by(removal, node)) {
            relations.attack(removal.number(), node.number());
        }
    }
    // Ancestors come first, so what they settle is always known.
    let mut removals: Vec<&Node> = about.values().flat_map(|about| about.removals.iter().copied()).collect();
    removals.sort_unstable_by_key(|removal| removal.entry.order());
    for removal in removals {
        relations.settle(considered, removal);
    }

    let mut devices = Vec::new();
    for (device, about) in about.iter().filter(|(_, about)| !about.memberships.is_empty()) {
        let item = relations.add();
        devices.push((*device, item));
        relations.item(item).needs_membership = true;
        for membership in &about.memberships {
            relations.support(membership.item, item);
        }
        for removal in about.removals.iter().filter(|removal| !about.returned_after(removal, None)) {
            relations.attack(removal.number(), item);
        }
    }

    let mut included = relations.included(considered.iter().map(|node| node.number()));
    for (_, item) in &devices {
        included.insert(*item);
    }
    let labels = relations.solve(&included);
    let label = |item: usize| labels.get(item).copied().unwrap_or(Label::Undecided);
    let is_removed = |about: &About<'_>| {
        about
            .removals
            .iter()
            .any(|removal| label(removal.number()) == Label::In && !about.returned_after(removal, None))
    };
    Labels {
        entries: considered.iter().map(|node| label(node.number())).collect(),
        devices: devices.into_iter().map(|(device, item)| (device, label(item))).collect(),
        removed: about.iter().filter(|(_, about)| is_removed(about)).map(|(device, _)| *device).collect(),
    }
}

/// The device removed by an entry.
pub(crate) fn removed_device(node: &Node) -> Option<DeviceId> {
    match node.entry.operation() {
        Operation::Remove(device) => Some(*device),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) fn lists(node: &Node, device: DeviceId) -> bool {
    node.entry.operation().listed_devices().iter().any(|record| record.device_id() == device)
}

/// Step 3: gathers what is said about each device.
fn collect<'a>(considered: &[&'a Node]) -> HashMap<DeviceId, About<'a>> {
    let mut about: HashMap<DeviceId, About<'a>> = HashMap::new();
    for &node in considered {
        for record in node.entry.operation().listed_devices() {
            let about = about.entry(record.device_id()).or_default();
            if node.entry.author() == Author::Recovery {
                about.returns.push(node);
            }
            about.memberships.push(Membership { item: node.number(), node });
        }
    }
    // A removal counts if its author was a member and if its target was listed, as far as the author knew.
    let mut removals = Vec::new();
    for &node in considered {
        let Some(target) = removed_device(node) else { continue };
        let was_listed = |device: DeviceId| {
            about.get(&device).is_some_and(|about| about.memberships.iter().any(|listing| listing.node.precedes(node)))
        };
        let is_member = match node.entry.author() {
            Author::Recovery => true,
            Author::Device(author) => was_listed(author),
        };
        if is_member && was_listed(target) {
            removals.push((target, node));
        }
    }
    for (target, node) in removals {
        about.entry(target).or_default().removals.push(node);
    }
    about
}

impl About<'_> {
    /// Tells whether the recovery key added the device again after `removal`, and before `node` if it is given.
    fn returned_after(&self, removal: &Node, node: Option<&Node>) -> bool {
        self.returns.iter().any(|back| removal.precedes(back) && node.is_none_or(|node| back.precedes(node)))
    }

    /// Step 4: tells whether a removal of this device challenges `node`, an entry it made: whatever a removed device
    /// does in parallel or afterwards, unless it came back meanwhile.
    fn is_challenged_by(&self, removal: &Node, node: &Node) -> bool {
        removal.is_concurrent(node) || (removal.precedes(node) && !self.returned_after(removal, Some(node)))
    }
}

/// An entry, a device, or the membership that an addition gives.
#[derive(Clone, Default)]
struct Item {
    /// It only stands if one of its memberships does.
    needs_membership: bool,
    /// How many memberships it has.
    memberships: usize,
    /// The items this one makes a member.
    supports: Vec<usize>,
    /// The removals that attack this item.
    attackers: Numbers,
    /// The items this removal attacks.
    attacks: Numbers,
}

/// Who attacks and supports whom. It is the same among all the entries and among the ancestors of one of them, so it is
/// only built once. An entry is the item of its own number; the others come after.
struct Relations {
    items: Vec<Item>,
    /// The items of the memberships that a removal can cancel, with the number of the addition that gives them.
    given: Vec<(usize, usize)>,
}

/// Where an item stands during the computation.
#[derive(Clone, Default)]
struct Progress {
    label: Option<Label>,
    /// It needs no membership, or one of them is in.
    is_member: bool,
    /// How many memberships are not out yet.
    memberships: usize,
    /// How many attackers are not out yet.
    attackers: usize,
}

impl Relations {
    fn new(considered: &[&Node]) -> Self {
        let count = considered.iter().map(|node| node.number() + 1).max().unwrap_or_default();
        Self { items: vec![Item::default(); count], given: Vec::new() }
    }

    /// Adds an item, and returns its number.
    fn add(&mut self) -> usize {
        self.items.push(Item::default());
        self.items.len() - 1
    }

    fn item(&mut self, item: usize) -> &mut Item {
        if self.items.len() <= item {
            self.items.resize(item + 1, Item::default());
        }
        #[expect(clippy::indexing_slicing, reason = "the item was just added if it was missing")]
        &mut self.items[item]
    }

    fn support(&mut self, membership: usize, item: usize) {
        self.item(membership).supports.push(item);
        self.item(item).memberships += 1;
    }

    fn attack(&mut self, removal: usize, item: usize) {
        self.item(removal).attacks.insert(item);
        self.item(item).attackers.insert(removal);
    }

    /// Step 3: once removed, a device can only come back with the recovery key. So the removals that precede an addition
    /// made by a device cancel the membership it gives, unless they are cancelled themselves.
    fn cancel_memberships(&mut self, about: &mut About<'_>) {
        let mut memberships = std::mem::take(&mut about.memberships);
        for membership in memberships.iter_mut().filter(|membership| membership.node.entry.author() != Author::Recovery)
        {
            let addition = membership.node;
            let cancels =
                |removal: &&&Node| removal.precedes(addition) && !about.returned_after(removal, Some(addition));
            let mut removals = about.removals.iter().filter(cancels).peekable();
            if removals.peek().is_some() {
                let given = self.add();
                self.given.push((given, addition.number()));
                self.item(given).needs_membership = true;
                self.support(addition.number(), given);
                for removal in removals {
                    self.attack(removal.number(), given);
                }
                membership.item = given;
            }
        }
        about.memberships = memberships;
    }

    /// Step 4: something older that was already challenged is cancelled by whoever settles the conflict, knowing both
    /// sides. A removal made without knowing about the conflict, or once it was settled in favour of the device, settles
    /// nothing: selling a device must not cancel all it did.
    fn settle(&mut self, considered: &[&Node], removal: &Node) {
        let Some(target) = removed_device(removal) else { return };
        let is_challenged = |entry: &Node| {
            entry.entry.author() == Author::Device(target)
                && entry.precedes(removal)
                && self.items.get(entry.number()).is_some_and(|item| removal.descends_from_any(&item.attackers))
        };
        let challenged: Vec<usize> =
            considered.iter().filter(|entry| is_challenged(entry)).map(|entry| entry.number()).collect();
        if challenged.is_empty() {
            return;
        }
        let contested = removal.contested.get_or_init(|| {
            let past = considered.iter().filter(|node| node.precedes(removal)).map(|node| node.number());
            let labels = self.solve(&self.included(past));
            let mut contested = Numbers::default();
            for entry in &challenged {
                if labels.get(*entry) != Some(&Label::In) {
                    contested.insert(*entry);
                }
            }
            contested
        });
        for entry in challenged.into_iter().filter(|entry| contested.contains(*entry)) {
            self.attack(removal.number(), entry);
        }
    }

    /// These entries, and the memberships they give.
    fn included(&self, entries: impl Iterator<Item = usize>) -> Numbers {
        let mut included = Numbers::default();
        for entry in entries {
            included.insert(entry);
        }
        for (item, addition) in &self.given {
            if included.contains(*addition) {
                included.insert(*item);
            }
        }
        included
    }

    /// Finds the label of each included item, as if there were no other.
    fn solve(&self, included: &Numbers) -> Vec<Label> {
        let mut progress = vec![Progress::default(); self.items.len()];
        let mut waiting = Vec::new();
        for (number, (item, progress)) in self.items.iter().zip(&mut progress).enumerate() {
            if included.contains(number) {
                progress.is_member = !item.needs_membership;
                progress.memberships = item.memberships;
                progress.attackers = item.attackers.count_common(included);
                waiting.push(number);
            }
        }
        // What is decided is not looked at again: with thousands of hostile entries, that would take minutes.
        let mut undecided = included.clone();
        while let Some(number) = waiting.pop() {
            let Some(state) = progress.get(number).filter(|_| undecided.contains(number)) else { continue };
            let label = if !state.is_member && state.memberships == 0 {
                Label::Out
            } else if state.is_member && state.attackers == 0 {
                Label::In
            } else {
                continue;
            };
            self.decide(number, label, &mut undecided, &mut progress, &mut waiting);
        }
        progress.into_iter().map(|progress| progress.label.unwrap_or(Label::Undecided)).collect()
    }

    /// Gives an item its label, and draws the consequences.
    fn decide(
        &self,
        number: usize,
        label: Label,
        undecided: &mut Numbers,
        progress: &mut [Progress],
        waiting: &mut Vec<usize>,
    ) {
        undecided.remove(number);
        let mut decided = vec![(number, label)];
        while let Some((number, label)) = decided.pop() {
            let Some(item) = self.items.get(number) else { continue };
            if let Some(state) = progress.get_mut(number) {
                state.label = Some(label);
            }
            for &other in item.supports.iter().filter(|other| undecided.contains(**other)) {
                let Some(state) = progress.get_mut(other) else { continue };
                if label == Label::In {
                    state.is_member = true;
                } else {
                    state.memberships -= 1;
                }
                waiting.push(other);
            }
            let attacked: Vec<usize> = item.attacks.common(undecided).collect();
            for other in attacked {
                if label == Label::In {
                    undecided.remove(other);
                    decided.push((other, Label::Out));
                } else if let Some(state) = progress.get_mut(other) {
                    state.attackers -= 1;
                    if state.attackers == 0 {
                        waiting.push(other);
                    }
                }
            }
        }
    }
}
