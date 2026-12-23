//! What the engine sends to the other devices.

use super::{
    Clock, Content, Description, DeviceId, Engine, Event, File, HOUR, ItemPacket, MAX_CONTENT_LEN, MAX_RECIPIENTS,
    Outbox, Outcome, Packet, Result, Sent, Source, packets, to_u64,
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
        self.outbox.replace_clipboard(&recipients);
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
        let mut sent = Sent { items: Vec::new(), unreachable };
        for keys in keys.chunks(MAX_RECIPIENTS) {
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
                    return Err(error);
                }
            };
            sent.items.push(packet.item().item_id());
            let devices = keys.iter().map(navette_core::receive_key::RecipientKey::device_id).collect();
            let content = Content::Item { packet, is_clipboard, confirmed: std::collections::BTreeSet::new() };
            self.outbox.add(id, devices, content, lifetime, clock);
        }
        self.outbox.save(self.membership.storage())?;
        self.flush(clock)?;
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
        for item in expired {
            self.event(Event::Failed(item));
        }
        // Before that, the relay may not allow the recipients yet, and the book of this device may be old.
        if self.session.as_ref().is_none_or(|session| session.synchronisations == 0) {
            return Ok(());
        }
        let (frames, failed) = self.outbox.next(clock);
        if !frames.is_empty() || !failed.is_empty() {
            self.outbox.save(self.membership.storage())?;
        }
        for frame in frames {
            self.send(frame);
        }
        for item in failed {
            self.event(Event::Failed(item));
        }
        Ok(())
    }

    pub(super) fn sent(&mut self, outcome: Outcome, clock: Clock) -> Result<()> {
        match outcome {
            Outcome::Send(frame) => {
                self.send(frame);
                return Ok(());
            }
            Outcome::Stored(item) => self.event(Event::Stored(item)),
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
