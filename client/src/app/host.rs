//! What happens in the synchronisation, for the app.

use super::delivery::Step;
use super::history::{Exchange, ExchangeContent, ExchangeKind};
use super::state::{Failure, LinkState, Problem};
use super::transfers::Meters;
use super::{IncomingFile, Inner, Message, ReceivedCopy, ReceivedMessage, hex};
use crate::Error;
use crate::engine::{Clock, Engine, Event, ReceivedFile, Transfer};
use crate::relay::{Command, Host, Link};
use navette_core::content::{Description, Kind};
use navette_core::id::{DeviceId, ItemId};
use navette_core::message::Notification;
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::sync::mpsc;

/// How much later than its follower a message can arrive: it is forgotten after a minute.
const OVERTAKING: u64 = 2 * 60 * 1000;
const MAX_SUBJECTS: usize = 1024;
/// How many refusals of the relay in a row are not a matter of time: they take about 15 seconds.
const MANY_REFUSALS: u32 = 5;

/// What a message replaces.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Subject {
    Call,
    Ring,
    Ringing,
    Notification(String),
}

/// When the last message about each subject was made.
#[derive(Default)]
struct Latest(BTreeMap<(DeviceId, Subject), u64>);

impl Latest {
    /// Whether nothing later was already used about this subject.
    fn accepts(&mut self, sender: DeviceId, subject: Subject, created_at: u64) -> bool {
        let about = (sender, subject);
        let last = self.0.get(&about).copied().unwrap_or_default();
        // If the difference is larger, the clock of the sender was changed.
        if created_at < last && last - created_at < OVERTAKING {
            return false;
        }
        if self.0.len() >= MAX_SUBJECTS {
            self.0.retain(|_, time| *time > created_at.saturating_sub(OVERTAKING));
        }
        if self.0.len() < MAX_SUBJECTS {
            self.0.insert(about, created_at);
        }
        true
    }
}

pub(super) struct AppHost {
    inner: Arc<Inner>,
    /// Weak, so that dropping the app stops the synchronisation.
    commands: mpsc::WeakUnboundedSender<Command>,
    /// When the last message of each kind was sent, for those that tell a state.
    latest: Latest,
    /// How many times in a row the relay did not accept this device.
    refusals: u32,
    meters: Meters,
}

impl AppHost {
    pub(super) fn new(inner: Arc<Inner>, commands: mpsc::WeakUnboundedSender<Command>) -> Self {
        Self { inner, commands, latest: Latest::default(), refusals: 0, meters: Meters::default() }
    }

    fn received_message(&mut self, sender: DeviceId, created_at: u64, message: Message) {
        // The end of a call can overtake its start: only the latest state counts.
        let subject = match &message {
            Message::Call { .. } => Some(Subject::Call),
            Message::Ring { .. } => Some(Subject::Ring),
            Message::Ringing(_) => Some(Subject::Ringing),
            Message::Notification(Notification { key, .. }) | Message::NotificationGone { key } => {
                Some(Subject::Notification(key.clone()))
            }
            Message::Reply { .. }
            | Message::MuteApp { .. }
            | Message::ReplyFailed { .. }
            | Message::Link { .. }
            | Message::AskPhoto => None,
        };
        if subject.is_some_and(|subject| !self.latest.accepts(sender, subject, created_at)) {
            return;
        }
        let (device_id, device) = (hex(sender.as_bytes()), self.inner.name_of(sender));
        self.inner.config.platform.message(ReceivedMessage { device_id, device, message });
    }

    /// Does something with the engine, right after the current event.
    fn later(&self, action: impl FnOnce(&Inner, &mut Engine) + Send + 'static) {
        if let Some(commands) = self.commands.upgrade() {
            let inner = Arc::clone(&self.inner);
            let _ = commands.send(Command::Run(Box::new(move |engine, _| action(&inner, engine))));
        }
    }
}

