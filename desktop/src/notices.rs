//! What the notifications say about what the person sent. What was sent together has only one, which stays right as long
//! as it is displayed.

use crate::sendings::{Line, Subject};
use navette_client::app::{Delivery, Exchange, ExchangeKind};
use std::collections::BTreeMap;
use std::mem::discriminant;
use std::time::{Duration, Instant};

/// A connected device has a small thing within this time: the good news is given at once.
const SOON: Duration = Duration::from_millis(1500);
/// How long a notification stays as it is, for the person who reads it.
const STEADY: Duration = Duration::from_secs(5);
/// After this time, the person does something else.
const LATER: Duration = Duration::from_mins(1);

/// The state of each exchange that was asked. Some do not exist anymore.
pub(crate) type Found = BTreeMap<String, Option<Exchange>>;

/// What to do with the notification that has this tag.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// A quiet one replaces the previous one without showing up again.
    Show {
        tag: String,
        line: Line,
        is_quiet: bool,
    },
    Remove {
        tag: String,
    },
}

/// What a notification needs now.
enum Need {
    Nothing,
    /// Something, but later.
    Time(Duration),
    Say(Line),
    /// There is nothing to say anymore.
    Remove,
}

struct Notice {
    tag: String,
    ids: Vec<String>,
    /// What went wrong. Without it, they are on their way.
    failure: Option<Delivery>,
    started: Instant,
    /// When something was added.
    grown: Instant,
    /// What it says, and since when.
    said: Option<(Line, Instant)>,
}

/// The notifications about what the person sent.
#[derive(Default)]
pub(crate) struct Notices {
    shown: Vec<Notice>,
    count: u64,
    /// The tag of what is being sent now.
    current: String,
    /// How many more are about to leave with it.
    coming: usize,
}

impl Notices {
    fn new_tag(&mut self) -> String {
        self.count += 1;
        format!("sent{}", self.count)
    }

    /// The person sends things together.
    pub(crate) fn start(&mut self, count: usize) {
        self.current = self.new_tag();
        self.coming = count;
    }

    /// How many more are about to leave.
    pub(crate) fn expect(&mut self, count: usize) {
        self.coming = count;
    }

    /// One of them left.
    pub(crate) fn add(&mut self, id: String, now: Instant) {
        self.coming = self.coming.saturating_sub(1);
        if let Some(notice) = self.shown.iter_mut().find(|notice| notice.tag == self.current) {
            notice.grow(id, now);
        } else {
            self.shown.push(Notice::new(self.current.clone(), id, None, now));
        }
    }

    /// Something will not arrive. Files that fail one after the other are told together.
    pub(crate) fn add_failed(&mut self, exchange: Exchange, now: Instant) {
        let Exchange { id, kind, delivery, .. } = exchange;
        let is_same = |notice: &&mut Notice| {
            notice.failure.as_ref() == Some(&delivery) && now.duration_since(notice.grown) < LATER
        };
        let is_file = matches!(kind, ExchangeKind::File { .. });
        if let Some(notice) = self.shown.iter_mut().find(is_same).filter(|_| is_file) {
            notice.grow(id, now);
        } else {
            let tag = self.new_tag();
            self.shown.push(Notice::new(tag, id, Some(delivery), now));
        }
    }

    /// The person saw it.
    pub(crate) fn forget(&mut self, ids: &[String]) {
        for notice in &mut self.shown {
            notice.ids.retain(|id| !ids.contains(id));
        }
    }

    /// Those whose state must be known.
    pub(crate) fn ids(&self) -> impl Iterator<Item = &String> {
        self.shown.iter().flat_map(|notice| &notice.ids)
    }

    /// What to change now. Also returns how long until something else changes. The window says it itself if it is there,
    /// and a notification that the person closed never comes back.
    pub(crate) fn update(
        &mut self,
        now: Instant,
        is_hidden: bool,
        found: &Found,
        is_displayed: impl Fn(&str) -> bool,
    ) -> (Vec<Change>, Option<Duration>) {
        let (mut changes, mut next) = (Vec::new(), None);
        self.shown.retain_mut(|notice| {
            let coming = if notice.tag == self.current { self.coming } else { 0 };
            if notice.said.is_none() && notice.failure.is_none() && !is_hidden {
                return false;
            }
            match notice.need(now, found, coming) {
                Need::Nothing => true,
                Need::Time(left) => {
                    next = Some(next.map_or(left, |next: Duration| next.min(left)));
                    true
                }
                Need::Remove => {
                    if notice.said.is_some() {
                        changes.push(Change::Remove { tag: notice.tag.clone() });
                    }
                    false
                }
                Need::Say(line) => {
                    let is_closed = notice.said.is_some() && !is_displayed(&notice.tag);
                    let goes_on = !is_over(&line.delivery);
                    let change = notice.say(line, now, is_hidden, is_closed);
                    let is_told = change.is_some();
                    changes.extend(change);
                    is_told && goes_on
                }
            }
        });
        (changes, next)
    }
}

