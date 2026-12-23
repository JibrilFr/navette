//! What an entry of the device book changes (`docs/protocol.md` §4.2).

use super::entry::{Author, Entry};
use crate::cbor::{DecodeError, Reader, Writer};
use crate::device::{DeviceRecord, check_name};
use crate::id::DeviceId;
use crate::recovery::RecoveryPublicKeys;
use crate::relay_url::RelayUrl;
use crate::sign::IdentityPublicKey;
use crate::{Error, Result, envelope};
use std::collections::BTreeSet;

/// The most devices a network can have (§14).
pub const MAX_DEVICES: usize = 32;

/// The most devices a group secret can be sealed for. A hostile device can add more than [`MAX_DEVICES`], and they must
/// not prevent the others from going on.
const MAX_SEALED: usize = 512;

/// How long a relay may keep packets, in hours.
const RETENTION_HOURS: std::ops::RangeInclusive<u64> = 1..=168;

/// A 32-byte secret sealed with HPKE.
const WRAPPED_LEN: usize = 48;

/// Pairs `(from, to)` whose automatic clipboard is off.
pub type Rules = BTreeSet<(DeviceId, DeviceId)>;

/// The relay of a network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relay {
    /// Its address.
    pub url: RelayUrl,
    /// How long it keeps what is not delivered, in hours: 1 to 168.
    pub retention_hours: u64,
}

/// The first entry of a book.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Genesis {
    pub(crate) recovery: Option<RecoveryPublicKeys>,
    pub(crate) minimum_suite: u64,
    pub(crate) device: DeviceRecord,
}

/// A group secret, sealed for each device that may know it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedGroupSecret {
    pub(crate) devices: Vec<(DeviceId, WrappedSecret)>,
    pub(crate) recovery: Option<WrappedSecret>,
}

/// A secret sealed for one device, or for the recovery wrap key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrappedSecret {
    pub(crate) encapsulated: [u8; 32],
    pub(crate) ciphertext: [u8; WRAPPED_LEN],
}

/// A fresh start decided with the recovery key (§12.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reset {
    pub(crate) generation: u64,
    pub(crate) recovery: RecoveryPublicKeys,
    pub(crate) devices: Vec<DeviceRecord>,
    pub(crate) group_secret: SealedGroupSecret,
    pub(crate) relay: Option<Relay>,
    pub(crate) rules: Rules,
    pub(crate) minimum_suite: u64,
}

/// What an entry changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operation {
    /// Creates the network with its first device.
    Genesis(Genesis),
    /// Adds a device.
    Add(DeviceRecord),
    /// Removes a device.
    Remove(DeviceId),
    /// Changes the name of a device.
    Rename(DeviceId, String),
    /// Replaces the clipboard rules.
    SetRules(Rules),
    /// Sets or removes the relay.
    SetRelay(Option<Relay>),
    /// Sets the weakest cipher suite accepted.
    SetMinimumSuite(u64),
    /// Replaces the group secret.
    NewGroupSecret(SealedGroupSecret),
    /// Starts again from a list of devices.
    Reset(Reset),
    /// Offers to move to another network: the first entries of its book.
    Move(Vec<Entry>),
    /// Changes nothing: it only comes after several entries, so that the next one does not have to name them all.
    Merge,
    /// Made by a later version: kept, without effect.
    Unknown {
        /// The code of the operation.
        code: u64,
        /// Its content, not understood.
        body: Vec<u8>,
    },
}

impl Operation {
    pub(crate) fn code(&self) -> u64 {
        match self {
            Self::Genesis(_) => 0,
            Self::Add(_) => 1,
            Self::Remove(_) => 2,
            Self::Rename(..) => 3,
            Self::SetRules(_) => 4,
            Self::SetRelay(_) => 5,
            Self::SetMinimumSuite(_) => 6,
            Self::NewGroupSecret(_) => 7,
            Self::Reset(_) => 8,
            Self::Move(_) => 9,
            Self::Merge => 10,
            Self::Unknown { code, .. } => *code,
        }
    }

