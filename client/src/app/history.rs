//! The recent exchanges: what this device sent and received, encrypted, for a week.

use super::delivery::{Delivery, Sending, Step};
use super::{from_hex, hex};
use crate::Result;
use crate::engine::Engine;
use crate::storage::Storage;
use navette_core::cbor::{Reader, Writer};
use navette_core::id::{DeviceId, ItemId};
use navette_core::rng;
use sha2::{Digest as _, Sha256};

const INDEX: &str = "history";
const MAX_EXCHANGES: usize = 100;
const MAX_AGE: u64 = 7 * 24 * 3_600_000;
/// Larger contents are listed, but cannot be copied again.
const MAX_CONTENT: usize = 20 * 1024 * 1024;
const PREVIEW_CHARS: usize = 200;
/// How many things that are not kept are followed.
const MAX_PASSING: usize = 16;

/// A text or an image.
#[derive(Clone, PartialEq, Eq)]
pub enum ExchangeContent {
    /// A text.
    Text(String),
    /// An image.
    Image {
        /// Its type.
        mime_type: String,
        /// The image file.
        bytes: Vec<u8>,
    },
}

impl std::fmt::Debug for ExchangeContent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ExchangeContent(<redacted>)")
    }
}

impl ExchangeContent {
    /// Its bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        match self {
            Self::Text(text) => text.as_bytes(),
            Self::Image { bytes, .. } => bytes,
        }
    }

    pub(super) fn digest(&self) -> [u8; 32] {
        let mut hash = Sha256::new();
        // Windows changes the line endings of a text put on the clipboard.
        match self {
            Self::Text(text) => hash.update(text.replace("\r\n", "\n").as_bytes()),
            Self::Image { bytes, .. } => hash.update(bytes),
        }
        hash.finalize().into()
    }
}

/// What was exchanged.
#[derive(Clone, PartialEq, Eq)]
pub enum ExchangeKind {
    /// A text, with its start. The start is empty for a secret.
    Text {
        /// Its start.
        preview: String,
    },
    /// An image.
    Image,
    /// A file.
    File {
        /// Its name.
        name: String,
        /// Where it was saved, as the platform says it. It is empty for a file sent.
        location: String,
    },
}

impl std::fmt::Debug for ExchangeKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ExchangeKind(<redacted>)")
    }
}

impl ExchangeKind {
    pub(super) fn of(content: &ExchangeContent, is_secret: bool) -> Self {
        match content {
            ExchangeContent::Text(_) if is_secret => Self::Text { preview: String::new() },
            ExchangeContent::Text(text) => Self::Text { preview: text.trim().chars().take(PREVIEW_CHARS).collect() },
            ExchangeContent::Image { .. } => Self::Image,
        }
    }
}

/// Something sent or received.
#[derive(Clone, PartialEq, Eq)]
pub struct Exchange {
    /// Its identifier.
    pub id: String,
    /// When, in milliseconds since 1970.
    pub time: u64,
    /// This device sent it.
    pub is_sent: bool,
    /// The device it comes from, or those it was sent to. It is empty for a copy sent to all of them.
    pub device: String,
    /// What it is.
    pub kind: ExchangeKind,
    /// How far it went, if this device sent it.
    pub delivery: Delivery,
}

impl std::fmt::Debug for Exchange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Exchange({}, is_sent: {}, {:?}, <redacted>)", self.id, self.is_sent, self.delivery)
    }
}

impl Exchange {
    pub(super) fn new(time: u64, is_sent: bool, device: String, kind: ExchangeKind) -> Self {
        let id = rng::system_rng().map_or([0; 16], |mut rng| rng::random(&mut rng));
        Self { id: hex(&id), time, is_sent, device, kind, delivery: Delivery::Unknown }
    }
}

/// An exchange, and what is followed of it if it was sent.
struct Entry {
    exchange: Exchange,
    sending: Option<Sending>,
    is_kept: bool,
}