impl Notice {
    fn new(tag: String, id: String, failure: Option<Delivery>, now: Instant) -> Self {
        Self { tag, ids: vec![id], failure, started: now, grown: now, said: None }
    }

    fn grow(&mut self, id: String, now: Instant) {
        if !self.ids.contains(&id) {
            self.ids.push(id);
        }
        self.grown = now;
    }

    fn need(&mut self, now: Instant, found: &Found, coming: usize) -> Need {
        if self.ids.iter().any(|id| !found.contains_key(id)) {
            // It was just added: its state comes at once.
            return Need::Nothing;
        }
        let state = |id: &String| found.get(id).and_then(Option::as_ref);
        let failure = self.failure.as_ref().map(discriminant);
        self.ids.retain(|id| {
            state(id).is_some_and(|exchange| match failure {
                Some(failure) => discriminant(&exchange.delivery) == failure,
                None => is_on_its_way(&exchange.delivery) || is_over(&exchange.delivery),
            })
        });
        let exchanges: Vec<_> = self.ids.iter().filter_map(state).collect();
        let Some(line) = line(&exchanges, coming) else {
            return if coming == 0 { Need::Remove } else { Need::Nothing };
        };
        let ready = match &self.said {
            Some((said, _)) if (&said.subject, &said.delivery) == (&line.subject, &line.delivery) => {
                return Need::Nothing;
            }
            Some((_, since)) => *since + STEADY,
            None if is_over(&line.delivery) => now,
            None => self.started + SOON,
        };
        let left = ready.saturating_duration_since(now);
        if left.is_zero() { Need::Say(line) } else { Need::Time(left) }
    }

    /// Returns nothing if the person closed it: only a new failure comes back.
    fn say(&mut self, line: Line, now: Instant, is_hidden: bool, is_closed: bool) -> Option<Change> {
        let has_grown = self.said.as_ref().is_none_or(|(said, _)| said.ids.len() < line.ids.len());
        if is_closed && !(self.failure.is_some() && has_grown) {
            return None;
        }
        let is_late = is_over(&line.delivery) && now.duration_since(self.started) >= LATER;
        let shows_up = self.said.is_none() || is_closed || (is_late && is_hidden);
        self.said = Some((line.clone(), now));
        Some(Change::Show { tag: self.tag.clone(), line, is_quiet: !shows_up })
    }
}

fn is_on_its_way(delivery: &Delivery) -> bool {
    matches!(delivery, Delivery::Sending { .. } | Delivery::Waiting { .. })
}

fn is_over(delivery: &Delivery) -> bool {
    matches!(delivery, Delivery::Arrived | Delivery::Replaced)
}

/// What is true for all of them: how far the slowest ones are. `coming` more are not here yet.
fn line(exchanges: &[&Exchange], coming: usize) -> Option<Line> {
    let mut delivery =
        exchanges.iter().map(|exchange| &exchange.delivery).min_by_key(|delivery| place(delivery))?.clone();
    if coming > 0 && is_over(&delivery) {
        return None;
    }
    if let Delivery::Waiting { is_stored, .. } = &mut delivery {
        *is_stored &= coming == 0;
    }
    // The others have already arrived.
    let is_told =
        |exchange: &&&Exchange| place(&delivery) == 0 || is_on_its_way(&exchange.delivery) == is_on_its_way(&delivery);
    let told: Vec<_> = exchanges.iter().filter(is_told).collect();
    let subject = match (told.as_slice(), coming) {
        ([only], 0) => match &only.kind {
            ExchangeKind::File { name, .. } => Subject::File(name.clone()),
            ExchangeKind::Text { .. } | ExchangeKind::Image => Subject::Copy,
        },
        (told, coming) => Subject::Files(told.len() + coming),
    };
    Some(Line { ids: told.iter().map(|exchange| exchange.id.clone()).collect(), subject, delivery })
}

/// The slowest comes first.
fn place(delivery: &Delivery) -> u8 {
    match delivery {
        Delivery::Sending { .. } => 0,
        Delivery::Waiting { is_stored: false, .. } => 1,
        Delivery::Waiting { is_stored: true, .. } => 2,
        _ => 3,
    }
}

#[cfg(test)]
mod tests;
