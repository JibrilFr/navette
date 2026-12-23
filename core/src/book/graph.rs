//! The entries a device knows, and which ones come before which (`docs/protocol.md` §4).

use super::entry::Entry;
use super::state::State;
use crate::id::EntryId;
use std::collections::HashMap;
use std::sync::OnceLock;

/// A set of small numbers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Numbers(Vec<u64>);

impl Numbers {
    pub(crate) fn contains(&self, number: usize) -> bool {
        self.0.get(number / 64).is_some_and(|word| word >> (number % 64) & 1 == 1)
    }

    pub(crate) fn insert(&mut self, number: usize) {
        let word = number / 64;
        if self.0.len() <= word {
            self.0.resize(word + 1, 0);
        }
        if let Some(word) = self.0.get_mut(word) {
            *word |= 1 << (number % 64);
        }
    }

    pub(crate) fn remove(&mut self, number: usize) {
        if let Some(word) = self.0.get_mut(number / 64) {
            *word &= !(1 << (number % 64));
        }
    }

    /// The numbers that are in both sets, in ascending order.
    pub(crate) fn common<'a>(&'a self, other: &'a Self) -> impl Iterator<Item = usize> + 'a {
        self.0.iter().zip(&other.0).enumerate().flat_map(|(index, (word, other))| {
            let mut left = word & other;
            std::iter::from_fn(move || {
                let bit = usize::try_from(left.trailing_zeros()).ok().filter(|bit| *bit < 64)?;
                left &= left - 1;
                Some(index * 64 + bit)
            })
        })
    }

    /// How many numbers are in both sets.
    pub(crate) fn count_common(&self, other: &Self) -> usize {
        self.0.iter().zip(&other.0).map(|(word, other)| usize::try_from((word & other).count_ones()).unwrap_or(0)).sum()
    }

    fn union(&mut self, other: &Self) {
        if self.0.len() < other.0.len() {
            self.0.resize(other.0.len(), 0);
        }
        for (word, other) in self.0.iter_mut().zip(&other.0) {
            *word |= other;
        }
    }
}

/// An entry and its place in the graph.
#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub(crate) entry: Entry,
    /// Where the node is in [`Graph`]: a parent always has a smaller number.
    number: usize,
    ancestors: Numbers,
    /// The network that a move offers, if it is valid: verified only once.
    pub(crate) offer: Option<Box<State>>,
    /// For a removal: the entries of its target that did not stand, as far as its author knew. It only depends on the
    /// ancestors, so it is computed once.
    pub(crate) contested: OnceLock<Numbers>,
}

impl Node {
    /// Tells whether this entry is an ancestor of `other`.
    pub(crate) fn precedes(&self, other: &Self) -> bool {
        other.ancestors.contains(self.number)
    }

    /// The number of the entry, for [`Numbers`].
    pub(crate) fn number(&self) -> usize {
        self.number
    }

    /// Tells whether one of these entries is an ancestor of this one.
    pub(crate) fn descends_from_any(&self, others: &Numbers) -> bool {
        self.ancestors.0.iter().zip(&others.0).any(|(ancestors, others)| ancestors & others != 0)
    }

    /// Tells whether neither entry is an ancestor of the other.
    pub(crate) fn is_concurrent(&self, other: &Self) -> bool {
        self.number != other.number && !self.precedes(other) && !other.precedes(self)
    }
}

/// Entries whose parents are all known.
#[derive(Clone, Debug, Default)]
pub(crate) struct Graph {
    nodes: Vec<Node>,
    numbers: HashMap<EntryId, usize>,
}

impl Graph {
    pub(crate) fn get(&self, id: EntryId) -> Option<&Node> {
        self.numbers.get(&id).and_then(|&number| self.nodes.get(number))
    }

    pub(crate) fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// Places an entry after its parents, or returns `None` if one is unknown.
    pub(crate) fn place(&self, entry: Entry) -> Option<Node> {
        let mut ancestors = Numbers::default();
        for parent in &entry.body.parents {
            let parent = self.get(*parent)?;
            ancestors.union(&parent.ancestors);
            ancestors.insert(parent.number);
        }
        Some(Node { entry, number: self.nodes.len(), ancestors, offer: None, contested: OnceLock::new() })
    }

    /// Adds a node that [`Self::place`] has just made.
    pub(crate) fn push(&mut self, node: Node) {
        debug_assert_eq!(node.number, self.nodes.len());
        self.numbers.insert(node.entry.id(), node.number);
        self.nodes.push(node);
    }

    /// The entries that have no child, sorted.
    pub(crate) fn heads(&self) -> Vec<EntryId> {
        let mut has_child = Numbers::default();
        for node in &self.nodes {
            has_child.union(&node.ancestors);
        }
        let mut heads: Vec<_> =
            self.nodes.iter().filter(|node| !has_child.contains(node.number)).map(|node| node.entry.id()).collect();
        heads.sort_unstable();
        heads
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_of_numbers() {
        let mut bits = Numbers::default();
        for number in [0, 63, 64, 200] {
            assert!(!bits.contains(number));
            bits.insert(number);
            assert!(bits.contains(number));
        }
        assert!(!bits.contains(65) && !bits.contains(10_000));
        let mut some = Numbers::default();
        for number in [1, 63, 200, 500] {
            some.insert(number);
        }
        assert_eq!(bits.common(&some).collect::<Vec<_>>(), [63, 200]);
        assert_eq!((some.common(&bits).count(), bits.count_common(&some)), (2, 2));
        some.remove(63);
        some.remove(10_000);
        assert_eq!(bits.common(&some).collect::<Vec<_>>(), [200]);
        let mut other = Numbers::default();
        other.insert(1);
        other.union(&bits);
        assert!(other.contains(1) && other.contains(200));
    }
}
