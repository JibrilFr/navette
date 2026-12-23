//! What a device knows of its network, kept across restarts: its keys, the device book, the receive keys of everyone,
//! and the items it already accepted. There is no connection here.

use crate::storage::Storage;
use crate::{Error, Result};
use navette_core::book::{Book, Entry, GroupSecret, GroupSecrets};
use navette_core::cbor::{Reader, Writer};
use navette_core::device::DeviceKeys;
use navette_core::id::{DeviceId, EntryId};
use navette_core::receive_key::{Announcement, EPOCH_MS, ReceiveKey, RecipientKey, epoch_at, expiry};
use navette_core::replay::ReplayGuard;
use navette_core::rng;
use std::collections::BTreeMap;
use std::sync::Arc;
use zeroize::Zeroizing;

const DEVICE_KEYS: &str = "device-keys";
const GROUP_SECRETS: &str = "group-secrets";
const RECEIVE_EPOCHS: &str = "receive-epochs";
const BOOK: &str = "book";
const ANNOUNCEMENTS: &str = "announcements";
const REPLAYS: &str = "replays";

/// How many announcements are kept for one device (`docs/protocol.md` §3.2).
const KEPT_EPOCHS: usize = 9;
/// How many announcements of devices that the book does not list yet are kept aside.
const MAX_ASIDE: usize = 256;
/// How many entries that carry a group secret are kept while they wait for others.
const MAX_EARLY: usize = 64;

/// The keys of a device, before it has a network: they are needed to pair it.
///
/// # Errors
/// If the storage fails.
pub fn device_keys(storage: &Storage) -> Result<DeviceKeys> {
    if let Some(stored) = storage.secrets().get(DEVICE_KEYS)? {
        let (identity, rest) = stored.split_first_chunk::<32>().ok_or(Error::Damaged)?;
        let (local, wrap) = rest.split_first_chunk::<32>().ok_or(Error::Damaged)?;
        let wrap = Zeroizing::new(wrap.try_into().map_err(|_| Error::Damaged)?);
        return Ok(DeviceKeys::from_secrets(identity, Zeroizing::new(*local), wrap));
    }
    let keys = DeviceKeys::generate(&mut rng::system_rng()?);
    let mut stored = Zeroizing::new(Vec::with_capacity(96));
    stored.extend_from_slice(keys.identity().to_seed().as_slice());
    stored.extend_from_slice(keys.local().as_slice());
    stored.extend_from_slice(keys.wrap().as_slice());
    storage.secrets().set(DEVICE_KEYS, &stored)?;
    Ok(keys)
}

/// Erases the keys and the network of this device. It can then join another network, as a new device.
///
/// # Errors
/// If the storage fails.
pub fn erase(storage: &Storage) -> Result<()> {
    // Without the book, nothing is used anymore, even if this stops half-way.
    storage.remove(BOOK)?;
    let epochs = storage.read(RECEIVE_EPOCHS).ok().flatten().and_then(|stored| {
        let mut reader = Reader::new(&stored);
        (0..reader.array().ok()?).map(|_| reader.uint().ok()).collect::<Option<Vec<u64>>>()
    });
    for epoch in epochs.unwrap_or_default() {
        storage.secrets().delete(&receive_key_name(epoch))?;
    }
    storage.secrets().delete(GROUP_SECRETS)?;
    storage.secrets().delete(DEVICE_KEYS)
}

/// A device in its network.
#[derive(Debug)]
pub struct Membership {
    storage: Storage,
    keys: Arc<DeviceKeys>,
    book: Book,
    secrets: GroupSecrets,
    receive_keys: Vec<ReceiveKey>,
    announcements: BTreeMap<(DeviceId, u64), Announcement>,
    replays: ReplayGuard,
    /// Entries that carry a group secret, received before the entries they follow. These may be sealed with that very
    /// secret, so it must be usable at once. It is not stored.
    early: Vec<Entry>,
}

impl Membership {
    /// Joins a network: one just created, or the one of a pairing.
    ///
    /// # Errors
    /// If the storage fails, or if the device is not in the book.
    pub fn join(storage: Storage, book: Book, secrets: GroupSecrets, now: u64) -> Result<Self> {
        let keys = Arc::new(device_keys(&storage)?);
        book.active_device(keys.device_id())?;
        let mut membership = Self {
            storage,
            keys,
            book,
            secrets,
            receive_keys: Vec::new(),
            announcements: BTreeMap::new(),
            replays: ReplayGuard::new(),
            early: Vec::new(),
        };
        membership.save_replays()?;
        membership.save_announcements()?;
        membership.save_secrets()?;
        membership.renew_receive_keys(now)?;
        // Last: `load` only finds a network once everything else is there.
        membership.save_book()?;
        Ok(membership)
    }

