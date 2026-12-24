//! What the engine does with the packets of other devices.

use super::inbox::Waiting;
use super::links::CATCH_UP_TIME;
use super::{
    AcceptedItem, AckOutcome, BOOK_WAIT, Clock, Engine, Event, HOUR, Key, MAX_SMALL_ITEM, Output, Route,
    SHORT_LIFETIME, inbox, packets, relay_frame, to_u64,
};
use crate::{Error, Result};
use navette_core::book::Entry;
use navette_core::id::DeviceId;
use navette_core::packet::{Packet, is_item};
use navette_core::relay_frame::{PART_LEN, Part};
use std::fs::{self, File};
use std::io::Read as _;

impl Engine {
    pub(super) fn receive_part(&mut self, part: &Part, clock: Clock) -> Result<()> {
        let key = Key { sender: part.sender, packet: part.packet_id, route: Route::Relay };
        let next = match self.inbox.part(part, clock) {
            Err(Error::Io(_)) if inbox::is_large(part.count) => inbox::Next::NoSpace(0),
            Err(error) => {
                // The file is not known to be right anymore: the relay sends it all again at the next connection.
                self.inbox.remove(key);
                return Err(error);
            }
            Ok(next) => next,
        };
        match next {
            inbox::Next::Request(index) => {
                if part.index == 0 {
                    self.has_space(part.count.saturating_mul(to_u64(PART_LEN)));
                }
                if self.describe(key, clock) {
                    self.send(relay_frame::request_part(key.sender, key.packet, index));
                }
            }
            inbox::Next::Complete => self.open_packet(key, false, clock)?,
            inbox::Next::Drop => self.say_received(key),
            inbox::Next::NoSpace(length) => self.cannot_store(key, part.count, length, clock)?,
            inbox::Next::Wait => {}
        }
        Ok(())
    }

    /// The disk has no room for a large packet of the relay. It is asked for again later, but the relay sends nothing
    /// else while too many packets wait: the next ones are refused.
    fn cannot_store(&mut self, key: Key, count: u64, length: u64, clock: Clock) -> Result<()> {
        if self.inbox.ask_later(key, count, clock) {
            self.inbox.remove(key);
            self.no_space(key, length);
            return Ok(());
        }
        if !self.describe(key, clock) {
            return Ok(());
        }
        self.no_space(key, length);
        let coming: Vec<_> = self.inbox.coming().map(|(key, item, ..)| (key, item.item_id())).collect();
        if let Some((_, item)) = coming.iter().find(|(other, _)| *other == key)
            && coming.iter().filter(|(_, other)| other == item).count() == 1
        {
            return self.refuse(*item, clock);
        }
        // It also comes through another way, or it is not a file: its sender sees that nothing confirms it.
        self.inbox.remove(key);
        self.say_received(key);
        Ok(())
    }

    /// Opens the items that were waiting for the book.
    pub(super) fn open_waiting(&mut self, clock: Clock) -> Result<()> {
        for key in self.inbox.ready(self.synchronisations, &self.heads, clock) {
            self.open_packet(key, true, clock)?;
        }
        self.place_candidate(clock)
    }

    /// Uses a complete packet, then confirms it. What is refused is confirmed too, so that it does not come again.
    pub(super) fn open_packet(&mut self, key: Key, has_waited: bool, clock: Clock) -> Result<()> {
        let result = self.use_packet(key, has_waited, clock);
        self.packet_used(key, result, clock)
    }

