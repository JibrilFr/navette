//! What a phone asks this computer: to pause during a call, and to show its notifications.
//!
//! The person chooses on the phone what it sends. Everything here comes from outside, and is only ever shown as text.

use crate::integration::APP_ID;
use crate::notify;
use crate::session::Session;
use crate::trial;
use crate::ui::{Model, Texts};
use navette_client::app::ReceivedMessage;
use navette_core::message::{Message, Notification, Ringing};
use slint::ComponentHandle as _;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::{IPropertyValue, TypedEventHandler};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Player,
    GlobalSystemMediaTransportControlsSessionManager as PlayerManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Playback,
};
use windows::UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager};
use windows::core::{HSTRING, IInspectable, Interface as _, Result};

/// The notifications of phones are together, apart from those of Navette.
const GROUP: &str = "phone";
/// The names of what the person can do on a notification.
const SEND: &str = "send";
const MUTE: &str = "mute";
const REPLY: &str = "reply";
/// Windows forgets the old ones too.
const MAX_SHOWN: usize = 50;
/// The longest title and text, in characters: Windows refuses a notification that is too large.
const MAX_TITLE: usize = 120;
const MAX_TEXT: usize = 700;
/// A phone that is away for longer does not hold the next calls.
const LONGEST_AWAY: Duration = Duration::from_mins(2);
/// After this time, music that starts again would be a surprise.
const LONGEST_PAUSE: Duration = Duration::from_hours(2);
/// A phone stops by itself before.
const LONGEST_RINGING: Duration = Duration::from_secs(75);

/// The players that were paused for a call.
#[derive(Default)]
struct Calls {
    /// The phones that are in a call.
    phones: BTreeSet<String>,
    paused: Vec<Player>,
    paused_at: Option<Instant>,
    /// Since when a phone in a call is not connected.
    away: BTreeMap<String, Instant>,
}

/// The notifications that can still be clicked. Windows only tells it while they are kept here.
#[derive(Default)]
struct Shown {
    /// With the phone of each.
    toasts: BTreeMap<String, (String, ToastNotification)>,
    order: VecDeque<String>,
}

