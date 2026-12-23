//! What the engine does with the book of the network: its changes, and what follows from them.

use super::{
    Clock, Content, DeviceId, ENTRIES_LEN, Engine, EntryId, Event, InviterEnd, InviterReady, Operation, Outbox, Output,
    Packet, RENEWAL_DELAY, RecoveryKeys, Result, SHORT_LIFETIME, Signer, rng,
};
use navette_core::book::{Book, GroupSecrets};

impl Engine {
    /// Changes the network: renames or removes a device, changes a setting.
    ///
    /// # Errors
    /// If this device may not do it now, or if the storage fails.
    pub fn change(&mut self, operation: Operation, clock: Clock) -> Result<()> {
        self.change_as(None, operation, clock)
    }

    /// Changes the network with the recovery words.
    ///
    /// # Errors
    /// If the words are not those of the network, if they may not do it now, or if the storage fails.
    pub fn change_with_words(&mut self, words: &RecoveryKeys, operation: Operation, clock: Clock) -> Result<()> {
        self.change_as(Some(words), operation, clock)
    }

    pub(super) fn change_as(&mut self, words: Option<&RecoveryKeys>, operation: Operation, clock: Clock) -> Result<()> {
        let before = self.membership.book().heads();
        self.membership.change_book(|keys, book, secrets| {
            let signer = words.map_or(Signer::Device(keys), Signer::Recovery);
            book.append(signer, operation, clock.wall)?;
            if book.state().needs_new_group_secret() && book.active_device(keys.device_id()).is_ok() {
                book.renew_group_secret(&mut rng::system_rng()?, secrets, Signer::Device(keys), clock.wall)?;
            }
            Ok(())
        })?;
        self.book_changed(&before, clock)
    }

    /// Adds the device that was just paired, once the person has confirmed the icons. Returns what waits
    /// for its answer, and the messages to send it.
    ///
    /// # Errors
    /// If this device may not do it now, or if the storage fails.
    pub fn add_device(&mut self, ready: InviterReady, clock: Clock) -> Result<(InviterEnd, Vec<Vec<u8>>)> {
        self.change(Operation::Add(ready.device().clone()), clock)?;
        Ok(ready.accept(self.membership.keys(), self.membership.book(), self.membership.secrets())?)
    }

    /// Uses the book of a recovery that was done on this device ([`crate::relay::Recovery::finish`]).
    ///
    /// # Errors
    /// If the storage fails.
    pub fn recovered(&mut self, book: Book, secrets: GroupSecrets, clock: Clock) -> Result<()> {
        let before = self.membership.book().heads();
        self.membership.change_book(|_, current, known| {
            *current = book;
            *known = secrets;
            Ok(())
        })?;
        self.book_changed(&before, clock)
    }

    /// Tells the relay and the other devices what this device changed in the book.
    pub(super) fn book_changed(&mut self, before: &[EntryId], clock: Clock) -> Result<()> {
        self.event(Event::BookChanged);
        self.send_entries_after(before, &self.others(), clock)?;
        self.settle(clock)
    }

    /// The other devices that must know the book: paused ones have a conflict to settle.
    pub(super) fn others(&self) -> Vec<DeviceId> {
        let (state, own) = (self.membership.book().state(), self.own_id());
        let active = state.active().map(|device| device.device_id());
        let paused = state.paused().map(navette_core::device::DeviceRecord::device_id);
        active.chain(paused).filter(|device| *device != own).collect()
    }

    /// Sends the entries that do not precede `heads`.
    pub(super) fn send_entries_after(&mut self, heads: &[EntryId], to: &[DeviceId], clock: Clock) -> Result<()> {
        if (self.session.is_none() && self.links.is_empty()) || to.is_empty() {
            return Ok(());
        }
        let (book, secrets) = (self.membership.book(), self.membership.secrets());
        let missing = book.missing_for(heads);
        let mut rng = rng::system_rng()?;
        let mut all = Vec::new();
        // First those that can be read without a secret, since they give it.
        let clear: Vec<_> =
            missing.iter().filter(|entry| entry.travels_in_clear()).map(|&entry| entry.clone()).collect();
        for entries in split(clear, |entry| entry.encoded().len()) {
            all.push(Packet::ClearEntries(entries));
        }
        // With a stale secret, the new one comes soon, and the entries are sent then.
        if !book.state().needs_new_group_secret() {
            let sealed: navette_core::Result<Vec<_>> = missing
                .iter()
                .filter(|entry| !entry.travels_in_clear())
                .map(|entry| secrets.seal_entry(&mut rng, book, entry))
                .collect();
            for entries in split(sealed?, Vec::len) {
                all.push(Packet::SealedEntries(entries));
            }
        }
        for packet in all {
            self.send_packet(&packet, to, SHORT_LIFETIME, clock)?;
        }
        Ok(())
    }

