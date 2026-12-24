//! What the person sends.

use super::delivery::Sending;
use super::history::{Exchange, ExchangeContent, ExchangeKind};
use super::{App, Failure, Inner, Message, Result, device_id, item_id};
use crate::engine::{Clock, Engine, Sent, Source};
use navette_core::content::{Description, Kind};
use navette_core::device::DeviceKind;
use navette_core::id::DeviceId;
use navette_core::message::link;
use std::path::PathBuf;
use std::sync::Arc;

/// A file to send.
#[derive(Clone, PartialEq, Eq)]
pub struct OutgoingFile {
    /// Where it is.
    pub path: PathBuf,
    /// Its name.
    pub name: String,
    /// Its MIME type, if known.
    pub mime_type: Option<String>,
}

impl std::fmt::Debug for OutgoingFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OutgoingFile(<redacted>)")
    }
}

/// What became of the files to send.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SentFiles {
    /// The exchanges of those that are on their way: see [`App::exchange`].
    pub exchanges: Vec<String>,
    /// Those that could not be sent.
    pub failed: Vec<FailedFile>,
}

/// A file that could not be sent.
#[derive(Clone, PartialEq, Eq)]
pub struct FailedFile {
    /// Its name.
    pub name: String,
    /// Why.
    pub failure: Failure,
}

impl std::fmt::Debug for FailedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FailedFile({:?})", self.failure)
    }
}

/// What to remember of something that is sent.
struct Record {
    exchange: Exchange,
    /// To copy it again. It is `None` for a file.
    content: Option<ExchangeContent>,
    /// It must not be kept.
    is_passing: bool,
    source: Option<(PathBuf, Option<String>)>,
}

impl App {
    /// Something was copied on this device: it goes to the devices that receive its clipboard. What Navette itself put
    /// on the clipboard is ignored. Returns whether something was sent.
    ///
    /// # Errors
    /// If it is too large, or if there is no network.
    pub fn copied(&self, content: ExchangeContent, is_sensitive: bool) -> Result<bool> {
        let digest = content.digest();
        if self.inner.shared().placed == Some(digest) {
            return Ok(false);
        }
        self.inner.shared().placed = None;
        Ok(self.send_copy(content, is_sensitive, false, false)?.is_some())
    }

    /// Something that Navette does not send by itself was put on the clipboard: older copies must not replace it.
    ///
    /// # Errors
    /// If there is no network.
    pub fn clipboard_changed(&self) -> Result<()> {
        self.inner.shared().placed = None;
        self.inner.send(|_, engine, clock| engine.copied_here(clock))
    }

    /// Sends the clipboard because the person asked, even if it was already sent. Returns the exchange: see
    /// [`Self::exchange`].
    ///
    /// # Errors
    /// If it is too large, if there is no network, or if no device receives the clipboard of this one.
    pub fn send_clipboard(&self, content: ExchangeContent, is_sensitive: bool, one_time: bool) -> Result<String> {
        self.send_copy(content, is_sensitive, one_time, true)?.ok_or(Failure::NoRecipient)
    }

    /// `is_asked` tells whether the person did more than copy it.
    fn send_copy(
        &self,
        content: ExchangeContent,
        sensitive: bool,
        one_time: bool,
        is_asked: bool,
    ) -> Result<Option<String>> {
        if content.bytes().is_empty() {
            return Ok(None);
        }
        // What a password manager marks must not stay on the other devices either.
        let one_time = one_time || sensitive || is_code(&content);
        let (kind, mime_type) = kind_of(&content);
        let description = Description { kind, one_time, sensitive, mime_type };
        // The preview of what is not kept is not kept either.
        let kind = ExchangeKind::of(&content, one_time);
        let inner = Arc::clone(&self.inner);
        self.inner.run(move |engine, clock| {
            let recipients = engine.clipboard_recipients();
            if recipients.is_empty() {
                engine.copied_here(clock);
                return Ok(None);
            }
            let sent = engine.send_clipboard(&description, content.bytes(), clock)?;
            // Its device is empty: it goes to all of them.
            let exchange = Exchange::new(clock.wall, true, String::new(), kind);
            if is_asked {
                say_link(engine, &description, &content, &recipients, false, clock);
            }
            let record = Record { exchange, content: Some(content), is_passing: one_time, source: None };
            Ok(inner.record_sent(engine, &sent, &recipients, record))
        })
    }

    /// Sends a text to some devices, as a copy. Returns the exchange: see [`Self::exchange`].
    ///
    /// # Errors
    /// If it is too large, or if none of these devices can receive it.
    pub fn send_text(&self, text: String, devices: &[String]) -> Result<String> {
        self.send_content(ExchangeContent::Text(text), device_ids(devices)?)
    }

