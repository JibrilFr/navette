//! Creating a network, taking it back with the recovery words, and leaving it.

use super::state::{Device, State};
use super::{App, Draft, Failure, Inner, Recovering, Result, device_id, hex};
use crate::engine::{Clock, Engine};
use crate::membership::{Membership, device_keys};
use crate::relay::{Command, Recovery, set_up};
use navette_core::book::{Book, Operation, Relay, Signer};
use navette_core::device::DeviceKind;
use navette_core::recovery::RecoveryWords;
use navette_core::relay_url::RelayUrl;
use navette_core::rng::system_rng;
use navette_core::words::Language;
use std::sync::Arc;

const DEFAULT_RETENTION_HOURS: u64 = 24;

impl App {
    /// Creates a network with a relay that was just deployed. Returns the recovery words, which are shown once: they
    /// are not kept on any device.
    ///
    /// # Errors
    /// If the relay cannot be reached or refuses, or if this device already has a network. Try again with the same
    /// values: the relay may have accepted, and its answer may have been lost.
    pub fn create(&self, relay: &str, code: &str, name: &str, kind: DeviceKind, language: Language) -> Result<String> {
        if self.inner.shared().running.is_some() {
            return Err(Failure::NotAllowed);
        }
        let (relay, code) = (RelayUrl::parse(relay.trim())?, code.trim().to_owned());
        let storage = self.inner.network_storage()?;
        let keys = device_keys(&storage)?;
        let known = self.inner.shared().draft.take().filter(|draft| draft.relay == relay && draft.code == code);
        let draft = if let Some(draft) = known {
            draft
        } else {
            let mut rng = system_rng()?;
            let words = RecoveryWords::generate(&mut rng);
            let record = keys.record(kind, name.trim()).map_err(|_| Failure::InvalidName)?;
            let now = self.inner.now();
            let (mut book, secrets) = Book::create(&mut rng, &keys, record, Some(&words.keys()?), now)?;
            let setting = Relay { url: relay.clone(), retention_hours: DEFAULT_RETENTION_HOURS };
            book.append(Signer::Device(&keys), Operation::SetRelay(Some(setting)), now)?;
            Draft { relay, code, book, secrets, words }
        };
        let result =
            self.runtime.block_on(set_up(&self.inner.connector, &draft.relay, &draft.code, &keys, &draft.book));
        if let Err(error) = result {
            self.inner.shared().draft = Some(draft);
            return Err(error.into());
        }
        let words = draft.words.words(language).to_string();
        let membership = Membership::join(storage, draft.book, draft.secrets, self.inner.now())?;
        self.runtime.block_on(async { self.inner.start(membership) })?;
        Ok(words)
    }

    /// Creates a network that only works on the local network. There is nothing to recover without a relay, so it has no
    /// recovery words.
    ///
    /// # Errors
    /// If this device already has a network, or if the name is not valid.
    pub fn create_local(&self, name: &str, kind: DeviceKind) -> Result<()> {
        if self.inner.shared().running.is_some() {
            return Err(Failure::NotAllowed);
        }
        let storage = self.inner.network_storage()?;
        let keys = device_keys(&storage)?;
        let record = keys.record(kind, name.trim()).map_err(|_| Failure::InvalidName)?;
        let now = self.inner.now();
        let (book, secrets) = Book::create(&mut system_rng()?, &keys, record, None, now)?;
        let membership = Membership::join(storage, book, secrets, now)?;
        self.runtime.block_on(async { self.inner.start(membership) })
    }