    /// Restores what was stored, or gives the storage back if the device has no network yet.
    ///
    /// # Errors
    /// If the storage fails or is damaged.
    pub fn load(storage: Storage) -> Result<std::result::Result<Self, Storage>> {
        let Some(book) = storage.read(BOOK)? else {
            return Ok(Err(storage));
        };
        let mut reader = Reader::new(&book);
        let mut entries = Vec::new();
        for _ in 0..reader.array()? {
            entries.push(Entry::decode(reader.bytes()?)?);
        }
        let book = Book::from_entries(&entries)?;
        let keys = Arc::new(device_keys(&storage)?);
        let secrets = load_secrets(&storage)?;
        let receive_keys = load_receive_keys(&storage)?;
        let stored = storage.read(ANNOUNCEMENTS)?.ok_or(Error::Damaged)?;
        let mut reader = Reader::new(&stored);
        let mut announcements = BTreeMap::new();
        for _ in 0..reader.array()? {
            let announcement = Announcement::decode(reader.bytes()?)?;
            announcements.insert((announcement.device_id(), announcement.epoch()), announcement);
        }
        let replays = ReplayGuard::decode(&storage.read(REPLAYS)?.ok_or(Error::Damaged)?)?;
        Ok(Ok(Self { storage, keys, book, secrets, receive_keys, announcements, replays, early: Vec::new() }))
    }

    /// Where everything is stored.
    #[must_use]
    pub fn storage(&self) -> &Storage {
        &self.storage
    }

    /// The keys of this device.
    #[must_use]
    pub fn keys(&self) -> &Arc<DeviceKeys> {
        &self.keys
    }

    /// The device book.
    #[must_use]
    pub fn book(&self) -> &Book {
        &self.book
    }

    /// The group secrets this device knows.
    #[must_use]
    pub fn secrets(&self) -> &GroupSecrets {
        &self.secrets
    }

    /// The receive keys that are not destroyed yet.
    #[must_use]
    pub fn receive_keys(&self) -> &[ReceiveKey] {
        &self.receive_keys
    }

    /// The items already accepted.
    #[must_use]
    pub fn replays(&self) -> &ReplayGuard {
        &self.replays
    }

    /// Changes the book and stores the result. Nothing changes if `change` or the storage fails.
    ///
    /// # Errors
    /// If `change` or the storage fails.
    pub fn change_book<T>(
        &mut self,
        change: impl FnOnce(&DeviceKeys, &mut Book, &mut GroupSecrets) -> Result<T>,
    ) -> Result<T> {
        let mut book = self.book.clone();
        let mut secrets = self.secrets.clone();
        let result = change(&self.keys, &mut book, &mut secrets)?;
        secrets.learn(&book, &self.keys);
        let old_secrets = std::mem::replace(&mut self.secrets, secrets);
        let old_book = std::mem::replace(&mut self.book, book);
        // The secrets first: a book whose secret is lost could not be synchronised anymore.
        if let Err(error) = self.save_secrets().and_then(|()| self.save_book()) {
            self.secrets = old_secrets;
            self.book = old_book;
            return Err(error);
        }
        self.sort_announcements();
        // The change is stored. The announcements are asked for again at each connection.
        let _ = self.save_announcements();
        Ok(result)
    }

    /// Adds entries received from elsewhere, and tells whether the book changed. Those that are not valid are left out.
    ///
    /// # Errors
    /// If the storage fails.
    pub fn receive_entries(&mut self, entries: Vec<Entry>) -> Result<bool> {
        let before = self.book.entries().len();
        if entries.iter().all(|entry| self.book.entry(entry.id()).is_some()) {
            return Ok(false);
        }
        self.early.extend(entries.iter().filter(|entry| entry.travels_in_clear()).cloned());
        self.change_book(|_, book, _| {
            // The valid entries were added even if there is an error.
            let _ = book.insert_all(entries);
            Ok(())
        })?;
        self.early.retain(|entry| self.book.entry(entry.id()).is_none());
        self.early.drain(..self.early.len().saturating_sub(MAX_EARLY));
        Ok(self.book.entries().len() != before)
    }