    fn send_content(&self, content: ExchangeContent, devices: Vec<DeviceId>) -> Result<String> {
        let one_time = is_code(&content);
        let (kind, mime_type) = kind_of(&content);
        let description = Description { one_time, mime_type, ..Description::new(kind) };
        let (device, kind) = (self.names(&devices), ExchangeKind::of(&content, one_time));
        let inner = Arc::clone(&self.inner);
        let exchange = self.inner.run(move |engine, clock| {
            let sent = engine.send_to(&description, Source::Bytes(content.bytes()), &devices, clock)?;
            say_link(engine, &description, &content, &devices, true, clock);
            let exchange = Exchange::new(clock.wall, true, device, kind);
            let record = Record { exchange, content: Some(content), is_passing: one_time, source: None };
            Ok(inner.record_sent(engine, &sent, &devices, record))
        })?;
        exchange.ok_or(Failure::NoRecipient)
    }

    /// Sends again something that some devices did not get, to them only. Returns the new exchange, which replaces the
    /// previous one.
    ///
    /// # Errors
    /// If it is not there anymore, or if it cannot be sent.
    pub fn resend(&self, id: &str) -> Result<String> {
        let shared = self.inner.shared();
        let sending = shared.history.sending(id).ok_or(Failure::NotFound)?;
        let (devices, source) = (sending.missed(), sending.source.clone());
        let content = shared.history.content(&self.inner.storage, id);
        let kind = shared.history.get(id, &[]).map(|exchange| exchange.kind);
        drop(shared);
        if devices.is_empty() {
            return Err(Failure::NotFound);
        }
        let exchange = match (source, kind, content) {
            (Some((path, mime_type)), Some(ExchangeKind::File { name, .. }), _) => {
                self.send_file(OutgoingFile { path, name, mime_type }, devices)?
            }
            (_, _, Some(content)) => self.send_content(content, devices)?,
            _ => return Err(Failure::NotFound),
        };
        self.forget_exchanges(Some(id));
        Ok(exchange)
    }

    /// An exchange, even one that must not be listed, to show how far it went.
    #[must_use]
    pub fn exchange(&self, id: &str) -> Option<Exchange> {
        let shared = self.inner.shared();
        shared.history.get(id, &shared.seen.connected)
    }

    /// Tells something to the computers of the network that are connected now. Returns whether there is one.
    ///
    /// # Errors
    /// If there is no network, or if the storage fails.
    pub fn tell_computers(&self, message: Message) -> Result<bool> {
        self.inner.run(move |engine, clock| {
            let (state, own) = (engine.membership().book().state(), engine.membership().keys().device_id());
            let connected = engine.connected_devices();
            let computers: Vec<_> = state
                .active()
                .filter(|device| !matches!(device.kind(), DeviceKind::Phone | DeviceKind::Tablet))
                .map(|device| device.device_id())
                .filter(|device| *device != own && connected.contains(device))
                .collect();
            if computers.is_empty() {
                return Ok(false);
            }
            engine.send_message(&message, &computers, clock)?;
            Ok(true)
        })
    }

    /// Says something to one device, if it is connected now.
    ///
    /// # Errors
    /// [`Failure::NoRecipient`] if it is not connected.
    pub fn send_message(&self, message: Message, device: &str) -> Result<()> {
        let device = device_id(device)?;
        let is_connected = self.inner.run(move |engine, clock| {
            let is_connected = engine.connected_devices().contains(&device);
            if is_connected {
                engine.send_message(&message, &[device], clock)?;
            }
            Ok(is_connected)
        })?;
        if is_connected { Ok(()) } else { Err(Failure::NoRecipient) }
    }

    /// The largest file that these devices can receive now.
    ///
    /// # Errors
    /// If this device has no network.
    pub fn max_file_len(&self, devices: &[String]) -> Result<u64> {
        let devices = device_ids(devices)?;
        self.inner.run(move |engine, clock| Ok(engine.max_file_len(&devices, clock)))
    }

    /// Sends files to some devices. They are read before this returns. If one cannot be sent, the others are.
    ///
    /// # Errors
    /// If there is no such device.
    pub fn send_files(&self, files: Vec<OutgoingFile>, devices: &[String]) -> Result<SentFiles> {
        let devices = device_ids(devices)?;
        let mut sent = SentFiles::default();
        for file in files {
            let name = file.name.clone();
            match self.send_file(file, devices.clone()) {
                Ok(exchange) => sent.exchanges.push(exchange),
                Err(Failure::Cancelled) => {}
                Err(failure) => sent.failed.push(FailedFile { name, failure }),
            }
        }
        Ok(sent)
    }