impl Host for AppHost {
    fn clock(&self) -> Clock {
        self.inner.config.platform.clock()
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Synchronised | Event::BookChanged | Event::ConnectedDevices => {
                self.later(|inner, engine| inner.refresh(engine));
            }
            Event::Clipboard { sender, description, content, .. } => {
                self.inner.received_copy(sender, &description, &content);
            }
            Event::Message { sender, created_at, message } => self.received_message(sender, created_at, message),
            Event::File(file) => self.later(move |inner, engine| inner.received_file(engine, &file)),
            Event::Failed(item) | Event::Expired(item) => {
                // Otherwise the person erased it since, or it is too old to matter.
                if let Some(exchange) = self.inner.followed(item, Step::Lost) {
                    self.inner.config.platform.not_delivered(Some(exchange));
                }
            }
            Event::ReplyLost => self.inner.config.platform.not_delivered(None),
            Event::Lost { item, device } => drop(self.inner.followed(item, Step::Gone(device))),
            Event::Missed(item) => drop(self.inner.followed(item, Step::Lost)),
            Event::Replaced(item) => drop(self.inner.followed(item, Step::Replaced)),
            Event::Stored(item) => drop(self.inner.followed(item, Step::Stored)),
            Event::Refused { item, device } => {
                if let Some(exchange) = self.inner.followed(item, Step::Refused(device)) {
                    self.inner.config.platform.not_delivered(Some(exchange));
                }
            }
            Event::Delivered { item, device, .. } => drop(self.inner.followed(item, Step::Delivered(device))),
            Event::WrongGeneration => self.inner.add_problem(Problem::WrongRecoveryKey),
            Event::RelayFull => self.inner.add_problem(Problem::RelayFull),
            Event::NoSpace => self.inner.add_problem(Problem::Storage),
            Event::SpaceAgain => {
                self.inner.update_network(|network| network.problems.retain(|problem| *problem != Problem::Storage));
            }
        }
    }

    fn link(&mut self, link: Link) {
        let link = LinkState::from(link);
        match link {
            LinkState::Connected => self.refusals = 0,
            LinkState::Waiting(Failure::Refused | Failure::Removed) => self.refusals = self.refusals.saturating_add(1),
            _ => {}
        }
        // A device that was just paired can come before the relay knows it: the first refusals mean nothing.
        let is_refused = self.refusals >= MANY_REFUSALS;
        self.inner.update_network(|network| {
            network.link = link;
            if link == LinkState::Connected {
                // They are found again if they are still there.
                let is_temporary = |problem: &Problem| {
                    matches!(
                        problem,
                        Problem::RelayFull | Problem::Storage | Problem::WrongRecoveryKey | Problem::Refused
                    )
                };
                network.problems.retain(|problem| !is_temporary(problem));
            }
            // The other message says more.
            let is_explained = network.problems.contains(&Problem::Removed);
            if is_refused && !is_explained && !network.problems.contains(&Problem::Refused) {
                network.problems.push(Problem::Refused);
            }
        });
        if !matches!(link, LinkState::Connected) {
            self.later(|inner, engine| inner.refresh(engine));
        }
    }

    fn transfers(&mut self, transfers: Vec<Transfer>) {
        self.inner.moving(transfers, &mut self.meters);
    }

    fn storage_failed(&mut self, _error: Error) {
        self.inner.add_problem(Problem::Storage);
    }
}

impl Inner {
    /// Something happened to an item. Returns the exchange it belongs to, if it is still known.
    pub(super) fn followed(&self, item: ItemId, step: Step) -> Option<Exchange> {
        let mut shared = self.shared();
        let connected = shared.seen.connected.clone();
        let changed = shared.history.update(&self.storage, item, step, &connected);
        drop(shared);
        if changed.is_some() {
            self.config.platform.changed();
        }
        changed
    }

    /// The name of a device, as it is shown.
    pub(super) fn name_of(&self, device: DeviceId) -> String {
        let id = hex(device.as_bytes());
        let shared = self.shared();
        let devices = shared.state.network.iter().flat_map(|network| &network.devices);
        devices.filter(|device| device.id == id).map(|device| device.name.clone()).next().unwrap_or_default()
    }

