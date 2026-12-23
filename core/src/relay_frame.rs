//! The frames exchanged with the relay (`docs/protocol.md` §8, §9.2 and §12.3), without any network.

use crate::book::Author;
use crate::cbor::{DecodeError, MapReader, Reader, Writer};
use crate::device::DeviceKeys;
use crate::hash::hash;
use crate::id::{DeviceId, EntryId, NetworkId};
use crate::receive_key::Announcement;
use crate::recovery::RecoveryKeys;
use crate::relay_url::RelayUrl;
use crate::sign::{Context, IdentityPublicKey};
use crate::{Error, Result, rng};
use rand_core::CryptoRng;
use zeroize::Zeroizing;

/// Every part of a packet has this length, except the last one.
pub const PART_LEN: usize = 1024 * 1024;
/// How many bytes of entries fit in one frame.
pub const MAX_ENTRIES_LEN: usize = PART_LEN;
/// The longest list in a frame.
const MAX_LIST: usize = 8_192;

/// Why the relay closed a connection.
pub mod close_code {
    /// Setup or recovery is done.
    pub const DONE: u16 = 1000;
    /// The relay itself failed.
    pub const FAILED: u16 = 1011;
    /// Wrong signature, unknown device or wrong setup code.
    pub const REFUSED: u16 = 4001;
    /// The device is connected elsewhere.
    pub const REPLACED: u16 = 4003;
    /// The device was revoked, or the relay was set up or recovered again.
    pub const REVOKED: u16 = 4004;
    /// Too many frames: wait for the next minute.
    pub const TOO_MANY: u16 = 4005;
    /// Pairing: the other device is not there, or left.
    pub const PEER_LEFT: u16 = 4006;
}

/// The first frame of the relay on a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Challenge {
    nonce: [u8; 32],
    /// Only for a recovery.
    recovery: Option<(u64, NetworkId)>,
}

impl Challenge {
    /// The recovery generation the relay knows, and its network. Only for a recovery.
    #[must_use]
    pub fn recovery(&self) -> Option<(u64, NetworkId)> {
        self.recovery
    }
}

/// What the relay sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromRelay {
    /// To be signed.
    Challenge(Challenge),
    /// The device is accepted.
    Welcome {
        /// The sequence of the last order.
        sequence: u64,
        /// The generation of the recovery key.
        generation: u64,
    },
    /// The order was applied; this is its sequence.
    OrderAccepted(u64),
    /// The order was not applied.
    OrderRefused {
        /// The sequence of the last order.
        sequence: u64,
        /// The relay already allows as many devices as it can.
        is_full: bool,
    },
    /// A part of a packet for this device.
    Part(Part),
    /// Every packet that was waiting has been sent once.
    CaughtUp,
    /// How many parts of a packet are stored.
    Stored {
        /// The packet.
        packet_id: [u8; 16],
        /// From the first part.
        parts: u64,
        /// The recipients that will not get it.
        skipped: Vec<DeviceId>,
    },
    /// A packet is not kept.
    Refused {
        /// The packet.
        packet_id: [u8; 16],
        /// Why.
        reason: Refusal,
    },
    /// The other devices that are connected now. The relay can lie: this is only to be shown.
    Connected(Vec<DeviceId>),
    /// How many entries of the last request are stored.
    EntriesStored(u64),
    /// Some stored entries of the book, sealed or not, with their identifiers.
    Entries {
        /// Each version of each entry.
        entries: Vec<(EntryId, Vec<u8>)>,
        /// Nothing more follows.
        is_last: bool,
    },
    /// The receive keys of every device.
    Announcements(Vec<Announcement>),
    /// A message of the other device, during a pairing.
    Pairing(Vec<u8>),
}

/// Why the relay does not keep a packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The relay allows none of the recipients.
    NoRecipient,
    /// Too much is waiting: try again later.
    Full,
    /// The relay does not know this packet anymore: start again.
    Unknown,
}

/// A part of a packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// The device that sent the packet, according to the relay.
    pub sender: DeviceId,
    /// The packet.
    pub packet_id: [u8; 16],
    /// Which part this is.
    pub index: u64,
    /// How many parts the packet has.
    pub count: u64,
    /// The bytes.
    pub bytes: Vec<u8>,
    /// How long ago the packet was made, in milliseconds.
    pub age: u64,
}

