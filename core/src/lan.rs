//! Talking directly on the local network (`docs/protocol.md` §10), without any network here: the caller carries the
//! messages.
//!
//! | Initiator | | Responder |
//! |---|---|---|
//! | [`Initiator::new`] | → | [`Responder::answer`] |
//! | [`Initiator::finish`] | ← | |
//! | | → | [`Responder::finish`] |
//! | [`Channel::hello`], [`Hello::verify`] | ↔ | [`Channel::hello`], [`Hello::verify`] |
//! | [`Frame`] | ↔ | [`Frame`] |

use crate::book::{Book, Entry, GroupSecrets};
use crate::cbor::{DecodeError, Reader, Writer};
use crate::device::DeviceKeys;
use crate::hash::label;
use crate::id::{BookHead, DeviceId, EntryId, NetworkId};
use crate::relay_frame::frame;
use crate::sign::{Context, Signature};
use crate::{Error, Result};
use hkdf::Hkdf;
use sha2::Sha256;
use snow::{HandshakeState, TransportState};
use std::collections::BTreeSet;
use zeroize::Zeroizing;

/// How long a name is announced: another one follows.
pub const NAME_LIFETIME_MS: u64 = 3_600_000;
/// The largest message.
pub const MAX_MESSAGE_LEN: usize = 65_535;
/// How many bytes of a packet go in one frame.
pub const PIECE_LEN: usize = 60 * 1024;

/// How long a secret still opens connections once it was replaced: a device may have been away.
const OLD_SECRET_LIFETIME_MS: u64 = 60 * 24 * NAME_LIFETIME_MS;
/// How many secrets are tried at most.
const MAX_SECRETS: usize = 8;

const PATTERN: &str = "Noise_XXpsk0_25519_ChaChaPoly_SHA256";
const TAG_LEN: usize = 16;

/// What the devices of the network know, and that strangers on the local network do not.
pub struct LanSecret {
    discovery: Zeroizing<[u8; 32]>,
    psk: Zeroizing<[u8; 32]>,
}

impl std::fmt::Debug for LanSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LanSecret(<redacted>)")
    }
}

impl LanSecret {
    /// The secret made from the current group secret, then those of the group secrets replaced in the last 60 days, the
    /// latest first. The others may have been away when they were replaced.
    ///
    /// # Errors
    /// Never in practice: the derivations have a valid length.
    pub fn of(book: &Book, secrets: &GroupSecrets, now: u64) -> Result<Vec<Self>> {
        let current = secrets.current(book.state()).map(|(entry, _)| entry);
        let known: BTreeSet<EntryId> = secrets.iter().map(|(entry, _)| entry).collect();
        let mut entries: Vec<_> = current.into_iter().collect();
        // When the secret that comes after was made.
        let mut replaced_at = current.and_then(|entry| book.entry(entry)).map_or(now, Entry::created_at);
        let previous: Vec<_> =
            book.entries().filter(|entry| Some(entry.id()) != current && known.contains(&entry.id())).collect();
        for entry in previous.into_iter().rev().take(MAX_SECRETS - 1) {
            if now > replaced_at.saturating_add(OLD_SECRET_LIFETIME_MS) {
                break;
            }
            entries.push(entry.id());
            replaced_at = entry.created_at();
        }
        entries.into_iter().map(|entry| Self::new(book.network_id(), secrets, entry)).collect()
    }

    fn new(network_id: NetworkId, secrets: &GroupSecrets, entry: EntryId) -> Result<Self> {
        let discovery = secrets.discovery_key(network_id, entry)?;
        let mut psk = Zeroizing::new([0; 32]);
        Hkdf::<Sha256>::new(None, &*discovery)
            .expand(&label("lan-psk"), &mut *psk)
            .map_err(|_| Error::InvalidLength)?;
        Ok(Self { discovery, psk })
    }

    /// The name that a device announces at this time. Only the devices of the network recognise it.
    #[must_use]
    pub fn name(&self, device: DeviceId, now: u64) -> String {
        self.name_of_hour(device, now / NAME_LIFETIME_MS)
    }

