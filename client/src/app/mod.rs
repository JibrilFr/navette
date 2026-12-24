//! What every Navette app does, whatever its screens: it runs the synchronisation, says what to show, and does what the
//! person asks.
//!
//! The functions of [`App`] can wait for the storage or the network: they must not be called from the thread that draws
//! the screen, nor from [`Platform`].

mod account;
mod delivery;
mod history;
mod host;
mod pairing;
mod sending;
mod state;
#[cfg(test)]
mod tests;
mod transfers;

pub use delivery::Delivery;
pub use history::{Exchange, ExchangeContent, ExchangeKind};
pub use sending::{FailedFile, OutgoingFile, SentFiles};
pub use state::{Device, Failure, LinkState, Network, Pairing, Problem, State};
pub use transfers::{Transfer, TransferStage};

use crate::engine::{Clock, Engine};
use crate::membership::Membership;
use crate::relay::{Command, Connector, Recovery, synchronise};
use crate::storage::{SecretStore, Storage};
use history::History;
use navette_core::book::{Book, GroupSecrets, Operation};
use navette_core::id::{DeviceId, ItemId};
pub use navette_core::message::{Message, Notification, Ringing};
use navette_core::recovery::{RecoveryKeys, RecoveryWords};
use navette_core::relay_url::RelayUrl;
use qrcodegen::{QrCode, QrCodeEcc};
pub use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject as _;
use state::Seen;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc as channel};
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use transfers::Preparing;

/// The result of what the person asked.
pub type Result<T> = std::result::Result<T, Failure>;

/// Something copied on another device.
#[derive(Clone, PartialEq, Eq)]
pub struct ReceivedCopy {
    /// The name of the device it comes from.
    pub device: String,
    /// The text or the image.
    pub content: ExchangeContent,
    /// To be erased from the clipboard once pasted, or after two minutes.
    pub one_time: bool,
    /// Its preview must be hidden.
    pub sensitive: bool,
}

/// What another device says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceivedMessage {
    /// The identifier of the device, to answer it.
    pub device_id: String,
    /// Its name.
    pub device: String,
    /// The message.
    pub message: Message,
}

/// A file to save where the person finds it. Then call [`App::file_saved`].
#[derive(Clone, PartialEq, Eq)]
pub struct IncomingFile {
    /// Its identifier.
    pub id: String,
    /// The name of the device it comes from.
    pub device: String,
    /// Its name, already made safe for the platform.
    pub name: String,
    /// Its MIME type, if known.
    pub mime_type: Option<String>,
    /// Where it is now.
    pub path: PathBuf,
}

impl std::fmt::Debug for ReceivedCopy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReceivedCopy(<redacted>)")
    }
}

impl std::fmt::Debug for IncomingFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "IncomingFile({}, <redacted>)", self.id)
    }
}

/// What the platform does for the app. These functions must return quickly, and must not call [`App`].
pub trait Platform: Send + Sync {
    /// The time now.
    fn clock(&self) -> Clock;
    /// Something to show changed: read [`App::state`] again.
    fn changed(&self);
    /// Puts something on the clipboard.
    fn clipboard(&self, copy: ReceivedCopy);
    /// Does what another device asks, if the person allowed it here.
    fn message(&self, message: ReceivedMessage);
    /// Saves a file.
    fn file(&self, file: IncomingFile);
    /// Something sent will not reach every device: see [`Exchange::delivery`]. Without an exchange, it was an answer to
    /// a notification.
    fn not_delivered(&self, exchange: Option<Exchange>);
}

/// How to start.
pub struct Config {
    /// A directory for Navette only, which is not backed up.
    pub directory: PathBuf,
    /// The protected storage of keys.
    pub secrets: Arc<dyn SecretStore>,
    /// The platform.
    pub platform: Arc<dyn Platform>,
    /// How long the connection can stay silent before it is checked.
    pub keep_alive: Duration,
    /// Whether the local network can be used: see [`App::use_local_network`].
    pub local_network: bool,
    /// The certificate of a relay that runs on this computer, for the tests.
    pub extra_certificates: Vec<CertificateDer<'static>>,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config").field("keep_alive", &self.keep_alive).finish_non_exhaustive()
    }
}

/// The synchronisation that runs.
struct Running {
    commands: mpsc::UnboundedSender<Command>,
    task: JoinHandle<Engine>,
}

/// A network made on this device, whose relay is not set up yet. The same one is used to try again.
struct Draft {
    relay: RelayUrl,
    code: String,
    book: Book,
    secrets: GroupSecrets,
    words: RecoveryWords,
}

/// A recovery that waits for the person to choose the devices to keep.
struct Recovering {
    recovery: Recovery,
    words: RecoveryKeys,
    is_member: bool,
}

