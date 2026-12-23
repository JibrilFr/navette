//! The files that are on their way: how far they are, and how to stop them.

use super::inbox::Described;
use super::{
    AckOutcome, Clock, DeviceId, Engine, Error, HOUR, ItemId, Key, Kind, Packet, RELAY_MAX_PADDED_LEN, Result, Route,
    packets,
};
use navette_core::ack::Ack;

/// Smaller ones arrive before anyone can read how far they are.
const SHOWN_FROM: u64 = 1024 * 1024;

/// A file on its way to a device or from one.
#[derive(Clone, PartialEq, Eq)]
pub struct Transfer {
    /// The item.
    pub item: ItemId,
    /// This device sends it.
    pub is_sent: bool,
    /// The device it comes from, or the one it goes to. It is `None` on its way to the relay.
    pub device: Option<DeviceId>,
    /// The name of a file that is received, if it has one.
    pub name: Option<String>,
    /// How many bytes have travelled.
    pub done: u64,
    /// How many there are.
    pub length: u64,
}

impl std::fmt::Debug for Transfer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Transfer({:?}, is_sent: {}, {} of {} bytes)", self.item, self.is_sent, self.done, self.length)
    }
}

impl Engine {
    /// The large files that are on their way now.
    #[must_use]
    pub fn transfers(&self, clock: Clock) -> Vec<Transfer> {
        let mut transfers = Vec::new();
        for (item, packet, length, at_relay) in self.outbox.leaving(SHOWN_FROM) {
            let sent = |device, done| Transfer { item, is_sent: true, device, name: None, done, length };
            transfers.extend(at_relay.map(|done| sent(None, done)));
            for (device, link) in &self.links {
                transfers.extend(link.sent(packet, length).map(|done| sent(Some(*device), done)));
            }
        }
        // Without a connection to the relay, nothing moves. With one, it does not say that it has nothing more to send.
        let does_relay_send = |key| self.session.is_some() && !self.inbox.is_still(key, clock);
        let coming = self
            .inbox
            .coming()
            .filter(|(key, _, _, done, length)| key.route == Route::Local || done == length || does_relay_send(*key));
        transfers.extend(coming.map(|(_, item, name, done, length)| Transfer {
            item: item.item_id(),
            is_sent: false,
            // The relay could say something else.
            device: Some(item.sender()),
            name: name.map(str::to_owned),
            done,
            length,
        }));
        transfers
    }

    /// Reads the name of a file that is coming, as soon as possible. Returns false if it does not have to come: it was
    /// already received, or refused.
    pub(super) fn describe(&mut self, key: Key, clock: Clock) -> bool {
        if !self.inbox.can_describe(key) {
            return true;
        }
        let max = if key.route == Route::Local { u64::MAX } else { RELAY_MAX_PADDED_LEN };
        let described = packets::describe(&self.membership, &self.inbox.path(key), max, clock.wall);
        let described = match described {
            Ok((item, description)) => match description.kind {
                Kind::File { name } => Described::File(Box::new(item), name),
                Kind::Text | Kind::Image | Kind::Message => Described::Nothing,
            },
            Err(Error::Core(navette_core::Error::Replayed)) => {
                self.inbox.remove(key);
                self.say_received(key);
                return false;
            }
            // Its sender may not be known yet: it is verified again at the end.
            Err(_) => Described::Nothing,
        };
        self.inbox.set_description(key, described);
        true
    }

    /// The person does not want to send this anymore. A device that already has it keeps it.
    ///
    /// # Errors
    /// If the storage fails.
    pub fn cancel(&mut self, item: ItemId, clock: Clock) -> Result<()> {
        self.outbox.withdraw(item);
        self.outbox.save(self.membership.storage())?;
        self.flush(clock)
    }

    /// The person does not want this file, which is coming: its sender is told.
    ///
    /// # Errors
    /// If it is not coming anymore, or if the storage fails.
    pub fn refuse(&mut self, item: ItemId, clock: Clock) -> Result<()> {
        // It can come through both ways.
        let coming = self.inbox.coming().filter(|(_, coming, ..)| coming.item_id() == item);
        let (keys, mut coming): (Vec<_>, Vec<_>) = coming.map(|(key, coming, ..)| (key, coming.clone())).unzip();
        let coming = coming.pop().ok_or(Error::Damaged)?;
        let sender = coming.sender();
        if self.inbox.is_item_opening(item) {
            return Err(Error::Damaged);
        }
        // It must not come through the other way either.
        self.membership.accept(|_, replays, _| {
            replays.record(sender, item, clock.wall);
            Ok(())
        })?;
        let ack = Ack::refuse(self.membership.keys().identity(), &coming, clock.wall);
        debug_assert_eq!(ack.outcome(), AckOutcome::Refused);
        for key in keys {
            self.inbox.remove(key);
            self.say_received(key);
        }
        let lifetime = self.membership.book().state().retention_hours().saturating_mul(HOUR);
        self.send_packet(&Packet::Ack(ack), &[sender], lifetime, clock)?;
        self.outbox.save(self.membership.storage())?;
        self.flush(clock)
    }
}
