//! The large files on their way. The core forgets one that stops for a moment: here, it stays a little, so that what is
//! shown does not come and go.

use crate::ui::{self, MainWindow, Model, Texts};
use crate::{names, show, size};
use navette_client::app::{Transfer, TransferStage};
use slint::ComponentHandle as _;
use std::time::{Duration, Instant};

/// How long a file that does not move anymore stays.
const PATIENCE: Duration = Duration::from_secs(8);
/// The same between two steps, and once everything has travelled.
const SHORT_PATIENCE: Duration = Duration::from_secs(1);

struct Followed {
    transfer: Transfer,
    /// Since when the core does not talk about it.
    missing: Option<Instant>,
}

/// The files on their way, always in the same order.
#[derive(Default)]
pub(crate) struct Moves {
    followed: Vec<Followed>,
    /// Those that the person stopped, until the core knows it.
    stopped: Vec<String>,
}

impl Moves {
    /// The files to show now. Also returns how long until they change by themselves.
    pub(crate) fn update(
        &mut self,
        now: Instant,
        transfers: Vec<Transfer>,
        is_over: impl Fn(&Transfer) -> bool,
    ) -> (Vec<Transfer>, Option<Duration>) {
        self.stopped.retain(|id| transfers.iter().any(|transfer| transfer.id == *id));
        for followed in &mut self.followed {
            followed.missing = followed.missing.or(Some(now));
        }
        for transfer in transfers.into_iter().filter(|transfer| !self.stopped.contains(&transfer.id)) {
            match self.followed.iter_mut().find(|followed| followed.transfer.id == transfer.id) {
                Some(followed) => *followed = Followed { transfer, missing: None },
                None => self.followed.push(Followed { transfer, missing: None }),
            }
        }
        let mut next: Option<Duration> = None;
        self.followed.retain_mut(|Followed { transfer, missing }| {
            let Some(since) = *missing else { return true };
            let patience = if transfer.stage == TransferStage::Moving { PATIENCE } else { SHORT_PATIENCE };
            let left = patience.saturating_sub(now.duration_since(since));
            if left.is_zero() || is_over(transfer) {
                return false;
            }
            transfer.speed = 0;
            next = Some(next.map_or(left, |next| next.min(left)));
            true
        });
        (self.followed.iter().map(|followed| followed.transfer.clone()).collect(), next)
    }

    /// The person stopped it, or it arrived.
    pub(crate) fn stop(&mut self, id: &str) {
        self.followed.retain(|followed| followed.transfer.id != id);
        self.stopped.push(id.to_owned());
    }
}

/// Shows the files on their way.
pub(crate) fn show(window: &MainWindow, transfers: &[Transfer]) {
    let (model, texts) = (window.global::<Model>(), window.global::<Texts>());
    let transfers = transfers.iter().map(|transfer| one(&texts, transfer)).collect();
    if let Some(transfers) = show::update(&model.get_transfers(), transfers, |transfer| transfer.id.clone()) {
        model.set_transfers(transfers);
    }
}

fn one(texts: &Texts<'_>, transfer: &Transfer) -> ui::Transfer {
    let (start, end) = names::split(&transfer.name);
    ui::Transfer {
        id: transfer.id.as_str().into(),
        is_sent: transfer.is_sent,
        name: transfer.name.as_str().into(),
        name_start: start.into(),
        name_end: end.into(),
        device: transfer.device.as_str().into(),
        step: match transfer.stage {
            TransferStage::Preparing => ui::TransferStep::Preparing,
            TransferStage::Moving => ui::TransferStep::Moving,
            TransferStage::Checking => ui::TransferStep::Checking,
        },
        share: share(transfer.done, transfer.length),
        amount: amount(texts, transfer),
    }
}

/// How much was done, from 0 to 1. The length of a folder is not known at first.
fn share(done: u64, length: u64) -> f32 {
    let thousandths = done.min(length).saturating_mul(1000).checked_div(length).unwrap_or(0);
    f32::from(u16::try_from(thousandths).unwrap_or(1000)) / 1000.0
}

