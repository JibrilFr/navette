//! What the engine sends to the other devices.

use super::{
    Clock, Content, Description, DeviceId, Engine, Error, Event, File, HOUR, ItemPacket, Kind, MAX_CONTENT_LEN,
    MAX_LOCAL_LEN, MAX_MESSAGES, MAX_RECIPIENTS, MESSAGE_LIFETIME, Message, Outbox, Outcome, Packet, Purpose, Result,
    SHORT_LIFETIME, Sent, Source, packets, to_u64,
};

impl Engine {
    /// The largest file that these devices can receive now. The relay takes less than a direct connection.
    #[must_use]
    pub fn max_file_len(&self, recipients: &[DeviceId], clock: Clock) -> u64 {
        let answering = self.answering(clock);
        if recipients.iter().all(|device| answering.contains(device)) { MAX_LOCAL_LEN } else { MAX_CONTENT_LEN }
    }

    /// Something was copied on this device, by the person and not by Navette: older copies must not replace it.
    pub fn copied_here(&mut self, clock: Clock) {
        self.clipboard_at = i128::from(clock.steady);
    }

    /// The devices that receive the clipboard of this one.
    #[must_use]
    pub fn clipboard_recipients(&self) -> Vec<DeviceId> {
        let (state, own) = (self.membership.book().state(), self.own_id());
        let ids = state.active().map(|device| device.device_id());
        ids.filter(|device| *device != own && state.shares_clipboard(own, *device)).collect()
    }

    /// Sends a text or an image that was just copied, instead of the previous one.
    ///
    /// # Errors
    /// If the content is too large or cannot be read, or if the storage fails.
    pub fn send_clipboard(&mut self, description: &Description, content: &[u8], clock: Clock) -> Result<Sent> {
        self.copied_here(clock);
        let recipients = self.clipboard_recipients();
        self.send_item(description, Source::Bytes(content), &recipients, Purpose::Clipboard, clock)
    }

    /// Sends something to these devices only.
    ///
    /// # Errors
    /// If the content is too large or cannot be read, or if the storage fails.
    pub fn send_to(
        &mut self,
        description: &Description,
        source: Source<'_>,
        recipients: &[DeviceId],
        clock: Clock,
    ) -> Result<Sent> {
        self.send_item(description, source, recipients, Purpose::Direct, clock)
    }

    /// Sends a message to these devices. It is forgotten after a minute: it only makes sense for a moment.
    ///
    /// [`Event::Failed`] and [`Event::Expired`] only tell about an answer to a notification, which a person wrote.
    ///
    /// # Errors
    /// If the storage fails, or if this device cannot send anything.
    pub fn send_message(&mut self, message: &Message, recipients: &[DeviceId], clock: Clock) -> Result<Sent> {
        let is_written = matches!(message, Message::Reply { .. });
        let purpose = if is_written { Purpose::Direct } else { Purpose::Message };
        let sent = self.send_item(
            &Description::new(Kind::Message),
            Source::Bytes(&message.encode()),
            recipients,
            purpose,
            clock,
        )?;
        if !is_written {
            self.messages.extend(&sent.items);
            let excess = self.messages.len().saturating_sub(MAX_MESSAGES);
            self.messages.drain(..excess);
        }
        Ok(sent)
    }

