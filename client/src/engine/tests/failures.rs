//! What can go wrong: a full disk, a relay that cannot take everything, keys that expire.

use super::*;
use navette_core::relay_url::RelayUrl;

/// A directory in the place of a temporary file makes the storage of this name fail.
struct Block(std::path::PathBuf);

impl Block {
    fn new(world: &World, number: usize, name: &str) -> Self {
        let path = world.state_directory(number).join(format!("{name}.new"));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        std::fs::remove_dir(&self.0).unwrap();
    }
}

fn file_count(world: &mut World, number: usize) -> usize {
    world.engine(number).files().len()
}

#[test]
fn a_file_that_could_not_be_stored_comes_again() {
    let mut world = world(2);
    let block = Block::new(&world, 1, "replays");
    let item = send_file(&mut world, 0, &[1], b"precious");
    world.fails.insert(1);
    world.run();
    drop(block);
    world.fails.clear();
    world.connect(1);
    world.run();
    assert_eq!(world.engine(1).files().first().map(|file| file.item), Some(item));
}

#[test]
fn many_files_are_all_sent_or_refused() {
    let mut world = world(2);
    world.disconnect(0);
    let description = Description::new(Kind::File { name: Some("a".to_owned()) });
    let (clock, to) = (world.clock(), [world.devices[1].id]);
    let mut sent = 0;
    while world.engine(0).send_to(&description, Source::Bytes(b"a"), &to, clock).is_ok() {
        sent += 1;
    }
    assert_eq!(sent, 512);
    world.connect(0);
    world.run();
    assert_eq!(file_count(&mut world, 1), sent);
}

#[test]
fn a_device_does_not_spin_while_it_is_offline() {
    let mut world = world(3);
    let first = world.devices.iter().map(|device| device.id).min().unwrap();
    let number = world.devices.iter().position(|device| device.id != first).unwrap();
    let clock = world.clock();
    let new = navette_core::device::DeviceKeys::generate(&mut rng::system_rng().unwrap());
    let record = new.record(navette_core::device::DeviceKind::Phone, "x").unwrap();
    let engine = world.engine(number);
    let add = |keys: &_, book: &mut navette_core::book::Book, _: &mut _| {
        Ok(book.append(Signer::Device(keys), Operation::Add(record), clock.wall)?)
    };
    engine.membership.change_book(add).unwrap();
    engine.settle(clock).unwrap();
    assert!(engine.renew_at.is_some());
    world.disconnect(number);
    world.time += RENEWAL_DELAY + 5;
    let clock = world.clock();
    world.engine(number).tick(clock).unwrap();
    assert!(world.engine(number).next_time(clock) > clock.steady);
}

#[test]
fn a_full_relay_is_not_asked_all_the_time() {
    let mut world = world(2);
    world.is_full = true;
    for _ in 0..6 {
        send_file(&mut world, 0, &[1], b"photo");
    }
    world.run();
    world.time += 60_001;
    let clock = world.clock();
    world.engine(0).tick(clock).unwrap();
    assert!(world.engine(0).next_time(clock) > clock.steady);
    world.is_full = false;
    world.run();
    world.wait(HOUR);
    assert_eq!(file_count(&mut world, 1), 6);
}

#[test]
fn another_relay_allows_the_same_devices() {
    let mut world = world(2);
    for number in 0..2 {
        world.disconnect(number);
    }
    world.new_relay();
    let url = RelayUrl::parse("other.example").unwrap();
    change(&mut world, 0, Operation::SetRelay(Some(navette_core::book::Relay { url, retention_hours: 24 })));
    world.connect(0);
    world.run();
    assert!(world.is_allowed(1));
}

#[test]
fn an_accomplice_cannot_allow_a_removed_device_for_long() {
    let mut world = world(3);
    let gone = world.devices[2].id;
    change(&mut world, 0, Operation::Remove(gone));
    world.run();
    assert!(!world.is_allowed(2));
    world.allow_again(2);
    world.connect(0);
    world.run();
    assert!(!world.is_allowed(2));
}

#[test]
fn a_file_reaches_a_device_that_the_relay_skipped() {
    let mut world = world(3);
    world.skipped = Some(world.devices[2].id);
    let item = send_file(&mut world, 0, &[1, 2], b"photo");
    world.run();
    assert!(!world.devices[0].events.contains(&Event::Stored(item)));
    world.skipped = None;
    world.restart(0);
    world.connect(0);
    world.run();
    world.wait(HOUR);
    assert_eq!((file_count(&mut world, 1), file_count(&mut world, 2)), (1, 1));
    assert_eq!(world.devices[0].events.iter().filter(|event| **event == Event::Stored(item)).count(), 1);
}

#[test]
fn an_item_is_not_kept_longer_than_the_key_that_opens_it() {
    let mut world = world(2);
    world.disconnect(1);
    // The last key of the absent device lives until the end of the fourth day.
    world.time += 24 * HOUR * 7 / 2;
    let clock = world.clock();
    world.engine(0).tick(clock).unwrap();
    let item = send_file(&mut world, 0, &[1], b"photo");
    world.run();
    world.wait(14 * HOUR);
    assert!(world.devices[0].events.contains(&Event::Expired(item)));
}

#[test]
fn what_waits_is_not_sent_to_a_device_removed_since() {
    let mut world = world(4);
    let gone = [world.devices[2].id, world.devices[3].id];
    world.disconnect(0);
    send_file(&mut world, 0, &[1, 2, 3], b"private");
    for id in gone {
        change(&mut world, 0, Operation::Remove(id));
    }
    world.connect(0);
    world.run();
    let counts = [1, 2, 3].map(|number| file_count(&mut world, number));
    assert_eq!(counts, [1, 0, 0]);
}

#[test]
fn a_crash_after_the_relay_has_an_item_is_not_a_failure() {
    let mut world = world(2);
    world.disconnect(1);
    let item = send_file(&mut world, 0, &[1], b"photo");
    let block = Block::new(&world, 0, "outbox");
    world.fails.insert(0);
    world.run();
    drop(block);
    world.fails.clear();
    world.restart(0);
    world.connect(0);
    world.run();
    world.connect(1);
    world.run();
    assert!(!world.devices[0].events.contains(&Event::Failed(item)));
    assert_eq!(file_count(&mut world, 1), 1);
}

#[test]
fn an_item_that_could_not_be_stored_is_not_sent() {
    let mut world = world(2);
    let block = Block::new(&world, 0, "outbox");
    let (clock, to) = (world.clock(), [world.devices[1].id]);
    let description = Description::new(Kind::File { name: Some("a".to_owned()) });
    assert!(world.engine(0).send_to(&description, Source::Bytes(b"a"), &to, clock).is_err());
    drop(block);
    send_file(&mut world, 0, &[1], b"a");
    world.run();
    assert_eq!(file_count(&mut world, 1), 1);
}