impl FromRelay {
    /// Reads a frame.
    ///
    /// # Errors
    /// If it is not a frame that the relay can send.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        reader.array_of(2)?;
        let kind = reader.uint()?;
        let mut map = reader.map()?;
        let frame = match kind {
            1 => {
                reader.key(&mut map, 1)?;
                let nonce = reader.fixed()?;
                let recovery = if reader.optional_key(&mut map, 2)? {
                    reader.uint()?;
                    reader.key(&mut map, 3)?;
                    let generation = reader.uint()?;
                    reader.key(&mut map, 4)?;
                    Some((generation, NetworkId(reader.fixed()?)))
                } else {
                    None
                };
                Self::Challenge(Challenge { nonce, recovery })
            }
            3 => {
                let sequence = if reader.optional_key(&mut map, 1)? { reader.uint()? } else { 0 };
                let generation = if reader.optional_key(&mut map, 2)? { reader.uint()? } else { 0 };
                Self::Welcome { sequence, generation }
            }
            11 => {
                reader.key(&mut map, 1)?;
                Self::OrderAccepted(reader.uint()?)
            }
            12 => {
                reader.key(&mut map, 1)?;
                let sequence = reader.uint()?;
                reader.key(&mut map, 2)?;
                Self::OrderRefused { sequence, is_full: reader.uint()? == 1 }
            }
            23 => Self::CaughtUp,
            34 => {
                reader.key(&mut map, 1)?;
                Self::EntriesStored(reader.uint()?)
            }
            35 | 112 => {
                reader.key(&mut map, 1)?;
                let entries = list(&mut reader, |reader| {
                    reader.array_of(2)?;
                    Ok((EntryId(reader.fixed()?), reader.bytes()?.to_vec()))
                })?;
                reader.key(&mut map, 2)?;
                Self::Entries { entries, is_last: reader.uint()? == 1 }
            }
            36 => {
                reader.key(&mut map, 1)?;
                let devices = list(&mut reader, |reader| {
                    reader.array_of(2)?;
                    reader.fixed::<16>()?;
                    Ok(read_announcements(reader.bytes()?))
                })?;
                Self::Announcements(devices.into_iter().flatten().collect())
            }
            40 => {
                reader.key(&mut map, 1)?;
                reader.fixed::<16>()?;
                reader.key(&mut map, 2)?;
                Self::Pairing(reader.bytes()?.to_vec())
            }
            _ => Self::decode_packet_frame(kind, &mut reader, &mut map)?,
        };
        reader.end(&map)?;
        reader.finish()?;
        Ok(frame)
    }

    /// Reads the fields of a frame about packets.
    fn decode_packet_frame(kind: u64, reader: &mut Reader<'_>, map: &mut MapReader) -> Result<Self> {
        Ok(match kind {
            21 => {
                reader.key(map, 1)?;
                let sender = DeviceId(reader.fixed()?);
                reader.key(map, 2)?;
                let packet_id = reader.fixed()?;
                reader.key(map, 3)?;
                let index = reader.uint()?;
                reader.key(map, 4)?;
                let count = reader.uint()?;
                reader.key(map, 5)?;
                let bytes = reader.bytes()?.to_vec();
                reader.key(map, 6)?;
                Self::Part(Part { sender, packet_id, index, count, bytes, age: reader.uint()? })
            }
            24 => {
                reader.key(map, 1)?;
                let packet_id = reader.fixed()?;
                reader.key(map, 2)?;
                let parts = reader.uint()?;
                let skipped = if reader.optional_key(map, 3)? {
                    list(reader, |reader| Ok(DeviceId(reader.fixed()?)))?
                } else {
                    Vec::new()
                };
                Self::Stored { packet_id, parts, skipped }
            }
            25 => {
                reader.key(map, 1)?;
                let packet_id = reader.fixed()?;
                reader.key(map, 2)?;
                let reason = match reader.uint()? {
                    0 => Refusal::NoRecipient,
                    1 => Refusal::Full,
                    2 => Refusal::Unknown,
                    _ => return Err(DecodeError::OutOfRange.into()),
                };
                Self::Refused { packet_id, reason }
            }
            28 => {
                reader.key(map, 1)?;
                Self::Connected(list(reader, |reader| Ok(DeviceId(reader.fixed()?)))?)
            }
            _ => return Err(DecodeError::OutOfRange.into()),
        })
    }
}

