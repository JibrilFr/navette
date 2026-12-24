//! What the screens show.

use super::{Inner, Transfer, hex};
use crate::Error;
use crate::engine::Engine;
use crate::relay::{Link, RelayError};
use crate::storage::Storage;
use navette_core::Error as CoreError;
use navette_core::cbor::{Reader, Writer};
use navette_core::device::DeviceKind;
use navette_core::id::DeviceId;
use std::collections::BTreeMap;

/// Everything to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// The network of this device, if it has one.
    pub network: Option<Network>,
    /// The device being added, or the network being joined.
    pub pairing: Pairing,
    /// The large files on their way.
    pub transfers: Vec<Transfer>,
}

/// A network, seen from this device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    /// The connection to the relay.
    pub link: LinkState,
    /// The address of the relay, if there is one.
    pub relay: Option<String>,
    /// The devices, this one first, then by name.
    pub devices: Vec<Device>,
    /// What needs the attention of the person.
    pub problems: Vec<Problem>,
}

/// The connection to the relay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    /// The network has no relay: it only works on the local network.
    Local,
    /// It is being opened.
    Connecting,
    /// Everything works.
    Connected,
    /// It failed, and will be tried again.
    Waiting(Failure),
}

/// A device of the network.
#[expect(clippy::struct_excessive_bools, reason = "each one is a separate fact, shown apart")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// Its identifier.
    pub id: String,
    /// Its name. It is empty when the name is not known yet.
    pub name: String,
    /// What it is.
    pub kind: DeviceKind,
    /// It is this device.
    pub is_this: bool,
    /// It is connected now.
    pub is_connected: bool,
    /// When it was last connected at the same time as this one, in milliseconds since 1970.
    pub last_seen: Option<u64>,
    /// What is copied here goes to it.
    pub receives_copies: bool,
    /// What is copied on it comes here.
    pub sends_copies: bool,
}

/// What needs the attention of the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Devices removed each other: the recovery words settle it.
    Conflict,
    /// This device was removed from the network.
    Removed,
    /// The relay does not accept this device anymore: it may have been removed, or the relay may have been set up again.
    Refused,
    /// The recovery key of the relay is not the one of the network.
    WrongRecoveryKey,
    /// The relay has no more room.
    RelayFull,
    /// Another device uses a more recent version.
    NeedsUpdate,
    /// The disk is full, or the storage does not work.
    Storage,
}

/// The device being added, or the network being joined.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum Pairing {
    /// Nothing is in progress.
    #[default]
    None,
    /// Connecting to the relay or to the other device.
    Opening,
    /// Show this link as a QR code. It changes from time to time.
    Showing {
        /// What the QR code contains.
        link: String,
    },
    /// Show this code, that a person types on the other device.
    ShowingCode {
        /// The code.
        code: String,
    },
    /// The person must check that both screens show these icons.
    Comparing {
        /// Their positions in [`navette_core::icons::ICONS`].
        icons: Vec<u8>,
    },
    /// The person confirmed here: the other device is not ready yet.
    Finishing,
    /// The device was added, or the network was joined.
    Done,
    /// It did not work.
    Failed(Failure),
}

impl std::fmt::Debug for Pairing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::None => "None",
            Self::Opening => "Opening",
            Self::Showing { .. } => "Showing(<redacted>)",
            Self::ShowingCode { .. } => "ShowingCode(<redacted>)",
            Self::Comparing { .. } => "Comparing(<redacted>)",
            Self::Finishing => "Finishing",
            Self::Done => "Done",
            Self::Failed(failure) => return write!(f, "Failed({failure:?})"),
        })
    }
}