    /// The secrets to read entries with, including those whose own entry is not in the book yet. Anyone can claim to give
    /// one, but it only opens entries, which are verified like all the others.
    pub(crate) fn reading_secrets(&self) -> GroupSecrets {
        let mut secrets = self.secrets.clone();
        secrets.learn_from(self.book.network_id(), &self.early, &self.keys);
        secrets
    }

    /// Opens sealed entries. The device may not know the secret of some of them yet: they are left out.
    pub fn open_entries<'a>(&self, sealed: impl IntoIterator<Item = &'a [u8]>) -> Vec<Entry> {
        let network = self.book.network_id();
        let secrets = self.reading_secrets();
        sealed.into_iter().filter_map(|bytes| secrets.open_entry(network, bytes).ok()).collect()
    }

    /// Creates the receive keys of today and tomorrow if they do not exist, and destroys the expired ones. Returns
    /// whether something changed: the keys must then be announced.
    ///
    /// # Errors
    /// If the storage fails.
    pub fn renew_receive_keys(&mut self, now: u64) -> Result<bool> {
        let is_expired = |key: &ReceiveKey| now > key.not_after();
        let today = epoch_at(now);
        let is_missing = |epoch: &u64| !self.receive_keys.iter().any(|key| key.epoch() == *epoch);
        let missing: Vec<u64> = [today, today.saturating_add(1)].into_iter().filter(is_missing).collect();
        if missing.is_empty() && !self.receive_keys.iter().any(is_expired) {
            return Ok(false);
        }

        // The list names every key before it is created and until it is erased, so that a crash forgets none.
        let known = self.receive_keys.iter().map(ReceiveKey::epoch);
        self.save_epochs(&known.chain(missing.iter().copied()).collect::<Vec<_>>())?;
        let retention = self.book.state().retention_hours();
        for epoch in missing {
            let key = ReceiveKey::generate(&mut rng::system_rng()?, epoch, expiry(epoch, retention));
            let mut stored = Zeroizing::new(key.not_after().to_be_bytes().to_vec());
            stored.extend_from_slice(key.secret().as_slice());
            self.storage.secrets().set(&receive_key_name(epoch), &stored)?;
            self.receive_keys.push(key);
        }
        for key in self.receive_keys.iter().filter(|key| is_expired(key)) {
            self.storage.secrets().delete(&receive_key_name(key.epoch()))?;
        }
        self.receive_keys.retain(|key| !is_expired(key));
        self.save_epochs(&self.receive_keys.iter().map(ReceiveKey::epoch).collect::<Vec<_>>())?;
        Ok(true)
    }

    fn save_epochs(&self, epochs: &[u64]) -> Result<()> {
        let mut writer = Writer::new();
        writer.array(epochs.len());
        for epoch in epochs {
            writer.uint(*epoch);
        }
        self.storage.write(RECEIVE_EPOCHS, &writer.into_bytes())
    }

    /// The announcements of the receive keys of this device.
    ///
    /// # Errors
    /// If a key is unusable.
    pub fn own_announcements(&self) -> Result<Vec<Announcement>> {
        let network = self.book.network_id();
        let mut keys: Vec<&ReceiveKey> = self.receive_keys.iter().collect();
        keys.sort_by_key(|key| std::cmp::Reverse(key.epoch()));
        keys.truncate(KEPT_EPOCHS);
        keys.into_iter().map(|key| Ok(key.announce(self.keys.identity(), network)?)).collect()
    }

    /// Keeps the announcements of other devices.
    ///
    /// # Errors
    /// If the storage fails.
    pub fn receive_announcements(&mut self, announcements: Vec<Announcement>) -> Result<()> {
        let before = self.announcements.clone();
        for announcement in announcements {
            let device = announcement.device_id();
            let is_known = self.book.active_device(device).is_ok();
            if device != self.keys.device_id() && (!is_known || announcement.verify(&self.book).is_ok()) {
                self.announcements.insert((device, announcement.epoch()), announcement);
            }
        }
        self.sort_announcements();
        if self.announcements == before { Ok(()) } else { self.save_announcements() }
    }

    /// The key to use now for each of these devices, and those that have none.
    #[must_use]
    pub fn recipients(&self, devices: &[DeviceId], now: u64) -> (Vec<RecipientKey>, Vec<DeviceId>) {
        let mut found = Vec::new();
        let mut missing = Vec::new();
        for device in devices {
            let keys: Vec<RecipientKey> = self
                .announcements
                .range((*device, 0)..=(*device, u64::MAX))
                .filter_map(|(_, announcement)| announcement.verify(&self.book).ok())
                .collect();
            match RecipientKey::choose(*device, &keys, now) {
                Some(key) => found.push(key),
                None => missing.push(*device),
            }
        }
        (found, missing)
    }

    /// Changes the list of accepted items and stores it. It MUST be stored before the content of an item is used.
    ///
    /// # Errors
    /// If `change` or the storage fails.
    pub fn accept<T>(&mut self, change: impl FnOnce(&Book, &mut ReplayGuard, &Storage) -> Result<T>) -> Result<T> {
        // If anything fails, the item comes again and must still be accepted.
        let mut replays = self.replays.clone();
        let result = change(&self.book, &mut replays, &self.storage)?;
        self.storage.write(REPLAYS, &replays.encode())?;
        self.replays = replays;
        Ok(result)
    }

    /// Forgets the announcements that do not verify, are too old or too many.
    fn sort_announcements(&mut self) {
        let mut aside = 0;
        let mut per_device: BTreeMap<DeviceId, usize> = BTreeMap::new();
        let mut kept = BTreeMap::new();
        // The most recent epochs of each device come first.
        while let Some(((device, epoch), announcement)) = self.announcements.pop_last() {
            let count = per_device.entry(device).or_default();
            let is_active = self.book.active_device(device).is_ok();
            let is_kept = if is_active { announcement.verify(&self.book).is_ok() } else { aside < MAX_ASIDE };
            if is_kept && *count < KEPT_EPOCHS && !self.book.state().is_removed(device) {
                *count += 1;
                aside += usize::from(!is_active);
                kept.insert((device, epoch), announcement);
            }
        }
        self.announcements = kept;
    }

    fn save_book(&self) -> Result<()> {
        let mut writer = Writer::new();
        writer.array(self.book.entries().len());
        for entry in self.book.entries() {
            writer.bytes(entry.encoded());
        }
        self.storage.write(BOOK, &writer.into_bytes())
    }

    fn save_secrets(&self) -> Result<()> {
        let mut stored = Zeroizing::new(Vec::new());
        for (entry, secret) in self.secrets.iter() {
            stored.extend_from_slice(entry.as_bytes());
            stored.extend_from_slice(secret.as_bytes().as_slice());
        }
        self.storage.secrets().set(GROUP_SECRETS, &stored)
    }

    fn save_announcements(&self) -> Result<()> {
        let mut writer = Writer::new();
        writer.array(self.announcements.len());
        for announcement in self.announcements.values() {
            writer.bytes(&announcement.encode());
        }
        self.storage.write(ANNOUNCEMENTS, &writer.into_bytes())
    }

    fn save_replays(&self) -> Result<()> {
        self.storage.write(REPLAYS, &self.replays.encode())
    }
}

