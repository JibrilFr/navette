//! What a phone asks this computer: to pause during a call, to show its notifications, and to open a link.
//!
//! The person chooses on the phone what it sends. Everything here comes from outside, and is only ever shown as text.

use crate::calls::Calls;
use crate::session::Session;
use crate::toast::{Button, Group, Pressed, Toast};
use crate::ui::{Model, Texts};
use crate::{codes, links, notify};
use navette_client::app::{ExchangeContent, ReceivedMessage};
use navette_core::message::{Message, Notification, Ringing};
use slint::ComponentHandle as _;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// The names of what the person can do on a notification.
const SEND: &str = "send";
const MUTE: &str = "mute";
const COPY: &str = "copy";
/// A phone stops by itself before.
const LONGEST_RINGING: Duration = Duration::from_secs(75);

/// Does what a phone asks. It can take some time.
pub(crate) fn receive(session: &Arc<Session>, calls: &Calls, received: ReceivedMessage) {
    let ReceivedMessage { device_id, device, message } = received;
    match message {
        Message::Call { is_active } => calls.changed(device_id, is_active),
        Message::Notification(notification) => show(session, device_id, device, notification),
        Message::NotificationGone { key } => {
            // In the same queue as those that appear.
            let session = Arc::clone(session);
            session.clone().on_window(move |_| session.board.remove(&tag(&device_id, &key)));
        }
        Message::ReplyFailed { .. } => notify::tell(session, |texts| (texts.invoke_reply_failed(), None)),
        Message::Ringing(ringing) => show_ringing(session, device_id, ringing),
        Message::Link { url, is_shared } => links::receive(session, device, url, is_shared),
        // Computers do not do that.
        Message::Ring { .. } | Message::Reply { .. } | Message::MuteApp { .. } | Message::AskPhoto => {}
    }
}

fn show_ringing(session: &Arc<Session>, device: String, ringing: Ringing) {
    if ringing == Ringing::Started {
        forget_ringing_later(session, device.clone());
    }
    session.on_window(move |window| {
        let model = window.global::<Model>();
        let is_it = model.get_ringing_device() == device.as_str();
        if ringing == Ringing::Started {
            model.set_ringing_device(device.into());
            return;
        }
        if is_it {
            model.set_ringing_device("".into());
        }
        if ringing == Ringing::NotAllowed {
            model.set_silent_device(device.into());
        }
    });
}

/// If the phone left, it cannot tell that it stopped.
fn forget_ringing_later(session: &Arc<Session>, device: String) {
    let session = Arc::downgrade(session);
    thread::spawn(move || {
        thread::sleep(LONGEST_RINGING);
        let Some(session) = session.upgrade() else { return };
        session.on_window(move |window| {
            let model = window.global::<Model>();
            if model.get_ringing_device() == device.as_str() {
                model.set_ringing_device("".into());
            }
        });
    });
}

/// Windows names each notification with 64 characters at most.
fn tag(device: &str, key: &str) -> String {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    (device, key).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn show(session: &Arc<Session>, device_id: String, device: String, notification: Notification) {
    let session = Arc::clone(session);
    session.clone().on_window(move |window| {
        let toast = toast(&window.global::<Texts>(), &device, &notification);
        let tag = tag(&device_id, &notification.key);
        let (weak, phone) = (Arc::downgrade(&session), device_id.clone());
        session.board.show((Group::Phone, &tag, &device_id), &toast, move |pressed| {
            if let Some(session) = weak.upgrade() {
                answer(&session, &phone, &notification, pressed);
            }
        });
    });
}

fn toast(texts: &Texts<'_>, device: &str, notification: &Notification) -> Toast {
    let app = notification.app_name.as_str();
    let code = codes::find(&notification.title, &notification.text);
    Toast {
        title: notification.title.clone(),
        text: notification.text.clone(),
        origin: texts.invoke_app_on(app.into(), device.into()).into(),
        reply: notification.can_reply.then(|| (texts.invoke_reply().into(), Button::new(texts.invoke_send(), SEND))),
        buttons: code.map(|code| Button::new(texts.invoke_copy_code(code.into()), COPY)).into_iter().collect(),
        menu: vec![Button::new(texts.invoke_mute_app(app.into()), MUTE)],
        ..Toast::default()
    }
}

/// The person pressed something.
fn answer(session: &Arc<Session>, phone: &str, notification: &Notification, pressed: Pressed) {
    let message = match pressed.argument.as_str() {
        SEND if !pressed.reply.is_empty() => Message::Reply { key: notification.key.clone(), text: pressed.reply },
        MUTE => Message::MuteApp { app: notification.app.clone() },
        COPY => {
            if let Some(code) = codes::find(&notification.title, &notification.text) {
                session.copy_code(&ExchangeContent::Text(code));
            }
            return;
        }
        _ => return,
    };
    let (session, phone) = (Arc::clone(session), phone.to_owned());
    thread::spawn(move || {
        let is_sent = session.app().is_ok_and(|app| app.send_message(message, &phone).is_ok());
        if !is_sent {
            notify::tell(&session, |texts| (texts.invoke_phone_not_reached(), None));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_is_short_and_says_nothing() {
        let tag = tag("device", "0|com.example|12|Mum|10123");
        assert_eq!(tag.len(), 16);
        assert_ne!(tag, super::tag("other", "0|com.example|12|Mum|10123"));
    }
}