    /// Ends what [`Self::open_packet`] started. `result` says whether the packet is finished.
    pub(super) fn packet_used(&mut self, key: Key, result: Result<bool>, clock: Clock) -> Result<()> {
        match result {
            Ok(false) => return Ok(()),
            // Its start came from an earlier connection, and may be damaged: it comes again entirely.
            Err(Error::Core(error))
                if self.inbox.is_resumed(key) && !matches!(error, navette_core::Error::Replayed) =>
            {
                self.inbox.remove(key);
                self.postpone(key);
                return Ok(());
            }
            Ok(true) | Err(Error::Core(_)) => {}
            Err(Error::Io(_)) if key.route == Route::Local => {
                self.inbox.remove(key);
                self.no_space(key, 0);
                return Ok(());
            }
            // The disk or the protected storage failed: the relay keeps the packet for the next connection. A large one
            // must not come again and again.
            Err(error) => {
                if let Some(count) = self.inbox.large_count(key) {
                    return self.cannot_store(key, count, 0, clock);
                }
                self.inbox.remove(key);
                return Err(error);
            }
        }
        self.inbox.remove(key);
        self.inbox.has_taken(key);
        self.outbox.save(self.membership.storage())?;
        self.say_received(key);
        self.flush(clock)
    }

    /// The packet must not come again.
    pub(super) fn say_received(&mut self, key: Key) {
        match key.route {
            Route::Relay => self.send(relay_frame::delivered(key.sender, key.packet)),
            Route::Local => self.say_taken(key.sender, key.packet),
        }
    }

    /// Returns whether the packet is finished: it may have to wait for the book.
    fn use_packet(&mut self, key: Key, has_waited: bool, clock: Clock) -> Result<bool> {
        let (path, length) = (self.inbox.path(key), self.inbox.length(key)?);
        let mut start = Vec::new();
        File::open(&path)?.take(2).read_to_end(&mut start)?;
        if !is_item(&start) {
            if length > MAX_SMALL_ITEM {
                return Err(navette_core::Error::TooLarge.into());
            }
            let packet = Packet::decode(&fs::read(path)?)?;
            self.receive_packet(key.sender, packet, clock)?;
            return Ok(true);
        }

        let head = packets::read_item(&path)?.book_head();
        if !has_waited && head != self.membership.book().head() && !self.heads.contains(head) {
            // The sender stored its book on the relay before sending this.
            self.fetch_book();
            if key.route == Route::Local {
                let heads = Packet::BookSync(self.membership.book().heads());
                self.send_packet(&heads, &[key.sender], SHORT_LIFETIME, clock)?;
            }
            let next = self.session.as_ref().map(super::Session::remaining_synchronisations);
            let synchronisations = next.map_or(u64::MAX, |next| self.synchronisations.saturating_add(next));
            let deadline = clock.steady.saturating_add(BOOK_WAIT);
            self.inbox.wait(key, Waiting { head, synchronisations, deadline });
            return Ok(false);
        }
        self.heads.insert(head);
        if self.is_removed() {
            // Its sender does not know it yet.
            return Ok(true);
        }
        self.open_item(key, length, clock)
    }

    fn has_connection(&self) -> bool {
        self.session.is_some() || !self.links.is_empty()
    }

    /// When to stop waiting for something later than the last copy received, if no connection comes back.
    pub(super) fn candidate_time(&self, clock: Clock) -> Option<u64> {
        let time = self.candidate.as_ref()?.received_at.saturating_add(CATCH_UP_TIME);
        (!self.has_connection() && time > clock.steady).then_some(time)
    }

    /// Puts the latest copy on the clipboard, once nothing later can be on its way.
    pub(super) fn place_candidate(&mut self, clock: Clock) -> Result<()> {
        let has_connection = self.has_connection();
        // The connection may come back soon, with something later.
        let is_alone_for_long = !has_connection && self.candidate_time(clock).is_none();
        let is_catching_up = self.session.as_ref().is_some_and(|session| !session.caught_up)
            || self.links.values().any(|link| link.is_catching_up(clock));
        if !(has_connection || is_alone_for_long) || is_catching_up || self.inbox.is_waiting() {
            return Ok(());
        }
        let Some(candidate) = self.candidate.take() else { return Ok(()) };
        let is_kept = candidate.copied_at.replaces(&self.clipboard_at);
        if is_kept {
            self.clipboard_at = candidate.copied_at;
            self.output.push_back(Output::Event(Event::Clipboard {
                item: candidate.item.item_id(),
                sender: candidate.item.sender(),
                description: candidate.item.description().clone(),
                content: candidate.content,
            }));
        }
        let outcome = if is_kept { AckOutcome::Kept } else { AckOutcome::Superseded };
        self.acknowledge(&candidate.item, outcome, clock)?;
        self.outbox.save(self.membership.storage())?;
        self.flush(clock)
    }

