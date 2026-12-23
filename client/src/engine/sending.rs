//! What the engine sends to the other devices.

use super::{
    Clock, Content, Description, DeviceId, Engine, Error, Event, File, HOUR, ItemPacket, MAX_CONTENT_LEN,
    MAX_RECIPIENTS, Outbox, Outcome, Packet, Result, Sent, Source, packets, to_u64,
};

impl Engine {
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
        self.send_item(description, Source::Bytes(content), &recipients, true, clock)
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
        self.send_item(description, source, recipients, false, clock)
    }

    pub(super) fn send_item(
        &mut self,
        description: &Description,
        source: Source<'_>,
        recipients: &[DeviceId],
        is_clipboard: bool,
        clock: Clock,
    ) -> Result<Sent> {
        let state = self.membership.book().state();
        if state.is_frozen() || self.membership.book().active_device(self.own_id()).is_err() {
            return Err(navette_core::Error::NotAllowed.into());
        }
        let lifetime = state.retention_hours().saturating_mul(HOUR);
        let length = match source {
            Source::Bytes(bytes) => to_u64(bytes.len()),
            Source::File(path) => std::fs::metadata(path)?.len(),
        };
        if length > MAX_CONTENT_LEN {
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
            let content = Content::Item { packet, is_clipboard, confirmed: std::collections::BTreeSet::new() };
            packets.push((id, devices, content, lifetime.min(left)));
        }
        if is_clipboard {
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
        for (item, was_stored) in expired {
            self.event(if was_stored { Event::Expired(item) } else { Event::Failed(item) });
        }
        // Before that, the relay may not allow the recipients yet, and the book of this device may be old.
        if self.session.as_ref().is_none_or(|session| session.synchronisations == 0) {
            return Ok(());
        }
        let (frames, failed) = self.outbox.next(self.membership.book().state(), clock);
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
