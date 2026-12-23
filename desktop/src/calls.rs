//! Pauses what plays on this computer during the calls of the phones.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Player,
    GlobalSystemMediaTransportControlsSessionManager as PlayerManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Playback,
};
use windows::core::Result;

/// A phone that is away for longer does not hold the next calls.
const LONGEST_AWAY: Duration = Duration::from_mins(2);
/// After this time, music that starts again would be a surprise.
const LONGEST_PAUSE: Duration = Duration::from_hours(2);

/// The phones that are in a call, and what was paused for them.
struct State<P> {
    phones: BTreeSet<String>,
    paused: Vec<P>,
    paused_at: Option<Instant>,
    /// Since when a phone in a call is not connected.
    away: BTreeMap<String, Instant>,
}

impl<P> Default for State<P> {
    fn default() -> Self {
        Self { phones: BTreeSet::new(), paused: Vec::new(), paused_at: None, away: BTreeMap::new() }
    }
}

impl<P> State<P> {
    /// A call starts: `pause` pauses what plays, unless another call already did.
    fn start(&mut self, phone: String, now: Instant, pause: impl FnOnce() -> Vec<P>) {
        let was_calling = !self.phones.is_empty();
        self.phones.insert(phone);
        if !was_calling {
            self.paused = pause();
            self.paused_at = Some(now);
        }
    }

    /// A call ends. Returns what plays again, once no phone is in a call.
    fn end(&mut self, phone: &str, now: Instant) -> Vec<P> {
        self.away.remove(phone);
        if !self.phones.remove(phone) || !self.phones.is_empty() {
            return Vec::new();
        }
        let paused = std::mem::take(&mut self.paused);
        let is_recent = self.paused_at.take().is_some_and(|time| now.duration_since(time) < LONGEST_PAUSE);
        if is_recent { paused } else { Vec::new() }
    }

    /// Looks at the phones that are connected: one that left during a call cannot tell its end. If it comes back soon,
    /// it does. Otherwise nobody knows whether the call goes on: what was paused stays paused, and is forgotten, so
    /// that it does not start again by surprise after another call.
    fn follow(&mut self, connected: &BTreeSet<&str>, now: Instant) {
        let Self { phones, away, .. } = self;
        away.retain(|phone, _| !connected.contains(phone.as_str()));
        phones.retain(|phone| {
            connected.contains(phone.as_str())
                || now.duration_since(*away.entry(phone.clone()).or_insert(now)) < LONGEST_AWAY
        });
        away.retain(|phone, _| phones.contains(phone));
        if phones.is_empty() {
            self.paused.clear();
            self.paused_at = None;
        }
    }
}

/// The calls of the phones.
#[derive(Default)]
pub(crate) struct Calls(Mutex<State<Player>>);

impl Calls {
    fn lock(&self) -> MutexGuard<'_, State<Player>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A call starts or ends on a phone. A player can take long to answer.
    pub(crate) fn changed(&self, phone: String, is_active: bool) {
        if is_active {
            self.lock().start(phone, Instant::now(), || pause_players().unwrap_or_default());
        } else {
            let paused = self.lock().end(&phone, Instant::now());
            paused.iter().for_each(resume);
        }
    }

    pub(crate) fn follow(&self, connected: &BTreeSet<&str>) {
        // A player can take long to answer: this comes again soon.
        if let Ok(mut state) = self.0.try_lock() {
            state.follow(connected, Instant::now());
        }
    }
}

/// Pauses what plays, and returns it.
fn pause_players() -> Result<Vec<Player>> {
    let sessions = PlayerManager::RequestAsync()?.join()?.GetSessions()?;
    Ok(sessions
        .into_iter()
        .filter(|player| is(player, Playback::Playing))
        .filter(|player| player.TryPauseAsync().and_then(|pausing| pausing.join()).unwrap_or(false))
        .collect())
}

fn is(player: &Player, status: Playback) -> bool {
    player.GetPlaybackInfo().and_then(|info| info.PlaybackStatus()).is_ok_and(|current| current == status)
}

/// The person may have played it again or closed it meanwhile.
fn resume(player: &Player) {
    if is(player, Playback::Paused) {
        let _ = player.TryPlayAsync().and_then(|playing| playing.join());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A phone in a call that paused some music, one minute after the start of the test.
    fn calling(start: Instant) -> State<&'static str> {
        let mut state = State::default();
        state.start("phone".to_owned(), start, || vec!["music"]);
        state
    }

    const MINUTE: Duration = Duration::from_mins(1);
    const NOTHING: [&str; 0] = [];

    #[test]
    fn music_plays_again_once_every_call_is_over() {
        let start = Instant::now();
        let mut state = calling(start);
        state.start("other".to_owned(), start + MINUTE, || unreachable!("it is already paused"));
        assert_eq!(state.end("phone", start + 2 * MINUTE), NOTHING);
        assert_eq!(state.end("other", start + 3 * MINUTE), ["music"]);
        assert!(state.end("other", start + 3 * MINUTE).is_empty(), "only once");
    }

    #[test]
    fn a_short_absence_changes_nothing() {
        let start = Instant::now();
        let mut state = calling(start);
        state.follow(&BTreeSet::new(), start + MINUTE);
        state.follow(&BTreeSet::from(["phone"]), start + 2 * MINUTE);
        state.follow(&BTreeSet::new(), start + 3 * MINUTE);
        state.follow(&BTreeSet::new(), start + 4 * MINUTE);
        assert_eq!(state.end("phone", start + 4 * MINUTE), ["music"]);
    }

    #[test]
    fn what_a_lost_call_paused_never_starts_after_the_next_one() {
        let start = Instant::now();
        let mut state = calling(start);
        state.follow(&BTreeSet::new(), start + MINUTE);
        state.follow(&BTreeSet::new(), start + 3 * MINUTE);
        assert!(state.phones.is_empty() && state.paused.is_empty() && state.away.is_empty());
        // It comes back after its call: nothing starts by surprise.
        state.follow(&BTreeSet::from(["phone"]), start + 9 * MINUTE);
        assert_eq!(state.end("phone", start + 9 * MINUTE), NOTHING);
        // Nothing plays during the next call.
        state.start("phone".to_owned(), start + 10 * MINUTE, Vec::new);
        assert_eq!(state.end("phone", start + 11 * MINUTE), NOTHING);
    }

    #[test]
    fn a_lost_call_does_not_end_the_call_of_another_phone() {
        let start = Instant::now();
        let mut state = calling(start);
        state.start("other".to_owned(), start, Vec::new);
        let connected = BTreeSet::from(["other"]);
        state.follow(&connected, start);
        state.follow(&connected, start + 3 * MINUTE);
        assert_eq!(state.end("other", start + 4 * MINUTE), ["music"]);
    }

    #[test]
    fn music_does_not_start_again_after_a_very_long_call() {
        let start = Instant::now();
        assert_eq!(calling(start).end("phone", start + LONGEST_PAUSE), NOTHING);
    }
}
