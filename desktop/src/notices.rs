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
                    let has_grown = notice.said.as_ref().is_none_or(|(said, _)| said.ids.len() < line.ids.len());
                    let is_new_failure = notice.failure.is_some() && has_grown;
                    if is_closed && !is_new_failure {
                        return false;
                    }
                    let is_late = is_over(&line.delivery) && now.duration_since(notice.started) >= LATER;
                    let shows_up = notice.said.is_none() || is_closed || (is_late && is_hidden);
                    notice.said = Some((line.clone(), now));
                    let goes_on = !is_over(&line.delivery);
                    changes.push(Change::Show { tag: notice.tag.clone(), line, is_quiet: !shows_up });
                    goes_on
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
mod tests {
    use super::*;

    fn phone() -> Vec<String> {
        vec!["Phone".to_owned()]
    }

    fn sending() -> Delivery {
        Delivery::Sending { devices: phone() }
    }

    fn waiting(is_stored: bool) -> Delivery {
        Delivery::Waiting { devices: phone(), is_stored }
    }

    fn missed() -> Delivery {
        Delivery::Missed { devices: phone(), can_resend: true }
    }

    fn exchange(id: &str, delivery: Delivery) -> Exchange {
        let kind = ExchangeKind::File { name: format!("{id}.jpg"), location: String::new() };
        Exchange { id: id.to_owned(), time: 0, is_sent: true, device: String::new(), kind, delivery }
    }

    /// Notifications of a closed window, with what the core and Windows know.
    struct Trial {
        notices: Notices,
        start: Instant,
        found: Found,
        is_hidden: bool,
        is_displayed: bool,
    }

    impl Trial {
        fn new(count: usize) -> Self {
            let mut notices = Notices::default();
            notices.start(count);
            Self { notices, start: Instant::now(), found: Found::new(), is_hidden: true, is_displayed: true }
        }

        /// Files left.
        fn leave(&mut self, ids: &str, delivery: &Delivery) {
            for id in ids.chars().map(String::from) {
                self.notices.add(id, self.start);
            }
            self.set(ids, delivery);
        }

        fn set(&mut self, ids: &str, delivery: &Delivery) {
            for id in ids.chars().map(String::from) {
                self.found.insert(id.clone(), Some(exchange(&id, delivery.clone())));
            }
        }

        fn fail(&mut self, id: &str, after: Duration) {
            self.set(id, &missed());
            self.notices.add_failed(exchange(id, missed()), self.start + after);
        }

        /// What is said after some time: the subject, whether it arrived, and whether it shows up.
        fn at(&mut self, after: Duration) -> Vec<String> {
            let (changes, _) =
                self.notices.update(self.start + after, self.is_hidden, &self.found, |_| self.is_displayed);
            let write = |change| match change {
                Change::Remove { tag } => format!("{tag} removed"),
                Change::Show { tag, line, is_quiet } => {
                    let subject = match line.subject {
                        Subject::Copy => "copy".to_owned(),
                        Subject::File(name) => name,
                        Subject::Files(count) => format!("{count} files"),
                    };
                    let state = match line.delivery {
                        Delivery::Sending { .. } => "sending",
                        Delivery::Waiting { is_stored: true, .. } => "stored",
                        Delivery::Waiting { .. } => "waiting",
                        Delivery::Arrived => "arrived",
                        Delivery::Missed { .. } => "missed",
                        _ => "other",
                    };
                    format!("{tag} {}{subject} {state}", if is_quiet { "quiet " } else { "" })
                }
            };
            changes.into_iter().map(write).collect()
        }
    }

    const NOTHING: [&str; 0] = [];

    #[test]
    fn a_hundred_files_have_one_notification() {
        let mut trial = Trial::new(100);
        trial.leave("a", &sending());
        assert_eq!(trial.at(Duration::ZERO), NOTHING, "they may arrive at once");
        trial.leave("bc", &sending());
        assert_eq!(trial.at(SOON), ["sent1 100 files sending"]);
        for index in 3..100 {
            let id = char::from_u32(0x4e00 + index).unwrap().to_string();
            trial.leave(&id, &sending());
            trial.set(&id, &Delivery::Arrived);
            assert_eq!(trial.at(SOON + STEADY * index), NOTHING);
        }
        trial.set("abc", &Delivery::Arrived);
        assert_eq!(trial.at(LATER * 10), ["sent1 100 files arrived"]);
        assert_eq!(trial.notices.ids().count(), 0, "it is over");
    }

