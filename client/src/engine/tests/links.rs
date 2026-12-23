//! Direct connections, without a relay and together with one.

use super::*;
use navette_core::lan::Frame;

const CATCH_UP: u64 = 10_000;

/// A network without a relay, whose devices all met once.
fn local_world(count: usize) -> World {
    let mut world = World::local(count);
    link_all(&mut world);
    for device in &mut world.devices {
        device.events.clear();
    }
    world
}

fn link_all(world: &mut World) {
    for one in 0..world.devices.len() {
        for two in one + 1..world.devices.len() {
            if !world.is_linked(one, two) {
                assert!(world.link(one, two), "{one} and {two}");
            }
        }
    }
    world.run();
}

#[test]
fn a_copy_goes_directly() {
    let mut world = local_world(3);
    let sent = copy(&mut world, 0, "hello");
    world.run();
    assert_eq!((world.pasted(1), world.pasted(2)), (vec!["hello".to_owned()], vec!["hello".to_owned()]));
    for number in [1, 2] {
        let device = world.devices[number].id;
        let delivered = Event::Delivered { item: sent.items[0], device, is_kept: true };
        assert!(world.devices[0].events.contains(&delivered));
    }
    let clock = world.clock();
    assert!(world.engine(0).next_time(clock) > clock.steady + 60_000, "it does not wake up for nothing");
}

#[test]
fn an_absent_device_gets_the_latest_copy_and_every_file() {
    let mut world = local_world(3);
    world.unlink(1);
    for text in ["one", "two"] {
        copy(&mut world, 0, text);
        world.wait(1_000);
    }
    copy(&mut world, 2, "three");
    send_file(&mut world, 0, &[1], b"first");
    send_file(&mut world, 0, &[1], b"second");
    world.wait(HOUR);
    world.restart(0);
    link_all(&mut world);
    assert_eq!(world.pasted(1), ["three"]);
    assert_eq!(world.engine(1).files().len(), 2);
    // It is not said that a copy failed, only a file.
    world.unlink(1);
    copy(&mut world, 0, "four");
    let file = send_file(&mut world, 0, &[1], b"third");
    world.wait(25 * HOUR);
    let failures = |event: &&Event| matches!(event, Event::Failed(_) | Event::Expired(_));
    let events: Vec<_> = world.devices[0].events.iter().filter(failures).collect();
    assert_eq!(events, [&Event::Failed(file)]);
    assert!(world.devices[0].events.iter().any(|event| matches!(event, Event::Missed(_))));
}

#[test]
fn a_file_survives_cuts_of_the_link() {
    let bytes: Vec<u8> = (0..=255_u8).cycle().take(900_000).collect();
    for cut in 0..30 {
        let mut world = local_world(2);
        let item = send_file(&mut world, 0, &[1], &bytes);
        world.cut_links_after = Some(cut);
        world.run();
        world.cut_links_after = None;
        if cut % 2 == 0 {
            world.restart(0);
            world.restart(1);
        }
        link_all(&mut world);
        let files = world.engine(1).files().to_vec();
        assert_eq!(files.len(), 1, "cut after {cut}");
        assert!(std::fs::read(&files[0].path).unwrap() == bytes);
        let delivered = Event::Delivered { item, device: world.devices[1].id, is_kept: true };
        assert_eq!(world.devices[0].events.iter().filter(|event| **event == delivered).count(), 1, "cut after {cut}");
    }
}

#[test]
fn a_change_travels_from_device_to_device() {
    let mut world = local_world(3);
    world.unlink(2);
    let id = world.devices[0].id;
    change(&mut world, 0, Operation::Rename(id, "new name".to_owned()));
    world.run();
    // Device 2 only meets device 1.
    assert!(world.link(1, 2));
    world.run();
    assert_same_book(&mut world);
}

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
    world.unlink(2);
    assert!(!world.link(1, 2));
    world.restart(2);
    assert!(world.engine(2).is_removed());
}

