//! Large files: how far they are, how they go on after a cut, and how they are stopped.

use super::*;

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
        let coming = world.engine(1).transfers();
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
    let (sent, received) = (world.engine(0).transfers(), world.engine(1).transfers());
    let ([sent], [received]) = (&sent[..], &received[..]) else { panic!("{sent:?} {received:?}") };
    assert_eq!((sent.item, sent.is_sent, sent.device, &sent.name), (item, true, Some(ids[1]), &None));
    let name = Some("photo.jpg".to_owned());
    assert_eq!((received.item, received.is_sent, received.device), (item, false, Some(ids[0])));
    assert_eq!((&received.name, received.length), (&name, sent.length));
    assert!(sent.done >= received.done && sent.length > 5_500_000);
    world.run();
    assert_received(&mut world);
    assert!(world.engine(0).transfers().is_empty() && world.engine(1).transfers().is_empty());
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
        assert!(world.engine(1).files().is_empty() && world.engine(1).transfers().is_empty());
        assert!(world.engine(0).transfers().is_empty() && world.engine(0).awaited(item).is_empty());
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
        assert!(world.engine(1).files().is_empty() && world.engine(1).transfers().is_empty());
        assert!(world.devices[0].events.contains(&Event::Refused { item, device }));
        assert!(world.engine(0).transfers().is_empty() && world.engine(0).awaited(item).is_empty());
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
