//! Pairing between two simulated devices, honest or not (`docs/protocol.md` §9).
#![cfg(test)]

use navette_core::Error;
use navette_core::book::{Book, GroupSecrets, Operation, Signer};
use navette_core::device::{DeviceKeys, DeviceKind, DeviceRecord};
use navette_core::invitation::{INVITATION_LIFETIME_MS, Invitation, Rendezvous};
use navette_core::pairing::{
    HANDSHAKE_TIME_MS, Inviter, InviterHandshake, InviterReady, InviterStep, Joiner, JoinerCheck, JoinerReady,
};
use navette_core::relay_url::RelayUrl;
use navette_core::rng::system_rng;

const NOW: u64 = 1_800_000_000_000;

struct Network {
    keys: DeviceKeys,
    book: Book,
    secrets: GroupSecrets,
}

fn device(name: &str) -> (DeviceKeys, DeviceRecord) {
    let keys = DeviceKeys::generate(&mut system_rng().unwrap());
    let record = keys.record(DeviceKind::Phone, name).unwrap();
    (keys, record)
}

fn network() -> Network {
    let (keys, record) = device("Laptop");
    let (book, secrets) = Book::create(&mut system_rng().unwrap(), &keys, record, None, NOW).unwrap();
    Network { keys, book, secrets }
}

impl Network {
    fn invite(&self) -> Invitation {
        let relay = Rendezvous::Relay(RelayUrl::parse("relay.example").unwrap());
        Invitation::new(&mut system_rng().unwrap(), self.keys.device_id(), relay)
    }

    fn add(&mut self, device: &DeviceRecord) {
        self.book.append(Signer::Device(&self.keys), Operation::Add(device.clone()), NOW).unwrap();
    }
}

const EXPIRY: u64 = NOW + INVITATION_LIFETIME_MS;

/// The handshake between the network and someone who has the invitation, until the device is known.
fn shake(
    network: &Network,
    invitation: Invitation,
    keys: &DeviceKeys,
    record: &DeviceRecord,
) -> (InviterHandshake, Vec<u8>, JoinerCheck) {
    let mut rng = system_rng().unwrap();
    let (joiner, first) = Joiner::new(invitation.clone(), keys).unwrap();
    let (mut inviter, answer) = Inviter::new(invitation, EXPIRY).answer(&mut rng, &network.keys, &first, NOW).unwrap();
    let (joiner, messages) = joiner.read_answer(&mut rng, keys, record, &answer).unwrap();
    assert!(matches!(inviter.receive(&messages[0], NOW), Ok(InviterStep::Wait)));
    let nonce = sent(inviter.receive(&messages[1], NOW).unwrap());
    (inviter, nonce, joiner)
}

fn sent(step: InviterStep) -> Vec<u8> {
    let InviterStep::Send(mut messages) = step else { panic!("nothing to send") };
    assert_eq!(messages.len(), 1);
    messages.remove(0)
}

fn ready(step: InviterStep) -> InviterReady {
    let InviterStep::Ready(ready) = step else { panic!("not ready") };
    *ready
}

/// Runs everything until both screens show the icons.
fn meet_with(
    network: &Network,
    invitation: Invitation,
    keys: &DeviceKeys,
    record: &DeviceRecord,
) -> (InviterReady, JoinerReady) {
    let (mut inviter, nonce, joiner) = shake(network, invitation, keys, record);
    let (joiner, messages) = joiner.reveal(&nonce).unwrap();
    (ready(inviter.receive(&messages[0], NOW).unwrap()), joiner)
}

fn meet(network: &Network, keys: &DeviceKeys, record: &DeviceRecord) -> (InviterReady, JoinerReady) {
    let scanned = Invitation::from_link(&network.invite().to_link().unwrap()).unwrap();
    meet_with(network, scanned, keys, record)
}

