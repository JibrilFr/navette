//! What the person sent, followed until it arrives.

use navette_client::app::{Delivery, Exchange, ExchangeKind};
use std::time::{Duration, Instant};

/// How long the good news stays.
const SHOWN: Duration = Duration::from_secs(5);
/// More lines would hide the rest.
const MAX_PROBLEMS: usize = 4;

/// Something that the person sent.
struct Followed {
    id: String,
    /// When it was over.
    ended: Option<Instant>,
}

/// What a line is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Subject {
    /// The clipboard.
    Copy,
    /// A file, by its name.
    File(String),
    /// Several files that went as far.
    Files(usize),
}

/// A line to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) ids: Vec<String>,
    pub(crate) subject: Subject,
    pub(crate) delivery: Delivery,
}

/// What the person sent since the last time.
#[derive(Default)]
pub(crate) struct Sendings(Vec<Followed>);

impl Sendings {
    /// The person sends something else: what was shown before does not matter anymore.
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    pub(crate) fn add(&mut self, id: String) {
        self.0.push(Followed { id, ended: None });
    }

    /// Something was sent again, under another name.
    pub(crate) fn replace(&mut self, old: &str, new: &str) {
        self.0.retain(|followed| followed.id != new);
        match self.0.iter_mut().find(|followed| followed.id == old) {
            Some(followed) => *followed = Followed { id: new.to_owned(), ended: None },
            None => self.add(new.to_owned()),
        }
    }

    pub(crate) fn forget(&mut self, ids: &[String]) {
        self.0.retain(|followed| !ids.contains(&followed.id));
    }

    /// The lines to show now. Also returns how long until they change by themselves.
    pub(crate) fn lines(
        &mut self,
        now: Instant,
        find: impl Fn(&str) -> Option<Exchange>,
    ) -> (Vec<Line>, Option<Duration>) {
        let mut lines: Vec<Line> = Vec::new();
        let mut next = None;
        self.0.retain_mut(|followed| {
            let Some(exchange) = find(&followed.id) else { return false };
            let is_over = matches!(exchange.delivery, Delivery::Arrived | Delivery::Replaced | Delivery::Cancelled);
            followed.ended = if is_over { followed.ended.or(Some(now)) } else { None };
            if let Some(ended) = followed.ended {
                let left = SHOWN.saturating_sub(now.duration_since(ended));
                if left.is_zero() {
                    return false;
                }
                next = Some(next.map_or(left, |next: Duration| next.min(left)));
            }
            add(&mut lines, exchange);
            true
        });
        (lines, next)
    }
}

/// Files that went as far are on the same line. One that has a problem has its own, but for the last ones if there are
/// many.
fn add(lines: &mut Vec<Line>, exchange: Exchange) {
    let Exchange { id, kind, delivery, .. } = exchange;
    let ExchangeKind::File { name, .. } = kind else {
        lines.push(Line { ids: vec![id], subject: Subject::Copy, delivery });
        return;
    };
    let has_problem = matches!(delivery, Delivery::Missed { .. } | Delivery::Refused { .. });
    let mut same = lines.iter_mut().filter(|line| line.subject != Subject::Copy && line.delivery == delivery);
    let same = if has_problem { same.nth(MAX_PROBLEMS - 1) } else { same.next() };
    if let Some(line) = same {
        line.ids.push(id);
        line.subject = Subject::Files(line.ids.len());
    } else {
        lines.push(Line { ids: vec![id], subject: Subject::File(name), delivery });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn exchange(id: &str, name: Option<&str>, delivery: Delivery) -> Exchange {
        let kind = match name {
            Some(name) => ExchangeKind::File { name: name.to_owned(), location: String::new() },
            None => ExchangeKind::Text { preview: String::new() },
        };
        Exchange { id: id.to_owned(), time: 0, is_sent: true, device: String::new(), kind, delivery }
    }

    fn sending() -> Delivery {
        Delivery::Sending { devices: vec!["Phone".to_owned()] }
    }

    fn missed() -> Delivery {
        Delivery::Missed { devices: vec!["Phone".to_owned()], can_resend: true }
    }

    fn sendings(ids: &str) -> Sendings {
        let mut sendings = Sendings::default();
        ids.chars().for_each(|id| sendings.add(id.to_string()));
        sendings
    }

    #[test]
    fn files_that_go_as_far_are_on_one_line() {
        let all: BTreeMap<_, _> = [
            exchange("a", Some("a.txt"), sending()),
            exchange("b", Some("b.txt"), Delivery::Arrived),
            exchange("c", Some("c.txt"), sending()),
            exchange("d", Some("d.txt"), missed()),
            exchange("e", Some("e.txt"), missed()),
            exchange("f", None, sending()),
        ]
        .map(|exchange| (exchange.id.clone(), exchange))
        .into();
        let (lines, _) = sendings("abcdef").lines(Instant::now(), |id| all.get(id).cloned());
        let subjects: Vec<_> = lines.iter().map(|line| (line.ids.concat(), line.subject.clone())).collect();
        let file = |name: &str| Subject::File(name.to_owned());
        assert_eq!(
            subjects,
            [
                ("ac".to_owned(), Subject::Files(2)),
                ("b".to_owned(), file("b.txt")),
                ("d".to_owned(), file("d.txt")),
                ("e".to_owned(), file("e.txt")),
                ("f".to_owned(), Subject::Copy),
            ]
        );
    }

    #[test]
    fn many_problems_do_not_fill_the_window() {
        let find = |id: &str| Some(exchange(id, Some(id), missed()));
        let (lines, _) = sendings("abcdefg").lines(Instant::now(), find);
        let ids: Vec<_> = lines.iter().map(|line| line.ids.concat()).collect();
        assert_eq!(ids, ["a", "b", "c", "defg"]);
        assert_eq!(lines.last().map(|line| line.subject.clone()), Some(Subject::Files(4)));
    }

    #[test]
    fn good_news_goes_away_and_problems_stay() {
        let start = Instant::now();
        let mut sendings = sendings("ab");
        let find = |id: &str| Some(exchange(id, None, if id == "a" { Delivery::Arrived } else { missed() }));
        assert_eq!(sendings.lines(start, find).1, Some(SHOWN));
        assert_eq!(sendings.lines(start + SHOWN / 2, find).0.len(), 2);
        let (lines, next) = sendings.lines(start + SHOWN, find);
        assert_eq!((lines.len(), next), (1, None));
        assert_eq!(lines.first().map(|line| line.ids.concat()).as_deref(), Some("b"));
    }

    #[test]
    fn what_is_sent_again_takes_the_same_place() {
        let mut sendings = sendings("abc");
        sendings.replace("b", "d");
        let ids = |sendings: &mut Sendings| {
            let (lines, _) = sendings.lines(Instant::now(), |id| Some(exchange(id, None, sending())));
            lines.into_iter().map(|line| line.ids.concat()).collect::<String>()
        };
        assert_eq!(ids(&mut sendings), "adc");
        sendings.replace("z", "e");
        sendings.forget(&["a".to_owned(), "c".to_owned()]);
        assert_eq!(ids(&mut sendings), "de");
        sendings.clear();
        assert_eq!(ids(&mut sendings), "");
    }

    #[test]
    fn what_was_forgotten_is_not_shown() {
        assert_eq!(sendings("a").lines(Instant::now(), |_| None), (Vec::new(), None));
    }
}