impl Entry {
    fn exchange(&self, connected: &[DeviceId]) -> Exchange {
        let has_content = self.is_kept && !matches!(&self.exchange.kind, ExchangeKind::File { .. });
        let delivery = self.sending.as_ref().map(|sending| sending.delivery(connected, has_content));
        Exchange { delivery: delivery.unwrap_or_default(), ..self.exchange.clone() }
    }
}

/// The exchanges, the oldest first. If the storage fails, only the history is lost: nothing is reported.
#[derive(Default)]
pub(super) struct History {
    entries: Vec<Entry>,
    /// What was sent but must not be kept, such as a code: it is only followed until the app stops, and never listed.
    passing: Vec<Entry>,
}

impl History {
    pub(super) fn load(storage: &Storage, now: u64) -> Self {
        let stored = storage.read(INDEX).ok().flatten();
        let entries = stored.and_then(|stored| decode(&stored).ok()).unwrap_or_default();
        let mut history = Self { entries, passing: Vec::new() };
        history.forget_old(storage, now);
        history
    }

    pub(super) fn list(&self, connected: &[DeviceId]) -> Vec<Exchange> {
        self.entries.iter().rev().map(|entry| entry.exchange(connected)).collect()
    }

    fn find(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().chain(&self.passing).find(|entry| entry.exchange.id == id)
    }

    /// An exchange, even one that is not listed.
    pub(super) fn get(&self, id: &str, connected: &[DeviceId]) -> Option<Exchange> {
        self.find(id).map(|entry| entry.exchange(connected))
    }

    /// What is followed of something that was sent.
    pub(super) fn sending(&self, id: &str) -> Option<&Sending> {
        self.find(id)?.sending.as_ref()
    }

    /// The exchange, the devices and the name of a file that is sent.
    pub(super) fn file_of(&self, item: ItemId) -> Option<(String, String, String)> {
        let entries = self.entries.iter().rev();
        let is_it = |entry: &&Entry| entry.sending.as_ref().is_some_and(|sending| sending.awaited().contains(&item));
        let Exchange { id, device, kind, .. } = &entries.clone().find(is_it)?.exchange;
        let ExchangeKind::File { name, .. } = kind else { return None };
        Some((id.clone(), device.clone(), name.clone()))
    }

    /// Something happened to an item. Returns the exchange that changed.
    pub(super) fn update(
        &mut self,
        storage: &Storage,
        item: ItemId,
        step: Step,
        connected: &[DeviceId],
    ) -> Option<Exchange> {
        let change = |entry: &mut Entry| {
            let has_changed = entry.sending.as_mut().is_some_and(|sending| sending.update(item, step));
            has_changed.then(|| entry.exchange(connected))
        };
        if let Some(changed) = self.passing.iter_mut().find_map(change) {
            return Some(changed);
        }
        let changed = self.entries.iter_mut().rev().find_map(change)?;
        self.save(storage);
        Some(changed)
    }

    /// After a start, forgets what the engine does not follow anymore: nobody knows how it ended.
    pub(super) fn reconcile(&mut self, storage: &Storage, engine: &Engine) {
        let is_lost = |entry: &&mut Entry| entry.sending.as_ref().is_some_and(|sending| !sending.is_followed(engine));
        let mut has_changed = false;
        for entry in self.entries.iter_mut().filter(is_lost) {
            entry.sending = None;
            has_changed = true;
        }
        if has_changed {
            self.save(storage);
        }
    }

    /// Follows something that must not be kept.
    pub(super) fn follow(&mut self, exchange: Exchange, sending: Sending) {
        self.passing.push(Entry { exchange, sending: Some(sending), is_kept: false });
        let excess = self.passing.len().saturating_sub(MAX_PASSING);
        self.passing.drain(..excess);
    }