fn receive_key_name(epoch: u64) -> String {
    format!("receive-key-{epoch}")
}

fn load_secrets(storage: &Storage) -> Result<GroupSecrets> {
    let stored = storage.secrets().get(GROUP_SECRETS)?.ok_or(Error::Damaged)?;
    let mut secrets = GroupSecrets::new();
    let mut rest = stored.as_slice();
    while !rest.is_empty() {
        let (entry, after) = rest.split_first_chunk::<32>().ok_or(Error::Damaged)?;
        let (secret, after) = after.split_first_chunk::<32>().ok_or(Error::Damaged)?;
        secrets.insert(EntryId(*entry), GroupSecret::from_bytes(Zeroizing::new(*secret)));
        rest = after;
    }
    Ok(secrets)
}

fn load_receive_keys(storage: &Storage) -> Result<Vec<ReceiveKey>> {
    let stored = storage.read(RECEIVE_EPOCHS)?.ok_or(Error::Damaged)?;
    let mut reader = Reader::new(&stored);
    let mut keys = Vec::new();
    for _ in 0..reader.array()? {
        let epoch = reader.uint()?;
        // A key may be missing after a crash while it was being destroyed.
        if let Some(stored) = storage.secrets().get(&receive_key_name(epoch))? {
            let (not_after, secret) = stored.split_first_chunk::<8>().ok_or(Error::Damaged)?;
            let secret: [u8; 32] = secret.try_into().map_err(|_| Error::Damaged)?;
            keys.push(ReceiveKey::from_secret(epoch, u64::from_be_bytes(*not_after), Zeroizing::new(secret)));
        }
    }
    Ok(keys)
}

