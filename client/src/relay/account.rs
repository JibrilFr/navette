//! Setting up a relay, and taking it back with the recovery words (`docs/protocol.md` §8.2 and §12).

use super::{Connector, RelayError, Socket};
use crate::Result;
use navette_core::Error as CoreError;
use navette_core::book::{Book, Entry, GroupSecrets, Operation, Relay, Restart};
use navette_core::device::{DeviceKeys, DeviceRecord};
use navette_core::id::{DeviceId, EntryId, NetworkId};
use navette_core::recovery::RecoveryKeys;
use navette_core::relay_frame::{self, Challenge, FromRelay, Recovered};
use navette_core::relay_url::RelayUrl;
use navette_core::rng;

/// Claims a relay that was just deployed, for the network of this book. The same call can be repeated if its answer was
/// lost.
///
/// # Errors
/// If the relay cannot be reached, or refuses: the code is wrong, or it already serves a network.
pub async fn set_up(connector: &Connector, relay: &RelayUrl, code: &str, keys: &DeviceKeys, book: &Book) -> Result<()> {
    let recovery = book.state().recovery().ok_or(CoreError::NotAllowed)?;
    let mut socket = connector.open(relay, "setup").await?;
    let challenge = challenge(&mut socket).await?;
    let frame = relay_frame::set_up(relay, &challenge, code, book.network_id(), &recovery.keys.sign, keys).to_vec();
    socket.send(frame).await?;
    welcome(&mut socket).await?;
    socket.close().await;
    Ok(())
}

async fn challenge(socket: &mut Socket) -> Result<Challenge> {
    match FromRelay::decode(&socket.receive().await?)? {
        FromRelay::Challenge(challenge) => Ok(challenge),
        _ => Err(RelayError::Unexpected.into()),
    }
}

async fn welcome(socket: &mut Socket) -> Result<()> {
    match FromRelay::decode(&socket.receive().await?)? {
        FromRelay::Welcome { .. } => Ok(()),
        _ => Err(RelayError::Unexpected.into()),
    }
}

/// A recovery in progress. The relay waits for a few minutes, while the person chooses.
pub struct Recovery {
    socket: Socket,
    relay: RelayUrl,
    challenge: Challenge,
    network: NetworkId,
    book: Book,
    secrets: GroupSecrets,
    /// How many stored entries could not be read.
    unreadable: usize,
}

impl std::fmt::Debug for Recovery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recovery").field("network", &self.network).finish_non_exhaustive()
    }
}

impl Recovery {
    /// Starts on a device of the network, that has the book.
    ///
    /// # Errors
    /// If the relay cannot be reached, or serves another network.
    pub async fn with_book(connector: &Connector, relay: &RelayUrl, book: Book, secrets: GroupSecrets) -> Result<Self> {
        let mut socket = connector.open(relay, "recover").await?;
        let challenge = challenge(&mut socket).await?;
        let (_, network) = challenge.recovery().ok_or(RelayError::Unexpected)?;
        if network != book.network_id() {
            return Err(RelayError::Refused.into());
        }
        Ok(Self { socket, relay: relay.clone(), challenge, network, book, secrets, unreadable: 0 })
    }

    /// Starts on a device that knows nothing: the relay gives the book.
    ///
    /// # Errors
    /// If the relay cannot be reached, if the words are wrong, or if what the relay holds is not their network.
    pub async fn from_words(connector: &Connector, relay: &RelayUrl, words: &RecoveryKeys) -> Result<Self> {
        let mut socket = connector.open(relay, "recover").await?;
        let challenge = challenge(&mut socket).await?;
        let (_, network) = challenge.recovery().ok_or(RelayError::Unexpected)?;
        socket.send(relay_frame::recover_read(relay, &challenge, words)?).await?;
        let mut stored = Vec::new();
        loop {
            let FromRelay::Entries { entries, is_last } = FromRelay::decode(&socket.receive().await?)? else {
                return Err(RelayError::Unexpected.into());
            };
            stored.extend(entries);
            if is_last {
                break;
            }
        }
        let (book, secrets, unreadable) = read_book(network, &stored, words)?;
        if book.state().recovery().map(|recovery| recovery.keys) != Some(words.public()) {
            return Err(CoreError::InvalidWords.into());
        }
        Ok(Self { socket, relay: relay.clone(), challenge, network, book, secrets, unreadable })
    }