    /// Tells whether a device can announce this name around this time: the clocks may differ.
    #[must_use]
    pub fn is_name_of(&self, name: &str, device: DeviceId, now: u64) -> bool {
        self.names_around(device, now).iter().any(|known| known.eq_ignore_ascii_case(name))
    }

    /// The names that a device can announce around this time.
    #[must_use]
    pub fn names_around(&self, device: DeviceId, now: u64) -> [String; 3] {
        let hour = now / NAME_LIFETIME_MS;
        [hour.saturating_sub(1), hour, hour.saturating_add(1)].map(|hour| self.name_of_hour(device, hour))
    }

    fn name_of_hour(&self, device: DeviceId, hour: u64) -> String {
        let data = [&label("discovery")[..], &hour.to_be_bytes(), device.as_bytes()].concat();
        // The first step of HKDF is HMAC-SHA256(salt, input).
        let (code, _) = Hkdf::<Sha256>::extract(Some(&*self.discovery), &data);
        base32(code.get(..10).unwrap_or_default())
    }
}

/// RFC 4648, in lower case. Ten bytes make sixteen letters, without padding.
fn base32(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut text = String::new();
    for group in bytes.chunks(5) {
        let bits = group.iter().fold(0_u64, |bits, byte| bits << 8 | u64::from(*byte));
        for position in (0..group.len() * 8 / 5).rev() {
            let index = usize::try_from(bits >> (5 * position) & 31).unwrap_or_default();
            text.extend(LETTERS.get(index).copied().map(char::from));
        }
    }
    text
}

fn handshake(secret: &LanSecret, keys: &DeviceKeys, initiator: bool) -> Result<HandshakeState> {
    let prologue = label("lan");
    let builder = snow::Builder::new(PATTERN.parse()?)
        .local_private_key(&**keys.local())?
        .prologue(&prologue)?
        .psk(0, &secret.psk)?;
    Ok(if initiator { builder.build_initiator()? } else { builder.build_responder()? })
}

/// The messages of the handshake carry nothing.
fn read_empty(noise: &mut HandshakeState, message: &[u8]) -> Result<()> {
    let mut payload = [0; 256];
    if noise.read_message(message, &mut payload)? == 0 { Ok(()) } else { Err(Error::Handshake) }
}

fn write_empty(noise: &mut HandshakeState) -> Result<Vec<u8>> {
    let mut message = vec![0; 256];
    let length = noise.write_message(&[], &mut message)?;
    message.truncate(length);
    Ok(message)
}

/// The device that opens the connection, before the answer.
pub struct Initiator(Box<HandshakeState>);

impl std::fmt::Debug for Initiator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Initiator")
    }
}

impl Initiator {
    /// Starts with the secret that made the name of the other device. Returns the first message.
    ///
    /// # Errors
    /// If the keys are unusable.
    pub fn new(secret: &LanSecret, keys: &DeviceKeys) -> Result<(Self, Vec<u8>)> {
        let mut noise = handshake(secret, keys, true)?;
        let message = write_empty(&mut noise)?;
        Ok((Self(Box::new(noise)), message))
    }

    /// Reads the answer. Returns the last message of the handshake.
    ///
    /// # Errors
    /// If the other device does not know the secret.
    pub fn finish(mut self, answer: &[u8]) -> Result<(Channel, Vec<u8>)> {
        read_empty(&mut self.0, answer)?;
        let message = write_empty(&mut self.0)?;
        Ok((Channel::new(*self.0)?, message))
    }
}

/// The device that receives the connection, after its answer.
pub struct Responder(Box<HandshakeState>);

impl std::fmt::Debug for Responder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Responder")
    }
}

impl Responder {
    /// Reads the first message with one of these secrets. Returns the answer.
    ///
    /// # Errors
    /// If the other device knows none of them.
    pub fn answer(secrets: &[LanSecret], keys: &DeviceKeys, message: &[u8]) -> Result<(Self, Vec<u8>)> {
        for secret in secrets {
            let mut noise = handshake(secret, keys, false)?;
            if read_empty(&mut noise, message).is_ok() {
                let answer = write_empty(&mut noise)?;
                return Ok((Self(Box::new(noise)), answer));
            }
        }
        Err(Error::Handshake)
    }

