//! Which entries stand when devices remove each other (`docs/protocol.md` §4.5, steps 3 and 4).
//!
//! A removal attacks what the removed device did in parallel or afterwards. The labels are the "grounded" solution of
//! that attack relation: it is unique, so every device finds the same one whatever the order in which it received the
//! entries.

use super::entry::Author;
use super::graph::Node;
use super::operation::Operation;
use crate::id::DeviceId;

/// What becomes of an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Label {
    /// It stands.
    In,
    /// It is cancelled.
    Out,
    /// Devices contradict each other, and nobody has settled it yet.
    Undecided,
}

/// A removal, by its position in the considered entries.
struct Removal<'a> {
    position: usize,
    node: &'a Node,
    target: DeviceId,
}

/// Why an entry could be cancelled, as positions in the considered entries.
struct Ties {
    /// The entries that made its author a member; `None` if it needs none.
    memberships: Option<Vec<usize>>,
    /// The removals that attack it.
    attackers: Vec<usize>,
}

/// Labels the considered entries, given in the common order: the first one is the genesis entry or the checkpoint, and
/// all the others descend from it.
pub(crate) fn label(considered: &[&Node]) -> Vec<Label> {
    let removals = attacking_removals(considered);
    let ties: Vec<Ties> = considered
        .iter()
        .enumerate()
        .map(|(position, node)| Ties {
            memberships: memberships(considered, position, node),
            attackers: attackers(considered, &removals, position, node),
        })
        .collect();

    let mut labels: Vec<Option<Label>> = vec![None; considered.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for (position, ties) in ties.iter().enumerate() {
            let label_of = |position: &usize| labels.get(*position).copied().flatten();
            if label_of(&position).is_some() {
                continue;
            }
            let any = |positions: &[usize], label| positions.iter().any(|position| label_of(position) == Some(label));
            let all = |positions: &[usize], label| positions.iter().all(|position| label_of(position) == Some(label));
            let (is_member, is_stranger) = match &ties.memberships {
                None => (true, false),
                Some(memberships) => (any(memberships, Label::In), all(memberships, Label::Out)),
            };
            let label = if is_stranger || any(&ties.attackers, Label::In) {
                Label::Out
            } else if is_member && all(&ties.attackers, Label::Out) {
                Label::In
            } else {
                continue;
            };
            if let Some(slot) = labels.get_mut(position) {
                *slot = Some(label);
                changed = true;
            }
        }
    }
    labels.into_iter().map(|label| label.unwrap_or(Label::Undecided)).collect()
}

/// The device removed by an entry.
pub(crate) fn removed_device(node: &Node) -> Option<DeviceId> {
    match node.entry.operation() {
        Operation::Remove(device) => Some(*device),
        _ => None,
    }
}

pub(crate) fn lists(node: &Node, device: DeviceId) -> bool {
    node.entry.operation().listed_devices().iter().any(|record| record.device_id() == device)
}

/// Step 3: the entries that made the author of `node` a member of the network. Any of them is enough, so that adding a
/// device again never makes what it does depend on whoever added it again.
fn memberships(considered: &[&Node], position: usize, node: &Node) -> Option<Vec<usize>> {
    let Author::Device(author) = node.entry.author() else {
        return None;
    };
    if position == 0 {
        return None;
    }
    let is_valid = |addition: &Node| {
        // Once removed, a device can only come back with the recovery key.
        addition.entry.author() == Author::Recovery
            || !considered.iter().any(|removal| removed_device(removal) == Some(author) && removal.precedes(addition))
    };
    let additions = considered
        .iter()
        .enumerate()
        .filter(|(_, addition)| addition.precedes(node) && lists(addition, author) && is_valid(addition));
    Some(additions.map(|(position, _)| position).collect())
}

/// The removals that can cancel something: made by the recovery key or a member, of a device that was a member.
fn attacking_removals<'a>(considered: &[&'a Node]) -> Vec<Removal<'a>> {
    let mut removals = Vec::new();
    for (position, node) in considered.iter().enumerate() {
        let Some(target) = removed_device(node) else { continue };
        let author_is_known = memberships(considered, position, node).is_none_or(|entries| !entries.is_empty());
        let target_is_known = considered.iter().any(|addition| addition.precedes(node) && lists(addition, target));
        if author_is_known && target_is_known {
            removals.push(Removal { position, node, target });
        }
    }
    removals
}

/// Step 4: the removals that attack `node`.
fn attackers(considered: &[&Node], removals: &[Removal<'_>], position: usize, node: &Node) -> Vec<usize> {
    let Author::Device(author) = node.entry.author() else {
        return Vec::new();
    };
    // The genesis entry and the checkpoint stand by themselves.
    if position == 0 {
        return Vec::new();
    }
    // Whatever a removed device does in parallel or afterwards, unless the recovery key added it again meanwhile.
    let is_challenged_by = |removal: &Node| {
        let was_added_again = || {
            considered.iter().any(|addition| {
                addition.entry.author() == Author::Recovery
                    && lists(addition, author)
                    && removal.precedes(addition)
                    && addition.precedes(node)
            })
        };
        removal.is_concurrent(node) || (removal.precedes(node) && !was_added_again())
    };
    // Something older that was already challenged: whoever settles the conflict, knowing both sides, cancels it. A
    // removal made without knowing about the conflict settles nothing.
    let is_settled_by = |removal: &Node| {
        node.precedes(removal)
            && removals
                .iter()
                .any(|other| other.target == author && is_challenged_by(other.node) && other.node.precedes(removal))
    };
    let is_attacked_by = |removal: &Node| is_challenged_by(removal) || is_settled_by(removal);
    removals
        .iter()
        .filter(|removal| removal.position != position && removal.target == author && is_attacked_by(removal.node))
        .map(|removal| removal.position)
        .collect()
}