#[test]
fn both_ways_deliver_once() {
    let mut world = world(3);
    assert!(world.link(0, 1));
    world.run();
    copy(&mut world, 0, "hello");
    let file = send_file(&mut world, 0, &[1, 2], &vec![1; 2_000_000]);
    world.run();
    for number in [1, 2] {
        assert_eq!(world.pasted(number), ["hello"]);
        assert_eq!(world.engine(number).files().len(), 1);
        let delivered = Event::Delivered { item: file, device: world.devices[number].id, is_kept: true };
        assert_eq!(world.devices[0].events.iter().filter(|event| **event == delivered).count(), 1);
    }
    assert_eq!((0..3).map(|number| world.waiting(number)).sum::<usize>(), 0);
}

#[test]
fn the_relay_is_used_when_a_device_stops_answering() {
    let mut world = world(2);
    assert!(world.link(0, 1));
    world.run();
    // Its frames are lost, and nobody knows it yet.
    let (clock, other) = (world.clock(), world.devices[1].id);
    copy(&mut world, 0, "hello");
    while world.engine(0).link_next(other, clock).unwrap().is_some() {}
    world.wait(5_000);
    assert_eq!(world.pasted(1), ["hello"]);
}

#[test]
fn a_large_file_only_goes_directly() {
    let mut world = local_world(2);
    let to = [world.devices[1].id];
    let clock = world.clock();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("large");
    let file = File::create(&path).unwrap();
    file.set_len(MAX_CONTENT_LEN + 1).unwrap();
    let description = Description::new(Kind::File { name: None });
    let source = || Source::File(&path);
    world.engine(0).send_to(&description, source(), &to, clock).unwrap();
    world.run();
    assert_eq!(world.engine(1).files().len(), 1);
    world.unlink(1);
    assert!(world.engine(0).send_to(&description, source(), &to, clock).is_err());
}

/// The way back is always open for a while: the one that was away learns the new secrets.
#[test]
fn a_device_that_missed_many_changes_comes_back() {
    let mut world = local_world(5);
    world.unlink(1);
    for number in [3, 4] {
        let removed = world.devices[number].id;
        change(&mut world, 0, Operation::Remove(removed));
        world.wait(RENEWAL_DELAY);
    }
    assert!(world.link(0, 1));
    world.run();
    copy(&mut world, 0, "welcome back");
    world.run();
    assert_eq!(world.pasted(1), ["welcome back"]);
}

#[test]
fn devices_that_removed_each_other_are_in_conflict_whatever_the_order() {
    for order in [[0, 1], [1, 0]] {
        let mut world = local_world(3);
        world.unlink(0);
        world.unlink(1);
        let ids = [world.devices[0].id, world.devices[1].id];
        change(&mut world, 0, Operation::Remove(ids[1]));
        change(&mut world, 1, Operation::Remove(ids[0]));
        for number in order {
            assert!(world.link(2, number));
            world.run();
        }
        let state = world.engine(2).membership().book().state().clone();
        assert_eq!((state.conflicts().len(), state.paused().len()), (2, 2), "{order:?}");
    }
}

