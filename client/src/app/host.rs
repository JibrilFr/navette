//! What happens in the synchronisation, for the app.

use super::history::{Exchange, ExchangeContent, ExchangeKind};
use super::state::{LinkState, Problem};
use super::{IncomingFile, Inner, Message, ReceivedCopy, ReceivedMessage, hex};
use crate::Error;
use crate::engine::{Clock, Engine, Event, ReceivedFile};
use crate::relay::{Command, Host, Link};
use navette_core::content::{Description, Kind};
use navette_core::id::DeviceId;
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::sync::mpsc;

pub(super) struct AppHost {
    inner: Arc<Inner>,
    /// Weak, so that dropping the app stops the synchronisation.
    commands: mpsc::WeakUnboundedSender<Command>,
    /// When the last message of each kind was sent, for those that tell a state.
    latest: BTreeMap<(DeviceId, u8), i128>,
}

impl AppHost {
    pub(super) fn new(inner: Arc<Inner>, commands: mpsc::WeakUnboundedSender<Command>) -> Self {
        Self { inner, commands, latest: BTreeMap::new() }
    }

    fn received_message(&mut self, sender: DeviceId, sent_at: i128, message: Message) {
        // The end of a call can overtake its start: only the latest state counts.
        let state = match message {
            Message::Call { .. } => 0,
            Message::Ring { .. } => 1,
            Message::Ringing(_) => 2,
            _ => 3,
        };
        if state < 3 {
            let last = self.latest.entry((sender, state)).or_insert(i128::MIN);
            if sent_at < *last {
                return;
            }
            *last = sent_at;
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
            Event::Message { sender, sent_at, message } => self.received_message(sender, sent_at, message),
            Event::File(file) => self.later(move |inner, engine| inner.received_file(engine, &file)),
            Event::Failed(_) | Event::Expired(_) => self.inner.config.platform.not_delivered(),
            Event::WrongGeneration => self.inner.add_problem(Problem::WrongRecoveryKey),
            Event::RelayFull => self.inner.add_problem(Problem::RelayFull),
            Event::NoSpace => self.inner.add_problem(Problem::Storage),
            Event::SpaceAgain => {
                self.inner.update_network(|network| network.problems.retain(|problem| *problem != Problem::Storage));
            }
            Event::Stored(_) | Event::Delivered { .. } => {}
        }
    }

    fn link(&mut self, link: Link) {
        let link = LinkState::from(link);
        self.inner.update_network(|network| {
            network.link = link;
            if link == LinkState::Connected {
                // They are found again if they are still there.
                let is_temporary = |problem: &Problem| {
                    matches!(problem, Problem::RelayFull | Problem::Storage | Problem::WrongRecoveryKey)
                };
                network.problems.retain(|problem| !is_temporary(problem));
            }
        });
        if !matches!(link, LinkState::Connected) {
            self.later(|inner, engine| inner.refresh(engine));
        }
    }

    fn storage_failed(&mut self, _error: Error) {
        self.inner.add_problem(Problem::Storage);
    }
}

impl Inner {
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
            shared.history.add(&self.storage, Exchange::new(now, false, device.clone(), kind), Some(&content));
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