    pub(super) fn add(
        &mut self,
        storage: &Storage,
        exchange: Exchange,
        content: Option<&ExchangeContent>,
        sending: Option<Sending>,
    ) {
        if let Some(content) = content.filter(|content| content.bytes().len() <= MAX_CONTENT) {
            let mut writer = Writer::new();
            match content {
                ExchangeContent::Text(text) => writer.array(1).text(text),
                ExchangeContent::Image { mime_type, bytes } => writer.array(2).text(mime_type).bytes(bytes),
            };
            let _ = storage.write(&content_name(&exchange.id), &writer.into_bytes());
        }
        self.entries.push(Entry { exchange, sending, is_kept: true });
        while self.entries.len() > MAX_EXCHANGES {
            let oldest = self.entries.remove(0).exchange;
            let _ = storage.remove(&content_name(&oldest.id));
        }
        self.save(storage);
    }

    pub(super) fn content(&self, storage: &Storage, id: &str) -> Option<ExchangeContent> {
        self.entries.iter().find(|entry| entry.exchange.id == id)?;
        let stored = storage.read(&content_name(id)).ok().flatten()?;
        let mut reader = Reader::new(&stored);
        if reader.array().ok()? == 1 {
            return Some(ExchangeContent::Text(reader.text().ok()?.to_owned()));
        }
        let mime_type = reader.text().ok()?.to_owned();
        Some(ExchangeContent::Image { mime_type, bytes: reader.bytes().ok()?.to_vec() })
    }

    /// Forgets one exchange, or all of them.
    pub(super) fn forget(&mut self, storage: &Storage, id: Option<&str>) {
        self.retain(storage, |exchange| id.is_some_and(|id| exchange.id != id));
    }

    pub(super) fn forget_old(&mut self, storage: &Storage, now: u64) {
        self.retain(storage, |exchange| now.saturating_sub(exchange.time) < MAX_AGE);
    }

    fn retain(&mut self, storage: &Storage, is_kept: impl Fn(&Exchange) -> bool) {
        let before = self.entries.len();
        self.entries.retain(|Entry { exchange, .. }| {
            let is_kept = is_kept(exchange);
            if !is_kept {
                let _ = storage.remove(&content_name(&exchange.id));
            }
            is_kept
        });
        if self.entries.len() != before {
            self.save(storage);
        }
    }

    fn save(&self, storage: &Storage) {
        let mut writer = Writer::new();
        writer.array(self.entries.len());
        for Entry { exchange, sending, .. } in &self.entries {
            let (kind, texts) = match &exchange.kind {
                ExchangeKind::Text { preview } => (0, [preview.as_str(), ""]),
                ExchangeKind::Image => (1, ["", ""]),
                ExchangeKind::File { name, location } => (2, [name.as_str(), location.as_str()]),
            };
            let id = from_hex(&exchange.id).unwrap_or_default();
            writer.array(8).bytes(&id).uint(exchange.time).uint(u64::from(exchange.is_sent)).text(&exchange.device);
            writer.uint(kind).text(texts[0]).text(texts[1]);
            match sending {
                Some(sending) => sending.write(&mut writer),
                None => {
                    writer.null();
                }
            }
        }
        let _ = storage.write(INDEX, &writer.into_bytes());
    }
}

fn content_name(id: &str) -> String {
    format!("history-{id}")
}

fn decode(stored: &[u8]) -> Result<Vec<Entry>> {
    let mut reader = Reader::new(stored);
    let mut entries = Vec::new();
    for _ in 0..reader.array()? {
        // The first versions did not follow what they sent.
        let is_followed = reader.array()? > 7;
        let id = hex(&reader.fixed::<16>()?);
        let (time, is_sent) = (reader.uint()?, reader.uint()? == 1);
        let device = reader.text()?.to_owned();
        let kind = reader.uint()?;
        let (first, second) = (reader.text()?.to_owned(), reader.text()?.to_owned());
        let kind = match kind {
            0 => ExchangeKind::Text { preview: first },
            1 => ExchangeKind::Image,
            _ => ExchangeKind::File { name: first, location: second },
        };
        let sending = if !is_followed || reader.take_null() { None } else { Some(Sending::read(&mut reader)?) };
        let exchange = Exchange { id, time, is_sent, device, kind, delivery: Delivery::Unknown };
        entries.push(Entry { exchange, sending, is_kept: true });
    }
    Ok(entries)
}