    pub(crate) fn encode_body(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        match self {
            Self::Genesis(genesis) => write_genesis(&mut writer, genesis),
            Self::Add(device) => device.write(&mut writer),
            Self::Remove(device) => {
                writer.bytes(device.as_bytes());
            }
            Self::Rename(device, name) => {
                writer.array(2).bytes(device.as_bytes()).text(name);
            }
            Self::SetRules(rules) => write_rules(&mut writer, rules),
            Self::SetRelay(relay) => write_relay(&mut writer, relay.as_ref()),
            Self::SetMinimumSuite(suite) => {
                writer.uint(*suite);
            }
            Self::NewGroupSecret(secret) => write_group_secret(&mut writer, secret),
            Self::Reset(reset) => write_reset(&mut writer, reset),
            Self::Move(entries) => {
                writer.map(1).uint(1).array(entries.len());
                for entry in entries {
                    writer.encoded(entry.encoded());
                }
            }
            Self::Merge => {
                writer.null();
            }
            Self::Unknown { body, .. } => {
                writer.encoded(body);
            }
        }
        writer.into_bytes()
    }

    /// Reads the body of an operation. `nested` entries, those a move carries, cannot be moves themselves: the new
    /// network has a recovery key, and a network with a recovery key never moves.
    pub(crate) fn decode(code: u64, body: &[u8], nested: bool) -> Result<Self> {
        let mut reader = Reader::new(body);
        let operation = match code {
            0 => Self::Genesis(read_genesis(&mut reader)?),
            1 => Self::Add(DeviceRecord::read(&mut reader, true)?),
            2 => Self::Remove(DeviceId(reader.fixed()?)),
            3 => {
                reader.array_of(2)?;
                let device = DeviceId(reader.fixed()?);
                let name = reader.text()?;
                check_name(name)?;
                Self::Rename(device, name.to_owned())
            }
            4 => Self::SetRules(read_rules(&mut reader)?),
            5 => Self::SetRelay(read_relay(&mut reader)?),
            6 => Self::SetMinimumSuite(reader.uint()?),
            7 => Self::NewGroupSecret(read_group_secret(&mut reader)?),
            8 => Self::Reset(read_reset(&mut reader)?),
            9 if nested => return Err(Error::InvalidEntry("a move inside a move")),
            9 => Self::Move(read_move(&mut reader)?),
            10 if reader.take_null() => Self::Merge,
            10 => return Err(DecodeError::UnexpectedType.into()),
            _ => return Ok(Self::Unknown { code, body: body.to_vec() }),
        };
        reader.finish()?;
        Ok(operation)
    }

    /// The devices this entry makes members of the network.
    pub(crate) fn listed_devices(&self) -> &[DeviceRecord] {
        match self {
            Self::Genesis(genesis) => std::slice::from_ref(&genesis.device),
            Self::Add(device) => std::slice::from_ref(device),
            Self::Reset(reset) => &reset.devices,
            _ => &[],
        }
    }

    /// The group secret this entry carries.
    pub(crate) fn sealed_group_secret(&self) -> Option<&SealedGroupSecret> {
        match self {
            Self::NewGroupSecret(secret) => Some(secret),
            Self::Reset(reset) => Some(&reset.group_secret),
            _ => None,
        }
    }
}

fn check_recovery(keys: &RecoveryPublicKeys) -> Result<()> {
    IdentityPublicKey::from_bytes(&keys.sign)?;
    if envelope::is_weak(&keys.wrap) { Err(Error::InvalidKey) } else { Ok(()) }
}

/// Checks that a list is sorted without duplicates.
fn check_sorted<T: Ord>(items: impl Iterator<Item = T> + Clone) -> Result<()> {
    if items.clone().zip(items.skip(1)).all(|(a, b)| a < b) { Ok(()) } else { Err(DecodeError::NotSorted.into()) }
}

fn read_count(reader: &mut Reader<'_>, maximum: usize) -> Result<usize> {
    let count = reader.array()?;
    if (1..=maximum).contains(&count) { Ok(count) } else { Err(DecodeError::OutOfRange.into()) }
}