/// The announcements stored by one device. The relay does not check them, so those that make no sense are left out.
fn read_announcements(bytes: &[u8]) -> Vec<Announcement> {
    let mut reader = Reader::new(bytes);
    let all = list(&mut reader, |reader| Ok(Announcement::decode(reader.bytes()?).ok()));
    all.unwrap_or_default().into_iter().flatten().collect()
}

fn list<T>(reader: &mut Reader<'_>, read: impl Fn(&mut Reader<'_>) -> Result<T>) -> Result<Vec<T>> {
    let count = reader.array()?;
    if count > MAX_LIST {
        return Err(Error::TooLarge);
    }
    (0..count).map(|_| read(reader)).collect()
}

pub(crate) fn frame(kind: u64, fields: usize, write: impl FnOnce(&mut Writer)) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.array(2).uint(kind).map(fields);
    write(&mut writer);
    writer.into_bytes()
}

/// Answers the challenge of `/v1/connect`.
#[must_use]
pub fn authenticate(rng: &mut impl CryptoRng, url: &RelayUrl, challenge: &Challenge, keys: &DeviceKeys) -> Vec<u8> {
    let nonce: [u8; 32] = rng::random(rng);
    let device = keys.device_id();
    let mut signed = Writer::new();
    signed.array(4).bytes(&url.relay_id()).bytes(&challenge.nonce).bytes(&nonce).bytes(device.as_bytes());
    let signature = keys.identity().sign(Context::RelayAuth, &signed.into_bytes());
    frame(2, 3, |writer| {
        writer.uint(1).bytes(device.as_bytes()).uint(2).bytes(&nonce).uint(3).bytes(&signature);
    })
}

/// Answers the challenge of `/v1/setup`: this device claims the relay for its network.
#[must_use]
pub fn set_up(
    url: &RelayUrl,
    challenge: &Challenge,
    setup_code: &str,
    network_id: NetworkId,
    recovery: &[u8; 32],
    keys: &DeviceKeys,
) -> Zeroizing<Vec<u8>> {
    let device = keys.device_id();
    let mut signed = Writer::new();
    signed.array(6).bytes(&url.relay_id()).bytes(&challenge.nonce).bytes(network_id.as_bytes());
    signed.bytes(recovery).uint(0).bytes(device.as_bytes());
    let signature = keys.identity().sign(Context::RelaySetup, &signed.into_bytes());
    Zeroizing::new(frame(100, 7, |writer| {
        writer.uint(1).text(setup_code).uint(2).bytes(network_id.as_bytes()).uint(3).bytes(recovery).uint(4).uint(0);
        writer.uint(5).bytes(device.as_bytes()).uint(6).bytes(&keys.identity().public().to_bytes());
        writer.uint(7).bytes(&signature);
    }))
}

/// A change of the list of devices that the relay allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// Lets a device connect.
    Allow(IdentityPublicKey),
    /// Refuses a device from now on.
    Revoke(DeviceId),
}

/// Signs an order. `sequence` is one more than the last one of the relay.
#[must_use]
pub fn order(url: &RelayUrl, network_id: NetworkId, sequence: u64, order: Order, keys: &DeviceKeys) -> Vec<u8> {
    let mut body = Writer::new();
    let (kind, target, key) = match order {
        Order::Allow(key) => (0, key.device_id(), Some(key.to_bytes())),
        Order::Revoke(device) => (1, device, None),
    };
    body.map(if key.is_some() { 6 } else { 5 });
    body.uint(1).bytes(network_id.as_bytes()).uint(2).uint(sequence).uint(3).uint(kind);
    body.uint(4).bytes(target.as_bytes());
    if let Some(key) = key {
        body.uint(5).bytes(&key);
    }
    body.uint(6);
    Author::Device(keys.device_id()).write(&mut body);
    let body = body.into_bytes();
    let mut signed = Writer::new();
    signed.array(2).bytes(&url.relay_id()).encoded(&body);
    let signature = keys.identity().sign(Context::RelayOrder, &signed.into_bytes());
    let mut writer = Writer::new();
    writer.array(2).uint(10).array(2).encoded(&body).bytes(&signature);
    writer.into_bytes()
}

