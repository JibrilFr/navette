mod failures;
mod links;
mod messages;
mod relay;
mod removal;
mod transfers;

use super::*;
use relay::World;

const TEXT: Description = Description { kind: Kind::Text, one_time: false, sensitive: false, mime_type: None };

/// Every device connected at least once: they all know each other's keys.
fn world(count: usize) -> World {
    let mut world = World::new(count);
    for number in 0..count {
        assert!(world.connect(number), "device {number} is not allowed");
        world.run();
    }
    for device in &mut world.devices {
        device.events.clear();
    }
    world
}

fn copy(world: &mut World, number: usize, text: &str) -> Sent {
    let clock = world.clock();
    world.engine(number).send_clipboard(&TEXT, text.as_bytes(), clock).unwrap()
}

fn send_file(world: &mut World, from: usize, to: &[usize], bytes: &[u8]) -> ItemId {
    let clock = world.clock();
    let to: Vec<DeviceId> = to.iter().map(|&number| world.devices[number].id).collect();
    let description = Description::new(Kind::File { name: Some("photo.jpg".to_owned()) });
    let sent = world.engine(from).send_to(&description, Source::Bytes(bytes), &to, clock).unwrap();
    assert_eq!((sent.items.len(), sent.unreachable.len()), (1, 0));
    sent.items[0]
}

fn change(world: &mut World, number: usize, operation: Operation) {
    let clock = world.clock();
    world.engine(number).change(operation, clock).unwrap();
}

fn assert_same_book(world: &mut World) {
    let head = world.engine(0).membership().book().head();
    for number in 1..world.devices.len() {
        assert_eq!(world.engine(number).membership().book().head(), head, "device {number}");
    }
}

#[test]
fn a_copy_reaches_every_device_and_is_confirmed() {
    let mut world = world(3);
    let sent = copy(&mut world, 0, "hello");
    world.run();
    assert_eq!((world.pasted(1), world.pasted(2)), (vec!["hello".to_owned()], vec!["hello".to_owned()]));
    let events = &world.devices[0].events;
    assert_eq!(events.first(), Some(&Event::Stored(sent.items[0])));
    for number in [1, 2] {
        let device = world.devices[number].id;
        assert!(events.contains(&Event::Delivered { item: sent.items[0], device, is_kept: true }));
    }
    assert_eq!((world.waiting(0), world.waiting(1), world.waiting(2)), (0, 0, 0));
}

#[test]
fn only_the_latest_copy_is_placed_after_an_absence() {
    let mut world = world(3);
    world.disconnect(1);
    copy(&mut world, 0, "first");
    world.wait(1_000);
    copy(&mut world, 2, "second");
    world.wait(1_000);
    copy(&mut world, 0, "third");
    world.wait(1_000);
    world.connect(1);
    world.run();
    assert_eq!(world.pasted(1), ["third"]);
    // A copy made on the device itself meanwhile wins too.
    world.disconnect(1);
    copy(&mut world, 0, "fourth");
    world.wait(1_000);
    let clock = world.clock();
    world.engine(1).copied_here(clock);
    world.connect(1);
    world.run();
    assert_eq!(world.pasted(1), [""; 0]);
}

/// The first one travels for longer: on the clock of the device that receives them, it looks later.
#[test]
fn two_copies_made_at_once_keep_their_order() {
    let mut world = world(2);
    let to = [world.devices[1].id];
    let clock = world.clock();
    world.engine(0).send_to(&TEXT, Source::Bytes(b"first"), &to, clock).unwrap();
    world.time += 10;
    let clock = world.clock();
    let preparation = world.engine(0).prepare(&TEXT, 6, &to, Purpose::Direct, clock).unwrap();
    let prepared = preparation.seal(|| Ok(b"second".as_slice())).unwrap();
    world.time += 30;
    let clock = world.clock();
    world.engine(0).send_prepared(prepared, clock).unwrap();
    world.run();
    assert_eq!(world.pasted(1).last().map(String::as_str), Some("second"));
}

#[test]
fn a_later_copy_replaces_the_one_that_waits() {
    let mut world = world(2);
    world.disconnect(1);
    for text in ["one", "two", "three"] {
        copy(&mut world, 0, text);
        world.wait(10);
    }
    assert_eq!(world.waiting(1), 1);
    let replaced = |world: &World| {
        let is_replaced = |event: &&Event| matches!(event, Event::Replaced(_));
        world.devices[0].events.iter().filter(is_replaced).count()
    };
    assert_eq!(replaced(&world), 2);
    // Offline too, only the last one is sent afterwards.
    world.disconnect(0);
    for text in ["four", "five"] {
        copy(&mut world, 0, text);
        world.wait(10);
    }
    world.restart(0);
    world.connect(0);
    world.run();
    world.connect(1);
    world.run();
    assert_eq!(world.pasted(1), ["five"]);
}

