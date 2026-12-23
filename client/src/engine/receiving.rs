//! What the engine does with the packets of other devices.

use super::inbox::Waiting;
use super::links::CATCH_UP_TIME;
use super::{
    AcceptedItem, AckOutcome, BOOK_WAIT, Candidate, Clock, Engine, Event, HOUR, Key, Kind, Message, Output,
    ReceivedFile, Route, SHORT_LIFETIME, Zeroizing, inbox, packets, relay_frame,
};
use crate::storage::sync_directory;
use crate::{Error, Result};
use navette_core::book::Entry;
use navette_core::id::DeviceId;
use navette_core::packet::{Packet, is_item};
use navette_core::padding::RELAY_MAX_PADDED_LEN;
use navette_core::relay_frame::Part;
use std::fs::{self, File};
use std::io::{Read as _, Write};

/// Items up to this length are opened in memory, so that a short secret is never written anywhere in clear.
const IN_MEMORY: u64 = 16 * 1024 * 1024;
/// The largest packet that is not an item.
const MAX_SMALL: u64 = 8 * 1024 * 1024;

/// Where the content of an item goes while it is verified.
enum Opened {
    Memory(Zeroizing<Vec<u8>>),
    File(File),
}

impl Write for Opened {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Memory(content) => content.write(bytes),
            Self::File(file) => file.write(bytes),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Memory(_) => Ok(()),
            Self::File(file) => file.sync_all(),
        }
    }
}

impl Engine {
    pub(super) fn receive_part(&mut self, part: &Part, clock: Clock) -> Result<()> {
        let key = Key { sender: part.sender, packet: part.packet_id, route: Route::Relay };
        match self.inbox.part(part, clock)? {
            inbox::Next::Request(index) => self.send(relay_frame::request_part(key.sender, key.packet, index)),
            inbox::Next::Complete => self.open_packet(key, false, clock)?,
            inbox::Next::Drop => self.say_received(key),
            inbox::Next::Wait => {}
        }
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
        match result {
            Ok(false) => return Ok(()),
            Ok(true) | Err(Error::Core(_)) => {}
            Err(Error::Io(_)) if key.route == Route::Local => {
                self.inbox.remove(key);
                self.no_space(key.sender, key.packet, 0);
                return Ok(());
            }
            // The disk or the protected storage failed: the relay keeps the packet for the next connection.
            Err(error) => {
                self.inbox.remove(key);
                return Err(error);
            }
        }
        self.inbox.remove(key);
        self.outbox.save(self.membership.storage())?;
        self.say_received(key);
        self.flush(clock)
    }

    /// The packet must not come again.
    fn say_received(&mut self, key: Key) {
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
            if length > MAX_SMALL {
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
        self.open_item(key, length, clock)?;
        Ok(true)
    }

    fn open_item(&mut self, key: Key, length: u64, clock: Clock) -> Result<()> {
        let packet = self.inbox.path(key);
        let item_id = packets::read_item(&packet)?.item_id();
        let path = self.inbox.file_path(item_id);
        if self.inbox.files().iter().any(|file| file.item == item_id) {
            return Err(navette_core::Error::Replayed.into());
        }
        let mut output = if length <= IN_MEMORY {
            Opened::Memory(Zeroizing::new(Vec::with_capacity(usize::try_from(length).unwrap_or_default())))
        } else {
            Opened::File(File::create(&path)?)
        };
        let inbox = &mut self.inbox;
        let mut file = None;
        let opened = packets::open_item(
            &mut self.membership,
            &packet,
            &mut output,
            if key.route == Route::Local { u64::MAX } else { RELAY_MAX_PADDED_LEN },
            clock.wall,
            |storage, item, output| {
                let Kind::File { name } = &item.description().kind else {
                    // Only files can be larger than what the relay takes.
                    let is_message = item.description().kind == Kind::Message;
                    let is_small = length <= if is_message { MAX_SMALL } else { RELAY_MAX_PADDED_LEN };
                    return if is_small { Ok(()) } else { Err(navette_core::Error::TooLarge.into()) };
                };
                if let Opened::Memory(content) = output {
                    let mut file = File::create(&path)?;
                    file.write_all(content)?;
                    file.sync_all()?;
                }
                sync_directory(path.parent().ok_or(Error::Damaged)?)?;
                let mime_type = item.description().mime_type.clone();
                let (sender, name) = (item.sender(), name.clone());
                let received = ReceivedFile { item: item_id, sender, name, mime_type, path: path.clone() };
                inbox.add_file(storage, received.clone())?;
                file = Some(received);
                Ok(())
            },
        );
        let accepted = match opened {
            Ok(accepted) => accepted,
            Err(error) => {
                drop(output);
                self.inbox.remove_file(self.membership.storage(), item_id)?;
                return Err(error);
            }
        };
        if let Some(file) = file {
            self.event(Event::File(file));
            return self.acknowledge(&accepted, AckOutcome::Kept, clock);
        }
        let content = match output {
            Opened::Memory(content) => content,
            Opened::File(file) => {
                drop(file);
                let content = Zeroizing::new(fs::read(&path)?);
                fs::remove_file(&path)?;
                content
            }
        };
        if accepted.description().kind == Kind::Message {
            // A later version can say something that this one does not understand.
            if let Ok(Some(message)) = Message::decode(&content) {
                let (sender, created_at) = (accepted.sender(), accepted.created_at());
                self.event(Event::Message { sender, created_at, message });
            }
            return self.acknowledge(&accepted, AckOutcome::Kept, clock);
        }
        let candidate =
            Candidate { received_at: clock.steady, copied_at: self.inbox.copied_at(key), item: accepted, content };
        // If two copies have the same time, the last one received wins.
        let is_later = self.candidate.as_ref().is_none_or(|other| candidate.copied_at >= other.copied_at);
        let superseded = if is_later { self.candidate.replace(candidate) } else { Some(candidate) };
        if let Some(superseded) = superseded {
            self.acknowledge(&superseded.item, AckOutcome::Superseded, clock)?;
        }
        self.place_candidate(clock)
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
        let is_kept = candidate.copied_at >= self.clipboard_at;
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

    fn acknowledge(&mut self, item: &AcceptedItem, outcome: AckOutcome, clock: Clock) -> Result<()> {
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
                    let is_kept = ack.outcome() == AckOutcome::Kept;
                    self.event(Event::Delivered { item: ack.item_id(), device: ack.recipient(), is_kept });
                }
                Ok(())
            }
            Packet::BookSync(heads) => {
                if heads.iter().any(|head| self.membership.book().entry(*head).is_none()) {
                    self.fetch_book();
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
