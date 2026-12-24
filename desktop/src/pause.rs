//! For an hour, what is copied here stays here, and what arrives does not go on the clipboard.

use crate::integration;
use crate::session::{Session, lock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const LENGTH: Duration = Duration::from_hours(1);
/// The choice that remembers it: a restart does not end it.
const PAUSED_UNTIL: &str = "PausedUntil";

fn length() -> u64 {
    u64::try_from(LENGTH.as_millis()).unwrap_or(u64::MAX)
}

/// When a pause that starts now ends, in milliseconds since 1970.
pub(crate) fn end(now: u64) -> u64 {
    now.saturating_add(length())
}

/// The end of the pause, if it is not over. If the clock went back, it must not last longer than an hour.
pub(crate) fn current(until: Option<u64>, now: u64) -> Option<u64> {
    until.filter(|until| *until > now && until - now <= length())
}

fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(now.as_millis()).unwrap_or(u64::MAX)
}

/// The pause that was not over when Navette stopped.
pub(crate) fn last() -> Option<u64> {
    integration::text(PAUSED_UNTIL).and_then(|until| until.parse().ok())
}

impl Session {
    /// When the pause ends, in milliseconds since 1970, if there is one.
    pub(crate) fn paused_until(&self) -> Option<u64> {
        current(*lock(&self.pause), now())
    }

    pub(crate) fn set_paused(&self, is_paused: bool) {
        let until = is_paused.then(|| end(now()));
        *lock(&self.pause) = until;
        // If it is not written, only a restart ends it too soon.
        let _ = integration::set_text(PAUSED_UNTIL, &until.map_or_default(|until| until.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pause_ends_by_itself() {
        let now = 1_800_000_000_000;
        let until = Some(end(now));
        assert_eq!(current(until, now), until);
        assert_eq!(current(until, now + length() - 1), until);
        assert_eq!(current(until, now + length()), None);
        assert_eq!(current(until, now - 1), None, "the clock went back");
        assert_eq!(current(None, now), None);
    }
}