#[test]
fn a_file_survives_cuts_and_restarts_anywhere() {
    let bytes: Vec<u8> = (0..=255_u8).cycle().take(3_500_000).collect();
    for cut in 0..40 {
        let mut world = world(2);
        let item = send_file(&mut world, 0, &[1], &bytes);
        world.cut_after = Some(cut);
        world.run();
        // There may have been fewer frames than that.
        world.cut_after = None;
        if cut % 2 == 0 {
            world.restart(0);
            world.restart(1);
        }
        for number in [0, 1] {
            world.connect(number);
        }
        world.run();
        let files = world.engine(1).files().to_vec();
        assert_eq!(files.len(), 1, "cut after {cut}");
        assert_eq!((files[0].item, files[0].name.as_deref()), (item, Some("photo.jpg")));
        assert!(std::fs::read(&files[0].path).unwrap() == bytes);
        let device = world.devices[1].id;
        let delivered = Event::Delivered { item, device, is_kept: true };
        assert_eq!(world.devices[0].events.iter().filter(|event| **event == delivered).count(), 1, "cut after {cut}");
        world.engine(1).file_taken(item).unwrap();
        assert!(!files[0].path.exists() && world.engine(1).files().is_empty());
        assert_eq!(world.describe_waiting(1), [""; 0], "cut after {cut}");
    }
}

#[test]
fn a_change_reaches_the_others_and_the_absent() {
    let mut world = world(3);
    world.disconnect(2);
    let id = world.devices[1].id;
    change(&mut world, 0, Operation::Rename(id, "Phone".to_owned()));
    world.run();
    let name = |world: &mut World, number: usize| {
        let state = world.engine(number).membership().book().state().clone();
        state.active_device(id).and_then(|device| device.name().map(str::to_owned))
    };
    assert_eq!(name(&mut world, 1).as_deref(), Some("Phone"));
    world.connect(2);
    world.run();
    assert_eq!(name(&mut world, 2).as_deref(), Some("Phone"));
    assert_same_book(&mut world);
}

#[test]
fn a_removed_device_receives_nothing_more() {
    let mut world = world(3);
    let id = world.devices[2].id;
    change(&mut world, 0, Operation::Remove(id));
    copy(&mut world, 0, "secret");
    world.run();
    assert!(!world.is_allowed(2) && !world.is_connected(2) && !world.connect(2));
    assert_eq!((world.pasted(1), world.pasted(2)), (vec!["secret".to_owned()], Vec::new()));
    let state = world.engine(1).membership().book().state().clone();
    assert!(state.is_removed(id) && !state.needs_new_group_secret());
}

/// Two devices change the book while they cannot see each other, and one of them removes a device.
#[test]
fn changes_made_apart_come_together() {
    let mut world = world(4);
    for number in 0..4 {
        world.disconnect(number);
    }
    let (second, third, last) = (world.devices[1].id, world.devices[2].id, world.devices[3].id);
    change(&mut world, 0, Operation::Remove(last));
    change(&mut world, 1, Operation::Rename(third, "Tablet".to_owned()));
    change(&mut world, 2, Operation::Rename(second, "Laptop".to_owned()));
    for number in [2, 1, 0] {
        world.connect(number);
        world.run();
    }
    world.wait(RENEWAL_DELAY);
    let expected = world.engine(0).membership().book().head();
    for number in [1, 2] {
        let book = world.engine(number).membership().book();
        assert_eq!(book.head(), expected);
        assert!(!book.state().needs_new_group_secret() && book.state().is_removed(last));
    }
    assert!(!world.is_allowed(3));
    copy(&mut world, 2, "together");
    world.run();
    assert_eq!((world.pasted(0), world.pasted(1)), (vec!["together".to_owned()], vec!["together".to_owned()]));
}

/// The relay hides the stored book: the devices still tell each other what they know.
#[test]
fn a_relay_that_forgets_the_book_does_not_stop_it() {
    let mut world = world(3);
    world.disconnect(1);
    let id = world.devices[2].id;
    change(&mut world, 0, Operation::Rename(id, "Phone".to_owned()));
    world.run();
    world.forget_book();
    world.connect(1);
    world.run();
    assert_same_book(&mut world);
}