#[test]
fn a_new_device_joins_the_network() {
    let mut network = network();
    let (keys, record) = device("Phone");
    let (inviter, mut joiner) = meet(&network, &keys, &record);
    assert_eq!(inviter.icons(), joiner.icons());
    assert!(inviter.icons().iter().all(|icon| *icon < 64));
    assert_eq!(inviter.device(), &record);

    network.add(&record);
    let (end, messages) = inviter.accept(&network.keys, &network.book, &network.secrets).unwrap();
    assert!(joiner.receive(&messages[0]).unwrap());
    let (member, last) = joiner.finish().unwrap();
    end.confirm(&last[0]).unwrap();
    assert_eq!(member.book.head(), network.book.head());
    assert_eq!(member.book.state().active().len(), 2);
    let (id, secret) = member.secrets.current(member.book.state()).unwrap();
    let (expected_id, expected) = network.secrets.current(network.book.state()).unwrap();
    assert_eq!((id, secret.as_bytes()), (expected_id, expected.as_bytes()));
}

#[test]
fn a_new_device_joins_with_a_typed_code() {
    let mut network = network();
    let (keys, record) = device("Tower");
    let (invitation, code) = Invitation::with_code(&mut system_rng().unwrap());
    assert_eq!(Invitation::from_code(&code).unwrap(), invitation);
    let (inviter, mut joiner) = meet_with(&network, invitation, &keys, &record);
    assert_eq!(inviter.icons(), joiner.icons());
    network.add(&record);
    let (_, messages) = inviter.accept(&network.keys, &network.book, &network.secrets).unwrap();
    assert!(joiner.receive(&messages[0]).unwrap());
    assert_eq!(joiner.finish().unwrap().0.book.head(), network.book.head());
}

#[test]
fn a_large_book_travels_in_several_messages() {
    let mut network = network();
    for number in 0..500 {
        let rename = Operation::Rename(network.keys.device_id(), format!("{number} {}", "x".repeat(50)));
        network.book.append(Signer::Device(&network.keys), rename, NOW).unwrap();
    }
    let (keys, record) = device("Phone");
    let (inviter, mut joiner) = meet(&network, &keys, &record);
    network.add(&record);
    let (_, messages) = inviter.accept(&network.keys, &network.book, &network.secrets).unwrap();
    assert!(messages.len() > 1);
    for (index, message) in messages.iter().enumerate() {
        assert_eq!(joiner.receive(message).unwrap(), index + 1 == messages.len());
    }
    assert_eq!(joiner.finish().unwrap().0.book.head(), network.book.head());
}

#[test]
fn a_device_without_the_qr_code_cannot_pair() {
    let network = network();
    let (keys, _) = device("Phone");
    let (_, first) = Joiner::new(network.invite(), &keys).unwrap(); // another invitation
    let refused = Inviter::new(network.invite(), EXPIRY).answer(&mut system_rng().unwrap(), &network.keys, &first, NOW);
    assert!(matches!(refused, Err(Error::Handshake)));
}

#[test]
fn an_attempt_that_failed_cannot_go_on() {
    let network = network();
    let (keys, record) = device("Phone");
    let (mut inviter, nonce, joiner) = shake(&network, network.invite(), &keys, &record);
    let (_, messages) = joiner.reveal(&nonce).unwrap();
    assert!(matches!(inviter.receive(&nonce, NOW), Err(Error::Handshake)));
    assert!(matches!(inviter.receive(&messages[0], NOW), Err(Error::Handshake)));
}