fn write_genesis(writer: &mut Writer, genesis: &Genesis) {
    writer.map(if genesis.recovery.is_some() { 4 } else { 2 });
    if let Some(recovery) = &genesis.recovery {
        writer.uint(1).bytes(&recovery.sign);
    }
    writer.uint(2).uint(genesis.minimum_suite);
    writer.uint(3);
    genesis.device.write(writer);
    if let Some(recovery) = &genesis.recovery {
        writer.uint(4).bytes(&recovery.wrap);
    }
}

fn read_genesis(reader: &mut Reader<'_>) -> Result<Genesis> {
    let mut map = reader.map()?;
    let sign = if reader.optional_key(&mut map, 1)? { Some(reader.fixed()?) } else { None };
    reader.key(&mut map, 2)?;
    let minimum_suite = reader.uint()?;
    reader.key(&mut map, 3)?;
    let device = DeviceRecord::read(reader, true)?;
    let recovery = if let Some(sign) = sign {
        reader.key(&mut map, 4)?;
        let keys = RecoveryPublicKeys { sign, wrap: reader.fixed()? };
        check_recovery(&keys)?;
        Some(keys)
    } else {
        None
    };
    reader.end(&map)?;
    Ok(Genesis { recovery, minimum_suite, device })
}

fn write_rules(writer: &mut Writer, rules: &Rules) {
    writer.array(rules.len());
    for (from, to) in rules {
        writer.array(2).bytes(from.as_bytes()).bytes(to.as_bytes());
    }
}

fn read_rules(reader: &mut Reader<'_>) -> Result<Rules> {
    let count = reader.array()?;
    if count > MAX_DEVICES * MAX_DEVICES {
        return Err(DecodeError::OutOfRange.into());
    }
    let mut pairs = Vec::with_capacity(count);
    for _ in 0..count {
        reader.array_of(2)?;
        pairs.push((DeviceId(reader.fixed()?), DeviceId(reader.fixed()?)));
    }
    check_sorted(pairs.iter())?;
    Ok(pairs.into_iter().collect())
}

fn write_relay(writer: &mut Writer, relay: Option<&Relay>) {
    match relay {
        Some(relay) => writer.map(2).uint(1).text(relay.url.as_str()).uint(2).uint(relay.retention_hours),
        None => writer.null(),
    };
}

fn read_relay(reader: &mut Reader<'_>) -> Result<Option<Relay>> {
    if reader.take_null() {
        return Ok(None);
    }
    let mut map = reader.map()?;
    reader.key(&mut map, 1)?;
    let url = RelayUrl::from_normalised(reader.text()?)?;
    reader.key(&mut map, 2)?;
    let retention_hours = reader.uint()?;
    reader.end(&map)?;
    let relay = Relay { url, retention_hours };
    check_relay(&relay)?;
    Ok(Some(relay))
}

pub(crate) fn check_relay(relay: &Relay) -> Result<()> {
    if RETENTION_HOURS.contains(&relay.retention_hours) { Ok(()) } else { Err(DecodeError::OutOfRange.into()) }
}

fn write_wrapped(writer: &mut Writer, recipient: Author, secret: &WrappedSecret) {
    writer.map(3).uint(1);
    recipient.write(writer);
    writer.uint(2).bytes(&secret.encapsulated).uint(3).bytes(&secret.ciphertext);
}

fn read_wrapped(reader: &mut Reader<'_>) -> Result<(Author, WrappedSecret)> {
    let mut map = reader.map()?;
    reader.key(&mut map, 1)?;
    let recipient = Author::read(reader)?;
    reader.key(&mut map, 2)?;
    let encapsulated = reader.fixed()?;
    reader.key(&mut map, 3)?;
    let ciphertext = reader.fixed()?;
    reader.end(&map)?;
    Ok((recipient, WrappedSecret { encapsulated, ciphertext }))
}