    pub(super) fn send_item(
        &mut self,
        description: &Description,
        source: Source<'_>,
        recipients: &[DeviceId],
        purpose: Purpose,
        clock: Clock,
    ) -> Result<Sent> {
        let state = self.membership.book().state();
        if state.is_frozen() || self.membership.book().active_device(self.own_id()).is_err() {
            return Err(navette_core::Error::NotAllowed.into());
        }
        let lifetime = state.retention_hours().saturating_mul(HOUR);
        let lifetime = if description.kind == Kind::Message { MESSAGE_LIFETIME } else { lifetime };
        let length = match source {
            Source::Bytes(bytes) => to_u64(bytes.len()),
            Source::File(path) => std::fs::metadata(path)?.len(),
        };
        let is_file = matches!(description.kind, Kind::File { .. });
        if length > if is_file { self.max_file_len(recipients, clock) } else { MAX_CONTENT_LEN } {
            return Err(navette_core::Error::TooLarge.into());
        }
        let (keys, unreachable) = self.membership.recipients(recipients, clock.wall);
        // A device that was away for days has keys that expire sooner than the item: it gets an item of its own, which
        // is not kept longer than it could be opened.
        let end = clock.wall.saturating_add(lifetime);
        let (lasting, ending): (Vec<_>, Vec<_>) = keys.into_iter().partition(|key| key.not_after() >= end);
        let groups: Vec<_> = lasting.chunks(MAX_RECIPIENTS).chain(ending.chunks(1)).collect();
        if !self.outbox.has_room_for(groups.len()) {
            return Err(Error::TooManyItems);
        }
        let mut sent = Sent { items: Vec::new(), unreachable };
        let mut packets: Vec<(_, Vec<DeviceId>, Content, u64)> = Vec::new();
        let mut added = Vec::new();
        for keys in groups {
            let left = keys.iter().map(|key| key.not_after().saturating_sub(clock.wall)).min().unwrap_or(0);
            let id = Outbox::new_id()?;
            let body = self.outbox.body(id);
            let mut file;
            let mut bytes;
            let source: &mut dyn std::io::Read = match source {
                Source::Bytes(all) => {
                    bytes = all;
                    &mut bytes
                }
                Source::File(path) => {
                    file = File::open(path)?;
                    &mut file
                }
            };
            let mut content = packets::Content { description, length, source: &mut Reading(source) };
            let sealed = ItemPacket::seal(&self.membership, keys, &mut content, &body, clock.wall);
            let packet = match sealed {
                Ok(packet) => packet,
                Err(error) => {
                    let _ = std::fs::remove_file(body);
                    for (id, ..) in packets {
                        let _ = std::fs::remove_file(self.outbox.body(id));
                    }
                    return Err(error);
                }
            };
            sent.items.push(packet.item().item_id());
            let devices: Vec<DeviceId> = keys.iter().map(navette_core::receive_key::RecipientKey::device_id).collect();
            let content = Content::Item { packet, purpose, confirmed: std::collections::BTreeSet::new() };
            packets.push((id, devices, content, lifetime.min(left)));
        }
        if purpose == Purpose::Clipboard {
            self.outbox.replace_clipboard(recipients);
        }
        for (id, devices, content, lifetime) in packets {
            added.push(id);
            self.outbox.add(id, devices, content, lifetime, clock);
        }
        if let Err(error) = self.outbox.save(self.membership.storage()) {
            // The person will try again: it must not be sent twice.
            self.outbox.cancel(&added);
            return Err(error);
        }
        // The item is safe. If something fails now, it is sent at the next occasion.
        let _ = self.flush(clock);
        Ok(sent)
    }

    /// Queues a small packet for these devices.
    pub(super) fn send_packet(
        &mut self,
        packet: &Packet,
        recipients: &[DeviceId],
        lifetime: u64,
        clock: Clock,
    ) -> Result<()> {
        let bytes = packet.encode()?;
        // What only matters to connected devices is not kept for the others.
        let is_passing = lifetime <= SHORT_LIFETIME && self.session.is_none();
        let recipients: Vec<_> =
            recipients.iter().copied().filter(|device| !is_passing || self.links.contains_key(device)).collect();
        for recipients in recipients.chunks(MAX_RECIPIENTS) {
            let id = Outbox::new_id()?;
            self.outbox.add(id, recipients.to_vec(), Content::Small(bytes.clone()), lifetime, clock);
        }
        Ok(())
    }

    /// Sends what can be sent now.
    pub(super) fn flush(&mut self, clock: Clock) -> Result<()> {
        let expired = self.outbox.expire(clock);
        if !expired.is_empty() {
            self.outbox.save(self.membership.storage())?;
        }
        let is_local_only = self.is_local_only();
        for (item, was_stored, is_clipboard) in expired {
            // Without a relay, it is normal that a device which is away misses a copy.
            if is_local_only && is_clipboard {
                continue;
            }
            self.event(if was_stored { Event::Expired(item) } else { Event::Failed(item) });
        }
        for item in self.outbox.forget_removed(self.membership.book().state(), &self.links.keys().copied().collect()) {
            self.event(Event::Failed(item));
        }
        // Before that, the relay may not allow the recipients yet, and the book of this device may be old.
        if self.session.as_ref().is_none_or(|session| session.synchronisations == 0) {
            return Ok(());
        }
        let (frames, failed) = self.outbox.next(&self.answering(clock), clock);
        // What is in flight must be sent, even if the storage fails.
        let saved =
            if frames.is_empty() && failed.is_empty() { Ok(()) } else { self.outbox.save(self.membership.storage()) };
        for frame in frames {
            self.send(frame);
        }
        for item in failed {
            self.event(Event::Failed(item));
        }
        saved
    }

    pub(super) fn sent(&mut self, outcome: Outcome, clock: Clock) -> Result<()> {
        match outcome {
            Outcome::Send(frame) => {
                self.send(frame);
                return Ok(());
            }
            Outcome::Stored(item) => {
                self.outbox.save(self.membership.storage())?;
                self.outbox.erase_body(item);
                self.event(Event::Stored(item));
                return self.flush(clock);
            }
            Outcome::Failed(item) => self.event(Event::Failed(item)),
            Outcome::Nothing => {}
        }
        self.outbox.save(self.membership.storage())?;
        self.flush(clock)
    }
}

/// Lets a `dyn Read` be used where a sized reader is needed.
struct Reading<'a>(&'a mut dyn std::io::Read);

impl std::io::Read for Reading<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buffer)
    }
}