struct Shared {
    running: Option<Running>,
    state: State,
    seen: Seen,
    history: History,
    /// The large files that are encrypted, then those that travel.
    preparing: Vec<Arc<Preparing>>,
    moving: Vec<Transfer>,
    /// The digest of the last thing put on the clipboard: the platform says that it was copied.
    placed: Option<[u8; 32]>,
    uses_local_network: bool,
    draft: Option<Draft>,
    recovering: Option<Recovering>,
    pairing: Option<JoinHandle<()>>,
    /// Changes each time a pairing is closed: what is left of it must not be shown anymore.
    pairing_turn: u64,
    /// Whether the words are the same on both screens.
    answer: Option<oneshot::Sender<bool>>,
}

struct Inner {
    config: Config,
    connector: Connector,
    storage: Storage,
    shared: Mutex<Shared>,
}

/// A Navette app, without its screens.
pub struct App {
    inner: Arc<Inner>,
    runtime: Runtime,
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("App")
    }
}

impl App {
    /// Opens what is stored, and connects if this device has a network.
    ///
    /// # Errors
    /// If the storage does not work.
    pub fn open(config: Config) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("navette")
            .enable_all()
            .build()
            .map_err(|_| Failure::Storage)?;
        let connector = Connector::new(config.extra_certificates.iter().cloned())?;
        let storage = Storage::open(Box::new(Arc::clone(&config.secrets)), config.directory.join("app"))?;
        let now = config.platform.clock().wall;
        let shared = Shared {
            running: None,
            state: State::default(),
            seen: Seen::load(&storage),
            history: History::load(&storage, now),
            preparing: Vec::new(),
            moving: Vec::new(),
            placed: None,
            uses_local_network: config.local_network,
            draft: None,
            recovering: None,
            pairing: None,
            pairing_turn: 0,
            answer: None,
        };
        let app = Self { inner: Arc::new(Inner { config, connector, storage, shared: Mutex::new(shared) }), runtime };
        if let Ok(membership) = Membership::load(app.inner.network_storage()?)? {
            app.runtime.block_on(async { app.inner.start(membership) })?;
        }
        Ok(app)
    }

    /// What to show now.
    #[must_use]
    pub fn state(&self) -> State {
        let state = self.inner.shared().state.clone();
        State { transfers: self.transfers(), ..state }
    }

    /// The network of the device changed, or it was woken up: checks the connection, or opens it at once.
    pub fn check_connection(&self) {
        if let Some(running) = &self.inner.shared().running {
            let _ = running.commands.send(Command::CheckConnection);
        }
    }

    /// Talks directly to the devices of the same local network, or stops: the system may not allow it yet.
    pub fn use_local_network(&self, is_used: bool) {
        let mut shared = self.inner.shared();
        shared.uses_local_network = is_used;
        if let Some(running) = &shared.running {
            let _ = running.commands.send(Command::LocalNetwork(is_used));
        }
    }

    /// The address where another device can call this one, if they do not find each other: see [`Self::call`].
    #[must_use]
    pub fn local_port(&self) -> Option<u16> {
        let (sender, receiver) = oneshot::channel();
        let commands = self.inner.shared().running.as_ref()?.commands.clone();
        commands.send(Command::LocalPort(sender)).ok()?;
        receiver.blocking_recv().ok().flatten()
    }

    /// Calls the device of the network that is at this address, when the local network hides the devices from each
    /// other.
    ///
    /// # Errors
    /// If this device has no network.
    pub fn call(&self, address: SocketAddr) -> Result<()> {
        let shared = self.inner.shared();
        let running = shared.running.as_ref().ok_or(Failure::NoNetwork)?;
        running.commands.send(Command::Call(address)).map_err(|_| Failure::NoNetwork)
    }

    /// Changes the name of a device, for every device.
    ///
    /// # Errors
    /// If the name is not valid, or if there is no such device.
    pub fn rename(&self, device: &str, name: &str) -> Result<()> {
        let operation = Operation::Rename(device_id(device)?, name.trim().to_owned());
        self.inner.run(move |engine, clock| engine.change(operation, clock))
    }

    /// Removes a device from the network: it does not receive anything anymore.
    ///
    /// # Errors
    /// If there is no such device, or if it is this one: see [`Self::leave`].
    pub fn remove(&self, device: &str) -> Result<()> {
        let device = device_id(device)?;
        self.inner.run(move |engine, clock| {
            if engine.membership().keys().device_id() == device {
                return Err(navette_core::Error::NotAllowed.into());
            }
            engine.change(Operation::Remove(device), clock)
        })
    }

    /// Chooses whether what is copied on `from` goes to `to` by itself.
    ///
    /// # Errors
    /// If there is no such device.
    pub fn share_clipboard(&self, from: &str, to: &str, is_shared: bool) -> Result<()> {
        let pair = (device_id(from)?, device_id(to)?);
        self.inner.run(move |engine, clock| {
            let mut rules = engine.membership().book().state().rules().clone();
            let has_changed = if is_shared { rules.remove(&pair) } else { rules.insert(pair) };
            if has_changed { engine.change(Operation::SetRules(rules), clock) } else { Ok(()) }
        })
    }

    /// The last things sent and received, the latest first.
    #[must_use]
    pub fn history(&self) -> Vec<Exchange> {
        let mut shared = self.inner.shared();
        shared.history.forget_old(&self.inner.storage, self.inner.config.platform.clock().wall);
        shared.history.list(&shared.seen.connected)
    }

    /// The text or the image of an exchange, to copy it again.
    ///
    /// # Errors
    /// If it was forgotten, or if it is a file.
    pub fn exchange_content(&self, id: &str) -> Result<ExchangeContent> {
        let mut shared = self.inner.shared();
        let content = shared.history.content(&self.inner.storage, id).ok_or(Failure::NotFound)?;
        // It is put on this clipboard only.
        shared.placed = Some(content.digest());
        Ok(content)
    }

    /// Forgets one exchange, or all of them.
    pub fn forget_exchanges(&self, id: Option<&str>) {
        self.inner.shared().history.forget(&self.inner.storage, id);
        self.inner.config.platform.changed();
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let running = self.inner.shared().running.take();
        if let Some(running) = running {
            let _ = running.commands.send(Command::Stop);
            let stopping = async { tokio::time::timeout(Duration::from_secs(5), running.task).await };
            let _ = self.runtime.block_on(stopping);
        }
    }
}