    /// Reads the last message of the handshake.
    ///
    /// # Errors
    /// If the other device is not the one that sent the first message.
    pub fn finish(mut self, message: &[u8]) -> Result<Channel> {
        read_empty(&mut self.0, message)?;
        Channel::new(*self.0)
    }
}

/// The encrypted channel between two devices that know the group secret.
pub struct Channel {
    noise: TransportState,
    hash: [u8; 32],
    /// The static key of the other device, proven by the handshake.
    remote: [u8; 32],
}

impl std::fmt::Debug for Channel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Channel")
    }
}

impl Channel {
    fn new(noise: HandshakeState) -> Result<Self> {
        let hash = noise.get_handshake_hash().try_into().map_err(|_| Error::Handshake)?;
        let remote = noise.get_remote_static().and_then(|key| key.try_into().ok()).ok_or(Error::Handshake)?;
        Ok(Self { noise: noise.into_transport_mode()?, hash, remote })
    }

    /// Encrypts the next message to send.
    ///
    /// # Errors
    /// If it is too long.
    pub fn seal(&mut self, data: &[u8]) -> Result<Vec<u8>> {
        let mut message = vec![0; data.len().saturating_add(TAG_LEN)];
        let length = self.noise.write_message(data, &mut message)?;
        message.truncate(length);
        Ok(message)
    }

    /// Decrypts the next message received.
    ///
    /// # Errors
    /// If it was changed, lost or repeated: the connection must be closed.
    pub fn open(&mut self, message: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let mut data = Zeroizing::new(vec![0; message.len()]);
        let length = self.noise.read_message(message, &mut data)?;
        data.truncate(length);
        Ok(data)
    }

    /// Says who this device is. It is the first message of each side, to be encrypted like the others.
    #[must_use]
    pub fn hello(&self, keys: &DeviceKeys, book: &Book) -> Vec<u8> {
        let device = keys.device_id();
        let mut writer = Writer::new();
        writer.array(4).bytes(book.network_id().as_bytes()).bytes(device.as_bytes()).bytes(book.head().as_bytes());
        writer.bytes(&keys.identity().sign(Context::LanHello, &self.signed(device)));
        writer.into_bytes()
    }

    /// Reads what the other device says of itself. It is not verified yet.
    ///
    /// # Errors
    /// If it makes no sense, or if it comes from another network.
    pub fn read_hello(&self, bytes: &[u8], network_id: NetworkId) -> Result<Hello> {
        let mut reader = Reader::new(bytes);
        reader.array_of(4)?;
        if NetworkId(reader.fixed()?) != network_id {
            return Err(Error::WrongNetwork);
        }
        let device = DeviceId(reader.fixed()?);
        let head = BookHead(reader.fixed()?);
        let signature = reader.fixed()?;
        reader.finish()?;
        Ok(Hello { device, head, signed: self.signed(device), signature, remote: self.remote })
    }

    fn signed(&self, device: DeviceId) -> Vec<u8> {
        [&self.hash[..], device.as_bytes()].concat()
    }
}

/// Who the other device says it is.
#[derive(Clone, Debug)]
pub struct Hello {
    device: DeviceId,
    head: BookHead,
    signed: Vec<u8>,
    signature: Signature,
    remote: [u8; 32],
}

impl Hello {
    /// The device.
    #[must_use]
    pub fn device(&self) -> DeviceId {
        self.device
    }

    /// What its book was.
    #[must_use]
    pub fn book_head(&self) -> BookHead {
        self.head
    }

    /// Checks that it is an active device. Returns `false` if it is not one in the book: the two books must then be
    /// synchronised, and nothing else may be exchanged before this returns `true`. That is also true of a device that
    /// was removed: it may bring a change that this one does not know, such as a conflict. If the book has its keys, they
    /// are checked in all cases.
    ///
    /// # Errors
    /// If it is not what it claims to be: the connection must be closed.
    pub fn verify(&self, book: &Book) -> Result<bool> {
        let Some(device) = book.state().record(self.device) else { return Ok(false) };
        if *device.local() != self.remote {
            return Err(Error::WrongDevice);
        }
        device.identity().verify(Context::LanHello, &self.signed, &self.signature)?;
        Ok(book.state().active_device(self.device).is_some())
    }
}

