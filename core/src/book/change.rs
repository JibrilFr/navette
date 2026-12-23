//! Entries made by this device, or by the person with the recovery words.

use super::Book;
use super::entry::{Author, Body, Entry};
use super::operation::{self, MAX_DEVICES, Operation, Relay, Reset};
use super::secret::{self, GroupSecret, GroupSecrets};
use crate::device::{DeviceKeys, DeviceRecord, check_name};
use crate::id::DeviceId;
use crate::recovery::RecoveryKeys;
use crate::sign::IdentityKey;
use crate::{Error, Result};
use rand_core::CryptoRng;

/// Who signs a new entry.
#[derive(Clone, Copy, Debug)]
pub enum Signer<'a> {
    /// This device.
    Device(&'a DeviceKeys),
    /// The person, who has just typed the recovery words.
    Recovery(&'a RecoveryKeys),
}

impl<'a> Signer<'a> {
    fn author(self) -> Author {
        match self {
            Self::Device(keys) => Author::Device(keys.device_id()),
            Self::Recovery(_) => Author::Recovery,
        }
    }

    fn key(self) -> &'a IdentityKey {
        match self {
            Self::Device(keys) => keys.identity(),
            Self::Recovery(keys) => keys.signing_key(),
        }
    }
}

/// What the network becomes after a reset (§12.2).
#[derive(Debug)]
pub struct Restart<'a> {
    /// The devices to keep. Their names are published again right after.
    pub devices: &'a [DeviceRecord],
    /// The new recovery key, to replace the words.
    pub new_recovery: Option<&'a RecoveryKeys>,
    /// The relay from now on.
    pub relay: Option<Relay>,
}

impl Book {
    /// Adds an entry made by this device, or by the person with the recovery words, after everything known.
    ///
    /// # Errors
    /// If the author may not do it now.
    pub fn append(&mut self, signer: Signer<'_>, operation: Operation, now: u64) -> Result<Entry> {
        self.check_operation(signer, &operation)?;
        let body = self.next_body(signer.author(), operation, now);
        self.publish(&Entry::sign(body, signer.key()))
    }

    /// Replaces the group secret, sealed for every active device (§4.6).
    ///
    /// # Errors
    /// If the author may not do it, or if encryption fails.
    pub fn renew_group_secret(
        &mut self,
        rng: &mut impl CryptoRng,
        secrets: &mut GroupSecrets,
        signer: Signer<'_>,
        now: u64,
    ) -> Result<Entry> {
        let secret = GroupSecret::generate(rng);
        let recovery = self.state.recovery().map(|recovery| recovery.keys);
        let place = (self.network_id, signer.author(), self.next_lamport());
        let sealed = secret::seal(rng, &secret, place, self.state.active().map(|device| &**device), recovery)?;
        let entry = self.append(signer, Operation::NewGroupSecret(sealed), now)?;
        secrets.insert(entry.id(), secret);
        Ok(entry)
    }

    /// Starts again from a list of devices, with the recovery words (§12.2). It also unfreezes nothing: a frozen
    /// network must be abandoned.
    ///
    /// # Errors
    /// If the words are not those of this network, or if encryption fails.
    pub fn reset(
        &mut self,
        rng: &mut impl CryptoRng,
        secrets: &mut GroupSecrets,
        recovery: &RecoveryKeys,
        restart: Restart<'_>,
        now: u64,
    ) -> Result<Entry> {
        if self.state.is_frozen() {
            return Err(Error::Frozen);
        }
        let current = self.state.recovery().ok_or(Error::NotAllowed)?;
        if current.keys != recovery.public() {
            return Err(Error::InvalidWords);
        }
        if let Some(relay) = &restart.relay {
            operation::check_relay(relay)?;
        }
        let (generation, keys) = match restart.new_recovery {
            Some(new) => (current.generation.checked_add(1).ok_or(Error::NotAllowed)?, new.public()),
            None => (current.generation, current.keys),
        };
        let mut devices: Vec<_> = restart.devices.iter().map(DeviceRecord::without_name).collect();
        devices.sort_unstable_by_key(DeviceRecord::device_id);
        devices.dedup_by_key(|device| device.device_id());
        if !(1..=MAX_DEVICES).contains(&devices.len()) {
            return Err(Error::NotAllowed);
        }
        let secret = GroupSecret::generate(rng);
        let place = (self.network_id, Author::Recovery, self.next_lamport());
        let reset = Reset {
            generation,
            recovery: keys,
            group_secret: secret::seal(rng, &secret, place, devices.iter(), Some(keys))?,
            devices,
            relay: restart.relay,
            rules: self.state.rules().clone(),
            minimum_suite: self.state.minimum_suite(),
        };
        let body = self.next_body(Author::Recovery, Operation::Reset(reset), now);
        let entry = self.publish(&Entry::sign(body, recovery.signing_key()))?;
        secrets.insert(entry.id(), secret);
        Ok(entry)
    }

