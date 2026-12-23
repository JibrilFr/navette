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
use std::collections::{BTreeMap, HashMap};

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
}

/// An entry, with its position among the considered ones.
#[derive(Clone, Copy)]
struct Placed<'a> {
    position: usize,
    node: &'a Node,
}

/// What the considered entries say about one device.
#[derive(Default)]
struct About<'a> {
    /// The entries that make it a member: once removed, a device can only come back with the recovery key.
    memberships: Vec<Placed<'a>>,
    /// Those made by the recovery key, which put an end to earlier removals.
    returns: Vec<&'a Node>,
    /// Every entry that lists it, valid or not.
    listings: Vec<&'a Node>,
    /// The removals of this device that can cancel something.
    removals: Vec<Placed<'a>>,
}

/// Labels the considered entries, given in the common order: the first one is the genesis entry or the checkpoint, and
/// all the others descend from it.
pub(crate) fn label(considered: &[&Node]) -> Labels {
    let about = collect(considered);
    let devices: Vec<DeviceId> =
        about.iter().filter(|(_, about)| !about.listings.is_empty()).map(|(id, _)| *id).collect();

    let mut solver = Solver::new(considered.len() + devices.len());
    for (position, &node) in considered.iter().enumerate() {
        let author = match node.entry.author() {
            // The genesis entry and the checkpoint stand by themselves.
            Author::Device(device) if position > 0 => about.get(&device),
            _ => {
                solver.free(position);
                continue;
            }
        };
        let Some(author) = author else { continue };
        for membership in author.memberships.iter().filter(|addition| addition.node.precedes(node)) {
            solver.support(membership.position, position);
        }
        for removal in author.attackers_of(node) {
            solver.attack(removal, position);
        }
    }
    for (index, device) in devices.iter().enumerate() {
        let position = considered.len() + index;
        let Some(about) = about.get(device) else { continue };
        for membership in &about.memberships {
            solver.support(membership.position, position);
        }
        for removal in about.removals.iter().filter(|removal| !about.returned_after(removal.node, None)) {
            solver.attack(removal.position, position);
        }
    }
    let mut entries = solver.solve();
    let devices = devices.into_iter().zip(entries.split_off(considered.len())).collect();
    Labels { entries, devices }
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
    let mut removals: HashMap<DeviceId, Vec<&Node>> = HashMap::new();
    for node in considered {
        if let Some(device) = removed_device(node) {
            removals.entry(device).or_default().push(node);
        }
    }
    for (position, &node) in considered.iter().enumerate() {
        let is_return = node.entry.author() == Author::Recovery;
        for record in node.entry.operation().listed_devices() {
            let device = record.device_id();
            let was_removed =
                || removals.get(&device).is_some_and(|all| all.iter().any(|removal| removal.precedes(node)));
            let about = about.entry(device).or_default();
            about.listings.push(node);
            if is_return {
                about.returns.push(node);
            }
            if is_return || !was_removed() {
                about.memberships.push(Placed { position, node });
            }
        }
    }
    // A removal counts if its author was a member and if its target was listed, as far as the author knew.
    for (position, &node) in considered.iter().enumerate() {
        let Some(target) = removed_device(node) else { continue };
        let is_member = match node.entry.author() {
            Author::Recovery => true,
            Author::Device(author) => about
                .get(&author)
                .is_some_and(|about| about.memberships.iter().any(|addition| addition.node.precedes(node))),
        };
        if let Some(about) = about.get_mut(&target)
            && is_member
            && about.listings.iter().any(|listing| listing.precedes(node))
        {
            about.removals.push(Placed { position, node });
        }
    }
    about
}