#[test]
fn a_conflict_is_known_even_with_many_other_packets_waiting() {
    let mut world = local_world(3);
    world.unlink(0);
    world.unlink(1);
    let (clock, ids) = (world.clock(), [0, 1, 2].map(|number: usize| world.devices[number].id));
    for number in 0..200 {
        // A later version may have small packets of its own.
        let packet = Packet::Announcements(Vec::new()).encode().unwrap();
        let id = [number; 16];
        let content = Content::Small(packet);
        world.engine(1).outbox.add(id, vec![ids[2]], content, 24 * HOUR, clock);
    }
    change(&mut world, 0, Operation::Remove(ids[1]));
    change(&mut world, 1, Operation::Remove(ids[0]));
    for number in [0, 1] {
        assert!(world.link(2, number));
        world.run();
    }
    assert_eq!(world.engine(2).membership().book().state().conflicts().len(), 2);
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
fn a_copy_is_placed_even_if_the_link_is_lost_just_after() {
    for cut in 0..25 {
        let mut world = local_world(2);
        world.unlink(1);
        copy(&mut world, 0, "hello");
        assert!(world.link(0, 1));
        world.cut_links_after = Some(cut);
        world.run();
        world.cut_links_after = None;
        world.wait(CATCH_UP);
        let first = world.pasted(1);
        link_all(&mut world);
        world.wait(CATCH_UP);
        assert_eq!([first, world.pasted(1)].concat(), ["hello"], "cut after {cut}");
    }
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

#[test]
fn a_postponed_file_comes_later() {
    let mut world = local_world(2);
    let item = send_file(&mut world, 0, &[1], b"file");
    let (clock, other) = (world.clock(), world.devices[1].id);
    let mut packet = None;
    while let Some(frame) = world.engine(0).link_next(other, clock).unwrap() {
        if let Some(Frame::Start { packet: id, .. }) = Frame::decode(&frame).unwrap() {
            packet = Some(id);
        }
    }
    world.engine(0).link_received(other, Frame::Postponed(packet.unwrap()), clock).unwrap();
    world.wait(30_000);
    assert_eq!(world.engine(1).files(), []);
    let now = world.clock();
    let next = world.engine(0).next_time(now);
    assert_eq!(next, clock.steady + 60_000);
    world.wait(30_000);
    assert_eq!(world.engine(1).files()[0].item, item);
}

#[test]
fn a_full_relay_does_not_keep_a_linked_device_awake() {
    let mut world = world(2);
    world.is_full = true;
    send_file(&mut world, 0, &[1], &vec![1; 3_000_000]);
    world.run();
    let other = world.devices[1].id;
    assert!(world.link(0, 1));
    for step in 0..70 {
        world.time += 1_000;
        let clock = world.clock();
        // A slow transfer that goes on.
        if step % 2 == 0 {
            let _ = world.engine(0).link_next(other, clock).unwrap();
        }
        world.engine(0).link_received(other, Frame::Pong, clock).unwrap();
        world.engine(0).tick(clock).unwrap();
        assert!(world.engine(0).next_time(clock) > clock.steady, "after {step} seconds");
    }
}

#[test]
fn nothing_is_lost_with_links_1() {
    nothing_is_lost_with_links(1..=10);
}

#[test]
fn nothing_is_lost_with_links_2() {
    nothing_is_lost_with_links(11..=20);
}

#[test]
fn nothing_is_lost_with_links_3() {
    nothing_is_lost_with_links(21..=30);
}

#[test]
fn nothing_is_lost_with_links_4() {
    nothing_is_lost_with_links(31..=40);
}

fn nothing_is_lost_with_links(seeds: std::ops::RangeInclusive<u64>) {
    for seed in seeds {
        let mut random = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut below = |limit: usize| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            usize::try_from(random >> 40).unwrap() % limit
        };
        let has_relay = seed % 2 == 0;
        let mut world = if has_relay { world(3) } else { local_world(3) };
        let mut files = 0;
        for step in 0..40 {
            let number = below(3);
            match below(11) {
                0 => world.unlink(number),
                1..=3 => {
                    world.link(number, (number + 1) % 3);
                }
                4 => world.restart(number),
                5 => world.cut_links_after = Some(below(30)),
                6 => {
                    let id = world.devices[below(3)].id;
                    change(&mut world, number, Operation::Rename(id, format!("name {step}")));
                }
                7 => {
                    let others: Vec<usize> = (0..3).filter(|&other| other != number).collect();
                    // Some are large enough to go on from where they stopped.
                    let length = below(if step % 4 == 0 { 3_000_000 } else { 500_000 });
                    send_file(&mut world, number, &others, &vec![7; length]);
                    files += 2;
                }
                8 => {
                    copy(&mut world, number, &format!("copy {step}"));
                }
                9 if has_relay => world.disconnect(number),
                10 if has_relay => {
                    world.connect(number);
                }
                _ => {}
            }
            let time = below(3_000);
            world.wait(u64::try_from(time).unwrap());
        }
        (world.cut_after, world.cut_links_after) = (None, None);
        world.time += 1_000;
        copy(&mut world, 0, "last");
        if has_relay {
            (0..3).for_each(|number| assert!(world.connect(number)));
        }
        link_all(&mut world);
        world.wait(RENEWAL_DELAY);
        assert_same_book(&mut world);
        let received: usize = (0..3).map(|number| world.engine(number).files().len()).sum();
        assert_eq!(received, files, "seed {seed}");
        for number in [1, 2] {
            assert_eq!(world.pasted(number).last().map(String::as_str), Some("last"), "seed {seed}");
        }
        assert_eq!((0..3).map(|number| world.waiting(number)).sum::<usize>(), 0, "seed {seed}");
    }
}