/// What the first part of a packet says.
#[derive(Clone, Copy, Debug)]
pub struct PacketStart<'a> {
    /// Who must receive it: 1 to 32 devices.
    pub recipients: &'a [DeviceId],
    /// How long ago the packet was made, in milliseconds.
    pub age: u64,
    /// How long the relay may keep it, in milliseconds.
    pub lifetime: u64,
}

/// Sends a part of a packet.
#[must_use]
pub fn part(packet_id: [u8; 16], index: u64, count: u64, bytes: &[u8], start: PacketStart<'_>) -> Vec<u8> {
    let is_first = index == 0;
    frame(20, if is_first { 7 } else { 4 }, |writer| {
        if is_first {
            writer.uint(1).array(start.recipients.len());
            for recipient in start.recipients {
                writer.bytes(recipient.as_bytes());
            }
        }
        writer.uint(2).bytes(&packet_id).uint(3).uint(index).uint(4).uint(count).uint(5).bytes(bytes);
        if is_first {
            writer.uint(6).uint(start.age).uint(7).uint(start.lifetime);
        }
    })
}

/// Confirms that a packet was stored or refused: the relay forgets it.
#[must_use]
pub fn delivered(sender: DeviceId, packet_id: [u8; 16]) -> Vec<u8> {
    frame(22, 2, |writer| {
        writer.uint(1).bytes(sender.as_bytes()).uint(2).bytes(&packet_id);
    })
}

/// Asks for a part of a packet.
#[must_use]
pub fn request_part(sender: DeviceId, packet_id: [u8; 16], index: u64) -> Vec<u8> {
    frame(26, 3, |writer| {
        writer.uint(1).bytes(sender.as_bytes()).uint(2).bytes(&packet_id).uint(3).uint(index);
    })
}

/// Takes back a packet from those who have not received it.
#[must_use]
pub fn withdraw(packet_id: [u8; 16]) -> Vec<u8> {
    frame(27, 1, |writer| {
        writer.uint(1).bytes(&packet_id);
    })
}

/// Stores entries of the book, sealed or not. [`MAX_ENTRIES_LEN`] says how much fits in one frame.
#[must_use]
pub fn store_entries(entries: &[(EntryId, Vec<u8>)]) -> Vec<u8> {
    frame(30, 1, |writer| write_entries(writer.uint(1), entries))
}

fn write_entries(writer: &mut Writer, entries: &[(EntryId, Vec<u8>)]) {
    writer.array(entries.len());
    for (id, bytes) in entries {
        writer.array(2).bytes(id.as_bytes()).bytes(bytes);
    }
}

/// Asks for every stored entry.
#[must_use]
pub fn fetch_entries() -> Vec<u8> {
    frame(31, 0, |_| {})
}

/// Stores the receive keys of this device, instead of the previous ones.
#[must_use]
pub fn store_announcements(announcements: &[Announcement]) -> Vec<u8> {
    frame(32, 1, |writer| {
        writer.uint(1).array(announcements.len());
        for announcement in announcements {
            writer.bytes(&announcement.encode());
        }
    })
}

/// Asks for the receive keys of every device.
#[must_use]
pub fn fetch_announcements() -> Vec<u8> {
    frame(33, 0, |_| {})
}

/// Sends a message to the other device during a pairing. An empty one opens the meeting point.
#[must_use]
pub fn pairing(rendezvous: [u8; 16], message: &[u8]) -> Vec<u8> {
    frame(40, 2, |writer| {
        writer.uint(1).bytes(&rendezvous).uint(2).bytes(message);
    })
}

/// Asks for the stored book with the recovery key.
///
/// # Errors
/// If the challenge is not the one of a recovery.
pub fn recover_read(url: &RelayUrl, challenge: &Challenge, recovery: &RecoveryKeys) -> Result<Vec<u8>> {
    let (_, network_id) = challenge.recovery.ok_or(Error::Handshake)?;
    let mut signed = Writer::new();
    signed.array(3).bytes(&url.relay_id()).bytes(&challenge.nonce).bytes(network_id.as_bytes());
    let signature = recovery.signing_key().sign(Context::RelayRecoverRead, &signed.into_bytes());
    Ok(frame(111, 1, |writer| {
        writer.uint(1).bytes(&signature);
    }))
}