impl About<'_> {
    /// Tells whether the recovery key added the device again after `removal`, and before `node` if it is given.
    fn returned_after(&self, removal: &Node, node: Option<&Node>) -> bool {
        self.returns.iter().any(|back| removal.precedes(back) && node.is_none_or(|node| back.precedes(node)))
    }

    /// Step 4: the removals of this device that attack `node`, an entry it made.
    fn attackers_of(&self, node: &Node) -> Vec<usize> {
        // Whatever a removed device does in parallel or afterwards, unless it came back meanwhile.
        let is_challenged_by = |removal: &Node| {
            removal.is_concurrent(node) || (removal.precedes(node) && !self.returned_after(removal, Some(node)))
        };
        let mut challengers = Numbers::default();
        for removal in self.removals.iter().filter(|removal| is_challenged_by(removal.node)) {
            challengers.insert(removal.node.number());
        }
        // Something older that was already challenged: whoever settles the conflict, knowing both sides, cancels it. A
        // removal made without knowing about the conflict settles nothing.
        let is_settled_by = |removal: &Node| node.precedes(removal) && removal.descends_from_any(&challengers);
        self.removals
            .iter()
            .filter(|removal| challengers.contains(removal.node.number()) || is_settled_by(removal.node))
            .map(|removal| removal.position)
            .collect()
    }
}

/// Where an entry or a device stands during the computation.
#[derive(Clone, Default)]
struct Item {
    label: Option<Label>,
    /// It needs no membership, or one of them is in.
    is_member: bool,
    /// How many memberships are not out yet.
    memberships: usize,
    /// How many attackers are not out yet.
    attackers: usize,
    /// The items this one makes a member.
    supports: Vec<usize>,
    /// The items this one attacks.
    attacks: Vec<usize>,
}

/// Finds the labels, looking at each relation only once.
struct Solver {
    items: Vec<Item>,
    /// The items to look at again.
    waiting: Vec<usize>,
}

impl Solver {
    fn new(count: usize) -> Self {
        Self { items: vec![Item::default(); count], waiting: (0..count).collect() }
    }

    fn free(&mut self, item: usize) {
        if let Some(item) = self.items.get_mut(item) {
            item.is_member = true;
        }
    }

    fn support(&mut self, membership: usize, item: usize) {
        if let Some(membership) = self.items.get_mut(membership) {
            membership.supports.push(item);
        }
        if let Some(item) = self.items.get_mut(item) {
            item.memberships += 1;
        }
    }

    fn attack(&mut self, removal: usize, item: usize) {
        if let Some(removal) = self.items.get_mut(removal) {
            removal.attacks.push(item);
        }
        if let Some(item) = self.items.get_mut(item) {
            item.attackers += 1;
        }
    }

    fn solve(mut self) -> Vec<Label> {
        while let Some(position) = self.waiting.pop() {
            let Some(item) = self.items.get_mut(position).filter(|item| item.label.is_none()) else { continue };
            let label = if !item.is_member && item.memberships == 0 {
                Label::Out
            } else if item.is_member && item.attackers == 0 {
                Label::In
            } else {
                continue;
            };
            self.decide(position, label);
        }
        self.items.into_iter().map(|item| item.label.unwrap_or(Label::Undecided)).collect()
    }

    /// Gives a label for good, and draws the consequences.
    fn decide(&mut self, position: usize, label: Label) {
        let mut decided = vec![(position, label)];
        while let Some((position, label)) = decided.pop() {
            let Some(item) = self.items.get_mut(position).filter(|item| item.label.is_none()) else { continue };
            item.label = Some(label);
            let (supports, attacks) = (std::mem::take(&mut item.supports), std::mem::take(&mut item.attacks));
            for other in supports {
                if let Some(item) = self.items.get_mut(other) {
                    match label {
                        Label::In => item.is_member = true,
                        _ => item.memberships -= 1,
                    }
                    self.waiting.push(other);
                }
            }
            for other in attacks {
                match (label, self.items.get_mut(other)) {
                    (Label::In, _) => decided.push((other, Label::Out)),
                    (_, Some(item)) => {
                        item.attackers -= 1;
                        self.waiting.push(other);
                    }
                    (_, None) => {}
                }
            }
        }
    }
}