    fn received_copy(&self, sender: DeviceId, description: &Description, content: &[u8]) {
        let content = match description.kind {
            Kind::Text => String::from_utf8(content.to_vec()).ok().map(ExchangeContent::Text),
            Kind::Image => {
                let mime_type = description.mime_type.clone().unwrap_or_else(|| "image/png".to_owned());
                Some(ExchangeContent::Image { mime_type, bytes: content.to_vec() })
            }
            Kind::File { .. } | Kind::Message => None,
        };
        let Some(content) = content else { return };
        let device = self.name_of(sender);
        let now = self.now();
        let mut shared = self.shared();
        shared.placed = Some(content.digest());
        if !description.one_time {
            let kind = ExchangeKind::of(&content, description.sensitive);
            shared.history.add(&self.storage, Exchange::new(now, false, device.clone(), kind), Some(&content), None);
        }
        drop(shared);
        let (one_time, sensitive) = (description.one_time, description.sensitive);
        self.config.platform.clipboard(ReceivedCopy { device, content, one_time, sensitive });
        self.config.platform.changed();
    }

    /// Gives a file to the platform. It stays in the engine until it is saved.
    pub(super) fn received_file(&self, _engine: &mut Engine, file: &ReceivedFile) {
        let incoming = IncomingFile {
            id: hex(file.item.as_bytes()),
            device: self.name_of(file.sender),
            name: safe_name(file.name.as_deref().unwrap_or_default()),
            mime_type: file.mime_type.clone(),
            path: file.path.clone(),
        };
        self.config.platform.file(incoming);
    }
}

/// A file name that every platform accepts. It comes from another device: it must not choose where the file goes.
pub(super) fn safe_name(name: &str) -> String {
    const RESERVED: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    let is_forbidden = |c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c);
    let name: String = name.chars().map(|c| if is_forbidden(c) { '_' } else { c }).collect();
    // Room is left for what is added when the name is taken, in the 255 bytes of most systems.
    let extension = name.rfind('.').filter(|&at| at > 0 && name.len() - at <= 16).map_or("", |at| &name[at..]);
    let mut stem = name.strip_suffix(extension).unwrap_or(&name);
    while stem.len() + extension.len() > 200 {
        let Some((at, _)) = stem.char_indices().next_back() else { break };
        stem = &stem[..at];
    }
    let name = format!("{stem}{extension}");
    let name = name.trim_start_matches([' ', '.']).trim_end_matches([' ', '.']);
    if name.is_empty() {
        return "file".to_owned();
    }
    let first = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let is_port = |prefix| first.strip_prefix(prefix).is_some_and(|rest: &str| rest.chars().count() == 1);
    if RESERVED.contains(&first.as_str()) || is_port("COM") || is_port("LPT") {
        format!("_{name}")
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_does_not_undo_a_later_one() {
        let (mut latest, now) = (Latest::default(), 1_800_000_000_000);
        let (phone, other) = (DeviceId([1; 16]), DeviceId([2; 16]));
        let notification = |key: &str| Subject::Notification(key.to_owned());
        assert!(latest.accepts(phone, notification("a"), now));
        assert!(!latest.accepts(phone, notification("a"), now - 1));
        // Another notification, another subject and another phone have their own order.
        assert!(latest.accepts(phone, notification("b"), now - 1));
        assert!(latest.accepts(phone, Subject::Call, now - 1));
        assert!(latest.accepts(other, notification("a"), now - 1));
        // The clock of the phone went back.
        assert!(latest.accepts(phone, notification("a"), now - OVERTAKING));
        assert!(latest.accepts(phone, notification("a"), now - OVERTAKING + 1));
    }

    #[test]
    fn what_is_remembered_has_a_limit() {
        let (mut latest, phone) = (Latest::default(), DeviceId([1; 16]));
        for key in 0..2 * MAX_SUBJECTS {
            assert!(latest.accepts(phone, Subject::Notification(key.to_string()), 1));
        }
        assert_eq!(latest.0.len(), MAX_SUBJECTS);
        assert!(latest.accepts(phone, Subject::Call, 2 * OVERTAKING));
        assert_eq!(latest.0.len(), 1);
    }
}