/// What two devices say once they are connected. A packet is identified by its sender.
#[derive(Clone, PartialEq, Eq)]
pub enum Frame {
    /// A packet follows, in pieces.
    Start {
        /// The packet.
        packet: [u8; 16],
        /// How long ago it was made, in milliseconds.
        age: u64,
        /// Its length.
        length: u64,
    },
    /// The next bytes of a packet.
    Piece {
        /// The packet.
        packet: [u8; 16],
        /// The bytes.
        bytes: Vec<u8>,
    },
    /// The packet was stored or refused: it must not be sent again.
    Taken([u8; 16]),
    /// The rest of the packet will not come.
    Cancelled([u8; 16]),
    /// Every copy that was waiting has been sent.
    CaughtUp,
    /// Asks whether the other device is still there.
    Ping,
    /// Answers a ping.
    Pong,
    /// There is no room for the packet now: it can be sent again later.
    Postponed([u8; 16]),
    /// This device still has the start of a packet, from an earlier connection.
    Have {
        /// The packet.
        packet: [u8; 16],
        /// How many bytes of it.
        position: u64,
    },
    /// Instead of [`Self::Start`]: the packet goes on from where it stopped, in pieces.
    Continue {
        /// The packet.
        packet: [u8; 16],
        /// How long ago it was made, in milliseconds.
        age: u64,
        /// Its length.
        length: u64,
        /// How many bytes the other device has.
        position: u64,
    },
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Start { age, length, .. } => write!(f, "Start({length} bytes, {age} ms)"),
            Self::Piece { bytes, .. } => write!(f, "Piece({} bytes)", bytes.len()),
            Self::Taken(_) => f.write_str("Taken"),
            Self::Cancelled(_) => f.write_str("Cancelled"),
            Self::CaughtUp => f.write_str("CaughtUp"),
            Self::Ping => f.write_str("Ping"),
            Self::Pong => f.write_str("Pong"),
            Self::Postponed(_) => f.write_str("Postponed"),
            Self::Have { position, .. } => write!(f, "Have({position} bytes)"),
            Self::Continue { length, position, .. } => write!(f, "Continue({position} of {length} bytes)"),
        }
    }
}