fn write_group_secret(writer: &mut Writer, secret: &SealedGroupSecret) {
    writer.map(if secret.recovery.is_some() { 2 } else { 1 });
    writer.uint(1).array(secret.devices.len());
    for (device, wrapped) in &secret.devices {
        write_wrapped(writer, Author::Device(*device), wrapped);
    }
    if let Some(wrapped) = &secret.recovery {
        writer.uint(2);
        write_wrapped(writer, Author::Recovery, wrapped);
    }
}

fn read_group_secret(reader: &mut Reader<'_>) -> Result<SealedGroupSecret> {
    let mut map = reader.map()?;
    reader.key(&mut map, 1)?;
    let count = read_count(reader, MAX_SEALED)?;
    let mut devices = Vec::with_capacity(count);
    for _ in 0..count {
        match read_wrapped(reader)? {
            (Author::Device(device), wrapped) => devices.push((device, wrapped)),
            (Author::Recovery, _) => return Err(DecodeError::UnexpectedType.into()),
        }
    }
    check_sorted(devices.iter().map(|(device, _)| device))?;
    let recovery = if reader.optional_key(&mut map, 2)? {
        match read_wrapped(reader)? {
            (Author::Recovery, wrapped) => Some(wrapped),
            (Author::Device(_), _) => return Err(DecodeError::UnexpectedType.into()),
        }
    } else {
        None
    };
    reader.end(&map)?;
    Ok(SealedGroupSecret { devices, recovery })
}

fn write_reset(writer: &mut Writer, reset: &Reset) {
    writer.map(8);
    writer.uint(1).uint(reset.generation);
    writer.uint(2).bytes(&reset.recovery.sign);
    writer.uint(3).array(reset.devices.len());
    for device in &reset.devices {
        device.write(writer);
    }
    writer.uint(4);
    write_group_secret(writer, &reset.group_secret);
    writer.uint(5);
    write_relay(writer, reset.relay.as_ref());
    writer.uint(6);
    write_rules(writer, &reset.rules);
    writer.uint(7).uint(reset.minimum_suite);
    writer.uint(8).bytes(&reset.recovery.wrap);
}

fn read_reset(reader: &mut Reader<'_>) -> Result<Reset> {
    let mut map = reader.map()?;
    reader.key(&mut map, 1)?;
    let generation = reader.uint()?;
    reader.key(&mut map, 2)?;
    let sign = reader.fixed()?;
    reader.key(&mut map, 3)?;
    let count = read_count(reader, MAX_DEVICES)?;
    let mut devices = Vec::with_capacity(count);
    for _ in 0..count {
        devices.push(DeviceRecord::read(reader, false)?);
    }
    check_sorted(devices.iter().map(DeviceRecord::device_id))?;
    reader.key(&mut map, 4)?;
    let group_secret = read_group_secret(reader)?;
    if group_secret.recovery.is_none() {
        return Err(Error::InvalidEntry("a reset without a secret for the recovery key"));
    }
    if !group_secret.devices.iter().map(|(device, _)| *device).eq(devices.iter().map(DeviceRecord::device_id)) {
        return Err(Error::InvalidEntry("a reset whose secret is not for its devices"));
    }
    reader.key(&mut map, 5)?;
    let relay = read_relay(reader)?;
    reader.key(&mut map, 6)?;
    let rules = read_rules(reader)?;
    reader.key(&mut map, 7)?;
    let minimum_suite = reader.uint()?;
    reader.key(&mut map, 8)?;
    let recovery = RecoveryPublicKeys { sign, wrap: reader.fixed()? };
    reader.end(&map)?;
    check_recovery(&recovery)?;
    Ok(Reset { generation, recovery, devices, group_secret, relay, rules, minimum_suite })
}

fn read_move(reader: &mut Reader<'_>) -> Result<Vec<Entry>> {
    let mut map = reader.map()?;
    reader.key(&mut map, 1)?;
    let count = reader.array()?;
    // A genesis and its group secret, the other devices, the rules, the relay and the last group secret.
    if !(1..=MAX_DEVICES + 4).contains(&count) {
        return Err(DecodeError::OutOfRange.into());
    }
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        entries.push(Entry::read(reader, true)?);
    }
    reader.end(&map)?;
    Ok(entries)
}
