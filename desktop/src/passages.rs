//! What just went from one device to another: the shuttle only leaves then.

use navette_client::app::{Delivery, Exchange};

/// What changed since the last time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Passages {
    /// Something arrived, here or there.
    pub(crate) has_moved: bool,
    /// Something waits for a device that is away.
    pub(crate) is_waiting: bool,
    /// The last exchange that arrived here.
    pub(crate) newest: Option<String>,
}

pub(crate) fn between(before: &[Exchange], after: &[Exchange]) -> Passages {
    let mut passages = Passages::default();
    // The most recent ones are first.
    for exchange in after.iter().rev() {
        let old = before.iter().find(|old| old.id == exchange.id);
        if !exchange.is_sent {
            if old.is_none() {
                passages.has_moved = true;
                passages.newest = Some(exchange.id.clone());
            }
            continue;
        }
        let was = |test: fn(&Delivery) -> bool| old.is_some_and(|old| test(&old.delivery));
        let has_arrived = |delivery: &Delivery| *delivery == Delivery::Arrived;
        let is_waiting = |delivery: &Delivery| matches!(delivery, Delivery::Waiting { .. });
        passages.has_moved |= has_arrived(&exchange.delivery) && !was(has_arrived);
        passages.is_waiting |= is_waiting(&exchange.delivery) && !was(is_waiting);
    }
    passages
}

#[cfg(test)]
mod tests {
    use super::*;
    use navette_client::app::ExchangeKind;

    fn exchange(id: &str, is_sent: bool, delivery: Delivery) -> Exchange {
        Exchange { id: id.to_owned(), kind: ExchangeKind::Image, device: String::new(), is_sent, time: 0, delivery }
    }

    fn sending() -> Delivery {
        Delivery::Sending { devices: vec!["Phone".to_owned()] }
    }

    fn waiting() -> Delivery {
        Delivery::Waiting { devices: vec!["Phone".to_owned()], is_stored: false }
    }

    #[test]
    fn the_shuttle_leaves_when_something_arrives_there() {
        let leaves = |before: &[Exchange], after| between(before, &[exchange("a", true, after)]).has_moved;
        assert!(!leaves(&[], sending()));
        assert!(leaves(&[exchange("a", true, sending())], Delivery::Arrived));
        assert!(leaves(&[], Delivery::Arrived), "it can be faster than the window");
        assert!(!leaves(&[exchange("a", true, Delivery::Arrived)], Delivery::Arrived), "only once");
        assert!(!leaves(&[exchange("a", true, sending())], Delivery::Cancelled));
    }

    #[test]
    fn the_shuttle_gets_ready_once_for_a_device_that_is_away() {
        let gets_ready = |before, after| {
            let passages = between(&[exchange("a", true, before)], &[exchange("a", true, after)]);
            assert!(!passages.has_moved);
            passages.is_waiting
        };
        assert!(gets_ready(sending(), waiting()));
        assert!(!gets_ready(waiting(), waiting()));
        assert!(!gets_ready(waiting(), sending()));
    }

    #[test]
    fn what_arrives_here_is_new_once() {
        let received = |id| exchange(id, false, Delivery::Unknown);
        let passages = between(&[received("a")], &[received("c"), received("b"), received("a")]);
        assert_eq!(passages, Passages { has_moved: true, is_waiting: false, newest: Some("c".to_owned()) });
        assert_eq!(between(&[received("a")], &[received("a")]), Passages::default());
        assert_eq!(between(&[received("a")], &[]), Passages::default(), "it was only forgotten");
    }
}