/// The sender knows an entry that the recipient cannot get: the item waits a little, then is judged as it is.
#[test]
fn an_item_waits_for_the_book_but_not_for_ever() {
    let mut world = world(2);
    let id = world.devices[0].id;
    // Renamed while alone, and the relay loses it before the other one can read it.
    world.disconnect(1);
    change(&mut world, 0, Operation::Rename(id, "Laptop".to_owned()));
    copy(&mut world, 0, "patience");
    world.run();
    world.disconnect(0);
    world.forget_book();
    world.connect(1);
    world.run();
    world.wait(BOOK_WAIT);
    assert_eq!(world.pasted(1), ["patience"]);
}

#[test]
fn the_keys_of_the_next_days_are_announced() {
    let mut world = world(2);
    for day in 0..12 {
        world.wait(24 * HOUR);
        let text = format!("day {day}");
        copy(&mut world, day % 2, &text);
        world.run();
        assert_eq!(world.pasted(1 - day % 2), [text]);
    }
}

#[test]
fn an_item_that_nobody_takes_expires() {
    let mut world = world(2);
    world.disconnect(0);
    let item = send_file(&mut world, 0, &[1], b"late");
    world.wait(25 * HOUR);
    assert!(world.devices[0].events.contains(&Event::Failed(item)));
    world.connect(0);
    world.run();
    assert_eq!(world.engine(1).files(), []);
}

/// Random actions, cuts and restarts: in the end, everybody agrees and every file is there once.
#[test]
fn nothing_is_lost_whatever_happens_1() {
    nothing_is_lost(1..=15);
}

#[test]
fn nothing_is_lost_whatever_happens_2() {
    nothing_is_lost(16..=30);
}

#[test]
fn nothing_is_lost_whatever_happens_3() {
    nothing_is_lost(31..=45);
}

#[test]
fn nothing_is_lost_whatever_happens_4() {
    nothing_is_lost(46..=60);
}

fn nothing_is_lost(seeds: std::ops::RangeInclusive<u64>) {
    for seed in seeds {
        let mut random = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut below = |limit: usize| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            usize::try_from(random >> 40).unwrap() % limit
        };
        let mut world = world(3);
        let mut files = 0;
        for step in 0..40 {
            let number = below(3);
            match below(9) {
                0 => world.disconnect(number),
                1 | 2 => {
                    world.connect(number);
                }
                3 => world.restart(number),
                4 => world.cut_after = Some(below(30)),
                5 => {
                    let id = world.devices[below(3)].id;
                    change(&mut world, number, Operation::Rename(id, format!("name {step}")));
                }
                6 => {
                    let others: Vec<usize> = (0..3).filter(|&other| other != number).collect();
                    let length = below(1_500_000);
                    send_file(&mut world, number, &others, &vec![7; length]);
                    files += 2;
                }
                7 => {
                    copy(&mut world, number, &format!("copy {step}"));
                }
                _ => {}
            }
            let time = below(3_000);
            world.wait(u64::try_from(time).unwrap());
        }
        world.cut_after = None;
        world.time += 1_000;
        copy(&mut world, 0, "last");
        for number in 0..3 {
            world.connect(number);
        }
        world.run();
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

#[test]
fn the_connected_devices_are_known() {
    let mut world = world(2);
    let other = world.devices[1].id;
    let stranger = DeviceId([9; 16]);
    let mut frame = navette_core::cbor::Writer::new();
    frame.array(2).uint(28).map(1).uint(1).array(2).bytes(other.as_bytes()).bytes(stranger.as_bytes());
    let (frame, clock) = (frame.into_bytes(), world.clock());
    world.engine(0).receive(&frame, clock).unwrap();
    world.engine(0).receive(&frame, clock).unwrap();
    world.run();
    assert_eq!(world.devices[0].events, [Event::ConnectedDevices]);
    assert_eq!(world.engine(0).connected_devices(), [other]);
    world.disconnect(0);
    assert_eq!(world.engine(0).connected_devices(), []);
}

fn transfers(world: &mut World, number: usize) -> Vec<Transfer> {
    let clock = world.clock();
    world.engine(number).transfers(clock)
}

/// No timer of this device may stay in the past: it would wake up all the time.
fn assert_sleeps(world: &mut World, number: usize) {
    let clock = world.clock();
    world.engine(number).tick(clock).unwrap();
    assert!(world.engine(number).next_time(clock) > clock.steady, "device {number} wakes up all the time");
}

/// The disk of device 1 will not take this item.
fn block(world: &World, item: ItemId) {
    let received = world.devices[1].engine_directory().join("received");
    std::fs::create_dir(received.join(hex(item.as_bytes()))).unwrap();
}
