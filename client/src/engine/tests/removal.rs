//! What happens to a device that was removed, and to what goes to it.

use super::links::local_world;
use super::*;
use crate::relay::{Command, Connector, Host, Link, synchronise};
use navette_core::book::Restart;
use navette_core::lan::Frame;
use navette_core::recovery::RecoveryWords;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[test]
fn a_removed_device_is_disconnected() {
    let mut world = local_world(3);
    let removed = world.devices[2].id;
    change(&mut world, 0, Operation::Remove(removed));
    world.wait(RENEWAL_DELAY);
    assert!(!world.is_linked(0, 2) && !world.is_linked(1, 2) && world.is_linked(0, 1));
    // The others still know its old secret, but they only listen to what it says of the book.
    assert!(world.link(0, 2));
    copy(&mut world, 0, "secret");
    world.run();
    world.wait(15_000);
    assert!(!world.is_linked(0, 2));
    assert_eq!((world.pasted(1), world.pasted(2)), (vec!["secret".to_owned()], vec![]));
}

#[test]
fn a_removed_device_learns_it_and_nothing_else() {
    let mut world = local_world(3);
    world.unlink(2);
    let (kept, removed) = (world.devices[1].id, world.devices[2].id);
    change(&mut world, 0, Operation::Rename(kept, "before".to_owned()));
    change(&mut world, 0, Operation::Remove(removed));
    world.wait(RENEWAL_DELAY);
    change(&mut world, 0, Operation::Rename(kept, "after".to_owned()));
    world.run();
    copy(&mut world, 2, "still there");
    assert!(world.engine(2).awaited(ItemId([0; 16])).is_empty() && !world.engine(2).is_removed());

    // Another device than the one that removed it tells it.
    assert!(world.link(1, 2));
    world.run();
    assert!(world.engine(2).is_removed() && world.engine(2).connected_devices().is_empty());
    let state = world.engine(2).membership().book().state().clone();
    assert_eq!(state.active_device(kept).and_then(|device| device.name()), Some("before"));
    assert_eq!((world.pasted(0), world.pasted(1)), (vec![], vec![]));
    // It does not send anything anymore, and does not come back.
    let clock = world.clock();
    assert_eq!(world.engine(2).clipboard_recipients(), []);
    assert!(world.engine(2).send_to(&TEXT, Source::Bytes(b"a"), &[kept], clock).is_err());
    // Later connections only talk of the book, for a moment.
    copy(&mut world, 1, "between the others");
    assert!(!world.is_linked(1, 2) && world.link(1, 2));
    world.run();
    world.wait(15_000);
    assert!(!world.is_linked(1, 2));
    assert_eq!(world.pasted(2), [""; 0]);
    world.restart(2);
    assert!(world.engine(2).is_removed());
}

/// A thief removes device 1, which learns it. Device 0 did not know it and removed the thief: this undoes it.
#[test]
fn a_device_removed_by_a_thief_comes_back() {
    let mut world = local_world(3);
    world.unlink(0);
    let (owner, thief) = (world.devices[1].id, world.devices[2].id);
    change(&mut world, 2, Operation::Remove(owner));
    world.run();
    world.link(1, 2);
    world.run();
    assert!(world.engine(1).is_removed());
    world.unlink(1);
    change(&mut world, 0, Operation::Remove(thief));
    world.wait(RENEWAL_DELAY);
    assert!(world.link(0, 1));
    world.run();
    assert!(!world.engine(1).is_removed());
    copy(&mut world, 0, "welcome back");
    world.run();
    assert_eq!(world.pasted(1), ["welcome back"]);
}

