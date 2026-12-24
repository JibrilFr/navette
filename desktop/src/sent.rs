//! Says how far something went, in the window or in a notification if the window is closed.

use crate::notices::{Change, Found};
use crate::outgoing::NotSent;
use crate::sendings::{Line, Subject};
use crate::session::{Session, lock};
use crate::toast::{Button, Group, Toast};
use crate::ui::{self, Delivery as Shown, DeliveryStep, MainWindow, Model, Problem, Texts};
use crate::{names, show};
use navette_client::app::Delivery;
use slint::{ComponentHandle as _, Model as _, SharedString};
use std::sync::Arc;
use std::time::Instant;

const RESEND: &str = "resend";

/// Writes a list of names as a person says it.
fn list(names: &[String], unnamed: &str, and: impl Fn(SharedString, SharedString) -> SharedString) -> SharedString {
    let names: Vec<_> = names.iter().map(|name| if name.is_empty() { unnamed } else { name.as_str() }).collect();
    match names.split_last() {
        None => SharedString::new(),
        Some((only, [])) => (*only).into(),
        Some((last, first)) => and(first.join(", ").into(), (*last).into()),
    }
}

/// How far something went, for the interface.
pub(crate) fn delivery(texts: &Texts<'_>, delivery: &Delivery) -> Shown {
    let (step, devices, can_resend) = match delivery {
        Delivery::Unknown => (DeliveryStep::Unknown, [].as_slice(), false),
        Delivery::Sending { devices } => (DeliveryStep::Sending, devices.as_slice(), false),
        Delivery::Waiting { devices, is_stored: false } => (DeliveryStep::Waiting, devices.as_slice(), false),
        Delivery::Waiting { devices, is_stored: true } => (DeliveryStep::Stored, devices.as_slice(), false),
        Delivery::Arrived => (DeliveryStep::Arrived, [].as_slice(), false),
        Delivery::Replaced => (DeliveryStep::Replaced, [].as_slice(), false),
        Delivery::Missed { devices, can_resend } => (DeliveryStep::Missed, devices.as_slice(), *can_resend),
        Delivery::Refused { devices } => (DeliveryStep::Refused, devices.as_slice(), false),
        Delivery::Cancelled => (DeliveryStep::Cancelled, [].as_slice(), false),
    };
    let devices_text = list(devices, &texts.invoke_unnamed(), |first, last| texts.invoke_and(first, last));
    Shown { step, devices: devices_text, are_several: devices.len() > 1, can_resend }
}

/// Shows how far everything that the person sent went.
pub(crate) fn show(window: &MainWindow, lines: &[(i32, Line)]) {
    let (model, texts) = (window.global::<Model>(), window.global::<Texts>());
    let lines: Vec<_> = lines
        .iter()
        .map(|(place, line)| {
            let (name, count) = match &line.subject {
                Subject::Copy => ("", 0),
                Subject::File(name) | Subject::Link(name) => (name.as_str(), 1),
                Subject::Files(count) => ("", i32::try_from(*count).unwrap_or(i32::MAX)),
            };
            let (start, end) = names::split(name);
            ui::Sending {
                place: *place,
                ids: line.ids.join(" ").into(),
                count,
                name: name.into(),
                name_start: start.into(),
                name_end: end.into(),
                delivery: delivery(&texts, &line.delivery),
            }
        })
        .collect();
    if let Some(lines) = show::update(&model.get_sendings(), lines, |line| line.place) {
        model.set_sendings(lines);
    }
}

/// Keeps the notifications about it right, or shows one if the window is closed.
pub(crate) fn tell(session: &Arc<Session>, window: &MainWindow, found: &Found) {
    let is_displayed = |tag: &str| session.board.is_displayed(tag);
    let (changes, next) =
        lock(&session.outgoing.notices).update(Instant::now(), show::is_hidden(window), found, is_displayed);
    for change in changes {
        match change {
            Change::Show { tag, line, is_quiet } => tell_line(session, window, &tag, line, is_quiet),
            Change::Remove { tag } => session.board.remove(&tag),
        }
    }
    if let Some(next) = next {
        session.show_sendings_after(next);
    }
}

