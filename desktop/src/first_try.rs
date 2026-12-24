//! Right after the first pairing, the window suggests to try. Only once, and it can be ignored.

use crate::integration;
use crate::ui::{MainWindow, Model, TryStep};
use slint::ComponentHandle as _;
use std::time::Duration;

/// The choice that remembers that it was suggested, or that it is not useful anymore.
const HAS_TRIED: &str = "HasTried";
/// How long it says that it worked.
const PRAISE: Duration = Duration::from_secs(8);

#[derive(Clone, Copy)]
enum Moment {
    /// A device was just added.
    Linked { has_tried: bool },
    /// Something went from one device to another.
    Arrived,
}

fn next(step: TryStep, moment: Moment) -> TryStep {
    match (step, moment) {
        (TryStep::None, Moment::Linked { has_tried: false }) => TryStep::Suggested,
        (TryStep::Suggested, Moment::Arrived) => TryStep::Done,
        _ => step,
    }
}

/// A device was just added.
pub(crate) fn suggest(window: &MainWindow) {
    let model = window.global::<Model>();
    model.set_try_step(next(model.get_try_step(), Moment::Linked { has_tried: integration::choice(HAS_TRIED) }));
    forget();
}

/// The person already knows how it works.
pub(crate) fn forget() {
    // If it is not written, it is only suggested again.
    let _ = integration::set_choice(HAS_TRIED, true);
}

/// Something went from one device to another.
pub(crate) fn succeed(window: &MainWindow) {
    let model = window.global::<Model>();
    let step = next(model.get_try_step(), Moment::Arrived);
    if step == model.get_try_step() {
        return;
    }
    model.set_try_step(step);
    let window = window.as_weak();
    slint::Timer::single_shot(PRAISE, move || {
        if let Some(window) = window.upgrade() {
            window.global::<Model>().set_try_step(TryStep::None);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_suggested_once_and_ends_when_something_arrives() {
        let suggested = next(TryStep::None, Moment::Linked { has_tried: false });
        assert_eq!(suggested, TryStep::Suggested);
        assert_eq!(next(suggested, Moment::Arrived), TryStep::Done);
        assert_eq!(next(TryStep::None, Moment::Linked { has_tried: true }), TryStep::None, "only once");
        assert_eq!(next(TryStep::None, Moment::Arrived), TryStep::None, "the person closed it");
    }
}