/// The same, with a relay: the owner is not allowed there anymore.
#[test]
fn a_device_removed_by_a_thief_comes_back_through_the_relay() {
    let mut world = world(3);
    let (owner, thief) = (world.devices[1].id, world.devices[2].id);
    world.disconnect(0);
    change(&mut world, 0, Operation::Rename(owner, "Marie's laptop".to_owned()));
    change(&mut world, 2, Operation::Remove(owner));
    world.run();
    world.wait(RENEWAL_DELAY);
    assert!(!world.is_connected(1) && !world.is_allowed(1));
    assert!(world.link(1, 2));
    world.run();
    assert!(world.engine(1).is_removed());
    assert_sleeps(&mut world, 1);
    world.unlink(1);
    assert_sleeps(&mut world, 1);
    change(&mut world, 0, Operation::Remove(thief));
    assert!(world.connect(0));
    world.run();
    world.wait(RENEWAL_DELAY);
    assert!(world.is_allowed(1) && world.connect(1));
    world.run();
    assert!(!world.engine(1).is_removed());
    copy(&mut world, 0, "welcome back");
    world.run();
    assert_eq!(world.pasted(1), ["welcome back"]);
    assert!(!world.has_seen("Marie's laptop"));
}

/// Device 0 knows it, and device 1 does not at first.
#[test]
fn a_removed_device_keeps_nobody_awake() {
    let mut world = local_world(3);
    world.unlink(1);
    let removed = world.devices[2].id;
    change(&mut world, 0, Operation::Remove(removed));
    world.wait(RENEWAL_DELAY);
    assert!(world.link(0, 2));
    world.run();
    assert!(world.engine(2).is_removed());
    for other in [0, 1, 0, 1] {
        world.unlink(2);
        assert!(world.link(2, other));
        assert!((0..200).any(|_| !world.step()), "they never stop talking");
        (0..3).for_each(|number| assert_sleeps(&mut world, number));
        world.wait(16_000);
        assert!(!world.is_linked(2, other));
    }
}

/// Device 2 sends a large file to device 3, which does not know its removal, and learns it from device 1 meanwhile.
#[test]
fn a_device_that_knows_it_was_removed_says_nothing_more() {
    let mut world = local_world(4);
    world.unlink(2);
    world.unlink(3);
    let (removed, other) = (world.devices[2].id, world.devices[3].id);
    change(&mut world, 0, Operation::Remove(removed));
    world.wait(RENEWAL_DELAY);
    assert!(world.link(2, 3));
    world.run();
    let item = send_file(&mut world, 2, &[3], &vec![5; 5_500_000]);
    for _ in 0..10 {
        world.step();
    }
    assert!(world.link(1, 2));
    world.run();
    assert!(world.engine(2).is_removed() && !world.is_linked(2, 3));
    assert_eq!(world.engine(3).files().len(), 0);
    let lost = Event::Lost { item, device: other };
    assert!(world.devices[2].events.contains(&lost) && world.engine(2).awaited(item).is_empty());
    // It tells the others, which then send it nothing either.
    assert!(world.link(2, 3));
    world.run();
    assert!(world.engine(3).membership().book().state().is_removed(removed));
    copy(&mut world, 3, "for the others");
    world.run();
    assert_eq!(world.pasted(2), [""; 0]);
}

#[test]
fn the_relay_does_not_read_what_is_told_to_a_removed_device() {
    let mut world = world(3);
    let (kept, removed) = (world.devices[1].id, world.devices[2].id);
    // The device that is removed was away: it does not know the last names.
    world.disconnect(2);
    change(&mut world, 0, Operation::Rename(kept, "Marie's laptop".to_owned()));
    world.run();
    change(&mut world, 0, Operation::Remove(removed));
    world.run();
    world.wait(RENEWAL_DELAY);
    assert!(world.link(0, 2));
    world.run();
    assert!(world.engine(2).is_removed() && !world.has_seen("Marie's laptop"));
}

#[test]
fn a_removed_recipient_is_not_waited_for() {
    let mut world = local_world(3);
    world.unlink(1);
    let item = send_file(&mut world, 0, &[1, 2], b"file");
    world.run();
    let removed = world.devices[1].id;
    assert_eq!(world.engine(0).awaited(item), [removed]);
    change(&mut world, 0, Operation::Remove(removed));
    world.run();
    assert!(world.devices[0].events.contains(&Event::Lost { item, device: removed }));
    assert_eq!(world.engine(0).awaited(item), []);
    world.wait(25 * HOUR);
    let is_failure = |event: &Event| matches!(event, Event::Failed(_) | Event::Expired(_));
    assert!(!world.devices[0].events.iter().any(is_failure));
}