fn tell_line(session: &Arc<Session>, window: &MainWindow, tag: &str, line: Line, is_quiet: bool) {
    let texts = window.global::<Texts>();
    let shown = delivery(&texts, &line.delivery);
    let toast = Toast {
        title: match line.subject {
            Subject::Copy => texts.invoke_your_copy().into(),
            Subject::File(name) | Subject::Link(name) => name,
            Subject::Files(count) => texts.invoke_files(i32::try_from(count).unwrap_or(i32::MAX)).into(),
        },
        buttons: shown.can_resend.then(|| Button::new(texts.invoke_resend(), RESEND)).into_iter().collect(),
        text: texts.invoke_delivery(shown).into(),
        is_quiet,
        ..Toast::default()
    };
    let (weak, ids) = (Arc::downgrade(session), line.ids);
    session.board.show((Group::Own, tag, ""), &toast, move |pressed| {
        if let Some(session) = weak.upgrade().filter(|_| pressed.argument == RESEND) {
            session.resend(ids.clone());
        }
    });
}

/// Tells that a folder is being prepared, if the window does not show it.
pub(crate) fn tell_preparing(session: &Arc<Session>, id: &str, name: &str) {
    let (session, id, title) = (Arc::clone(session), id.to_owned(), name.to_owned());
    session.clone().on_window(move |window| {
        if show::is_hidden(window) {
            let text = window.global::<Texts>().invoke_preparing().into();
            session.board.show((Group::Own, &id, ""), &Toast { title, text, ..Toast::default() }, |_| {});
        }
    });
}

/// The file itself has its own notification.
pub(crate) fn forget_preparing(session: &Arc<Session>, id: &str) {
    let (session, id) = (Arc::clone(session), id.to_owned());
    session.clone().on_window(move |_| session.board.remove(&id));
}

/// A folder was sent without some of what it has.
pub(crate) fn show_left_out(session: &Arc<Session>, folder: String, count: usize) {
    let session = Arc::clone(session);
    session.clone().on_window(move |window| {
        let texts = window.global::<Texts>();
        let count = i32::try_from(count).unwrap_or(i32::MAX);
        let (title, reason) = (texts.invoke_left_out(count, folder.into()), texts.invoke_why_left_out(count));
        add_not_sent(&session, window, title, reason);
    });
}

fn add_not_sent(session: &Session, window: &MainWindow, title: SharedString, reason: SharedString) {
    if show::is_hidden(window) {
        crate::notify::show(&session.board, &title, &reason);
    }
    let model = window.global::<Model>();
    let shown: Vec<_> = model.get_not_sent().iter().chain([ui::NotSent { title, reason }]).collect();
    model.set_not_sent(shown.as_slice().into());
}

/// Shows the files that did not leave. The previous ones are kept if they were sent together.
pub(crate) fn show_not_sent(session: &Arc<Session>, device: &str, files: Vec<NotSent>, is_new: bool) {
    let (session, device) = (Arc::clone(session), device.to_owned());
    session.clone().on_window(move |window| {
        let texts = window.global::<Texts>();
        if is_new {
            window.global::<Model>().set_not_sent([].into());
        }
        for file in &files {
            let title = texts.invoke_not_sent(file.name.as_str().into(), device.as_str().into());
            let reason = texts.invoke_problem(file.problem);
            add_not_sent(&session, window, title, reason);
        }
    });
}

/// What the person asked did not work, and the window does not say it.
pub(crate) fn tell_problem(session: &Arc<Session>, problem: Problem) {
    let session = Arc::clone(session);
    session.clone().on_window(move |window| {
        if show::is_hidden(window) {
            let text = window.global::<Texts>().invoke_problem(problem);
            crate::notify::show(&session.board, &text, "");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_listed_as_a_person_says_them() {
        let write = |names: &[&str]| {
            let names: Vec<_> = names.iter().map(|name| (*name).to_owned()).collect();
            list(&names, "?", |first, last| format!("{first} et {last}").into()).to_string()
        };
        assert_eq!(write(&[]), "");
        assert_eq!(write(&["A"]), "A");
        assert_eq!(write(&["A", ""]), "A et ?");
        assert_eq!(write(&["A", "B", "C"]), "A, B et C");
    }
}
