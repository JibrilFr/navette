//! The rules of §4.5 on every small graph, then on many random ones, without signatures so that it is fast. The
//! signatures, secrets and exchanges are tested in `core/tests/book.rs`.

use super::entry::{Author, Body, Entry};
use super::graph::{Graph, Node};
use super::labels::{Label, label};
use super::operation::{Genesis, Operation};
use super::state::{State, compute};
use crate::SUITE_1;
use crate::device::{DeviceKeys, DeviceKind, DeviceRecord};
use crate::id::{DeviceId, EntryId, NetworkId};
use crate::recovery::{RecoveryPublicKeys, RecoveryWords};
use proptest::prelude::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;
use zeroize::Zeroizing;

/// The devices, by number. `A` creates the network.
const A: usize = 0;
const M: usize = 1;
/// The thief.
const T: usize = 2;
/// Its accomplice.
const X: usize = 3;

fn device(number: usize) -> &'static DeviceRecord {
    static DEVICES: OnceLock<Vec<DeviceRecord>> = OnceLock::new();
    &DEVICES.get_or_init(|| {
        (1..=5)
            .map(|seed| {
                let secret = || Zeroizing::new([seed; 32]);
                DeviceKeys::from_secrets(&[seed; 32], secret(), secret()).record(DeviceKind::Other, "device").unwrap()
            })
            .collect()
    })[number]
}

fn id(number: usize) -> DeviceId {
    device(number).device_id()
}

fn recovery() -> RecoveryPublicKeys {
    static KEYS: OnceLock<RecoveryPublicKeys> = OnceLock::new();
    *KEYS.get_or_init(|| RecoveryWords::from_entropy([7; 16]).keys().unwrap().public())
}

/// What an entry of a test does; devices are given by number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Add(usize),
    Remove(usize),
    Rename(usize),
}

/// A graph under construction. `None` as an author is the recovery key.
#[derive(Clone)]
struct World {
    graph: Graph,
}

impl World {
    /// `A` creates the network, then adds the others one after the other.
    fn new(others: &[usize]) -> Self {
        let body = Body {
            network_id: None,
            parents: Vec::new(),
            author: Author::Device(id(A)),
            lamport: 0,
            created_at: 0,
            operation: Operation::Genesis(Genesis {
                recovery: Some(recovery()),
                minimum_suite: SUITE_1,
                device: device(A).clone(),
            }),
        };
        let mut world = Self { graph: Graph::default() };
        world.graph.push(world.graph.place(Entry::new(body, [0; 64])).unwrap());
        for &other in others {
            world.append(Some(A), Act::Add(other));
        }
        world
    }

    fn len(&self) -> usize {
        self.graph.nodes().len()
    }

