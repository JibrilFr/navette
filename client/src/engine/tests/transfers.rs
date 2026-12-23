//! Large files: how far they are, how they go on after a cut, and how they are stopped.

use super::*;
use navette_core::lan::Frame;

/// It is sent in more than 80 pieces.
fn large() -> Vec<u8> {
    (0_u32..).flat_map(|word| word.wrapping_mul(0x9E37_79B1).to_le_bytes()).take(5_500_000).collect()
}

/// A file starts to go from device 0 to device 1, and is cut after so many frames.
fn interrupted(frames: usize) -> (World, ItemId) {
    let mut world = World::local(2);
    assert!(world.link(0, 1));
    world.run();
    let item = send_file(&mut world, 0, &[1], &large());
    world.cut_links_after = Some(frames);
    world.run();
    world.cut_links_after = None;
    (world, item)
}

fn assert_received(world: &mut World) {
    let files = world.engine(1).files().to_vec();
    assert_eq!(files.len(), 1);
    assert!(std::fs::read(&files[0].path).unwrap() == large());
    let left = world.devices[1].engine_directory().join("incoming");
    assert_eq!(std::fs::read_dir(left).unwrap().count(), 0, "nothing is left behind");
}

#[test]
fn a_large_file_goes_on_from_where_it_stopped() {
    for (frames, is_restarted) in [(50, false), (60, true)] {
        let (mut world, item) = interrupted(frames);
        assert_eq!(world.engine(1).files(), []);
        if is_restarted {
            world.restart(0);
            world.restart(1);
        }
        assert!(world.link(0, 1));
        world.run();
        assert!(matches!(world.resumed_at[..], [position] if position > 2_000_000), "{:?}", world.resumed_at);
        assert_received(&mut world);
        let delivered = Event::Delivered { item, device: world.devices[1].id, is_kept: true };
        assert!(world.devices[0].events.contains(&delivered));
    }
}

#[test]
fn a_damaged_start_is_not_trusted() {
    let (mut world, _) = interrupted(60);
    let directory = world.devices[1].engine_directory().join("incoming");
    let path = std::fs::read_dir(directory).unwrap().next().unwrap().unwrap().path();
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[1_000_000] ^= 1;
    std::fs::write(&path, bytes).unwrap();
    assert!(world.link(0, 1));
    world.run();
    assert_eq!((world.resumed_at.len(), world.engine(1).files().len()), (1, 0));
    // It comes again, entirely.
    world.wait(60_000);
    assert_eq!(world.resumed_at.len(), 1);
    assert_received(&mut world);
}

#[test]
fn the_start_of_a_file_that_is_not_sent_anymore_is_erased() {
    let (mut world, item) = interrupted(60);
    let clock = world.clock();
    world.engine(0).cancel(item, clock).unwrap();
    assert!(world.link(0, 1));
    world.run();
    let directory = world.devices[1].engine_directory().join("incoming");
    assert_eq!(std::fs::read_dir(directory).unwrap().count(), 0);
    assert_eq!((world.resumed_at.len(), world.engine(1).files().len()), (0, 0));
}

/// Lets the file go halfway on a direct connection, or through the relay.
fn halfway(is_linked: bool) -> (World, ItemId) {
    let mut world = if is_linked { World::local(2) } else { world(2) };
    if is_linked {
        assert!(world.link(0, 1));
    }
    world.run();
    let item = send_file(&mut world, 0, &[1], &large());
    for _ in 0..1_000 {
        let coming = transfers(&mut world, 1);
        if coming.first().is_some_and(|transfer| transfer.done > 2_000_000) {
            return (world, item);
        }
        world.step();
    }
    panic!("it does not come");
}

#[test]
fn both_sides_see_how_far_a_file_is() {
    let (mut world, item) = halfway(true);
    let ids = [world.devices[0].id, world.devices[1].id];
    let (sent, received) = (transfers(&mut world, 0), transfers(&mut world, 1));
    let ([sent], [received]) = (&sent[..], &received[..]) else { panic!("{sent:?} {received:?}") };
    assert_eq!((sent.item, sent.is_sent, sent.device, &sent.name), (item, true, Some(ids[1]), &None));
    let name = Some("photo.jpg".to_owned());
    assert_eq!((received.item, received.is_sent, received.device), (item, false, Some(ids[0])));
    assert_eq!((&received.name, received.length), (&name, sent.length));
    assert!(sent.done >= received.done && sent.length > 5_500_000);
    world.run();
    assert_received(&mut world);
    assert!(transfers(&mut world, 0).is_empty() && transfers(&mut world, 1).is_empty());
}

#[test]
fn a_file_can_be_stopped_by_its_sender() {
    for is_linked in [true, false] {
        let (mut world, item) = halfway(is_linked);
        let clock = world.clock();
        world.engine(0).cancel(item, clock).unwrap();
        world.run();
        if !is_linked {
            assert_eq!(world.waiting(1), 0);
            continue;
        }
        assert!(world.engine(1).files().is_empty() && transfers(&mut world, 1).is_empty());
        assert!(transfers(&mut world, 0).is_empty() && world.engine(0).awaited(item).is_empty());
    }
}