#[derive(Default)]
pub(crate) struct Phones {
    calls: Mutex<Calls>,
    shown: Mutex<Shown>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Phones {
    /// Does what a phone asks. It can take some time.
    pub(crate) fn receive(&self, session: &Arc<Session>, received: ReceivedMessage) {
        let ReceivedMessage { device_id, device, message } = received;
        match message {
            Message::Call { is_active } => self.call(device_id, is_active),
            Message::Notification(notification) => notify(session, device_id, device, notification),
            Message::NotificationGone { key } => {
                // In the same queue as those that appear.
                let session = Arc::clone(session);
                session.clone().on_window(move |_| session.phones.forget(&tag(&device_id, &key)));
            }
            Message::ReplyFailed { .. } => {
                notify::tell(session, |texts| (texts.invoke_reply_failed(), None), None);
            }
            Message::Ringing(ringing) => {
                if ringing == Ringing::Started {
                    forget_ringing_later(session, device_id.clone());
                }
                session.on_window(move |window| {
                    let model = window.global::<Model>();
                    let is_it = model.get_ringing_device() == device_id.as_str();
                    match ringing {
                        Ringing::Started => model.set_ringing_device(device_id.into()),
                        Ringing::Stopped if is_it => model.set_ringing_device("".into()),
                        Ringing::Stopped => {}
                        Ringing::NotAllowed => {
                            if is_it {
                                model.set_ringing_device("".into());
                            }
                            model.set_silent_device(device_id.into());
                        }
                    }
                });
            }
            // Computers do not do that.
            Message::Ring { .. }
            | Message::Reply { .. }
            | Message::MuteApp { .. }
            | Message::Link { .. }
            | Message::AskPhoto => {}
        }
    }

    fn call(&self, phone: String, is_active: bool) {
        let mut calls = lock(&self.calls);
        let was_calling = !calls.phones.is_empty();
        if is_active {
            calls.phones.insert(phone);
        } else {
            calls.phones.remove(&phone);
            calls.away.remove(&phone);
        }
        if !calls.phones.is_empty() {
            if !was_calling {
                calls.paused.extend(pause_players().unwrap_or_default());
                calls.paused_at = Some(Instant::now());
            }
            return;
        }
        let paused = std::mem::take(&mut calls.paused);
        if calls.paused_at.take().is_some_and(|time| time.elapsed() < LONGEST_PAUSE) {
            paused.iter().for_each(resume);
        }
    }

    /// Looks at the phones that are connected: one that left during a call cannot tell its end. If it comes back, it
    /// does.
    pub(crate) fn follow(&self, connected: &BTreeSet<&str>) {
        // A player can take long to answer: this comes again soon.
        let Ok(mut calls) = self.calls.try_lock() else { return };
        let Calls { phones, away, .. } = &mut *calls;
        away.retain(|phone, _| !connected.contains(phone.as_str()));
        phones.retain(|phone| {
            connected.contains(phone.as_str())
                || away.entry(phone.clone()).or_insert_with(Instant::now).elapsed() < LONGEST_AWAY
        });
    }

    /// Forgets what comes from phones that are not in the network anymore.
    pub(crate) fn keep(&self, devices: &BTreeSet<&str>) {
        let shown = lock(&self.shown);
        let is_gone = |phone: &str| !devices.contains(phone);
        let gone: Vec<_> =
            shown.toasts.iter().filter(|(_, (phone, _))| is_gone(phone)).map(|(tag, _)| tag.clone()).collect();
        drop(shown);
        for tag in &gone {
            self.forget(tag);
        }
    }

    fn remember(&self, tag: String, phone: String, toast: ToastNotification) {
        let mut shown = lock(&self.shown);
        if shown.toasts.insert(tag.clone(), (phone, toast)).is_none() {
            shown.order.push_back(tag);
        }
        while shown.order.len() > MAX_SHOWN {
            if let Some(oldest) = shown.order.pop_front() {
                shown.toasts.remove(&oldest);
            }
        }
    }

    /// It was read or dismissed on the phone.
    fn forget(&self, tag: &str) {
        let mut shown = lock(&self.shown);
        shown.order.retain(|other| other != tag);
        if shown.toasts.remove(tag).is_some() {
            // It may be gone already.
            let _ = ToastNotificationManager::History()
                .and_then(|history| history.RemoveGroupedTagWithId(&tag.into(), &GROUP.into(), &APP_ID.into()));
        }
    }
}

/// Removes the notifications of the last time: their buttons do nothing anymore.
pub(crate) fn clean() {
    if trial::directory().is_some() {
        return;
    }
    // There may be none.
    let _ = ToastNotificationManager::History()
        .and_then(|history| history.RemoveGroupWithId(&GROUP.into(), &APP_ID.into()));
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

/// Windows names each notification with 64 characters at most.
fn tag(device: &str, key: &str) -> String {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    (device, key).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn notify(session: &Arc<Session>, device_id: String, device: String, notification: Notification) {
    let weak = Arc::downgrade(session);
    session.on_window(move |window| {
        let texts = window.global::<Texts>();
        let app = notification.app_name.as_str();
        let xml = xml(
            &notification,
            &texts.invoke_app_on(app.into(), device.into()),
            [&texts.invoke_reply(), &texts.invoke_send(), &texts.invoke_mute_app(app.into())],
        );
        let tag = tag(&device_id, &notification.key);
        let target = Target { session: Weak::clone(&weak), device: device_id.clone(), notification };
        // The person may have turned the notifications off.
        if let (Ok(toast), Some(session)) = (show(&xml, &tag, target), weak.upgrade()) {
            session.phones.remember(tag, device_id, toast);
        }
    });
}

/// What a notification is about.
struct Target {
    session: Weak<Session>,
    device: String,
    notification: Notification,
}

impl Target {
    /// The person clicked on a button.
    fn activated(&self, arguments: &ToastActivatedEventArgs) -> Result<()> {
        let action = arguments.Arguments()?.to_string();
        let message = match action.as_str() {
            SEND => {
                let text = arguments.UserInput()?.Lookup(&REPLY.into())?.cast::<IPropertyValue>()?.GetString()?;
                if text.is_empty() {
                    return Ok(());
                }
                Message::Reply { key: self.notification.key.clone(), text: text.to_string() }
            }
            MUTE => Message::MuteApp { app: self.notification.app.clone() },
            _ => return Ok(()),
        };
        let (Some(session), device) = (self.session.upgrade(), self.device.clone()) else { return Ok(()) };
        thread::spawn(move || {
            let is_sent = session.app().is_ok_and(|app| app.send_message(message, &device).is_ok());
            if !is_sent {
                notify::tell(&session, |texts| (texts.invoke_phone_not_reached(), None), None);
            }
        });
        Ok(())
    }
}

fn show(xml: &str, tag: &str, target: Target) -> Result<ToastNotification> {
    let document = XmlDocument::new()?;
    document.LoadXml(&xml.into())?;
    let toast = ToastNotification::CreateToastNotification(&document)?;
    toast.SetTag(&tag.into())?;
    toast.SetGroup(&GROUP.into())?;
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, arguments| {
        arguments.as_ref().map_or(Ok(()), |arguments| target.activated(&arguments.cast()?))
    }))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&toast)?;
    Ok(toast)
}

