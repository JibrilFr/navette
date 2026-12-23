//! Short messages between devices.

use super::*;
use navette_core::message::Message;

const CALL: Message = Message::Call { is_active: true };

fn say(world: &mut World, from: usize, to: usize, message: &Message) -> Sent {
    let (clock, to) = (world.clock(), world.devices[to].id);
    world.engine(from).send_message(message, &[to], clock).unwrap()
}

fn heard(world: &World, number: usize) -> Vec<Message> {
    let events = world.devices[number].events.iter();
    events
        .filter_map(|event| if let Event::Message { message, .. } = event { Some(message.clone()) } else { None })
        .collect()
}

#[test]
fn a_message_arrives_and_leaves_the_clipboard_alone() {
    let mut world = world(3);
    copy(&mut world, 0, "hello");
    say(&mut world, 0, 1, &CALL);
    world.run();
    assert_eq!((heard(&world, 1), heard(&world, 2)), (vec![CALL], vec![]));
    assert_eq!(world.pasted(1), ["hello"]);
}

#[test]
fn a_message_goes_directly_without_a_relay() {
    let mut world = World::local(2);
    assert!(world.link(0, 1));
    world.run();
    say(&mut world, 1, 0, &CALL);
    world.run();
    assert_eq!(heard(&world, 0), [CALL]);
}

#[test]
fn a_late_message_is_forgotten_in_silence_but_not_an_answer() {
    let mut world = world(2);
    world.disconnect(1);
    world.devices[0].events.clear();
    say(&mut world, 0, 1, &CALL);
    let reply = Message::Reply { key: "key".to_owned(), text: "on my way".to_owned() };
    let failed = |event: &&Event| matches!(event, Event::ReplyLost | Event::Failed(_) | Event::Expired(_));
    for is_restarted in [false, true] {
        say(&mut world, 0, 1, &reply);
        if is_restarted {
            world.restart(0);
        }
        world.wait(MESSAGE_LIFETIME + 1);
        let failures: Vec<_> = world.devices[0].events.iter().filter(failed).collect();
        assert_eq!(failures, [&Event::ReplyLost]);
        world.devices[0].events.clear();
    }
}

#[test]
fn a_restart_forgets_the_messages() {
    let mut world = world(2);
    world.disconnect(0);
    say(&mut world, 0, 1, &CALL);
    world.restart(0);
    assert!(world.connect(0));
    world.run();
    assert_eq!(heard(&world, 1), []);
}
