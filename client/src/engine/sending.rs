//! What the engine sends to the other devices.

use super::preparing::{Prepared, SealedPacket};
use super::{
    Clock, Content, CopiedAt, Description, DeviceId, Engine, Event, File, Kind, MAX_CONTENT_LEN, MAX_LOCAL_LEN,
    MAX_MESSAGES, MAX_RECIPIENTS, Message, Outbox, Outcome, Packet, Purpose, Result, SHORT_LIFETIME, Sent, Source,
    to_u64,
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
        self.clipboard_at = CopiedAt::here(clock.steady);
    }

    /// The devices that receive the clipboard of this one.
    #[must_use]
    pub fn clipboard_recipients(&self) -> Vec<DeviceId> {
        let (state, own) = (self.membership.book().state(), self.own_id());
        if self.is_removed() {
            return Vec::new();
        }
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
    /// [`Event::ReplyLost`] tells that an answer to a notification, which a person wrote, did not arrive. Nothing is
    /// told about the others.
    ///
    /// # Errors
    /// If the storage fails, or if this device cannot send anything.
    pub fn send_message(&mut self, message: &Message, recipients: &[DeviceId], clock: Clock) -> Result<Sent> {
        let is_written = matches!(message, Message::Reply { .. });
        let purpose = if is_written { Purpose::Reply } else { Purpose::Message };
        let sent = self.send_item(
            &Description::new(Kind::Message),
            Source::Bytes(&message.encode()),
            recipients,
            purpose,
            clock,
        )?;
        let messages = if is_written { &mut self.replies } else { &mut self.messages };
        messages.extend(&sent.items);
        let excess = messages.len().saturating_sub(MAX_MESSAGES);
        messages.drain(..excess);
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
        let length = match source {
            Source::Bytes(bytes) => to_u64(bytes.len()),
            Source::File(path) => std::fs::metadata(path)?.len(),
        };
        let preparation = self.prepare(description, length, recipients, purpose, clock)?;
        let prepared = match source {
            Source::Bytes(bytes) => preparation.seal(|| Ok(bytes)),
            Source::File(path) => preparation.seal(|| Ok(File::open(path)?)),
        };
        self.send_prepared(prepared?, clock)
    }

    /// Sends what was prepared.
    ///
    /// # Errors
    /// If this device was removed or changed of network meanwhile, if too many items are waiting, or if the storage
    /// fails.
    pub fn send_prepared(&mut self, prepared: Prepared, clock: Clock) -> Result<Sent> {
        self.check_can_send(prepared.packets.len())?;
        let Prepared { packets, unreachable, recipients, purpose, network, clock: made_at } = prepared;
        if network != self.membership.book().network_id() {
            return Err(navette_core::Error::WrongNetwork.into());
        }
        if purpose == Purpose::Clipboard {
            for item in self.outbox.replace_clipboard(&recipients) {
                self.event(Event::Replaced(item));
            }
        }
        let mut sent = Sent { items: Vec::new(), unreachable };
        let mut added = Vec::new();
        for packet in packets {
            let SealedPacket { id, body, devices, packet, lifetime } = packet;
            sent.items.push(packet.item().item_id());
            added.push(id);
            let content = Content::Item { packet, purpose, confirmed: std::collections::BTreeSet::new() };
            body.keep();
            self.outbox.add(id, devices, content, lifetime, made_at);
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
            let content = Content::Small { bytes: bytes.clone(), is_direct: false };
            self.outbox.add(id, recipients.to_vec(), content, lifetime, clock);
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
            self.event(if is_local_only && is_clipboard {
                Event::Missed(item)
            } else if was_stored {
                Event::Expired(item)
            } else {
                Event::Failed(item)
            });
        }
        let linked = self.links.keys().copied().collect();
        for (item, device) in self.outbox.forget_removed(self.membership.book().state(), &linked) {
            self.event(Event::Lost { item, device });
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