    /// Starts to take a network back with its recovery words. Returns the devices it had: the person chooses those to
    /// keep, then [`Self::finish_recovery`] is called within a few minutes.
    ///
    /// # Errors
    /// If the relay cannot be reached, or if the words are not those of its network.
    pub fn start_recovery(&self, relay: &str, words: &str) -> Result<Vec<Device>> {
        let relay = RelayUrl::parse(relay.trim())?;
        let candidates = RecoveryWords::parse(words).map_err(|_| Failure::InvalidWords)?;
        let own = device_keys(&self.inner.network_storage()?)?.device_id();
        let book = if self.inner.shared().running.is_some() {
            let read = |engine: &mut Engine, _: Clock| {
                let membership = engine.membership();
                Ok((membership.book().clone(), membership.secrets().clone()))
            };
            Some(self.inner.run(read)?)
        } else {
            None
        };
        let mut failure = Failure::InvalidWords;
        // The same words can have a meaning in two languages, very rarely.
        for candidate in candidates {
            let words = candidate.keys()?;
            let recovery = match &book {
                Some((book, _)) if book.state().recovery().map(|recovery| recovery.keys) != Some(words.public()) => {
                    continue;
                }
                Some((book, secrets)) => {
                    let start = Recovery::with_book(&self.inner.connector, &relay, book.clone(), secrets.clone());
                    self.runtime.block_on(start)
                }
                None => self.runtime.block_on(Recovery::from_words(&self.inner.connector, &relay, &words)),
            };
            match recovery {
                Ok(recovery) => {
                    let devices = recovery.devices();
                    let devices = devices.iter().map(|device| Device {
                        id: hex(device.device_id().as_bytes()),
                        name: device.name().unwrap_or_default().to_owned(),
                        kind: device.kind(),
                        is_this: device.device_id() == own,
                        is_connected: false,
                        last_seen: None,
                        receives_copies: true,
                        sends_copies: true,
                    });
                    let devices = devices.collect();
                    let is_member = book.is_some();
                    self.inner.shared().recovering = Some(Recovering { recovery, words, is_member });
                    return Ok(devices);
                }
                Err(error) => failure = error.into(),
            }
        }
        // The relay refuses words that are not those of its network.
        Err(if failure == Failure::Refused { Failure::InvalidWords } else { failure })
    }

    /// Restarts the network with this device and those that are kept. The recovery words stay the same.
    ///
    /// # Errors
    /// If the relay cannot be reached anymore, or if [`Self::start_recovery`] was not called.
    pub fn finish_recovery(&self, kept: &[String], name: &str, kind: DeviceKind) -> Result<()> {
        let kept = kept.iter().map(|device| device_id(device)).collect::<Result<Vec<_>>>()?;
        let storage = self.inner.network_storage()?;
        let keys = device_keys(&storage)?;
        let own = keys.record(kind, name.trim()).map_err(|_| Failure::InvalidName)?;
        let Recovering { recovery, words, is_member } =
            self.inner.shared().recovering.take().ok_or(Failure::NotFound)?;
        let mut names: Vec<_> =
            recovery.devices().iter().map(|other| (other.device_id(), other.name().map(str::to_owned))).collect();
        names.retain(|(device, _)| kept.contains(device) && *device != own.device_id());
        names.push((own.device_id(), Some(name.trim().to_owned())));
        let finish = recovery.finish(&words, None, own, &kept, self.inner.now());
        let (book, secrets) = self.runtime.block_on(finish)?;
        if is_member {
            self.inner.run(move |engine, clock| engine.recovered(book, secrets, clock))?;
        } else {
            let membership = Membership::join(storage, book, secrets, self.inner.now())?;
            self.runtime.block_on(async { self.inner.start(membership) })?;
        }
        // A reset has no names (§12.2). Without them, the network works all the same.
        for (device, name) in names {
            let Some(name) = name else { continue };
            let _ = self.inner.run(move |engine, clock| engine.change(Operation::Rename(device, name), clock));
        }
        Ok(())
    }

    /// Leaves the network, and erases everything about it here. The other devices still list this one: the person must
    /// remove it on one of them.
    ///
    /// # Errors
    /// If the storage fails.
    pub fn leave(&self) -> Result<()> {
        self.close_pairing();
        let running = self.inner.shared().running.take();
        if let Some(running) = running {
            let _ = running.commands.send(Command::Stop);
            let _ = self.runtime.block_on(running.task);
        }
        self.inner.erase()
    }
}

impl Inner {
    fn erase(&self) -> Result<()> {
        let mut shared = self.shared();
        shared.history.forget(&self.storage, None);
        shared.state = State::default();
        shared.placed = None;
        shared.moving.clear();
        shared.preparing.iter().for_each(|preparing| preparing.cancel());
        drop(shared);
        let result = crate::membership::erase(&self.network_storage()?);
        for name in ["network", "engine"] {
            let directory = self.config.directory.join(name);
            if directory.exists() {
                std::fs::remove_dir_all(directory).map_err(|_| Failure::Storage)?;
            }
        }
        self.config.platform.changed();
        Ok(result?)
    }

    /// Does something with the engine, without waiting.
    pub(super) fn send(
        self: &Arc<Self>,
        action: impl FnOnce(&Self, &mut Engine, Clock) + Send + 'static,
    ) -> Result<()> {
        let this = Arc::clone(self);
        let command = Command::Run(Box::new(move |engine, clock| action(&this, engine, clock)));
        let shared = self.shared();
        let running = shared.running.as_ref().ok_or(Failure::NoNetwork)?;
        running.commands.send(command).map_err(|_| Failure::NoNetwork)
    }
}