/// Why something did not work, in terms that a person can act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Failure {
    /// There is no Internet connection, or no relay at this address.
    #[error("the relay cannot be reached")]
    Unreachable,
    /// The other device cannot be reached on the local network, or this device is not on one.
    #[error("the other device cannot be reached on the local network")]
    NoLocalNetwork,
    /// The address is that of something else.
    #[error("this is not a relay")]
    NotARelay,
    /// The address is not valid.
    #[error("the address is not valid")]
    InvalidAddress,
    /// The relay was deployed without a setup code.
    #[error("the relay has no setup code")]
    NoSetupCode,
    /// The relay does not serve any network yet.
    #[error("the relay is not set up")]
    NotSetUp,
    /// The setup code is wrong, or the relay serves another network.
    #[error("the relay refused")]
    Refused,
    /// This device was removed.
    #[error("this device was removed")]
    Removed,
    /// The relay cannot be used for a moment.
    #[error("the relay is busy")]
    Busy,
    /// The other device refused, or left.
    #[error("the other device left")]
    OtherDeviceLeft,
    /// The code of the other device is not valid.
    #[error("the code is not valid")]
    InvalidCode,
    /// It took too long.
    #[error("the code has expired")]
    ExpiredCode,
    /// No device shows this code around, nor at the relay.
    #[error("no device shows this code")]
    CodeNotFound,
    /// The recovery words are not right.
    #[error("the words are not right")]
    InvalidWords,
    /// A name must have 1 to 64 characters.
    #[error("the name is not valid")]
    InvalidName,
    /// The content is too large for the relay.
    #[error("the content is too large")]
    TooLarge,
    /// Too many items are waiting.
    #[error("too many items are waiting")]
    TooManyItems,
    /// No device can receive it.
    #[error("no device can receive it")]
    NoRecipient,
    /// This device has no network.
    #[error("there is no network")]
    NoNetwork,
    /// It is not there anymore.
    #[error("it does not exist")]
    NotFound,
    /// This device may not do it now.
    #[error("it is not allowed")]
    NotAllowed,
    /// The disk is full, or the storage does not work.
    #[error("the storage failed")]
    Storage,
    /// The person stopped it.
    #[error("it was cancelled")]
    Cancelled,
    /// Cloudflare does not know this key, or it was deleted.
    #[error("the key of Cloudflare is not valid")]
    InvalidKey,
    /// The key of Cloudflare does not have the permissions that are needed.
    #[error("the key of Cloudflare cannot do that")]
    KeyRights,
    /// The key of Cloudflare opens several accounts: which one to use is not known.
    #[error("the key of Cloudflare has several accounts")]
    SeveralAccounts,
    /// The relay is not in the account of this key.
    #[error("the relay is not in this account")]
    OtherAccount,
    /// What was downloaded is not what was published.
    #[error("the download is damaged")]
    Damaged,
    /// Something that should not happen.
    #[error("something unexpected happened")]
    Unexpected,
}

impl From<RelayError> for Failure {
    fn from(error: RelayError) -> Self {
        match error {
            RelayError::Unreachable => Self::Unreachable,
            RelayError::NotARelay => Self::NotARelay,
            RelayError::NoSetupCode => Self::NoSetupCode,
            RelayError::NotSetUp => Self::NotSetUp,
            RelayError::Refused => Self::Refused,
            RelayError::Revoked => Self::Removed,
            RelayError::Busy | RelayError::OutOfService | RelayError::Replaced => Self::Busy,
            RelayError::PeerLeft => Self::OtherDeviceLeft,
            RelayError::NobodyThere => Self::CodeNotFound,
            RelayError::Unexpected => Self::Unexpected,
        }
    }
}

impl From<CoreError> for Failure {
    fn from(error: CoreError) -> Self {
        match error {
            CoreError::InvalidRelay => Self::InvalidAddress,
            CoreError::InvalidWords => Self::InvalidWords,
            CoreError::InvalidInvitation | CoreError::Handshake => Self::InvalidCode,
            CoreError::TooOld => Self::ExpiredCode,
            CoreError::TooLarge => Self::TooLarge,
            CoreError::NoReceiveKey | CoreError::InvalidRecipients => Self::NoRecipient,
            CoreError::NotAllowed | CoreError::NotActive | CoreError::Frozen => Self::NotAllowed,
            CoreError::Io(_) => Self::Storage,
            _ => Self::Unexpected,
        }
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        match error {
            Error::Core(error) => error.into(),
            Error::Relay(error) => error.into(),
            Error::TooManyItems => Self::TooManyItems,
            Error::Io(_) | Error::ProtectedStorage(_) | Error::Damaged => Self::Storage,
        }
    }
}

impl From<Link> for LinkState {
    fn from(link: Link) -> Self {
        match link {
            Link::NoRelay => Self::Local,
            Link::Connecting => Self::Connecting,
            Link::Connected => Self::Connected,
            Link::Waiting(error) => Self::Waiting(error.into()),
        }
    }
}

const SEEN: &str = "seen";