/// What the relay must hold after a recovery.
#[derive(Clone, Copy, Debug)]
pub struct Recovered<'a> {
    /// The generation of the recovery key.
    pub generation: u64,
    /// Its public key.
    pub key: [u8; 32],
    /// The devices to allow.
    pub devices: &'a [IdentityPublicKey],
    /// The whole book.
    pub entries: &'a [(EntryId, Vec<u8>)],
}

/// Replaces what the relay holds. `recovery` is the key the relay knows.
#[must_use]
pub fn recover(
    url: &RelayUrl,
    challenge: &Challenge,
    network_id: NetworkId,
    recovered: Recovered<'_>,
    recovery: &RecoveryKeys,
) -> Vec<u8> {
    let mut devices = Writer::new();
    devices.array(recovered.devices.len());
    for device in recovered.devices {
        devices.array(2).bytes(device.device_id().as_bytes()).bytes(&device.to_bytes());
    }
    let devices = devices.into_bytes();
    let mut book = Writer::new();
    write_entries(&mut book, recovered.entries);
    let book = book.into_bytes();
    let mut signed = Writer::new();
    signed.array(7).bytes(&url.relay_id()).bytes(&challenge.nonce).bytes(network_id.as_bytes());
    signed.uint(recovered.generation).bytes(&recovered.key).encoded(&devices).bytes(&hash("relay-book", &book));
    let signature = recovery.signing_key().sign(Context::RelayRecover, &signed.into_bytes());
    frame(110, 5, |writer| {
        writer.uint(1).uint(recovered.generation).uint(2).bytes(&recovered.key);
        writer.uint(3).encoded(&devices).uint(4).encoded(&book).uint(5).bytes(&signature);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receive_key::{ReceiveKey, epoch_at, expiry};
    use crate::rng::system_rng;
    use crate::testing::network;

    #[test]
    fn frames_of_the_relay_are_read() {
        let part = frame(21, 6, |writer| {
            writer.uint(1).bytes(&[1; 16]).uint(2).bytes(&[2; 16]).uint(3).uint(0).uint(4).uint(3);
            writer.uint(5).bytes(b"part").uint(6).uint(1_000);
        });
        let expected = Part {
            sender: DeviceId([1; 16]),
            packet_id: [2; 16],
            index: 0,
            count: 3,
            bytes: b"part".to_vec(),
            age: 1_000,
        };
        assert_eq!(FromRelay::decode(&part).unwrap(), FromRelay::Part(expected));
        for end in 0..part.len() {
            assert!(FromRelay::decode(&part[..end]).is_err());
        }

        let stored = frame(24, 3, |writer| {
            writer.uint(1).bytes(&[2; 16]).uint(2).uint(1).uint(3).array(1).bytes(&[3; 16]);
        });
        let expected = FromRelay::Stored { packet_id: [2; 16], parts: 1, skipped: vec![DeviceId([3; 16])] };
        assert_eq!(FromRelay::decode(&stored).unwrap(), expected);
        let refused = |reason| {
            frame(25, 2, |writer| {
                writer.uint(1).bytes(&[2; 16]).uint(2).uint(reason);
            })
        };
        let expected = FromRelay::Refused { packet_id: [2; 16], reason: Refusal::Unknown };
        assert_eq!(FromRelay::decode(&refused(2)).unwrap(), expected);
        assert!(FromRelay::decode(&refused(3)).is_err());
        assert_eq!(FromRelay::decode(&frame(23, 0, |_| {})).unwrap(), FromRelay::CaughtUp);
        assert!(FromRelay::decode(&frame(99, 0, |_| {})).is_err());
    }

    #[test]
    fn announcements_that_make_no_sense_are_left_out() {
        let (keys, book) = network();
        let key = ReceiveKey::generate(&mut system_rng().unwrap(), epoch_at(0), expiry(epoch_at(0), 24));
        let good = key.announce(keys.identity(), book.network_id()).unwrap();
        let mut stored = Writer::new();
        stored.array(2).bytes(b"nonsense").bytes(&good.encode());
        let stored = stored.into_bytes();
        let all = frame(36, 1, |writer| {
            writer.uint(1).array(2);
            writer.array(2).bytes(keys.device_id().as_bytes()).bytes(&stored);
            writer.array(2).bytes(&[9; 16]).bytes(b"nonsense");
        });
        assert_eq!(FromRelay::decode(&all).unwrap(), FromRelay::Announcements(vec![good]));
    }
}
