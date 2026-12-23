//! Encrypting what is sent. It takes seconds for a large file, so it can be done apart from the engine.

use super::outbox::PacketId;
use super::{
    Clock, Description, DeviceId, Engine, Error, HOUR, ItemPacket, Kind, MAX_CONTENT_LEN, MAX_RECIPIENTS,
    MESSAGE_LIFETIME, Outbox, Purpose, Result, packets,
};
use navette_core::id::NetworkId;
use navette_core::receive_key::RecipientKey;
use std::io::Read;
use std::path::{Path, PathBuf};

/// A file that is erased unless it is kept.
#[derive(Debug)]
pub(super) struct Body(pub(super) PathBuf);

impl Body {
    pub(super) fn path(&self) -> &Path {
        &self.0
    }

    pub(super) fn keep(mut self) {
        self.0 = PathBuf::new();
    }
}

impl Drop for Body {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            // If this fails, the next start removes the file.
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

/// The devices that get the same item.
#[derive(Debug)]
struct Group {
    id: PacketId,
    body: Body,
    keys: Vec<RecipientKey>,
    lifetime: u64,
}

/// Something to encrypt, then to give to [`Engine::send_prepared`].
#[derive(Debug)]
pub struct Preparation {
    sender: packets::Sender,
    description: Description,
    length: u64,
    groups: Vec<Group>,
    unreachable: Vec<DeviceId>,
    recipients: Vec<DeviceId>,
    purpose: Purpose,
    network: NetworkId,
    clock: Clock,
}

#[derive(Debug)]
pub(super) struct SealedPacket {
    pub(super) id: PacketId,
    pub(super) body: Body,
    pub(super) devices: Vec<DeviceId>,
    pub(super) packet: ItemPacket,
    pub(super) lifetime: u64,
}

/// Something encrypted, ready to be sent. Its files are erased if it is not.
#[derive(Debug)]
pub struct Prepared {
    pub(super) packets: Vec<SealedPacket>,
    pub(super) unreachable: Vec<DeviceId>,
    pub(super) recipients: Vec<DeviceId>,
    pub(super) purpose: Purpose,
    pub(super) network: NetworkId,
    /// When it was made.
    pub(super) clock: Clock,
}

impl Preparation {
    /// Whether nobody can receive it now.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// How many bytes are read in all: the content, once for each item.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.length.saturating_mul(super::to_u64(self.groups.len()))
    }

    /// Encrypts the content, which `open` gives once for each item.
    ///
    /// # Errors
    /// If the content cannot be read, or does not have the expected length.
    pub fn seal<R: Read>(self, open: impl Fn() -> Result<R>) -> Result<Prepared> {
        let Self { sender, description, length, groups, unreachable, recipients, purpose, network, clock } = self;
        let mut packets = Vec::with_capacity(groups.len());
        for Group { id, body, keys, lifetime } in groups {
            let mut source = open()?;
            let mut content = packets::Content { description: &description, length, source: &mut source };
            let packet = ItemPacket::seal(&sender, &keys, &mut content, &body.0)?;
            let devices = keys.iter().map(RecipientKey::device_id).collect();
            packets.push(SealedPacket { id, body, devices, packet, lifetime });
        }
        Ok(Prepared { packets, unreachable, recipients, purpose, network, clock })
    }
}

impl Engine {
    /// Prepares a file for these devices. [`Preparation::seal`] can then run apart.
    ///
    /// # Errors
    /// If it is too large or does not exist, or if this device cannot send anything.
    pub fn prepare_file(
        &mut self,
        description: &Description,
        file: &Path,
        recipients: &[DeviceId],
        clock: Clock,
    ) -> Result<Preparation> {
        self.prepare(description, std::fs::metadata(file)?.len(), recipients, Purpose::Direct, clock)
    }

    pub(super) fn check_can_send(&mut self, items: usize) -> Result<()> {
        let book = self.membership.book();
        if book.state().is_frozen() || book.active_device(self.own_id()).is_err() {
            return Err(navette_core::Error::NotAllowed.into());
        }
        if self.outbox.has_room_for(items) { Ok(()) } else { Err(Error::TooManyItems) }
    }

    pub(super) fn prepare(
        &mut self,
        description: &Description,
        length: u64,
        recipients: &[DeviceId],
        purpose: Purpose,
        clock: Clock,
    ) -> Result<Preparation> {
        self.check_can_send(0)?;
        let lifetime = self.membership.book().state().retention_hours().saturating_mul(HOUR);
        let lifetime = if description.kind == Kind::Message { MESSAGE_LIFETIME } else { lifetime };
        let is_file = matches!(description.kind, Kind::File { .. });
        if length > if is_file { self.max_file_len(recipients, clock) } else { MAX_CONTENT_LEN } {
            return Err(navette_core::Error::TooLarge.into());
        }
        let (keys, unreachable) = self.membership.recipients(recipients, clock.wall);
        // A device that was away for days has keys that expire sooner than the item: it gets an item of its own, which
        // is not kept longer than it could be opened.
        let end = clock.wall.saturating_add(lifetime);
        let (lasting, ending): (Vec<_>, Vec<_>) = keys.into_iter().partition(|key| key.not_after() >= end);
        let mut groups = Vec::new();
        for keys in lasting.chunks(MAX_RECIPIENTS).chain(ending.chunks(1)) {
            let left = keys.iter().map(|key| key.not_after().saturating_sub(clock.wall)).min().unwrap_or(0);
            let id = Outbox::new_id()?;
            let body = Body(self.outbox.body(id));
            groups.push(Group { id, body, keys: keys.to_vec(), lifetime: lifetime.min(left) });
        }
        self.check_can_send(groups.len())?;
        Ok(Preparation {
            sender: packets::Sender::new(&self.membership, clock.wall),
            description: description.clone(),
            length,
            groups,
            unreachable,
            recipients: recipients.to_vec(),
            purpose,
            network: self.membership.book().network_id(),
            clock,
        })
    }
}