#[test]
fn a_file_can_be_refused_by_its_recipient() {
    for is_linked in [true, false] {
        let (mut world, item) = halfway(is_linked);
        let (clock, device) = (world.clock(), world.devices[1].id);
        world.engine(1).refuse(item, clock).unwrap();
        assert!(world.engine(1).refuse(item, clock).is_err());
        world.run();
        assert!(world.engine(1).files().is_empty() && transfers(&mut world, 1).is_empty());
        assert!(world.devices[0].events.contains(&Event::Refused { item, device }));
        assert!(transfers(&mut world, 0).is_empty() && world.engine(0).awaited(item).is_empty());
        assert_eq!(world.waiting(0) + world.waiting(1), 0);
        // Everything else still goes.
        send_file(&mut world, 0, &[1], b"other");
        world.run();
        assert_eq!(world.engine(1).files().len(), 1);
    }
}

#[test]
fn a_large_item_is_opened_apart() {
    let mut world = World::local(2);
    assert!(world.link(0, 1));
    world.run();
    world.opens_later = true;
    let item = send_file(&mut world, 0, &[1], &vec![7; 17 * 1024 * 1024]);
    world.run();
    assert_eq!((world.opening.len(), world.engine(1).files().len()), (1, 0));
    // Everything else goes on, and the link can be lost meanwhile.
    copy(&mut world, 0, "hello");
    world.run();
    assert_eq!(world.pasted(1), ["hello"]);
    world.unlink(1);
    assert!(world.link(0, 1));
    world.run();
    assert_eq!(world.opening.len(), 1);
    world.open_items();
    world.run();
    assert_eq!(world.engine(1).files().len(), 1);
    let delivered = Event::Delivered { item, device: world.devices[1].id, is_kept: true };
    assert_eq!(world.devices[0].events.iter().filter(|event| **event == delivered).count(), 1);
}

#[test]
fn what_is_opened_when_the_app_stops_comes_again() {
    let mut world = World::local(2);
    assert!(world.link(0, 1));
    world.run();
    world.opens_later = true;
    send_file(&mut world, 0, &[1], &vec![7; 17 * 1024 * 1024]);
    world.run();
    world.engine(1).stop_opening();
    world.open_items();
    assert_eq!(world.engine(1).files(), []);
    world.opens_later = false;
    world.restart(1);
    assert!(world.link(0, 1));
    world.run();
    assert_eq!(world.engine(1).files().len(), 1);
}

/// It is opened apart.
const BIG: usize = 17 * 1024 * 1024;

/// Device 1 has all of a file, and is still verifying it.
fn verifying(mut world: World) -> (World, ItemId) {
    world.run();
    world.opens_later = true;
    let item = send_file(&mut world, 0, &[1], &vec![7; BIG]);
    world.run();
    assert_eq!(world.opening.len(), 1);
    (world, item)
}

fn linked(mut world: World) -> World {
    assert!(world.link(0, 1));
    world.run();
    // Long enough for the start of the connection to be over.
    world.wait(6_000);
    world
}

/// A real connection takes several frames before the other device can answer.
#[test]
fn a_link_that_comes_back_during_the_verification_stays_open() {
    let (mut world, _) = verifying(linked(World::local(2)));
    world.unlink(1);
    assert!(world.link(0, 1));
    let (clock, ids) = (world.clock(), [world.devices[0].id, world.devices[1].id]);
    for _ in 0..50 {
        for (from, to) in [(0, 1), (1, 0)] {
            let mut burst = Vec::new();
            while burst.len() < 4
                && let Some(frame) = world.engine(from).link_next(ids[to], clock).unwrap()
            {
                burst.push(Frame::decode(&frame).unwrap().unwrap());
            }
            for frame in burst {
                world.engine(to).link_received(ids[from], frame, clock).unwrap();
            }
        }
    }
    world.open_items();
    world.run();
    assert_eq!(world.engine(1).files().len(), 1);
}

#[test]
fn a_device_that_verifies_a_file_is_not_silent() {
    let (mut world, item) = verifying(linked(world(2)));
    world.wait(5_000);
    let (clock, to) = (world.clock(), [world.devices[1].id]);
    assert_eq!(world.waiting(1), 0, "the relay does not need the file");
    assert_eq!(world.engine(0).max_file_len(&to, clock), MAX_LOCAL_LEN);
    world.open_items();
    world.run();
    assert!(world.devices[0].events.contains(&Event::Delivered { item, device: to[0], is_kept: true }));
    // It is not trusted for ever.
    let (mut world, _) = verifying(linked(world));
    world.wait(11 * 60_000);
    assert_eq!(world.waiting(1), 1);
}

/// The disk of device 1 fails while it verifies the file.
fn fail(world: &mut World, item: ItemId) {
    let (_, mut large) = world.opening.pop().unwrap();
    block(world, item);
    large.run();
    std::fs::remove_dir(world.devices[1].engine_directory().join("received").join(hex(item.as_bytes()))).unwrap();
    let clock = world.clock();
    world.engine(1).opened(*large, clock).unwrap();
}