fn amount(texts: &Texts<'_>, transfer: &Transfer) -> slint::SharedString {
    let write = |bytes| {
        let (number, unit) = size::split(bytes, &texts.invoke_decimal_mark());
        texts.invoke_size(number.into(), unit)
    };
    let (done, length) = (write(transfer.done), write(transfer.length));
    if transfer.speed == 0 {
        texts.invoke_amount(done, length)
    } else {
        texts.invoke_moving(done, length, write(transfer.speed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transfer(id: &str, stage: TransferStage, done: u64) -> Transfer {
        let (id, device, name) = (id.to_owned(), "Phone".to_owned(), "film.mp4".to_owned());
        Transfer { id, is_sent: true, device, name, stage, done, length: 100, speed: 10 }
    }

    fn moving(id: &str, done: u64) -> Transfer {
        transfer(id, TransferStage::Moving, done)
    }

    fn ids(transfers: &[Transfer]) -> String {
        transfers.iter().map(|transfer| transfer.id.as_str()).collect::<Vec<_>>().join(", ")
    }

    const NEVER: fn(&Transfer) -> bool = |_| false;

    #[test]
    fn a_file_that_stops_for_a_moment_stays_where_it_was() {
        let (start, mut moves) = (Instant::now(), Moves::default());
        moves.update(start, vec![moving("a", 40), moving("b", 10)], NEVER);
        let (shown, next) = moves.update(start + Duration::from_secs(1), vec![moving("b", 20)], NEVER);
        assert_eq!((ids(&shown).as_str(), next), ("a, b", Some(PATIENCE)));
        assert_eq!(shown.first().map(|transfer| (transfer.done, transfer.speed)), Some((40, 0)));
        // It comes back further on.
        let (shown, next) = moves.update(start + Duration::from_secs(5), vec![moving("b", 30), moving("a", 60)], NEVER);
        assert_eq!((ids(&shown).as_str(), next), ("a, b", None));
        assert_eq!(shown.first().map(|transfer| transfer.done), Some(60));
    }

    #[test]
    fn a_file_that_does_not_come_back_goes_away() {
        let (start, mut moves) = (Instant::now(), Moves::default());
        moves.update(start, vec![moving("a", 40), transfer("b", TransferStage::Checking, 100)], NEVER);
        assert_eq!(moves.update(start, vec![], NEVER).1, Some(SHORT_PATIENCE));
        assert_eq!(ids(&moves.update(start + SHORT_PATIENCE, vec![], NEVER).0), "a");
        assert_eq!(moves.update(start + PATIENCE, vec![], NEVER), (vec![], None));
    }

    #[test]
    fn a_file_that_arrived_goes_away_at_once() {
        let (start, mut moves) = (Instant::now(), Moves::default());
        moves.update(start, vec![moving("a", 40), moving("b", 40)], NEVER);
        assert_eq!(ids(&moves.update(start, vec![], |transfer| transfer.id == "a").0), "b");
    }

    #[test]
    fn a_file_that_the_person_stopped_does_not_come_back() {
        let (start, mut moves) = (Instant::now(), Moves::default());
        moves.update(start, vec![moving("a", 40), moving("b", 40)], NEVER);
        moves.stop("a");
        // The core does not know it yet.
        assert_eq!(ids(&moves.update(start, vec![moving("a", 41), moving("b", 41)], NEVER).0), "b");
        assert_eq!(ids(&moves.update(start, vec![moving("b", 42)], NEVER).0), "b");
        assert_eq!(ids(&moves.update(start, vec![moving("a", 1), moving("b", 42)], NEVER).0), "b, a", "sent again");
    }

    #[test]
    fn a_share_is_never_more_than_everything() {
        assert!((share(0, 40) - 0.0).abs() < f32::EPSILON);
        assert!((share(10, 40) - 0.25).abs() < f32::EPSILON);
        assert!((share(50, 40) - 1.0).abs() < f32::EPSILON);
        assert!((share(0, 0) - 0.0).abs() < f32::EPSILON);
    }
}
