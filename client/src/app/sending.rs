//! What the person sends.

use super::history::{Exchange, ExchangeContent, ExchangeKind};
use super::{App, Failure, Message, Result, device_id, item_id};
use crate::engine::{Sent, Source};
use navette_core::content::{Description, Kind};
use navette_core::device::DeviceKind;
use navette_core::id::DeviceId;
use std::path::PathBuf;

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
        self.send_copy(content, is_sensitive, false)
    }

    /// Something that Navette does not send by itself was put on the clipboard: older copies must not replace it.
    ///
    /// # Errors
    /// If there is no network.
    pub fn clipboard_changed(&self) -> Result<()> {
        self.inner.shared().placed = None;
        self.inner.send(|_, engine, clock| engine.copied_here(clock))
    }

    /// Sends the clipboard because the person asked, even if it was already sent.
    ///
    /// # Errors
    /// If it is too large, if there is no network, or if no device receives the clipboard of this one.
    pub fn send_clipboard(&self, content: ExchangeContent, is_sensitive: bool, one_time: bool) -> Result<()> {
        if self.send_copy(content, is_sensitive, one_time)? { Ok(()) } else { Err(Failure::NoRecipient) }
    }

    fn send_copy(&self, content: ExchangeContent, sensitive: bool, one_time: bool) -> Result<bool> {
        if content.bytes().is_empty() {
            return Ok(false);
        }
        // What a password manager marks must not stay on the other devices either.
        let one_time = one_time || sensitive || is_code(&content);
        let (kind, mime_type) = match &content {
            ExchangeContent::Text(_) => (Kind::Text, None),
            ExchangeContent::Image { mime_type, .. } => (Kind::Image, Some(mime_type.clone())),
        };
        let description = Description { kind, one_time, sensitive, mime_type };
        let exchange = ExchangeKind::of(&content, sensitive);
        let (sent, content) = self.inner.run(move |engine, clock| {
            if engine.clipboard_recipients().is_empty() {
                engine.copied_here(clock);
                return Ok((Sent::default(), content));
            }
            Ok((engine.send_clipboard(&description, content.bytes(), clock)?, content))
        })?;
        if sent.items.is_empty() {
            return Ok(false);
        }
        if !one_time {
            self.record(Exchange::new(self.inner.now(), true, String::new(), exchange), Some(&content));
        }
        Ok(true)
    }

    /// Sends a text to some devices, as a copy.
    ///
    /// # Errors
    /// If it is too large, or if none of these devices can receive it.
    pub fn send_text(&self, text: String, devices: &[String]) -> Result<()> {
        let devices = devices.iter().map(|device| device_id(device)).collect::<Result<Vec<_>>>()?;
        let content = ExchangeContent::Text(text);
        let one_time = is_code(&content);
        let description = Description { one_time, ..Description::new(Kind::Text) };
        let names = self.names(&devices);
        let kind = ExchangeKind::of(&content, false);
        let (sent, content) = self.inner.run(move |engine, clock| {
            Ok((engine.send_to(&description, Source::Bytes(content.bytes()), &devices, clock)?, content))
        })?;
        if sent.items.is_empty() {
            return Err(Failure::NoRecipient);
        }
        if !one_time {
            self.record(Exchange::new(self.inner.now(), true, names, kind), Some(&content));
        }
        Ok(())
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
        let devices = devices.iter().map(|device| device_id(device)).collect::<Result<Vec<_>>>()?;
        self.inner.run(move |engine, clock| Ok(engine.max_file_len(&devices, clock)))
    }

    /// Sends files to some devices. They are read before this returns.
    ///
    /// # Errors
    /// If one is too large or cannot be read, or if none of these devices can receive it.
    pub fn send_files(&self, files: Vec<OutgoingFile>, devices: &[String]) -> Result<()> {
        let devices = devices.iter().map(|device| device_id(device)).collect::<Result<Vec<_>>>()?;
        let names = self.names(&devices);
        for file in files {
            let name = file.name.clone();
            let kind = Kind::File { name: Some(file.name) };
            let description = Description { mime_type: file.mime_type, ..Description::new(kind) };
            let (path, devices) = (file.path, devices.clone());
            let sent = self
                .inner
                .run(move |engine, clock| engine.send_to(&description, Source::File(&path), &devices, clock))?;
            if sent.items.is_empty() {
                return Err(Failure::NoRecipient);
            }
            let kind = ExchangeKind::File { name, location: String::new() };
            self.record(Exchange::new(self.inner.now(), true, names.clone(), kind), None);
        }
        Ok(())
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
        self.record(Exchange::new(self.inner.now(), false, device, kind), None);
        Ok(())
    }

    fn names(&self, devices: &[DeviceId]) -> String {
        devices.iter().map(|device| self.inner.name_of(*device)).collect::<Vec<_>>().join(", ")
    }

    fn record(&self, exchange: Exchange, content: Option<&ExchangeContent>) {
        self.inner.shared().history.add(&self.inner.storage, exchange, content);
        self.inner.config.platform.changed();
    }
}

/// A code received to sign in somewhere: it is only useful once.
fn is_code(content: &ExchangeContent) -> bool {
    let ExchangeContent::Text(text) = content else { return false };
    let text = text.trim();
    text.len() == 6 && text.bytes().all(|byte| byte.is_ascii_digit())
}
