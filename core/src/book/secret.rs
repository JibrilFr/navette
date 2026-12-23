//! The group secret and what it encrypts (`docs/protocol.md` §3.3, §4.6 and §4.7).

use super::Book;
use super::entry::{Author, Entry};
use super::operation::{SealedGroupSecret, WrappedSecret};
use super::state::State;
use crate::cbor::{Reader, Writer};
use crate::device::{DeviceKeys, DeviceRecord};
use crate::hash::label;
use crate::id::{DeviceId, EntryId, NetworkId};
use crate::recovery::{RecoveryKeys, RecoveryPublicKeys};
use crate::{Error, Result, envelope, rng};
use chacha20poly1305::aead::{Aead as _, KeyInit as _, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use rand_core::CryptoRng;
use sha2::Sha256;
use std::collections::BTreeMap;
use std::fmt;
use zeroize::Zeroizing;

/// A secret that the devices of the network share, replaced whenever one is removed.
#[derive(Clone)]
pub struct GroupSecret(Zeroizing<[u8; 32]>);

impl GroupSecret {
    /// Restores a secret from the platform's protected storage, or from the device that added this one.
    #[must_use]
    pub fn from_bytes(secret: Zeroizing<[u8; 32]>) -> Self {
        Self(secret)
    }

    /// The secret, to be kept in the platform's protected storage or given to a device being added.
    #[must_use]
    pub fn as_bytes(&self) -> &Zeroizing<[u8; 32]> {
        &self.0
    }

    pub(crate) fn generate(rng: &mut impl CryptoRng) -> Self {
        Self(Zeroizing::new(rng::random(rng)))
    }

    fn derive(&self, name: &str, network_id: NetworkId, entry: EntryId) -> Result<Zeroizing<[u8; 32]>> {
        let salt = [network_id.as_bytes(), entry.as_bytes()].concat();
        let mut key = Zeroizing::new([0; 32]);
        Hkdf::<Sha256>::new(Some(&salt), &*self.0).expand(&label(name), &mut *key).map_err(|_| Error::InvalidLength)?;
        Ok(key)
    }
}

impl fmt::Debug for GroupSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GroupSecret(<redacted>)")
    }
}

/// The group secrets a device knows, each with the entry that introduced it.
#[derive(Clone, Debug, Default)]
pub struct GroupSecrets(BTreeMap<EntryId, GroupSecret>);

impl GroupSecrets {
    /// Starts without any secret.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a secret received from another device, or restored from storage.
    pub fn insert(&mut self, entry: EntryId, secret: GroupSecret) {
        self.0.insert(entry, secret);
    }

    /// Every secret, to be stored.
    pub fn iter(&self) -> impl Iterator<Item = (EntryId, &GroupSecret)> {
        self.0.iter().map(|(entry, secret)| (*entry, secret))
    }

    /// The secret in use, if this device knows it.
    #[must_use]
    pub fn current(&self, state: &State) -> Option<(EntryId, &GroupSecret)> {
        let entry = state.group_secret()?;
        self.0.get(&entry).map(|secret| (entry, secret))
    }

    /// Opens the secrets the book has for this device, and returns how many are new.
    pub fn learn(&mut self, book: &Book, keys: &DeviceKeys) -> usize {
        self.learn_from(book.network_id(), book.entries(), keys)
    }