/// When the other devices were last connected.
#[derive(Debug, Default)]
pub(super) struct Seen {
    times: BTreeMap<DeviceId, u64>,
    pub(super) connected: Vec<DeviceId>,
}

impl Seen {
    /// What cannot be read is forgotten: it only helps the person.
    pub(super) fn load(storage: &Storage) -> Self {
        let times = storage.read(SEEN).ok().flatten().and_then(|stored| Self::decode(&stored).ok());
        Self { times: times.unwrap_or_default(), connected: Vec::new() }
    }

    fn decode(stored: &[u8]) -> crate::Result<BTreeMap<DeviceId, u64>> {
        let mut reader = Reader::new(stored);
        let mut times = BTreeMap::new();
        for _ in 0..reader.array()? {
            reader.array_of(2)?;
            times.insert(DeviceId(reader.fixed()?), reader.uint()?);
        }
        Ok(times)
    }

    /// Records the devices that are connected now, and when the others left.
    pub(super) fn update(&mut self, storage: &Storage, connected: Vec<DeviceId>, now: u64) {
        let left: Vec<DeviceId> = self.connected.iter().copied().filter(|device| !connected.contains(device)).collect();
        self.connected = connected;
        if left.is_empty() {
            return;
        }
        self.times.extend(left.into_iter().map(|device| (device, now)));
        let mut writer = Writer::new();
        writer.array(self.times.len());
        for (device, time) in &self.times {
            writer.array(2).bytes(device.as_bytes()).uint(*time);
        }
        let _ = storage.write(SEEN, &writer.into_bytes());
    }
}

impl Inner {
    /// Reads again what the engine knows.
    pub(super) fn refresh(&self, engine: &Engine) {
        let now = self.now();
        let membership = engine.membership();
        let (state, own) = (membership.book().state(), membership.keys().device_id());
        let mut shared = self.shared();
        shared.seen.update(&self.storage, engine.connected_devices(), now);
        let mut devices: Vec<Device> = state
            .active()
            .map(|device| {
                let id = device.device_id();
                Device {
                    id: hex(id.as_bytes()),
                    name: device.name().unwrap_or_default().to_owned(),
                    kind: device.kind(),
                    is_this: id == own,
                    is_connected: id == own || shared.seen.connected.contains(&id),
                    last_seen: shared.seen.times.get(&id).copied(),
                    receives_copies: state.shares_clipboard(own, id),
                    sends_copies: state.shares_clipboard(id, own),
                }
            })
            .collect();
        devices.sort_by_cached_key(|device| (!device.is_this, device.name.to_lowercase(), device.id.clone()));

        let old = shared.state.network.take();
        let (link, mut problems) = old.map_or((LinkState::Connecting, Vec::new()), |old| (old.link, old.problems));
        let is_removed = state.is_removed(own);
        let found = [
            (Problem::Conflict, state.is_frozen() || state.conflicts().len() > 0),
            (Problem::Removed, is_removed),
            (Problem::NeedsUpdate, state.needs_update()),
        ];
        if is_removed {
            // The relay may have said it first.
            problems.retain(|problem| *problem != Problem::Refused);
        }
        for (problem, is_there) in found {
            problems.retain(|other| *other != problem);
            if is_there {
                problems.push(problem);
            }
        }
        let link = if engine.relay().is_some() { link } else { LinkState::Local };
        let relay = engine.relay().map(|relay| relay.as_str().to_owned());
        shared.state.network = Some(Network { link, relay, devices, problems });
        drop(shared);
        self.config.platform.changed();
    }

    /// Changes the network shown, if there is one.
    pub(super) fn update_network(&self, change: impl FnOnce(&mut Network)) {
        if let Some(network) = &mut self.shared().state.network {
            change(network);
        }
        self.config.platform.changed();
    }

    pub(super) fn add_problem(&self, problem: Problem) {
        self.update_network(|network| {
            if !network.problems.contains(&problem) {
                network.problems.push(problem);
            }
        });
    }

    /// Shows how a pairing goes on, unless it was closed meanwhile.
    pub(super) fn turn_pairing(&self, turn: u64, pairing: Pairing) {
        let mut shared = self.shared();
        if shared.pairing_turn == turn {
            shared.state.pairing = pairing;
            drop(shared);
            self.config.platform.changed();
        }
    }

    pub(super) fn set_pairing(&self, pairing: Pairing) {
        self.shared().state.pairing = pairing;
        self.config.platform.changed();
    }
}