/// The notification as Windows reads it. `labels` are those of the answer, of its button, and of the menu.
fn xml(notification: &Notification, origin: &str, labels: [&str; 3]) -> String {
    let [reply, send, mute] = labels.map(escape);
    let (title, text, origin) =
        (escape(&cut(&notification.title, MAX_TITLE)), escape(&cut(&notification.text, MAX_TEXT)), escape(origin));
    let answer = if notification.can_reply {
        format!(
            r#"<input id="{REPLY}" type="text" placeHolderContent="{reply}"/><action content="{send}" arguments="{SEND}" hint-inputId="{REPLY}"/>"#
        )
    } else {
        String::new()
    };
    format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{title}</text><text>{text}</text><text placement="attribution">{origin}</text></binding></visual><actions>{answer}<action placement="contextMenu" content="{mute}" arguments="{MUTE}"/></actions><audio silent="true"/></toast>"#
    )
}

fn cut(text: &str, length: usize) -> String {
    let mut characters = text.chars();
    let start: String = characters.by_ref().take(length).collect();
    if characters.next().is_some() { start + "…" } else { start }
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

/// Makes a text that can be anywhere in XML, which refuses some characters.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            '\n' | '\t' => escaped.push(character),
            '\u{fffe}' | '\u{ffff}' => {}
            _ if character.is_control() => {}
            _ => escaped.push(character),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hostile_text_stays_a_text() {
        let hostile = "</text><action arguments=\"x\"/> & 'a' \u{0}\u{1b}\u{ffff}\nend";
        let notification = Notification {
            key: "key".to_owned(),
            app: "app".to_owned(),
            app_name: hostile.to_owned(),
            title: hostile.to_owned(),
            text: hostile.to_owned(),
            can_reply: true,
        };
        let document = XmlDocument::new().unwrap();
        document.LoadXml(&xml(&notification, hostile, [hostile; 3]).into()).unwrap();
        let count = |name: &str| document.GetElementsByTagName(&name.into()).unwrap().Length().unwrap();
        assert_eq!((count("text"), count("action"), count("input")), (3, 2, 1));
        let title = document.GetElementsByTagName(&"text".into()).unwrap().Item(0).unwrap().InnerText().unwrap();
        assert_eq!(title.to_string(), "</text><action arguments=\"x\"/> & 'a' \nend");
    }

    #[test]
    fn a_long_text_is_cut_between_two_characters() {
        assert_eq!((cut("éàü", 2), cut("éàü", 3)), ("éà…".to_owned(), "éàü".to_owned()));
    }

    #[test]
    fn a_phone_that_leaves_during_a_call_is_forgotten_later() {
        let phones = Phones::default();
        lock(&phones.calls).phones.insert("phone".to_owned());
        phones.follow(&BTreeSet::from(["phone"]));
        assert!(lock(&phones.calls).away.is_empty());
        phones.follow(&BTreeSet::new());
        assert_eq!(lock(&phones.calls).phones.len(), 1);
        let Some(before) = Instant::now().checked_sub(LONGEST_AWAY) else { return };
        lock(&phones.calls).away.insert("phone".to_owned(), before);
        phones.follow(&BTreeSet::new());
        assert!(lock(&phones.calls).phones.is_empty());
    }

    #[test]
    fn a_tag_is_short_and_says_nothing() {
        let tag = tag("device", "0|com.example|12|Mum|10123");
        assert_eq!(tag.len(), 16);
        assert_ne!(tag, super::tag("other", "0|com.example|12|Mum|10123"));
    }
}