#[test]
fn someone_in_the_middle_is_seen_in_the_icons() {
    // The attacker photographed the QR code, and pairs with each side.
    let network = network();
    let (phone, phone_record) = device("Phone");
    let (thief, thief_record) = device("Phone");
    let invitation = network.invite();
    let (joiner, first) = Joiner::new(invitation.clone(), &phone).unwrap();
    let mut rng = system_rng().unwrap();
    let fake = Inviter::new(invitation.clone(), EXPIRY);
    // The fake inviter needs keys whose device is the one of the invitation, which it does not have.
    assert!(matches!(fake.answer(&mut rng, &thief, &first, NOW), Err(Error::WrongDevice)));

    let (attacker, message) = Joiner::new(invitation.clone(), &thief).unwrap();
    let (mut inviter, answer) =
        Inviter::new(invitation, EXPIRY).answer(&mut rng, &network.keys, &message, NOW).unwrap();
    // What the attacker got cannot be passed on to the real phone.
    assert!(matches!(joiner.read_answer(&mut rng, &phone, &phone_record, &answer), Err(Error::Handshake)));
    let (attacker, messages) = attacker.read_answer(&mut rng, &thief, &thief_record, &answer).unwrap();
    assert!(matches!(inviter.receive(&messages[0], NOW), Ok(InviterStep::Wait)));
    let nonce = sent(inviter.receive(&messages[1], NOW).unwrap());
    let (attacker, messages) = attacker.reveal(&nonce).unwrap();
    let ready = ready(inviter.receive(&messages[0], NOW).unwrap());
    // It is connected, but the phone of the person shows no such icons, and it cannot go further alone.
    assert_eq!(ready.icons(), attacker.icons());
    assert!(matches!(ready.accept(&network.keys, &network.book, &network.secrets), Err(Error::NotActive)));
    assert!(attacker.finish().is_err());
}

#[test]
fn an_invitation_expires() {
    let network = network();
    let (keys, record) = device("Phone");
    let start = |now| {
        let invitation = network.invite();
        let (joiner, first) = Joiner::new(invitation.clone(), &keys).unwrap();
        let answer = Inviter::new(invitation, EXPIRY).answer(&mut system_rng().unwrap(), &network.keys, &first, now);
        answer.map(|answer| (joiner, answer))
    };
    assert!(matches!(start(EXPIRY), Err(Error::InvalidInvitation)));
    let (joiner, (mut inviter, answer)) = start(EXPIRY - 1).unwrap();
    let (_, messages) = joiner.read_answer(&mut system_rng().unwrap(), &keys, &record, &answer).unwrap();
    let late = EXPIRY + HANDSHAKE_TIME_MS;
    assert!(matches!(inviter.receive(&messages[0], late), Err(Error::Handshake)));
}

#[test]
fn a_device_cannot_claim_the_keys_of_another() {
    let network = network();
    let (keys, _) = device("Phone");
    let (_, other) = device("Other");
    let invitation = network.invite();
    let (joiner, first) = Joiner::new(invitation.clone(), &keys).unwrap();
    let mut rng = system_rng().unwrap();
    let (mut inviter, answer) = Inviter::new(invitation, EXPIRY).answer(&mut rng, &network.keys, &first, NOW).unwrap();
    let (_, messages) = joiner.read_answer(&mut rng, &keys, &other, &answer).unwrap();
    inviter.receive(&messages[0], NOW).unwrap();
    assert!(matches!(inviter.receive(&messages[1], NOW), Err(Error::BadSignature)));
}

#[test]
fn the_new_device_refuses_a_book_that_does_not_match() {
    // The inviter gives the book of a network it does not belong to.
    let mut elsewhere = network();
    let network = network();
    let (keys, record) = device("Phone");
    let (inviter, mut joiner) = meet(&network, &keys, &record);
    elsewhere.add(&record);
    let (_, messages) = inviter.accept(&network.keys, &elsewhere.book, &elsewhere.secrets).unwrap();
    assert!(matches!(joiner.receive(&messages[0]), Err(Error::NotActive)));
    assert!(joiner.finish().is_err());
}

#[test]
fn a_modified_message_ends_the_pairing() {
    let mut network = network();
    let (keys, record) = device("Phone");
    let (inviter, mut joiner) = meet(&network, &keys, &record);
    network.add(&record);
    let (_, mut messages) = inviter.accept(&network.keys, &network.book, &network.secrets).unwrap();
    messages[0][10] ^= 1;
    assert!(matches!(joiner.receive(&messages[0]), Err(Error::Handshake)));
    assert!(joiner.finish().is_err());
}