    /// Opens the secrets that entries have for this device, and returns how many are new. The entries are not verified:
    /// a secret only counts once the verified book names its entry.
    pub fn learn_from<'a>(
        &mut self,
        network_id: NetworkId,
        entries: impl IntoIterator<Item = &'a Entry>,
        keys: &DeviceKeys,
    ) -> usize {
        self.open_all(network_id, entries, Author::Device(keys.device_id()), keys.wrap())
    }

    /// Opens the secrets that entries have for the recovery key, and returns how many are new. The entries are not
    /// verified, as above.
    pub fn recover_from<'a>(
        &mut self,
        network_id: NetworkId,
        entries: impl IntoIterator<Item = &'a Entry>,
        keys: &RecoveryKeys,
    ) -> usize {
        self.open_all(network_id, entries, Author::Recovery, &keys.wrap)
    }

    fn open_all<'a>(
        &mut self,
        network_id: NetworkId,
        entries: impl IntoIterator<Item = &'a Entry>,
        recipient: Author,
        key: &[u8; 32],
    ) -> usize {
        let before = self.0.len();
        for entry in entries {
            if !self.0.contains_key(&entry.id())
                && let Some(sealed) = entry.operation().sealed_group_secret()
                && let Some(secret) = open(sealed, entry, network_id, recipient, key)
            {
                self.0.insert(entry.id(), secret);
            }
        }
        self.0.len() - before
    }

    /// Tells which group secret an encrypted entry was encrypted with, without opening it.
    #[must_use]
    pub fn sealed_with(sealed: &[u8]) -> Option<EntryId> {
        let mut reader = Reader::new(sealed);
        let mut map = reader.map().ok()?;
        reader.key(&mut map, 1).ok()?;
        reader.fixed().ok().map(EntryId)
    }

    /// Encrypts an entry of the book with the current group secret, to send it or to store it on the relay.
    ///
    /// # Errors
    /// If this device does not know the current secret, or if it must be replaced first
    /// ([`State::needs_new_group_secret`]).
    pub fn seal_entry(&self, rng: &mut impl CryptoRng, book: &Book, entry: &Entry) -> Result<Vec<u8>> {
        if book.state().needs_new_group_secret() {
            return Err(Error::StaleGroupSecret);
        }
        let (id, secret) = self.current(book.state()).ok_or(Error::NoReceiveKey)?;
        let key = secret.derive("book-key", book.network_id(), id)?;
        let nonce: [u8; 24] = rng::random(rng);
        let ciphertext = XChaCha20Poly1305::new((&*key).into())
            .encrypt(&XNonce::from(nonce), Payload { msg: entry.encoded(), aad: &associated(book.network_id(), id) })
            .map_err(|_| Error::Encryption)?;
        let mut writer = Writer::new();
        writer.map(3).uint(1).bytes(id.as_bytes()).uint(2).bytes(&nonce).uint(3).bytes(&ciphertext);
        Ok(writer.into_bytes())
    }

    /// Decrypts an entry. It still has to be inserted in the book, which verifies it.
    ///
    /// # Errors
    /// If this device does not know the secret, or if the entry was modified.
    pub fn open_entry(&self, network_id: NetworkId, sealed: &[u8]) -> Result<Entry> {
        let mut reader = Reader::new(sealed);
        let mut map = reader.map()?;
        reader.key(&mut map, 1)?;
        let id = EntryId(reader.fixed()?);
        reader.key(&mut map, 2)?;
        let nonce: [u8; 24] = reader.fixed()?;
        reader.key(&mut map, 3)?;
        let ciphertext = reader.bytes()?;
        reader.end(&map)?;
        reader.finish()?;
        let key = self.0.get(&id).ok_or(Error::NoReceiveKey)?.derive("book-key", network_id, id)?;
        let entry = XChaCha20Poly1305::new((&*key).into())
            .decrypt(&XNonce::from(nonce), Payload { msg: ciphertext, aad: &associated(network_id, id) })
            .map_err(|_| Error::Decryption)?;
        Entry::decode(&entry)
    }

    /// The key that hides devices from strangers on the local network, for a given secret (§10).
    ///
    /// # Errors
    /// If this device does not know that secret.
    pub fn discovery_key(&self, network_id: NetworkId, entry: EntryId) -> Result<Zeroizing<[u8; 32]>> {
        self.0.get(&entry).ok_or(Error::NoReceiveKey)?.derive("discovery-key", network_id, entry)
    }
}

fn associated(network_id: NetworkId, entry: EntryId) -> Vec<u8> {
    [network_id.as_bytes(), entry.as_bytes()].concat()
}

/// Binds a wrapped secret to the entry that carries it.
fn wrap_info(network_id: NetworkId, recipient: Author, author: Author, lamport: u64) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.array(4).bytes(network_id.as_bytes());
    recipient.write(&mut writer);
    author.write(&mut writer);
    writer.uint(lamport);
    let mut info = label("group-secret");
    info.extend_from_slice(&writer.into_bytes());
    info
}

/// Seals a secret for devices, and for the recovery key if there is one, inside the entry `(author, lamport)`.
pub(crate) fn seal<'a>(
    rng: &mut impl CryptoRng,
    secret: &GroupSecret,
    (network_id, author, lamport): (NetworkId, Author, u64),
    devices: impl Iterator<Item = &'a DeviceRecord>,
    recovery: Option<RecoveryPublicKeys>,
) -> Result<SealedGroupSecret> {
    let mut wrap = |recipient, key: &[u8; 32]| {
        let info = wrap_info(network_id, recipient, author, lamport);
        let sealed = envelope::seal(rng, key, &info, &[], &*secret.0)?;
        let ciphertext = sealed.ciphertext.try_into().map_err(|_| Error::Encryption)?;
        Ok::<_, Error>(WrappedSecret { encapsulated: sealed.encapsulated, ciphertext })
    };
    let mut wrapped = devices
        .map(|device| Ok((device.device_id(), wrap(Author::Device(device.device_id()), &device.wrap)?)))
        .collect::<Result<Vec<(DeviceId, WrappedSecret)>>>()?;
    wrapped.sort_unstable_by_key(|(device, _)| *device);
    let recovery = recovery.map(|keys| wrap(Author::Recovery, &keys.wrap)).transpose()?;
    Ok(SealedGroupSecret { devices: wrapped, recovery })
}

fn open(
    sealed: &SealedGroupSecret,
    entry: &Entry,
    network_id: NetworkId,
    recipient: Author,
    key: &[u8; 32],
) -> Option<GroupSecret> {
    let wrapped = match recipient {
        Author::Device(device) => sealed.devices.iter().find(|(id, _)| *id == device).map(|(_, wrapped)| wrapped),
        Author::Recovery => sealed.recovery.as_ref(),
    }?;
    let info = wrap_info(network_id, recipient, entry.author(), entry.body.lamport);
    let secret = envelope::open(key, &wrapped.encapsulated, &info, &[], &wrapped.ciphertext).ok()?;
    Some(GroupSecret(Zeroizing::new(secret.as_slice().try_into().ok()?)))
}