#[test]
fn a_device_removed_long_ago_is_refused() {
    let mut world = local_world(3);
    world.unlink(2);
    let removed = world.devices[2].id;
    change(&mut world, 0, Operation::Remove(removed));
    world.run();
    world.wait(8 * 24 * HOUR);
    assert!(!world.link(2, 1));
}

#[test]
fn a_removed_device_cannot_fill_the_inbox() {
    let mut world = local_world(3);
    let removed = world.devices[2].id;
    change(&mut world, 0, Operation::Remove(removed));
    world.wait(RENEWAL_DELAY);
    assert!(world.link(2, 0));
    let (clock, good) = (world.clock(), world.devices[1].id);
    let start = |number| Frame::Start { packet: [number; 16], age: 0, length: 1_000 };
    let mut postponed = 0;
    for number in 0..100 {
        world.engine(0).link_received(removed, start(number), clock).unwrap();
    }
    while let Some(frame) = world.engine(0).link_next(removed, clock).unwrap() {
        postponed += usize::from(matches!(Frame::decode(&frame), Ok(Some(Frame::Postponed(_)))));
    }
    assert_eq!(postponed, 84);
    world.engine(0).link_received(good, start(200), clock).unwrap();
    world.run();
    let from_good = world.engine(0).link_next(good, clock).unwrap();
    assert_eq!(from_good, None, "it is taken");
}

/// Records how the connection to the relay goes.
struct Links(Arc<Mutex<Vec<Link>>>);

impl Host for Links {
    fn clock(&self) -> Clock {
        relay::clock(200_000)
    }
    fn event(&mut self, _: Event) {}
    fn link(&mut self, link: Link) {
        self.0.lock().unwrap().push(link);
    }
    fn storage_failed(&mut self, _: Error) {}
}

/// The person takes the network back with the words, on the device that was removed.
#[test]
fn a_removed_device_connects_again_after_a_recovery() {
    let mut world = world(3);
    let removed = world.devices[2].id;
    change(&mut world, 0, Operation::Remove(removed));
    world.run();
    world.wait(RENEWAL_DELAY);
    assert!(world.link(1, 2));
    world.run();
    assert!(world.engine(2).is_removed());

    let engine = world.devices[2].engine.take().unwrap();
    let words = RecoveryWords::from_entropy([7; 16]).keys().unwrap();
    let own = engine.membership().keys().record(navette_core::device::DeviceKind::Laptop, "back").unwrap();
    let (mut book, mut secrets) = (engine.membership().book().clone(), engine.membership().secrets().clone());
    let setting = book.state().relay().cloned();
    let restart = Restart { device: own.device_id(), devices: &[own], relay: setting, new_recovery: None };
    let clock = relay::clock(200_000);
    book.reset(&mut rng::system_rng().unwrap(), &mut secrets, &words, restart, clock.wall).unwrap();

    let links = Arc::new(Mutex::new(Vec::new()));
    let (host, tries) = (Links(Arc::clone(&links)), || links.lock().unwrap().contains(&Link::Connecting));
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    runtime.block_on(async {
        let (commands, receiver) = tokio::sync::mpsc::unbounded_channel();
        let connector = Connector::new([]).unwrap();
        let task = tokio::spawn(synchronise(engine, connector, host, Duration::from_mins(1), receiver));
        let wait = || tokio::time::sleep(Duration::from_millis(300));
        wait().await;
        assert!(!tries(), "the relay refuses it");
        let recover = move |engine: &mut Engine, clock| engine.recovered(book, secrets, clock).unwrap();
        commands.send(Command::Run(Box::new(recover))).unwrap();
        wait().await;
        assert!(tries());
        commands.send(Command::Stop).unwrap();
        assert!(!task.await.unwrap().is_removed());
    });
}