    fn send_file(&self, file: OutgoingFile, devices: Vec<DeviceId>) -> Result<String> {
        let OutgoingFile { path, name, mime_type } = file;
        let device = self.names(&devices);
        let kind = Kind::File { name: Some(name.clone()) };
        let description = Description { mime_type: mime_type.clone(), ..Description::new(kind) };
        let kind = ExchangeKind::File { name: name.clone(), location: String::new() };
        let exchange = Exchange::new(self.inner.now(), true, device.clone(), kind);
        let (file, recipients) = (path.clone(), devices.clone());
        let preparation =
            self.inner.run(move |engine, clock| engine.prepare_file(&description, &file, &recipients, clock))?;
        if preparation.is_empty() {
            return Err(Failure::NoRecipient);
        }
        // A large file takes seconds: everything else goes on meanwhile.
        let (preparing, prepared) = self.inner.seal(preparation, &path, (exchange.id.clone(), device, name))?;
        let (inner, ready) = (Arc::clone(&self.inner), Arc::clone(&preparing));
        let exchange = self.inner.run(move |engine, clock| {
            // The person can stop it until here. Its exchange is recorded before anything else happens.
            if !inner.end_preparing(&ready) {
                return Ok(None);
            }
            let sent = engine.send_prepared(prepared, clock)?;
            let source = Some((path, mime_type));
            Ok(inner.record_sent(
                engine,
                &sent,
                &devices,
                Record { exchange, content: None, is_passing: false, source },
            ))
        });
        // The network may have been left meanwhile: then, nothing of the above was done.
        if !self.inner.end_preparing(&preparing) {
            self.inner.config.platform.changed();
            return Err(Failure::Cancelled);
        }
        exchange?.ok_or(Failure::NoRecipient)
    }

    /// A received file was saved at this location: Navette erases its own copy.
    ///
    /// # Errors
    /// If the storage fails.
    pub fn file_saved(&self, id: &str, location: &str) -> Result<()> {
        let item = item_id(id)?;
        let file = self.inner.run(move |engine, _| {
            let file = engine.files().iter().find(|file| file.item == item).cloned();
            engine.file_taken(item)?;
            Ok(file)
        })?;
        let Some(file) = file else { return Ok(()) };
        let name = super::host::safe_name(file.name.as_deref().unwrap_or_default());
        let kind = ExchangeKind::File { name, location: location.to_owned() };
        let device = self.inner.name_of(file.sender);
        let exchange = Exchange::new(self.inner.now(), false, device, kind);
        self.inner.shared().history.add(&self.inner.storage, exchange, None, None);
        self.inner.config.platform.changed();
        Ok(())
    }

    fn names(&self, devices: &[DeviceId]) -> String {
        devices.iter().map(|device| self.inner.name_of(*device)).collect::<Vec<_>>().join(", ")
    }
}

impl Inner {
    /// Remembers something that was just sent, before anything can happen to it. Returns the exchange, unless nobody
    /// can receive it.
    fn record_sent(&self, engine: &Engine, sent: &Sent, devices: &[DeviceId], record: Record) -> Option<String> {
        if sent.items.is_empty() {
            return None;
        }
        let devices: Vec<_> = devices.iter().map(|device| (*device, self.name_of(*device))).collect();
        let Record { exchange, content, is_passing, source } = record;
        let mut sending = Sending::new(engine, sent, &devices);
        sending.source = source;
        let id = exchange.id.clone();
        let mut shared = self.shared();
        if is_passing {
            shared.history.follow(exchange, sending);
        } else {
            shared.history.add(&self.storage, exchange, content.as_ref(), Some(sending));
        }
        Some(id)
    }
}

/// A link that the person sends can be opened on the devices that are there now. One that arrives later would open when
/// nobody expects it anymore. It is also on their clipboard: if this fails, nothing is lost.
fn say_link(
    engine: &mut Engine,
    description: &Description,
    content: &ExchangeContent,
    devices: &[DeviceId],
    is_shared: bool,
    clock: Clock,
) {
    let ExchangeContent::Text(text) = content else { return };
    if let Some(url) = link(text).filter(|_| !description.one_time) {
        let connected = engine.connected_devices();
        let devices: Vec<_> = devices.iter().copied().filter(|device| connected.contains(device)).collect();
        let _ = engine.send_message(&Message::Link { url: url.to_owned(), is_shared }, &devices, clock);
    }
}

fn device_ids(devices: &[String]) -> Result<Vec<DeviceId>> {
    devices.iter().map(|device| device_id(device)).collect()
}

fn kind_of(content: &ExchangeContent) -> (Kind, Option<String>) {
    match content {
        ExchangeContent::Text(_) => (Kind::Text, None),
        ExchangeContent::Image { mime_type, .. } => (Kind::Image, Some(mime_type.clone())),
    }
}

/// A code received to sign in somewhere: it is only useful once.
fn is_code(content: &ExchangeContent) -> bool {
    let ExchangeContent::Text(text) = content else { return false };
    let text = text.trim();
    text.len() == 6 && text.bytes().all(|byte| byte.is_ascii_digit())
}