impl Inner {
    /// Nothing that can panic runs while it is locked.
    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self) -> u64 {
        self.config.platform.clock().wall
    }

    fn network_storage(&self) -> Result<Storage> {
        let secrets = Box::new(Arc::clone(&self.config.secrets));
        Ok(Storage::open(secrets, self.config.directory.join("network"))?)
    }

    /// Runs the synchronisation. Must be called in the runtime.
    fn start(self: &Arc<Self>, membership: Membership) -> Result<()> {
        let clock = self.config.platform.clock();
        let mut engine = Engine::new(membership, &self.config.directory.join("engine"), clock)?;
        let (commands, receiver) = mpsc::unbounded_channel();
        let host = host::AppHost::new(Arc::clone(self), commands.downgrade());
        self.refresh(&engine);
        self.shared().history.reconcile(&self.storage, &engine);
        for file in engine.files().to_vec() {
            self.received_file(&mut engine, &file);
        }
        let (connector, keep_alive) = (self.connector.clone(), self.config.keep_alive);
        let task = tokio::spawn(synchronise(engine, connector, host, keep_alive, receiver));
        let mut shared = self.shared();
        let _ = commands.send(Command::LocalNetwork(shared.uses_local_network));
        shared.running = Some(Running { commands, task });
        drop(shared);
        self.config.platform.changed();
        Ok(())
    }

    /// Does something with the engine, and waits for the result.
    fn run<T: Send + 'static>(
        self: &Arc<Self>,
        action: impl FnOnce(&mut Engine, Clock) -> crate::Result<T> + Send + 'static,
    ) -> Result<T> {
        let (sender, receiver) = channel::sync_channel(1);
        let this = Arc::clone(self);
        let command = Command::Run(Box::new(move |engine, clock| {
            let result = action(engine, clock);
            this.refresh(engine);
            let _ = sender.send(result);
        }));
        let commands = self.shared().running.as_ref().map(|running| running.commands.clone());
        commands.ok_or(Failure::NoNetwork)?.send(command).map_err(|_| Failure::NoNetwork)?;
        Ok(receiver.recv().map_err(|_| Failure::NoNetwork)??)
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

pub(crate) fn from_hex(text: &str) -> Result<[u8; 16]> {
    let mut bytes = [0; 16];
    if text.len() != 32 {
        return Err(Failure::NotFound);
    }
    for (at, byte) in bytes.iter_mut().enumerate() {
        let digits = text.get(2 * at..2 * at + 2).ok_or(Failure::NotFound)?;
        *byte = u8::from_str_radix(digits, 16).map_err(|_| Failure::NotFound)?;
    }
    Ok(bytes)
}

fn device_id(text: &str) -> Result<DeviceId> {
    from_hex(text).map(DeviceId)
}

fn item_id(text: &str) -> Result<ItemId> {
    from_hex(text).map(ItemId)
}

/// Draws a text as a QR code: its rows, where `true` is dark. It is empty if the text is too long.
#[must_use]
pub fn qr_code(text: &str) -> Vec<Vec<bool>> {
    let Ok(code) = QrCode::encode_text(text, QrCodeEcc::Medium) else { return Vec::new() };
    (0..code.size()).map(|y| (0..code.size()).map(|x| code.get_module(x, y)).collect()).collect()
}

/// Reads a certificate for [`Config::extra_certificates`].
#[must_use]
pub fn certificate_from_pem(pem: &[u8]) -> Option<CertificateDer<'static>> {
    CertificateDer::from_pem_slice(pem).ok()
}