#[test]
fn a_file_that_comes_both_ways_is_verified_once_at_a_time() {
    for first_fails in [false, true] {
        let (mut world, item) = verifying(linked(world(2)));
        // The relay gives it too.
        world.wait(11 * 60_000);
        assert_eq!((world.opening.len(), world.waiting(1)), (1, 1));
        if first_fails {
            fail(&mut world, item);
            world.run();
            assert_eq!((world.opening.len(), world.engine(1).files().len()), (1, 0));
        }
        world.open_items();
        world.run();
        assert_eq!((world.engine(1).files().len(), world.waiting(1)), (1, 0), "the first one fails: {first_fails}");
        assert!(world.opening.is_empty());
    }
}

/// A hostile relay sends nonsense while the file is verified, then the whole file again.
#[test]
fn a_relay_cannot_erase_a_file_that_was_confirmed() {
    let (mut world, item) = verifying(world(2));
    let clock = world.clock();
    for part in world.parts_after_nonsense(1) {
        world.engine(1).receive(&part, clock).unwrap();
    }
    world.run();
    assert_eq!(world.opening.len(), 1, "nothing else writes the same file");
    world.open_items();
    world.run();
    let device = world.devices[1].id;
    assert!(world.devices[0].events.contains(&Event::Delivered { item, device, is_kept: true }));
    let files = world.engine(1).files().to_vec();
    assert_eq!(std::fs::read(&files[0].path).unwrap().len(), BIG);
}

/// The disk fails for a moment, while a file that came through the relay is verified.
#[test]
fn a_file_that_could_not_be_written_comes_again() {
    let (mut world, item) = verifying(world(2));
    fail(&mut world, item);
    world.opens_later = false;
    world.run();
    assert!(world.devices[1].events.contains(&Event::NoSpace) && world.is_connected(1));
    // Not at once: it is large.
    world.wait(60_000);
    assert_eq!((world.engine(1).files().len(), world.waiting(1)), (0, 1));
    let clock = world.clock();
    assert!(world.engine(1).next_time(clock) > clock.steady);
    world.wait(10 * 60_000);
    assert_eq!((world.engine(1).files().len(), world.waiting(1)), (1, 0));
    assert!(world.devices[1].events.contains(&Event::SpaceAgain));
}

#[test]
fn nothing_in_clear_is_left_when_the_app_stops() {
    let (mut world, _) = verifying(linked(World::local(2)));
    let (_, mut large) = world.opening.pop().unwrap();
    large.run();
    let received = world.devices[1].engine_directory().join("received");
    assert_eq!(std::fs::read_dir(&received).unwrap().count(), 1);
    world.engine(1).stop_opening();
    drop(large);
    assert_eq!(std::fs::read_dir(&received).unwrap().count(), 0);
}

#[test]
fn nothing_moves_without_a_connection() {
    let (mut world, _) = halfway(false);
    assert_eq!(transfers(&mut world, 1).len(), 1);
    world.disconnect(1);
    assert_eq!(transfers(&mut world, 1), []);
    // It goes on from where it was.
    assert!(world.connect(1));
    world.run();
    assert_received(&mut world);
}

/// The relay has the file for one recipient, but not for the other one: it knows the rest by another name.
#[test]
fn a_file_is_stopped_for_every_recipient() {
    for is_linked in [false, true] {
        let mut world = world(3);
        world.disconnect(2);
        if is_linked {
            world = linked(world);
        } else {
            world.disconnect(1);
            world.skipped = Some(world.devices[1].id);
        }
        let item = send_file(&mut world, 0, &[1, 2], &large());
        if is_linked {
            let (clock, other) = (world.clock(), world.devices[1].id);
            let packet = std::iter::from_fn(|| world.engine(0).link_next(other, clock).unwrap())
                .find_map(|frame| match Frame::decode(&frame).unwrap() {
                    Some(Frame::Start { packet, .. }) => Some(packet),
                    _ => None,
                })
                .unwrap();
            world.engine(0).link_received(other, Frame::Postponed(packet), clock).unwrap();
        }
        world.run();
        assert_eq!(world.waiting(2), 1);
        // The names are not forgotten either.
        if !is_linked {
            world.restart(0);
            assert!(world.connect(0));
            world.run();
        }
        let clock = world.clock();
        world.engine(0).cancel(item, clock).unwrap();
        world.run();
        assert!(world.connect(2));
        world.run();
        assert_eq!(world.engine(2).files().len(), 0, "linked: {is_linked}");
    }
}

/// The relay then has nothing more to send, and does not say so.
#[test]
fn a_file_that_its_sender_stopped_does_not_seem_to_come() {
    let (mut world, item) = halfway(false);
    let clock = world.clock();
    world.engine(0).cancel(item, clock).unwrap();
    world.run();
    assert_eq!(world.waiting(1), 0);
    world.wait(60_000);
    assert_eq!(transfers(&mut world, 1), []);
}