    /// Tells a device, which has these heads, that one of them was removed. The one that was removed does not have the
    /// secret made since: this goes on a direct connection only, which is encrypted, and says nothing that came after.
    pub(super) fn tell_removal(
        &mut self,
        to: DeviceId,
        removed: DeviceId,
        heads: &[EntryId],
        clock: Clock,
    ) -> Result<()> {
        if !self.links.contains_key(&to) {
            return Ok(());
        }
        let entries: Vec<_> = self.membership.book().removals_for(removed, heads).into_iter().cloned().collect();
        for entries in split(entries, |entry| entry.encoded().len()) {
            let (id, bytes) = (Outbox::new_id()?, Packet::ClearEntries(entries).encode()?);
            self.outbox.add(id, vec![to], Content::Small { bytes, is_direct: true }, SHORT_LIFETIME, clock);
        }
        Ok(())
    }

    /// Whether another device removed this one: it only talks of the book, since someone may undo it.
    #[must_use]
    pub fn is_removed(&self) -> bool {
        self.membership.book().state().is_removed(self.own_id())
    }

    /// This device may have just learnt that it was removed: it stops everything.
    fn check_removal(&mut self) -> Result<()> {
        let is_removed = self.is_removed();
        if !std::mem::replace(&mut self.was_removed, is_removed) && is_removed {
            for (item, device) in self.outbox.withdraw_all() {
                self.event(Event::Lost { item, device });
            }
            self.outbox.save(self.membership.storage())?;
            // The next connections only talk of the book. The others may learn it there.
            let links = self.links.keys().map(|device| Output::CloseLink(*device));
            self.output.extend(links);
        }
        Ok(())
    }

    /// Brings the group secret and the relay in line with the book.
    pub(super) fn settle(&mut self, clock: Clock) -> Result<()> {
        self.heads.insert(self.membership.book().head());
        self.check_removal()?;
        self.check_links(clock)?;
        let is_synchronised = self.session.as_ref().is_some_and(|session| session.synchronisations > 0);
        if !is_synchronised && !self.is_local_only() {
            return Ok(());
        }
        self.renew_secret(clock)?;
        let Some(session) = &mut self.session else { return self.flush(clock) };
        let mut frames = session.store_missing(&self.membership)?;
        frames.extend(session.next_order(&self.orders, &self.membership));
        for frame in frames {
            self.send(frame);
        }
        self.flush(clock)
    }

    /// Replaces the group secret if it must be: one device does it at once, the others only if it did not.
    pub(super) fn renew_secret(&mut self, clock: Clock) -> Result<()> {
        let state = self.membership.book().state();
        let own = self.own_id();
        if !state.needs_new_group_secret() || state.is_frozen() || state.active_device(own).is_none() {
            self.renew_at = None;
            return Ok(());
        }
        let is_first = state.active().next().is_some_and(|device| device.device_id() == own);
        let time = *self.renew_at.get_or_insert(clock.steady.saturating_add(if is_first { 0 } else { RENEWAL_DELAY }));
        if time > clock.steady {
            return Ok(());
        }
        self.renew_at = None;
        let before = self.membership.book().heads();
        self.membership.change_book(|keys, book, secrets| {
            Ok(book.renew_group_secret(&mut rng::system_rng()?, secrets, Signer::Device(keys), clock.wall)?)
        })?;
        self.heads.insert(self.membership.book().head());
        self.send_entries_after(&before, &self.others(), clock)
    }
}

/// Splits entries into lists that fit in a packet.
fn split<T>(entries: Vec<T>, length: impl Fn(&T) -> usize) -> Vec<Vec<T>> {
    let mut lists: Vec<Vec<T>> = Vec::new();
    let mut total = 0;
    for entry in entries {
        total += length(&entry);
        match lists.last_mut() {
            Some(last) if total <= ENTRIES_LEN && last.len() < 4_096 => last.push(entry),
            _ => {
                total = length(&entry);
                lists.push(vec![entry]);
            }
        }
    }
    lists
}