impl Frame {
    /// Its bytes, to be encrypted.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let only = |kind, packet: &[u8; 16]| {
            frame(kind, 1, |writer| {
                writer.uint(1).bytes(packet);
            })
        };
        match self {
            Self::Start { packet, age, length } => frame(1, 3, |writer| {
                writer.uint(1).bytes(packet).uint(2).uint(*age).uint(3).uint(*length);
            }),
            Self::Piece { packet, bytes } => frame(2, 2, |writer| {
                writer.uint(1).bytes(packet).uint(2).bytes(bytes);
            }),
            Self::Taken(packet) => only(3, packet),
            Self::Cancelled(packet) => only(4, packet),
            Self::CaughtUp => frame(5, 0, |_| {}),
            Self::Ping => frame(6, 0, |_| {}),
            Self::Pong => frame(7, 0, |_| {}),
            Self::Postponed(packet) => only(8, packet),
            Self::Have { packet, position } => frame(9, 2, |writer| {
                writer.uint(1).bytes(packet).uint(2).uint(*position);
            }),
            Self::Continue { packet, age, length, position } => frame(10, 4, |writer| {
                writer.uint(1).bytes(packet).uint(2).uint(*age).uint(3).uint(*length).uint(4).uint(*position);
            }),
        }
    }

    /// Reads a frame. A kind that this version does not know is `None`.
    ///
    /// # Errors
    /// If it makes no sense.
    pub fn decode(bytes: &[u8]) -> Result<Option<Self>> {
        let mut reader = Reader::new(bytes);
        reader.array_of(2)?;
        let kind = reader.uint()?;
        if kind == 0 {
            return Err(DecodeError::OutOfRange.into());
        }
        if kind > 10 {
            return Ok(None);
        }
        let mut map = reader.map()?;
        let mut packet = [0; 16];
        if kind <= 4 || kind >= 8 {
            reader.key(&mut map, 1)?;
            packet = reader.fixed()?;
        }
        let frame = match kind {
            1 => {
                reader.key(&mut map, 2)?;
                let age = reader.uint()?;
                reader.key(&mut map, 3)?;
                Self::Start { packet, age, length: reader.uint()? }
            }
            2 => {
                reader.key(&mut map, 2)?;
                Self::Piece { packet, bytes: reader.bytes()?.to_vec() }
            }
            3 => Self::Taken(packet),
            4 => Self::Cancelled(packet),
            5 => Self::CaughtUp,
            6 => Self::Ping,
            7 => Self::Pong,
            8 => Self::Postponed(packet),
            9 => {
                reader.key(&mut map, 2)?;
                Self::Have { packet, position: reader.uint()? }
            }
            _ => {
                let mut number = |key| -> Result<u64> {
                    reader.key(&mut map, key)?;
                    Ok(reader.uint()?)
                };
                let (age, length, position) = (number(2)?, number(3)?, number(4)?);
                Self::Continue { packet, age, length, position }
            }
        };
        reader.end(&map)?;
        reader.finish()?;
        Ok(Some(frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::{Operation, Signer};
    use crate::device::DeviceKind;
    use crate::rng::system_rng;
    use crate::testing::network;

    fn connect(secrets: (&[LanSecret], &[LanSecret]), keys: (&DeviceKeys, &DeviceKeys)) -> Result<(Channel, Channel)> {
        let (initiator, first) = Initiator::new(&secrets.0[0], keys.0)?;
        let (responder, answer) = Responder::answer(secrets.1, keys.1, &first)?;
        let (one, last) = initiator.finish(&answer)?;
        Ok((one, responder.finish(&last)?))
    }

    fn greet(from: &mut Channel, to: &mut Channel, keys: &DeviceKeys, book: &Book) -> Hello {
        let hello = from.seal(&from.hello(keys, book)).unwrap();
        let hello = to.open(&hello).unwrap();
        to.read_hello(&hello, book.network_id()).unwrap()
    }

    fn with_secrets() -> (DeviceKeys, Book, GroupSecrets) {
        let mut rng = system_rng().unwrap();
        let keys = DeviceKeys::generate(&mut rng);
        let record = keys.record(DeviceKind::Laptop, "Laptop").unwrap();
        let (book, secrets) = Book::create(&mut rng, &keys, record, None, 0).unwrap();
        (keys, book, secrets)
    }

    #[test]
    fn letters_are_those_of_the_standard() {
        assert_eq!(base32(b"fooba"), "mzxw6ytb");
        assert_eq!(base32(&[0xff; 10]), "7777777777777777");
    }

    #[test]
    fn a_name_is_only_known_by_the_network_and_changes() {
        let (keys, book, secrets) = with_secrets();
        let secret = &LanSecret::of(&book, &secrets, 0).unwrap()[0];
        let (device, now) = (keys.device_id(), 1_000 * NAME_LIFETIME_MS);
        let name = secret.name(device, now);
        assert_eq!(name.len(), 16);
        assert_ne!(name, secret.name(device, now + NAME_LIFETIME_MS));
        assert!(secret.is_name_of(&name.to_uppercase(), device, now + NAME_LIFETIME_MS));
        assert!(!secret.is_name_of(&name, device, now + 2 * NAME_LIFETIME_MS));
        assert!(!secret.is_name_of(&name, DeviceId([1; 16]), now));
        let (_, other, others) = with_secrets();
        assert!(!LanSecret::of(&other, &others, 0).unwrap()[0].is_name_of(&name, device, now));
    }

    #[test]
    fn two_devices_recognise_each_other() {
        let (keys, mut book, mut secrets) = with_secrets();
        let mut rng = system_rng().unwrap();
        let other = DeviceKeys::generate(&mut rng);
        let old_book = book.clone();
        let record = other.record(DeviceKind::Phone, "Phone").unwrap();
        book.append(Signer::Device(&keys), Operation::Add(record), 1).unwrap();
        let lan = LanSecret::of(&book, &secrets, 0).unwrap();
        let (mut one, mut two) = connect((&lan, &lan), (&keys, &other)).unwrap();
        let hello = greet(&mut one, &mut two, &keys, &book);
        assert!(hello.verify(&book).unwrap());
        assert_eq!((hello.device(), hello.book_head()), (keys.device_id(), book.head()));
        let hello = greet(&mut two, &mut one, &other, &book);
        assert!(hello.verify(&book).unwrap());
        assert!(!hello.verify(&old_book).unwrap(), "it was added through another device");

        let message = one.seal(b"message").unwrap();
        assert_eq!(**two.open(&message).unwrap(), *b"message");
        assert!(two.open(&message).is_err(), "repeated");

        // Once it is removed, the previous secret still opens the channel, but the book refuses it.
        book.append(Signer::Device(&keys), Operation::Remove(other.device_id()), 2).unwrap();
        let old = lan;
        book.renew_group_secret(&mut rng, &mut secrets, Signer::Device(&keys), 3).unwrap();
        let lan = LanSecret::of(&book, &secrets, 0).unwrap();
        assert_eq!(lan.len(), 2);
        let (mut one, mut two) = connect((&old, &lan), (&other, &keys)).unwrap();
        assert!(!greet(&mut one, &mut two, &other, &book).verify(&book).unwrap());
        assert!(connect((&lan, &old), (&keys, &other)).is_err(), "it does not know the new secret");
    }

    #[test]
    fn old_secrets_are_kept_for_a_while() {
        let (keys, mut book, mut secrets) = with_secrets();
        let mut rng = system_rng().unwrap();
        for day in 1..=10 {
            let time = day * 24 * NAME_LIFETIME_MS;
            book.renew_group_secret(&mut rng, &mut secrets, Signer::Device(&keys), time).unwrap();
        }
        let count = |day: u64| LanSecret::of(&book, &secrets, day * 24 * NAME_LIFETIME_MS).unwrap().len();
        assert_eq!((count(10), count(67), count(70), count(71)), (MAX_SECRETS, 5, 2, 1));
    }

    #[test]
    fn a_device_cannot_speak_for_another() {
        let (keys, mut book, secrets) = with_secrets();
        let mut rng = system_rng().unwrap();
        let (other, thief) = (DeviceKeys::generate(&mut rng), DeviceKeys::generate(&mut rng));
        for (device, name) in [(&other, "Phone"), (&thief, "Thief")] {
            let record = device.record(DeviceKind::Phone, name).unwrap();
            book.append(Signer::Device(&keys), Operation::Add(record), 1).unwrap();
        }
        let lan = LanSecret::of(&book, &secrets, 0).unwrap();
        let (mut one, mut two) = connect((&lan, &lan), (&thief, &keys)).unwrap();
        // The keys of the channel are not those of the device it claims to be.
        assert!(greet(&mut one, &mut two, &other, &book).verify(&book).is_err());
        let (_, stranger) = network();
        let hello = one.hello(&thief, &stranger);
        assert!(two.read_hello(&hello, book.network_id()).is_err(), "another network");
        // Nor for one that was removed.
        book.append(Signer::Device(&keys), Operation::Remove(other.device_id()), 2).unwrap();
        assert!(greet(&mut one, &mut two, &other, &book).verify(&book).is_err());
    }

    #[test]
    fn frames_are_read_back() {
        let packet = [7; 16];
        let frames = [
            Frame::Start { packet, age: 5, length: 1 << 40 },
            Frame::Piece { packet, bytes: vec![1; PIECE_LEN] },
            Frame::Taken(packet),
            Frame::Cancelled(packet),
            Frame::CaughtUp,
            Frame::Ping,
            Frame::Pong,
            Frame::Postponed(packet),
            Frame::Have { packet, position: 1 << 40 },
            Frame::Continue { packet, age: 5, length: 1 << 40, position: 7 },
        ];
        for frame in frames {
            let bytes = frame.encode();
            assert!(bytes.len() + TAG_LEN <= MAX_MESSAGE_LEN);
            assert_eq!(Frame::decode(&bytes).unwrap(), Some(frame));
            assert!(Frame::decode(&bytes[..bytes.len() - 1]).is_err());
        }
        assert_eq!(Frame::decode(&frame(99, 0, |_| {})).unwrap(), None);
    }
}