    /// Prepares the network with a relay that will replace this local-only one (§11.1): the same devices, names and
    /// rules, with a recovery key. [`Operation::Move`] then offers it to the other devices.
    ///
    /// # Errors
    /// If this network already has a recovery key, or if this device is not active.
    pub fn with_relay(
        &self,
        rng: &mut impl CryptoRng,
        keys: &DeviceKeys,
        recovery: &RecoveryKeys,
        relay: Relay,
        now: u64,
    ) -> Result<(Self, GroupSecrets)> {
        let device = self.state.active_device(keys.device_id()).ok_or(Error::NotAllowed)?;
        if self.state.recovery().is_some() {
            return Err(Error::NotAllowed);
        }
        let signer = Signer::Device(keys);
        let (mut book, mut secrets) = Self::create(rng, keys, (**device).clone(), Some(recovery), now)?;
        for other in self.state.active().filter(|other| other.device_id() != keys.device_id()) {
            book.append(signer, Operation::Add((**other).clone()), now)?;
        }
        if !self.state.rules().is_empty() {
            book.append(signer, Operation::SetRules(self.state.rules().clone()), now)?;
        }
        book.append(signer, Operation::SetRelay(Some(relay)), now)?;
        // The other devices were not paired here: they can only learn the secret from an entry.
        book.renew_group_secret(rng, &mut secrets, signer, now)?;
        Ok((book, secrets))
    }

    /// Refuses what would have no effect, so that the app can tell the person at once.
    fn check_operation(&self, signer: Signer<'_>, operation: &Operation) -> Result<()> {
        if self.state.is_frozen() {
            return Err(Error::Frozen);
        }
        let is_recovery = match signer {
            Signer::Device(keys) => {
                self.state.active_device(keys.device_id()).ok_or(Error::NotAllowed)?;
                false
            }
            Signer::Recovery(keys) => {
                if self.state.recovery().map(|recovery| recovery.keys) != Some(keys.public()) {
                    return Err(Error::InvalidWords);
                }
                true
            }
        };
        let is_active = |device: &DeviceId| self.state.active_device(*device).is_some();
        let is_possible = match operation {
            Operation::Add(device) => {
                device.name().is_some()
                    && !is_active(&device.device_id())
                    && (is_recovery || !self.state.is_removed(device.device_id()))
                    && self.state.active().len() < MAX_DEVICES
            }
            // Removing a device again settles a conflict it created. Otherwise it would be useless, and could even open a
            // new conflict.
            Operation::Remove(device) => {
                is_active(device)
                    || self.state.paused().any(|paused| paused.device_id() == *device)
                    || self.state.conflicts().any(|conflict| conflict.author == *device)
            }
            Operation::Rename(device, name) => {
                check_name(name)?;
                is_active(device)
            }
            Operation::SetRelay(Some(relay)) => {
                operation::check_relay(relay)?;
                self.state.recovery().is_some()
            }
            Operation::SetMinimumSuite(suite) => {
                crate::is_defined_suite(*suite) && (is_recovery || *suite > self.state.minimum_suite())
            }
            Operation::SetRules(_) | Operation::SetRelay(None) | Operation::NewGroupSecret(_) => true,
            Operation::Move(_) => !is_recovery && self.state.recovery().is_none(),
            Operation::Genesis(_) | Operation::Reset(_) | Operation::Unknown { .. } => false,
        };
        if is_possible { Ok(()) } else { Err(Error::NotAllowed) }
    }

    fn next_lamport(&self) -> u64 {
        let highest = self.entries().map(|entry| entry.body.lamport).max().unwrap_or_default();
        highest.saturating_add(1)
    }

    fn next_body(&self, author: Author, operation: Operation, now: u64) -> Body {
        Body {
            network_id: Some(self.network_id),
            parents: self.graph.heads(),
            author,
            lamport: self.next_lamport(),
            created_at: now,
            operation,
        }
    }

    fn publish(&mut self, entry: &Entry) -> Result<Entry> {
        // What this device publishes must be readable by the others.
        let entry = Entry::decode(entry.encoded())?;
        self.insert(entry.clone())?;
        Ok(entry)
    }
}