    /// Adds an entry after the entries with these positions.
    fn put(&mut self, parents: &[usize], author: Option<usize>, act: Act) -> usize {
        let nodes: Vec<&Node> = parents.iter().map(|&parent| &self.graph.nodes()[parent]).collect();
        let mut ids: Vec<EntryId> = nodes.iter().map(|node| node.entry.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        let mut body = Body {
            network_id: Some(NetworkId([1; 16])),
            parents: ids,
            author: author.map_or(Author::Recovery, |author| Author::Device(id(author))),
            lamport: 1 + nodes.iter().map(|node| node.entry.body.lamport).max().unwrap(),
            created_at: 0,
            operation: match act {
                Act::Add(target) => Operation::Add(device(target).clone()),
                Act::Remove(target) => Operation::Remove(id(target)),
                Act::Rename(target) => Operation::Rename(id(target), format!("name {}", self.len())),
            },
        };
        // The same entry twice is only one entry, unless something differs.
        let mut entry = Entry::new(body.clone(), [0; 64]);
        while self.graph.get(entry.id()).is_some() {
            body.created_at += 1;
            entry = Entry::new(body.clone(), [0; 64]);
        }
        self.graph.push(self.graph.place(entry).unwrap());
        self.len() - 1
    }

    fn heads(&self) -> Vec<usize> {
        let heads = self.graph.heads();
        (0..self.len()).filter(|&position| heads.contains(&self.graph.nodes()[position].entry.id())).collect()
    }

    /// Adds an entry after everything.
    fn append(&mut self, author: Option<usize>, act: Act) -> usize {
        self.put(&self.heads(), author, act)
    }

    fn state(&self) -> State {
        compute(self.graph.nodes())
    }

    /// Tells whether an entry by `author` after these parents would be kept: its key must be among the ancestors.
    fn knows(&self, parents: &[usize], author: usize) -> bool {
        (0..self.len()).any(|position| {
            super::labels::lists(&self.graph.nodes()[position], id(author))
                && parents.iter().any(|&parent| parent == position || self.precedes(position, parent))
        })
    }

    /// Each entry with its parents, for the messages of failed tests.
    fn describe(&self) -> String {
        let nodes = self.graph.nodes();
        let name = |device| (0..5).find(|&number| id(number) == device);
        let entries: Vec<_> = nodes
            .iter()
            .map(|node| {
                let parents: Vec<_> = (0..nodes.len())
                    .filter(|&parent| node.entry.body.parents.contains(&nodes[parent].entry.id()))
                    .collect();
                let act = match node.entry.operation() {
                    Operation::Add(record) => format!("add {:?}", name(record.device_id())),
                    Operation::Remove(device) => format!("remove {:?}", name(*device)),
                    _ => "other".to_owned(),
                };
                let author = match node.entry.author() {
                    Author::Device(device) => name(device),
                    Author::Recovery => None,
                };
                (parents, author, act)
            })
            .collect();
        format!("{entries:?}")
    }

    fn precedes(&self, a: usize, b: usize) -> bool {
        self.graph.nodes()[a].precedes(&self.graph.nodes()[b])
    }
}

fn is_active(state: &State, number: usize) -> bool {
    state.active_device(id(number)).is_some()
}

fn is_paused(state: &State, number: usize) -> bool {
    state.paused().any(|device| device.device_id() == id(number))
}

#[test]
fn a_removal_cancels_what_the_device_does_in_parallel_or_later() {
    let mut world = World::new(&[M, T]);
    let before = world.len() - 1;
    let removal = world.append(Some(A), Act::Remove(T));
    let accomplice = world.put(&[before], Some(T), Act::Add(X));
    world.put(&[accomplice], Some(X), Act::Remove(M));
    world.put(&[removal], Some(T), Act::Remove(A));
    let state = world.state();
    assert!(is_active(&state, A) && is_active(&state, M));
    assert!(state.is_removed(id(T)) && !is_active(&state, X));
    // Only what is said about the devices matters here: the thief is in conflict with `A`, not removed by anyone else.
    assert_eq!(state.conflicts().len(), 0);
}

#[test]
fn devices_that_remove_each_other_are_paused_until_a_third_one_settles() {
    let mut world = World::new(&[M, T]);
    let before = world.len() - 1;
    world.put(&[before], Some(A), Act::Remove(T));
    world.put(&[before], Some(T), Act::Remove(A));
    let state = world.state();
    assert!(is_paused(&state, A) && is_paused(&state, T) && is_active(&state, M));
    assert_eq!(state.conflicts().len(), 2);

    let mut settled = world.clone();
    settled.append(Some(M), Act::Remove(T));
    let state = settled.state();
    assert!(is_active(&state, A) && state.is_removed(id(T)) && state.conflicts().len() == 0);

    world.append(None, Act::Remove(T));
    let state = world.state();
    assert!(is_active(&state, A) && state.is_removed(id(T)));
}

/// `A` removed the thief, then `A` was sold and removed too. The thief cannot come back by pretending afterwards that
/// it had removed `A` in parallel.
#[test]
fn a_thief_does_not_come_back_when_the_device_that_removed_it_leaves() {
    let mut world = World::new(&[M, T]);
    let before = world.len() - 1;
    world.append(Some(A), Act::Remove(T));
    world.append(Some(M), Act::Remove(A));
    world.put(&[before], Some(T), Act::Remove(A));
    let state = world.state();
    assert!(!is_active(&state, T) && state.is_removed(id(A)) && is_active(&state, M));
    world.append(Some(M), Act::Remove(T));
    assert!(world.state().is_removed(id(T)) && world.state().conflicts().len() == 0);
}

/// Adding again an active device must not make what it does depend on the device that added it again.
#[test]
fn adding_a_device_again_does_not_silence_it() {
    let mut world = World::new(&[M, T]);
    let before = world.len() - 1;
    let again = world.append(Some(T), Act::Add(M));
    let removal = world.put(&[before], Some(A), Act::Remove(T));
    world.put(&[again, removal], Some(M), Act::Rename(M));
    let state = world.state();
    assert!(state.active_device(id(M)).unwrap().name().unwrap().starts_with("name "));
}

#[test]
fn only_the_recovery_key_brings_a_removed_device_back() {
    let mut world = World::new(&[M, T]);
    world.append(Some(A), Act::Remove(T));
    world.append(Some(M), Act::Add(T));
    assert!(!is_active(&world.state(), T));
    world.append(None, Act::Add(T));
    world.append(Some(T), Act::Rename(T));
    let state = world.state();
    assert!(is_active(&state, T) && !state.is_removed(id(T)));
    assert!(state.active_device(id(T)).unwrap().name().unwrap().starts_with("name "));
}

#[test]
fn a_device_can_leave() {
    let mut world = World::new(&[M, T]);
    world.append(Some(T), Act::Remove(T));
    let state = world.state();
    assert!(state.is_removed(id(T)) && state.conflicts().len() == 0);
}

#[test]
fn an_entry_of_a_later_version_is_kept_without_effect() {
    let (keys, mut book) = crate::testing::network();
    let genesis = book.entries().next().unwrap().id();
    let body = Body {
        network_id: Some(book.network_id()),
        parents: vec![genesis],
        author: Author::Device(keys.device_id()),
        lamport: 1,
        created_at: 0,
        operation: Operation::Unknown { code: 200, body: b"anything".to_vec() },
    };
    let entry = Entry::sign(body.clone(), keys.identity());
    let entry = Entry::decode(entry.encoded()).unwrap();
    book.insert(entry.clone()).unwrap();
    assert!(book.state().needs_update());
    assert_eq!(book.heads(), [entry.id()]);

    let wrong = Entry::sign(Body { lamport: 2, ..body }, keys.identity());
    assert!(matches!(book.insert(wrong), Err(crate::Error::InvalidEntry("wrong lamport number"))));
}

/// The number of the last entry of the honest beginning: `A` has added `M` and the thief, in either order.
const START: usize = 2;

/// A history where a thief attacks, and the entry by which an honest device removed it, if it did.
type Attack = (World, Option<EntryId>);

/// Every way to continue a history with one entry: the thief or its accomplice does anything after anything, or an
/// honest device removes the thief, with or without having seen what it did.
fn continuations((world, removal): &Attack) -> Vec<Attack> {
    let mut found = Vec::new();
    if removal.is_none() {
        for author in [A, M] {
            let mut views = vec![vec![START]];
            // A device that knows it was removed does not try.
            if is_active(&world.state(), author) {
                views.push(world.heads());
            }
            for parents in views {
                let mut next = world.clone();
                let position = next.put(&parents, Some(author), Act::Remove(T));
                let removal = next.graph.nodes()[position].entry.id();
                found.push((next, Some(removal)));
            }
        }
    }
    // The thief can pretend that it acted long ago, as soon as it was in the network.
    let mut views: Vec<Vec<usize>> = (1..world.len()).map(|position| vec![position]).collect();
    views.push(world.heads());
    for parents in views {
        for act in
            [Act::Remove(A), Act::Remove(M), Act::Remove(T), Act::Remove(X), Act::Add(X), Act::Add(M), Act::Add(T)]
        {
            for author in [T, X] {
                if world.knows(&parents, author) {
                    let mut next = world.clone();
                    next.put(&parents, Some(author), act);
                    found.push((next, *removal));
                }
            }
        }
    }
    found
}

/// Checks what must hold whatever the thief does.
fn check_attack((world, removal): &Attack) {
    let nodes = world.graph.nodes();
    let state = world.state();
    let describe = || world.describe();
    if let Some(removal) = world.graph.nodes().iter().find(|node| Some(node.entry.id()) == *removal) {
        // The removed thief never gets anything again, and neither does what it adds in secret.
        // An accomplice that was already a visible member can act like any other device, so it has to be removed too.
        let was_seen = nodes.iter().any(|node| node.precedes(removal) && super::labels::lists(node, id(X)));
        assert!(was_seen || !is_active(&state, T), "the thief is still active: {}", describe());
        assert!(was_seen || !is_active(&state, X), "the accomplice is active: {}", describe());
        // At worst, the honest devices are paused: never removed behind the back of the one that removed the thief.
        for victim in [A, M] {
            let was_removed_before = nodes
                .iter()
                .any(|node| super::labels::removed_device(node) == Some(id(victim)) && node.precedes(removal));
            let is_safe = was_seen || was_removed_before || !state.is_removed(id(victim));
            assert!(is_safe, "an honest device is removed: {}", describe());
        }
    }
    // An active honest device can always act, and settle the conflicts of the thief.
    // One exception: when a thief added first has `A` removed in the past, `M` may only owe its place to the thief, and
    // loses it with the thief. The app shows it, and the recovery key adds it again.
    let owes_its_place = |author| author == M && !is_active(&state, A) && super::labels::lists(&nodes[1], id(T));
    for author in [A, M].into_iter().filter(|&author| is_active(&state, author) && !owes_its_place(author)) {
        let mut next = world.clone();
        next.append(Some(author), Act::Rename(author));
        let name = next.state().active_device(id(author)).and_then(|device| device.name().map(str::to_owned));
        assert_eq!(name, Some(format!("name {}", next.len() - 1)), "silenced: {}", describe());
        let mut next = world.clone();
        next.append(Some(author), Act::Remove(X));
        next.append(Some(author), Act::Remove(T));
        let state = next.state();
        assert!(
            is_active(&state, author) && !is_active(&state, T) && !is_paused(&state, T),
            "cannot settle: {}",
            describe()
        );
        assert_eq!(state.conflicts().len(), 0, "conflicts remain: {}", describe());
    }
    // So can the recovery key, whatever happened.
    let mut next = world.clone();
    next.append(None, Act::Remove(X));
    next.append(None, Act::Remove(T));
    let state = next.state();
    let is_gone = [T, X].into_iter().all(|thief| !is_active(&state, thief) && !is_paused(&state, thief));
    assert!(is_gone && state.conflicts().len() == 0, "{}", describe());
}

#[test]
fn a_thief_never_wins_on_any_small_graph() {
    let mut histories: Vec<Attack> = vec![(World::new(&[M, T]), None), (World::new(&[T, M]), None)];
    let mut seen = HashSet::new();
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    for depth in 0..=4 {
        let share = histories.len().div_ceil(threads);
        let next: Vec<Vec<Attack>> = std::thread::scope(|scope| {
            let workers: Vec<_> = histories
                .chunks(share)
                .map(|histories| {
                    scope.spawn(move || {
                        histories.iter().for_each(check_attack);
                        if depth == 4 { Vec::new() } else { histories.iter().flat_map(continuations).collect() }
                    })
                })
                .collect();
            workers.into_iter().map(|worker| worker.join().unwrap()).collect()
        });
        // The same graph is reached in many orders.
        let is_new = |(world, removal): &Attack| seen.insert((world.graph.heads(), *removal));
        histories = next.into_iter().flatten().filter(is_new).collect();
    }
    assert!(seen.len() > 10_000, "only {} graphs", seen.len());
}

fn ancestors(node: &Node, by_id: &HashMap<EntryId, &Node>, found: &mut BTreeSet<EntryId>) {
    for parent in &node.entry.body.parents {
        if found.insert(*parent) {
            ancestors(by_id[parent], by_id, found);
        }
    }
}

/// The labels again, written directly from the specification without any optimisation, and applying the rules in the
/// opposite order.
fn reference_labels(nodes: &[&Node]) -> Vec<Label> {
    reference_labels_with(nodes, &mut HashMap::new())
}

/// `known` keeps the labels among the ancestors of each removal.
#[expect(clippy::too_many_lines, reason = "it follows the specification line by line")]
fn reference_labels_with(nodes: &[&Node], known: &mut HashMap<EntryId, Vec<(EntryId, Label)>>) -> Vec<Label> {
    let by_id: HashMap<EntryId, &Node> = nodes.iter().map(|node| (node.entry.id(), *node)).collect();
    let before: Vec<BTreeSet<usize>> = nodes
        .iter()
        .map(|node| {
            let mut found = BTreeSet::new();
            ancestors(node, &by_id, &mut found);
            (0..nodes.len()).filter(|&other| found.contains(&nodes[other].entry.id())).collect()
        })
        .collect();
    let author = |entry: usize| match nodes[entry].entry.author() {
        Author::Device(device) => Some(device),
        Author::Recovery => None,
    };
    let target = |entry: usize| match nodes[entry].entry.operation() {
        Operation::Remove(device) => Some(*device),
        _ => None,
    };
    let lists = |entry: usize, device: DeviceId| match nodes[entry].entry.operation() {
        Operation::Add(record) => record.device_id() == device,
        Operation::Genesis(genesis) => genesis.device.device_id() == device,
        _ => false,
    };
    let concurrent = |a: usize, b: usize| a != b && !before[a].contains(&b) && !before[b].contains(&a);
    let all = 0..nodes.len();
    let origins: Vec<Option<Vec<usize>>> = all
        .clone()
        .map(|entry| {
            let device = author(entry).filter(|_| entry != 0)?;
            Some(before[entry].iter().copied().filter(|&addition| lists(addition, device)).collect())
        })
        .collect();
    let is_attacker = |removal: usize| {
        target(removal).is_some_and(|device| before[removal].iter().any(|&addition| lists(addition, device)))
            && origins[removal].as_ref().is_none_or(|origins| !origins.is_empty())
    };
    let challenges = |removal: usize, entry: usize| {
        let device = author(entry).unwrap();
        concurrent(removal, entry)
            || (before[entry].contains(&removal)
                && !before[entry].iter().any(|&addition| {
                    author(addition).is_none() && lists(addition, device) && before[addition].contains(&removal)
                }))
    };
    // What each removal knew of the entries of its target.
    let mut stood: Vec<BTreeSet<usize>> = Vec::new();
    for removal in all.clone() {
        let id = nodes[removal].entry.id();
        if target(removal).is_some() && !known.contains_key(&id) {
            let past: Vec<&Node> = before[removal].iter().map(|&entry| nodes[entry]).collect();
            let labels = reference_labels_with(&past, known);
            known.insert(id, past.iter().map(|node| node.entry.id()).zip(labels).collect());
        }
        let labels = known.get(&id).into_iter().flatten().filter(|(_, label)| *label == Label::In);
        let ids: BTreeSet<EntryId> = labels.map(|(entry, _)| *entry).collect();
        stood.push(all.clone().filter(|&entry| ids.contains(&nodes[entry].entry.id())).collect());
    }
    let attacks = |removal: usize, entry: usize| {
        if entry == 0 || entry == removal || !is_attacker(removal) || target(removal) != author(entry) {
            return false;
        }
        challenges(removal, entry)
            || (before[removal].contains(&entry)
                && !stood[removal].contains(&entry)
                && before[removal]
                    .iter()
                    .any(|&other| is_attacker(other) && target(other) == author(entry) && challenges(other, entry)))
    };
    let mut labels = vec![Label::Undecided; nodes.len()];
    loop {
        let mut next = labels.clone();
        for entry in all.clone().rev() {
            let attackers: Vec<usize> = all.clone().filter(|&removal| attacks(removal, entry)).collect();
            // The label of the membership that an addition gives.
            let given = |addition: usize| {
                let device = author(entry).unwrap();
                let returned = |removal: usize| {
                    before[addition]
                        .iter()
                        .any(|&back| author(back).is_none() && lists(back, device) && before[back].contains(&removal))
                };
                let mut cancels = before[addition].iter().copied().filter(|&removal| {
                    author(addition).is_some()
                        && is_attacker(removal)
                        && target(removal) == Some(device)
                        && !returned(removal)
                });
                let cancels: Vec<Label> = cancels.by_ref().map(|removal| labels[removal]).collect();
                if labels[addition] == Label::Out || cancels.contains(&Label::In) {
                    Label::Out
                } else if labels[addition] == Label::In && cancels.iter().all(|&label| label == Label::Out) {
                    Label::In
                } else {
                    Label::Undecided
                }
            };
            let origins = &origins[entry];
            let stranger = origins.as_ref().is_some_and(|all| all.iter().all(|&origin| given(origin) == Label::Out));
            let member = origins.as_ref().is_none_or(|all| all.iter().any(|&origin| given(origin) == Label::In));
            if stranger || attackers.iter().any(|&removal| labels[removal] == Label::In) {
                next[entry] = Label::Out;
            } else if member && attackers.iter().all(|&removal| labels[removal] == Label::Out) {
                next[entry] = Label::In;
            }
        }
        if next == labels {
            return labels;
        }
        labels = next;
    }
}

/// A random history: for each entry, its author, what it does, its target, and which entries it follows.
fn histories() -> impl Strategy<Value = Vec<(u8, u8, u8, Vec<u8>)>> {
    prop::collection::vec((0..11_u8, 0..8_u8, 0..5_u8, prop::collection::vec(any::<u8>(), 1..3)), 1..14)
}

fn build(history: &[(u8, u8, u8, Vec<u8>)]) -> World {
    let mut world = World::new(&[M, T]);
    for (author, act, target, parents) in history {
        let parents: Vec<usize> = parents.iter().map(|&parent| usize::from(parent) % world.len()).collect();
        // Mostly devices, sometimes the recovery key.
        let author = (*author < 10).then_some(usize::from(*author % 5));
        let is_known = author.is_none_or(|author| world.knows(&parents, author));
        let target = usize::from(*target);
        let act = match act {
            0..=4 => Act::Remove(target),
            5..=6 => Act::Add(target),
            _ => Act::Rename(target),
        };
        if is_known {
            world.put(&parents, author, act);
        }
    }
    world
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2_000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn labels_match_the_specification(history in histories()) {
        let world = build(&history);
        let mut nodes: Vec<&Node> = world.graph.nodes().iter().collect();
        nodes.sort_unstable_by_key(|node| node.entry.order());
        let labels = label(&nodes);
        prop_assert_eq!(&labels.entries, &reference_labels(&nodes));
        // A device stands exactly when the next thing it does stands.
        for (device, label) in labels.devices {
            let number = (0..5).find(|&number| id(number) == device).unwrap();
            let mut next = world.clone();
            let position = next.append(Some(number), Act::Rename(number));
            let nodes: Vec<&Node> = next.graph.nodes().iter().collect();
            prop_assert_eq!(label, reference_labels(&nodes)[position]);
        }
    }

    #[test]
    fn the_order_of_arrival_does_not_matter(history in histories(), seed in any::<u64>()) {
        let world = build(&history);
        let mut waiting: Vec<Entry> = world.graph.nodes().iter().map(|node| node.entry.clone()).collect();
        let mut graph = Graph::default();
        let mut seed = seed;
        while !waiting.is_empty() {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let ready: Vec<usize> =
                (0..waiting.len()).filter(|&entry| graph.place(waiting[entry].clone()).is_some()).collect();
            let chosen = ready[usize::try_from(seed >> 33).unwrap() % ready.len()];
            let node = graph.place(waiting.remove(chosen)).unwrap();
            graph.push(node);
        }
        prop_assert_eq!(graph.heads(), world.graph.heads());
        prop_assert_eq!(compute(graph.nodes()), world.state());
    }

    /// Nobody is in two situations at once, and nobody inactive has a say.
    #[test]
    fn states_are_consistent(history in histories()) {
        let world = build(&history);
        let state = world.state();
        for number in 0..5 {
            let is_unrelated = state.unrelated().any(|device| device.device_id() == id(number));
            let situations =
                [is_active(&state, number), is_paused(&state, number), state.is_removed(id(number)), is_unrelated];
            let was_listed = world.graph.nodes().iter().any(|node| super::labels::lists(node, id(number)));
            let count = situations.iter().filter(|&&is| is).count();
            prop_assert_eq!(count, usize::from(was_listed), "{:?}", situations);
        }
        for conflict in state.conflicts() {
            // The author may be active: the recovery key can bring it back before the conflict is settled.
            prop_assert!(state.active_device(conflict.target).is_none());
        }
    }
}

/// When nothing is contested, removing or adding a device does just that, on many random graphs.
#[test]
fn a_removal_or_an_addition_does_what_it_says() {
    let active = |state: &State| (0..5).filter(|&number| is_active(state, number)).collect::<Vec<_>>();
    let mut checked = 0;
    for seed in 1..=40_000_u64 {
        let mut random = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut below = |limit: usize| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            usize::try_from(random >> 40).unwrap() % limit
        };
        let mut world = World::new(&[M, T]);
        for _ in 0..2 + below(9) {
            let author = (below(12) > 0).then(|| below(5));
            let parents = if below(3) == 0 { world.heads() } else { vec![below(world.len()), below(world.len())] };
            if author.is_none_or(|author| world.knows(&parents, author)) {
                let act = if below(10) < 6 { Act::Remove(below(5)) } else { Act::Add(below(5)) };
                world.put(&parents, author, act);
            }
        }
        let state = world.state();
        if state.conflicts().len() > 0 || state.paused().len() > 0 {
            continue;
        }
        let now = active(&state);
        for (&author, target) in now.iter().flat_map(|author| (0..5).map(move |target| (author, target))) {
            let mut next = world.clone();
            if now.contains(&target) && target != author {
                next.append(Some(author), Act::Remove(target));
                let expected: Vec<usize> = now.iter().copied().filter(|&number| number != target).collect();
                assert_eq!(active(&next.state()), expected, "{author} removes {target}: {}", world.describe());
            } else if state.unrelated().any(|device| device.device_id() == id(target)) {
                next.append(Some(author), Act::Add(target));
                assert!(is_active(&next.state(), target), "{author} adds {target}: {}", world.describe());
            } else {
                continue;
            }
            checked += 1;
        }
    }
    assert!(checked > 10_000, "only {checked} checks");
}
