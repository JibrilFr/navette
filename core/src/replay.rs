//! Refusing items already received (`docs/protocol.md` §7), whichever path they came through.

use crate::cbor::{DecodeError, Reader, Writer};
use crate::id::{DeviceId, ItemId};
use crate::receive_key::EPOCH_MS;
use crate::{Error, Result};
use std::collections::BTreeMap;

/// Accepted items are remembered this long: the longest retention of the relay, plus two days.
const MEMORY_MS: u64 = 9 * EPOCH_MS;
/// Older items are refused: the longest retention of the relay, plus one day.
const MAX_AGE_MS: u64 = 8 * EPOCH_MS;
/// How much another device's clock may be ahead.
const MAX_AHEAD_MS: u64 = 10 * 60 * 1000;

/// The items accepted recently. There is exactly one for the device, stored ([`Self::encode`]) each time an item is
/// accepted, **before** its content is used: otherwise a crash in between would let the item be accepted again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReplayGuard {
    accepted: BTreeMap<(DeviceId, ItemId), u64>,
    /// Items made before this time are refused, because some of that age may have been forgotten. It never goes back,
    /// even if the clock does.
    floor: u64,
}

impl ReplayGuard {
    /// Starts with no item.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Checks that an item is neither already accepted, nor too old, nor from the future.
    ///
    /// # Errors
    /// If the item must be refused.
    pub fn check(&self, sender: DeviceId, item: ItemId, created_at: u64, now: u64) -> Result<()> {
        if created_at > now.saturating_add(MAX_AHEAD_MS) {
            Err(Error::FromTheFuture)
        } else if created_at < now.saturating_sub(MAX_AGE_MS).max(self.floor) {
            Err(Error::TooOld)
        } else if self.accepted.contains_key(&(sender, item)) {
            Err(Error::Replayed)
        } else {
            Ok(())
        }
    }

    /// Remembers an item that has just been accepted, and forgets those that would be refused for their age anyway.
    pub(crate) fn record(&mut self, sender: DeviceId, item: ItemId, now: u64) {
        let known = self.accepted.len();
        self.accepted.retain(|_, &mut accepted_at| accepted_at >= now.saturating_sub(MEMORY_MS));
        if self.accepted.len() < known {
            self.floor = self.floor.max(now.saturating_sub(MAX_AGE_MS));
        }
        self.accepted.insert((sender, item), now);
    }

    /// Returns what must be stored.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.array(2).uint(self.floor).array(self.accepted.len());
        for ((sender, item), accepted_at) in &self.accepted {
            writer.array(3).bytes(sender.as_bytes()).bytes(item.as_bytes()).uint(*accepted_at);
        }
        writer.into_bytes()
    }

    /// Restores what was stored.
    ///
    /// # Errors
    /// If the bytes are malformed. The app must not continue as if no item had been received.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        reader.array_of(2)?;
        let floor = reader.uint()?;
        let mut accepted = BTreeMap::new();
        for _ in 0..reader.array()? {
            reader.array_of(3)?;
            let key = (DeviceId(reader.fixed()?), ItemId(reader.fixed()?));
            if accepted.last_key_value().is_some_and(|(last, _)| *last >= key) {
                return Err(DecodeError::NotSorted.into());
            }
            accepted.insert(key, reader.uint()?);
        }
        reader.finish()?;
        Ok(Self { accepted, floor })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SENDER: DeviceId = DeviceId([1; 16]);
    const ITEM: ItemId = ItemId([2; 16]);
    const NOW: u64 = 20_000 * EPOCH_MS;

    #[test]
    fn refuses_a_second_time_even_after_a_restart() {
        let mut guard = ReplayGuard::new();
        guard.check(SENDER, ITEM, NOW, NOW).unwrap();
        guard.record(SENDER, ITEM, NOW);
        let restored = ReplayGuard::decode(&guard.encode()).unwrap();
        assert_eq!(restored, guard);
        assert!(matches!(restored.check(SENDER, ITEM, NOW, NOW + 1), Err(Error::Replayed)));
        // Another device cannot use up the identifiers of this one.
        restored.check(DeviceId([3; 16]), ITEM, NOW, NOW).unwrap();
    }

    #[test]
    fn bounds_the_age_of_items() {
        let guard = ReplayGuard::new();
        let check = |created_at| guard.check(SENDER, ITEM, created_at, NOW);
        check(NOW - MAX_AGE_MS).unwrap();
        check(NOW + MAX_AHEAD_MS).unwrap();
        assert!(matches!(check(NOW - MAX_AGE_MS - 1), Err(Error::TooOld)));
        assert!(matches!(check(NOW + MAX_AHEAD_MS + 1), Err(Error::FromTheFuture)));
    }

    #[test]
    fn never_forgets_an_item_that_could_still_be_accepted() {
        // The worst case: an item made by a clock that is as far ahead as allowed.
        let created_at = NOW + MAX_AHEAD_MS;
        let mut guard = ReplayGuard::new();
        guard.record(SENDER, ITEM, NOW);
        for now in (NOW..NOW + 12 * EPOCH_MS).step_by(3_600_000) {
            guard.record(SENDER, ItemId(now.to_be_bytes().repeat(2).try_into().unwrap()), now);
            assert!(guard.check(SENDER, ITEM, created_at, now).is_err());
        }
        assert!(!guard.accepted.contains_key(&(SENDER, ITEM)));
    }

    #[test]
    fn a_clock_that_jumps_ahead_and_back_does_not_reopen_the_door() {
        let mut guard = ReplayGuard::new();
        guard.record(SENDER, ITEM, NOW);
        guard.record(SENDER, ItemId([4; 16]), NOW + 10 * EPOCH_MS); // the clock is wrong: the first item is forgotten
        let restored = ReplayGuard::decode(&guard.encode()).unwrap();
        assert!(matches!(restored.check(SENDER, ITEM, NOW, NOW + 1), Err(Error::TooOld)));
    }

    #[test]
    fn refuses_a_damaged_state() {
        let entry = [&[0x83, 0x50][..], &[1; 16], &[0x50], &[2; 16], &[5]].concat();
        let state = |entries: &[&[u8]]| {
            let head = [0x82, 0x00, 0x80 | u8::try_from(entries.len()).unwrap()];
            ReplayGuard::decode(&[&head[..], &entries.concat()].concat())
        };
        state(&[&entry]).unwrap();
        assert!(state(&[&entry, &entry]).is_err());
        assert!(ReplayGuard::decode(&[]).is_err());
    }
}