/// When the receive keys must be renewed next: at the start of the next epoch.
#[must_use]
pub fn next_renewal(now: u64) -> u64 {
    epoch_at(now).saturating_add(1).saturating_mul(EPOCH_MS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::testing::MemorySecrets;
    use navette_core::book::{Operation, Signer};
    use navette_core::device::DeviceKind;
    use std::path::Path;

    const NOW: u64 = 1_000 * EPOCH_MS + 5;

    fn storage(secrets: &MemorySecrets, directory: &Path) -> Storage {
        Storage::open(Box::new(secrets.clone()), directory.to_owned()).unwrap()
    }

    fn create(secrets: &MemorySecrets, directory: &Path) -> Membership {
        let storage = storage(secrets, directory);
        let keys = device_keys(&storage).unwrap();
        let record = keys.record(DeviceKind::Laptop, "Laptop").unwrap();
        let (book, group) = Book::create(&mut rng::system_rng().unwrap(), &keys, record, None, NOW).unwrap();
        Membership::join(storage, book, group, NOW).unwrap()
    }

    #[test]
    fn everything_survives_a_restart() {
        let (secrets, directory) = (MemorySecrets::default(), tempfile::tempdir().unwrap());
        assert!(Membership::load(storage(&secrets, directory.path())).unwrap().is_err());
        let created = create(&secrets, directory.path());
        let loaded = Membership::load(storage(&secrets, directory.path())).unwrap().unwrap();
        assert_eq!(loaded.keys().device_id(), created.keys().device_id());
        assert_eq!(loaded.book().head(), created.book().head());
        assert_eq!(loaded.own_announcements().unwrap(), created.own_announcements().unwrap());
        assert!(loaded.secrets().current(loaded.book().state()).is_some());
    }

    #[test]
    fn expired_receive_keys_are_destroyed() {
        let (secrets, directory) = (MemorySecrets::default(), tempfile::tempdir().unwrap());
        let mut device = create(&secrets, directory.path());
        assert!(!device.renew_receive_keys(NOW).unwrap());
        assert!(device.renew_receive_keys(NOW + EPOCH_MS).unwrap());
        assert_eq!(device.receive_keys().len(), 3);
        assert!(device.renew_receive_keys(NOW + 10 * EPOCH_MS).unwrap());
        let epochs: Vec<u64> = device.receive_keys().iter().map(ReceiveKey::epoch).collect();
        assert_eq!(epochs, [1_010, 1_011]);
        let names: Vec<String> = secrets.0.lock().unwrap().keys().cloned().collect();
        assert!(!names.contains(&receive_key_name(1_000)) && names.contains(&receive_key_name(1_010)));
        let loaded = Membership::load(storage(&secrets, directory.path())).unwrap().unwrap();
        assert_eq!(loaded.receive_keys().len(), 2);
    }

    #[test]
    fn announcements_wait_for_the_device_to_be_known() {
        let (secrets, directory) = (MemorySecrets::default(), tempfile::tempdir().unwrap());
        let mut device = create(&secrets, directory.path());
        let mut rng = rng::system_rng().unwrap();
        let other = DeviceKeys::generate(&mut rng);
        let key = ReceiveKey::generate(&mut rng, epoch_at(NOW), expiry(epoch_at(NOW), 24));
        let announcement = key.announce(other.identity(), device.book().network_id()).unwrap();
        device.receive_announcements(vec![announcement]).unwrap();
        assert_eq!(device.recipients(&[other.device_id()], NOW).1, [other.device_id()]);

        let record = other.record(DeviceKind::Phone, "Phone").unwrap();
        device
            .change_book(|keys, book, _| Ok(book.append(Signer::Device(keys), Operation::Add(record), NOW)?))
            .unwrap();
        assert_eq!(device.recipients(&[other.device_id()], NOW).0.len(), 1);
        device
            .change_book(|keys, book, _| {
                Ok(book.append(Signer::Device(keys), Operation::Remove(other.device_id()), NOW)?)
            })
            .unwrap();
        assert_eq!(device.recipients(&[other.device_id()], NOW).0.len(), 0);
        let loaded = Membership::load(storage(&secrets, directory.path())).unwrap().unwrap();
        assert!(loaded.announcements.is_empty());
    }
}