    pub(super) fn acknowledge(&mut self, item: &AcceptedItem, outcome: AckOutcome, clock: Clock) -> Result<()> {
        let ack = packets::acknowledge(&self.membership, item, outcome, clock.wall);
        let lifetime = self.membership.book().state().retention_hours().saturating_mul(HOUR);
        self.send_packet(&Packet::Ack(ack), &[item.sender()], lifetime, clock)
    }

    fn receive_packet(&mut self, sender: DeviceId, packet: Packet, clock: Clock) -> Result<()> {
        let is_about_book = matches!(packet, Packet::BookSync(_) | Packet::ClearEntries(_) | Packet::SealedEntries(_));
        // The relay should refuse it, but it may not know yet. On a direct connection, a device that was removed can
        // still tell what it knows of the book: two devices may have removed each other.
        if self.membership.book().state().is_removed(sender) && !(is_about_book && self.links.contains_key(&sender)) {
            return Ok(());
        }
        match packet {
            Packet::Ack(ack) => {
                if self.outbox.confirm(&ack, self.membership.book()) {
                    let (item, device) = (ack.item_id(), ack.recipient());
                    self.event(match ack.outcome() {
                        AckOutcome::Kept => Event::Delivered { item, device, is_kept: true },
                        AckOutcome::Superseded => Event::Delivered { item, device, is_kept: false },
                        AckOutcome::Refused => Event::Refused { item, device },
                    });
                }
                Ok(())
            }
            Packet::BookSync(heads) => {
                if heads.iter().any(|head| self.membership.book().entry(*head).is_none()) {
                    self.fetch_book();
                }
                if self.membership.book().state().is_removed(sender) {
                    return self.tell_removal(sender, sender, &heads, clock);
                }
                if self.is_removed() {
                    return self.tell_removal(sender, self.own_id(), &heads, clock);
                }
                let is_member = self.others().contains(&sender) || self.links.contains_key(&sender);
                if is_member { self.send_entries_after(&heads, &[sender], clock) } else { Ok(()) }
            }
            Packet::ClearEntries(entries) => self.receive_entries(sender, entries, true, clock),
            Packet::SealedEntries(sealed) => {
                let entries = self.membership.open_entries(sealed.iter().map(Vec::as_slice));
                let is_complete = entries.len() == sealed.len();
                self.receive_entries(sender, entries, is_complete, clock)
            }
            Packet::Announcements(announcements) => self.membership.receive_announcements(announcements),
            Packet::Unknown => Ok(()),
        }
    }

    fn receive_entries(
        &mut self,
        sender: DeviceId,
        entries: Vec<Entry>,
        is_complete: bool,
        clock: Clock,
    ) -> Result<()> {
        let ids: Vec<_> = entries.iter().map(Entry::id).collect();
        let has_changed = self.membership.receive_entries(entries)?;
        // Something is missing: the relay has it, or the sender.
        if !is_complete || ids.iter().any(|id| self.membership.book().entry(*id).is_none()) {
            self.fetch_book();
            // Only after something new, or this could go on for ever.
            if has_changed && self.links.contains_key(&sender) {
                let heads = Packet::BookSync(self.membership.book().heads());
                self.send_packet(&heads, &[sender], SHORT_LIFETIME, clock)?;
            }
        }
        if has_changed {
            self.event(Event::BookChanged);
            self.open_waiting(clock)?;
            self.settle(clock)?;
        }
        Ok(())
    }
}