    #[test]
    fn good_news_is_given_at_once() {
        let mut trial = Trial::new(2);
        trial.leave("a", &Delivery::Arrived);
        assert_eq!(trial.at(Duration::ZERO), NOTHING, "one more is coming");
        trial.leave("b", &Delivery::Arrived);
        assert_eq!(trial.at(Duration::ZERO), ["sent1 2 files arrived"]);
    }

    #[test]
    fn a_notification_stays_right_as_long_as_it_is_displayed() {
        let mut trial = Trial::new(2);
        trial.leave("ab", &waiting(false));
        assert_eq!(trial.at(SOON), ["sent1 2 files waiting"]);
        trial.set("ab", &waiting(true));
        assert_eq!(trial.at(SOON * 2), NOTHING, "the person is reading it");
        assert_eq!(trial.at(SOON + STEADY), ["sent1 quiet 2 files stored"]);
        trial.set("a", &Delivery::Arrived);
        assert_eq!(trial.at(LATER), ["sent1 quiet b.jpg stored"]);
        trial.set("b", &Delivery::Arrived);
        assert_eq!(trial.at(LATER * 600), ["sent1 2 files arrived"], "the person was waiting for it");
    }

    #[test]
    fn a_short_wait_does_not_show_up_twice() {
        let mut trial = Trial::new(1);
        trial.leave("a", &sending());
        assert_eq!(trial.at(SOON), ["sent1 a.jpg sending"]);
        trial.set("a", &Delivery::Arrived);
        let (changes, next) = trial.notices.update(trial.start + SOON * 2, true, &trial.found, |_| true);
        assert_eq!((changes, next), (Vec::new(), Some(Duration::from_millis(3500))));
        assert_eq!(trial.at(SOON + STEADY), ["sent1 quiet a.jpg arrived"]);
    }

    #[test]
    fn what_was_cancelled_is_not_announced_anymore() {
        let mut trial = Trial::new(2);
        trial.leave("ab", &sending());
        assert_eq!(trial.at(SOON), ["sent1 2 files sending"]);
        trial.set("a", &Delivery::Cancelled);
        assert_eq!(trial.at(SOON + STEADY), ["sent1 quiet b.jpg sending"]);
        trial.found.insert("b".to_owned(), None);
        assert_eq!(trial.at(SOON + STEADY), ["sent1 removed"], "at once");
        assert_eq!(trial.at(LATER), NOTHING);
    }

    #[test]
    fn what_the_person_sees_or_closed_is_not_told() {
        let mut trial = Trial::new(1);
        trial.is_hidden = false;
        trial.leave("a", &sending());
        assert_eq!(trial.at(SOON), NOTHING);
        trial.is_hidden = true;
        assert_eq!(trial.at(LATER), NOTHING);

        let mut trial = Trial::new(1);
        trial.leave("a", &waiting(false));
        assert_eq!(trial.at(SOON), ["sent1 a.jpg waiting"]);
        trial.is_displayed = false;
        trial.set("a", &Delivery::Arrived);
        assert_eq!(trial.at(LATER * 2), NOTHING);
        assert_eq!(trial.notices.ids().count(), 0);
    }

    #[test]
    fn files_that_fail_together_are_told_together() {
        let mut trial = Trial::new(3);
        trial.leave("abc", &sending());
        trial.at(SOON);
        trial.set("c", &Delivery::Arrived);
        trial.fail("a", LATER);
        trial.fail("b", LATER);
        assert_eq!(trial.at(LATER), ["sent1 c.jpg arrived"], "the others may fail too");
        assert_eq!(trial.at(LATER + SOON), ["sent2 2 files missed"]);
        // One was sent again.
        trial.found.insert("a".to_owned(), None);
        assert_eq!(trial.at(LATER + SOON + STEADY), ["sent2 quiet b.jpg missed"]);
        trial.notices.forget(&["b".to_owned()]);
        assert_eq!(trial.at(LATER * 2), ["sent2 removed"]);
    }

    #[test]
    fn a_new_failure_is_always_told() {
        let mut trial = Trial::new(0);
        trial.fail("a", Duration::ZERO);
        assert_eq!(trial.at(SOON), ["sent2 a.jpg missed"]);
        trial.is_displayed = false;
        trial.fail("b", LATER / 2);
        assert_eq!(trial.at(LATER / 2), ["sent2 2 files missed"], "the person closed the first one");
        trial.fail("c", LATER * 5);
        assert_eq!(trial.at(LATER * 5 + SOON), ["sent3 c.jpg missed"]);
    }
}
