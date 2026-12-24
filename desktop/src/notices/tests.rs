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
        let (changes, _) = self.notices.update(self.start + after, self.is_hidden, &self.found, |_| self.is_displayed);
        let write = |change| match change {
            Change::Remove { tag } => format!("{tag} removed"),
            Change::Show { tag, line, is_quiet } => {
                let subject = match line.subject {
                    Subject::Copy => "copy".to_owned(),
                    Subject::File(name) | Subject::Link(name) => name,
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