    /// The devices of the network, according to the relay: it could hide the latest removals. Only keep those that the
    /// person still holds.
    #[must_use]
    pub fn devices(&self) -> Vec<DeviceRecord> {
        self.book.state().active().map(|device| (**device).clone()).collect()
    }

    /// How many entries of the book could not be read: the person should know that something is missing.
    #[must_use]
    pub fn unreadable(&self) -> usize {
        self.unreadable
    }

    /// Restarts the network with this device and those that are kept, on the relay first. Returns the new book, which
    /// must be stored at once. `new_words` replace the current ones.
    ///
    /// # Errors
    /// If the words are wrong, or if the relay refuses or does not answer.
    pub async fn finish(
        mut self,
        words: &RecoveryKeys,
        new_words: Option<&RecoveryKeys>,
        own: DeviceRecord,
        kept: &[DeviceId],
        now: u64,
    ) -> Result<(Book, GroupSecrets)> {
        let mut rng = rng::system_rng()?;
        let device = own.device_id();
        let mut devices = self.devices();
        devices.retain(|other| other.device_id() != device && kept.contains(&other.device_id()));
        devices.push(own);
        let state = self.book.state();
        let relay = Relay { url: self.relay.clone(), retention_hours: state.retention_hours() };
        let restart = Restart { device, devices: &devices, relay: Some(relay), new_recovery: new_words };
        self.book.reset(&mut rng, &mut self.secrets, words, restart, now)?;
        let recovery = self.book.state().recovery().ok_or(CoreError::NotAllowed)?;
        let devices: Vec<_> = self.book.state().active().map(|device| device.identity()).collect();
        let mut entries: Vec<(EntryId, Vec<u8>)> = Vec::new();
        for entry in self.book.entries() {
            let is_clear = entry.travels_in_clear();
            let bytes = if is_clear {
                entry.encoded().to_vec()
            } else {
                self.secrets.seal_entry(&mut rng, &self.book, entry)?
            };
            entries.push((entry.id(), bytes));
        }
        let recovered = Recovered {
            generation: recovery.generation,
            key: recovery.keys.sign,
            devices: &devices,
            entries: &entries,
        };
        let frame = relay_frame::recover(&self.relay, &self.challenge, self.network, recovered, words);
        self.socket.send(frame).await?;
        welcome(&mut self.socket).await?;
        self.socket.close().await;
        Ok((self.book, self.secrets))
    }
}

/// Opens what the relay stores with the recovery words only.
fn read_book(
    network: NetworkId,
    stored: &[(EntryId, Vec<u8>)],
    words: &RecoveryKeys,
) -> Result<(Book, GroupSecrets, usize)> {
    let mut secrets = GroupSecrets::default();
    let mut left: Vec<&(EntryId, Vec<u8>)> = Vec::new();
    let mut entries: Vec<Entry> = Vec::new();
    for version in stored {
        match GroupSecrets::sealed_with(&version.1) {
            Some(_) => left.push(version),
            None => entries.extend(Entry::decode(&version.1).ok().filter(|entry| entry.id() == version.0)),
        }
    }
    loop {
        secrets.recover_from(network, &entries, words);
        let count = left.len();
        left.retain(|(id, bytes)| match secrets.open_entry(network, bytes) {
            Ok(entry) if entry.id() == *id => {
                entries.push(entry);
                false
            }
            _ => true,
        });
        if left.len() == count {
            break;
        }
    }
    let genesis = entries.iter().find_map(|entry| {
        let is_genesis = matches!(entry.operation(), Operation::Genesis(_));
        let book = if is_genesis { Book::open(entry.clone()).ok() } else { None };
        book.filter(|book| book.network_id() == network)
    });
    let mut book = genesis.ok_or(CoreError::InvalidWords)?;
    // Those that follow something unreadable are left out.
    let _ = book.insert_all(entries);
    let mut missing: Vec<EntryId> = stored.iter().map(|(id, _)| *id).filter(|id| book.entry(*id).is_none()).collect();
    missing.sort_unstable();
    missing.dedup();
    Ok((book, secrets, missing.len()))
}
