//! Direct connections on the local network (`docs/protocol.md` §10).
//!
//! Devices that hear each other through multicast DNS connect over TCP. Everything that needs the keys or the book is
//! asked to the engine, in the loop of [`crate::relay::synchronise`].

mod discovery;
mod link;
pub(crate) mod meeting;
mod wire;

pub(crate) use wire::{read_message, write_message};

use crate::engine::{Clock, Engine};
use discovery::Discovery;
use link::Handle;
use navette_core::id::{BookHead, DeviceId};
use navette_core::lan::{Frame, Hello, NAME_LIFETIME_MS};
use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::task::JoinSet;
use tokio::time::Instant;

/// How long reaching a device can take: they are next to each other.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
/// Strangers can open connections: only a few at a time.
const MAX_HANDSHAKES: usize = 16;
const MAX_HANDSHAKES_PER_ADDRESS: usize = 4;
/// Anyone can announce services too.
const MAX_SERVICES: usize = 64;
/// A connection that lasted this long worked: the next failure is a new one.
const STABLE_AFTER: Duration = Duration::from_mins(1);
const FIRST_RETRY: Duration = Duration::from_secs(3);
const LAST_RETRY: Duration = Duration::from_mins(5);
/// For a device that was removed: someone may undo it.
const REMOVED_RETRY: Duration = Duration::from_mins(30);
/// One of the two devices waits a little, so that they do not call each other at the same moment.
const POLITENESS: Duration = Duration::from_millis(1_500);
/// Two connections opened within this time crossed each other. A later one replaces the first, which must be dead.
const CROSSING: Duration = Duration::from_secs(10);

/// Something that only the engine can answer.
pub(crate) type Question = Box<dyn FnOnce(&Engine, Clock) + Send>;

/// What happens on the local network.
pub(crate) enum LanEvent {
    Ask(Question),
    Opened(Handle, Hello),
    /// Another device said something on this connection.
    Frame(u64, Frame),
    /// This connection can take one more frame.
    Room,
    Closed(u64),
    /// A service was heard, or changed.
    Found(String, Vec<SocketAddr>),
    Lost(String),
    /// Calling this service ended, well or not.
    Called(String),
}

/// A service that is announced around.
struct Service {
    addresses: Vec<SocketAddr>,
    call_at: Instant,
    is_calling: bool,
    /// The other device had the time to call first.
    has_waited: bool,
}

/// The names that the other devices can have now. Making them costs too much to do it at each event.
#[derive(Default)]
struct Names {
    made_for: Option<(BookHead, u64)>,
    /// One for each secret: two devices that replaced it apart only share an older one.
    own: Vec<String>,
    /// The position of the secret, and the device.
    others: BTreeMap<String, (usize, DeviceId)>,
}

impl Names {
    fn follow(&mut self, engine: &Engine, clock: Clock) {
        let book = engine.membership().book();
        let made_for = Some((book.head(), clock.wall / NAME_LIFETIME_MS));
        if self.made_for == made_for {
            return;
        }
        let Ok(secrets) = engine.lan_secrets(clock) else { return };
        let own = engine.membership().keys().device_id();
        self.made_for = made_for;
        self.own = secrets.iter().map(|secret| secret.name(own, clock.wall)).collect();
        self.others.clear();
        for (position, secret) in secrets.iter().enumerate() {
            for device in book.state().active().map(|device| device.device_id()).filter(|device| *device != own) {
                for name in secret.names_around(device, clock.wall) {
                    self.others.entry(name).or_insert((position, device));
                }
            }
        }
    }
}

/// The local network, while it is used.
pub(crate) struct Lan {
    events: mpsc::Receiver<LanEvent>,
    sender: mpsc::Sender<LanEvent>,
    tasks: JoinSet<()>,
    port: Option<u16>,
    discovery: Option<Discovery>,
    services: BTreeMap<String, Service>,
    names: Names,
    links: BTreeMap<DeviceId, Handle>,
    /// How many calls failed in a row, and when to call again. A device can have several names.
    failures: BTreeMap<DeviceId, (u32, Instant)>,
    keep_alive: Duration,
    next_link: u64,
}

impl Lan {
    /// Listens to the other devices. Without a port, this device can still call them.
    pub(crate) async fn start(keep_alive: Duration) -> Self {
        let (sender, events) = mpsc::channel(64);
        let mut tasks = JoinSet::new();
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await.ok();
        let port = listener.as_ref().and_then(|listener| Some(listener.local_addr().ok()?.port()));
        if let Some(listener) = listener {
            tasks.spawn(listen(listener, sender.clone(), keep_alive));
        }
        let discovery = Discovery::start(&sender);
        let (services, links) = (BTreeMap::new(), BTreeMap::new());
        Self {
            events,
            sender,
            tasks,
            port,
            discovery,
            services,
            names: Names::default(),
            links,
            failures: BTreeMap::new(),
            keep_alive,
            next_link: 1 << 32,
        }
    }

    /// The port to call this device.
    pub(crate) fn port(&self) -> Option<u16> {
        self.port
    }

    pub(crate) async fn next(&mut self) -> LanEvent {
        let call_at = self.services.values().filter(|service| !service.is_calling).map(|service| service.call_at).min();
        let call = async {
            match call_at {
                Some(time) => tokio::time::sleep_until(time.max(Instant::now() + Duration::from_millis(50))).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            Some(event) = self.events.recv() => event,
            // Only wakes the loop, which then calls `follow`.
            () = call => LanEvent::Ask(Box::new(|_, _| {})),
        }
    }

    /// The network changed, or the device was woken up: looks around again.
    pub(crate) fn look_again(&mut self) {
        self.services.clear();
        // The previous one stops first.
        self.discovery = None;
        self.discovery = Discovery::start(&self.sender);
    }

    /// Announces the right name, and calls the devices that are around. To be called after anything happened.
    pub(crate) fn follow(&mut self, engine: &Engine, clock: Clock) {
        while self.tasks.try_join_next().is_some() {}
        self.names.follow(engine, clock);
        let own = engine.membership().keys().device_id();
        if let (Some(discovery), Some(port)) = (&mut self.discovery, self.port) {
            discovery.announce(&self.names.own, port);
        }
        // A device can have several names.
        let is_called = self.services.iter().filter(|(_, service)| service.is_calling);
        let mut called: BTreeSet<_> =
            is_called.filter_map(|(name, _)| Some(self.names.others.get(&name.to_ascii_lowercase())?.1)).collect();
        for (name, service) in &mut self.services {
            if service.is_calling {
                continue;
            }
            let device = self.names.others.get(&name.to_ascii_lowercase()).copied();
            let Some((position, device)) =
                device.filter(|(_, device)| !self.links.contains_key(device) && !called.contains(device))
            else {
                // A stranger, or a device that is connected: to be looked at again after a change, or soon.
                service.call_at = Instant::now() + Duration::from_secs(30);
                continue;
            };
            let (failures, again_at) = self.failures.get(&device).copied().unwrap_or((0, service.call_at));
            service.call_at = service.call_at.max(again_at);
            if own > device && !service.has_waited {
                service.has_waited = true;
                service.call_at = service.call_at.max(Instant::now() + POLITENESS);
            }
            if service.call_at > Instant::now() {
                continue;
            }
            service.is_calling = true;
            called.insert(device);
            let growing = FIRST_RETRY.saturating_mul(2_u32.saturating_pow(failures)).min(LAST_RETRY);
            service.call_at = Instant::now() + if engine.is_removed() { REMOVED_RETRY } else { growing };
            self.failures.insert(device, (failures.saturating_add(1), service.call_at));
            self.next_link += 1;
            let call =
                link::call(service.addresses.clone(), position, self.next_link, self.sender.clone(), self.keep_alive);
            let (sender, name) = (self.sender.clone(), name.clone());
            self.tasks.spawn(async move {
                // The connection stays here for as long as it lives.
                let _ = call.await;
                let _ = sender.send(LanEvent::Called(name)).await;
            });
        }
    }

    /// Calls a device at this address, which the person typed.
    pub(crate) fn call(&mut self, address: SocketAddr) {
        self.next_link += 1;
        let call = link::call(vec![address], 0, self.next_link, self.sender.clone(), self.keep_alive);
        self.tasks.spawn(async move {
            let _ = call.await;
        });
    }

    pub(crate) fn found(&mut self, name: String, addresses: Vec<SocketAddr>) {
        if !self.services.contains_key(&name) && self.services.len() >= MAX_SERVICES {
            // Those that are not devices of the network leave first.
            let names = &self.names.others;
            let stranger = self.services.keys().find(|name| !names.contains_key(&name.to_ascii_lowercase())).cloned();
            let Some(stranger) = stranger else { return };
            self.services.remove(&stranger);
        }
        let now = Instant::now();
        let service = self.services.entry(name).or_insert_with(|| Service {
            addresses: Vec::new(),
            call_at: now,
            is_calling: false,
            has_waited: false,
        });
        if service.addresses != addresses {
            service.addresses = addresses;
            // Not at once: someone could change them all the time.
            service.call_at = service.call_at.min(now + FIRST_RETRY);
        }
    }

    pub(crate) fn lost(&mut self, name: &str) {
        self.services.remove(name);
    }

    pub(crate) fn called(&mut self, name: &str) {
        if let Some(service) = self.services.get_mut(name) {
            service.is_calling = false;
            service.call_at = service.call_at.max(Instant::now() + Duration::from_secs(1));
        }
    }

    /// Whether to use this new connection. Both devices choose the same one when two of them crossed.
    pub(crate) fn accepts(&self, handle: &Handle, own: DeviceId) -> bool {
        let caller = |handle: &Handle| if handle.is_caller { own } else { handle.device };
        self.links.get(&handle.device).is_none_or(|current| {
            current.opened.elapsed() > CROSSING
                || caller(handle) == caller(current)
                || caller(handle) == own.min(handle.device)
        })
    }

    pub(crate) fn opened(&mut self, handle: Handle) {
        self.links.insert(handle.device, handle);
    }

    pub(crate) fn device(&self, link: u64) -> Option<DeviceId> {
        self.links.values().find(|handle| handle.id == link).map(|handle| handle.device)
    }

    /// Closes the connection to this device.
    pub(crate) fn close(&mut self, device: DeviceId) {
        let handle = self.links.remove(&device);
        if handle.is_some_and(|handle| handle.opened.elapsed() >= STABLE_AFTER) {
            self.failures.remove(&device);
        }
    }

    /// The connections, to give them frames.
    pub(crate) fn links(&self) -> impl Iterator<Item = &Handle> {
        self.links.values()
    }
}

/// How many handshakes each address has now.
pub(crate) type Counts = Arc<Mutex<BTreeMap<IpAddr, usize>>>;

/// Lets one handshake happen.
pub(crate) struct Permit {
    _any: OwnedSemaphorePermit,
    address: IpAddr,
    counts: Counts,
}

impl Permit {
    pub(crate) fn new(any: OwnedSemaphorePermit, address: IpAddr, counts: &Counts) -> Option<Self> {
        let mut all = counts.lock().unwrap_or_else(PoisonError::into_inner);
        let count = all.entry(address).or_default();
        if *count >= MAX_HANDSHAKES_PER_ADDRESS {
            return None;
        }
        *count += 1;
        drop(all);
        Some(Self { _any: any, address, counts: Arc::clone(counts) })
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut all = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = all.get_mut(&self.address) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                all.remove(&self.address);
            }
        }
    }
}

/// Answers the devices that call.
async fn listen(listener: TcpListener, events: mpsc::Sender<LanEvent>, keep_alive: Duration) {
    let handshakes = Arc::new(Semaphore::new(MAX_HANDSHAKES));
    let mut tasks = JoinSet::new();
    let counts = Counts::default();
    let mut id = 0;
    loop {
        while tasks.try_join_next().is_some() {}
        let Ok(permit) = Arc::clone(&handshakes).acquire_owned().await else { return };
        let Ok((stream, address)) = listener.accept().await else {
            // Too many open files, for example.
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        };
        let Some(permit) = Permit::new(permit, address.ip(), &counts) else { continue };
        id += 1;
        let answer = link::answer(stream, id, events.clone(), keep_alive, permit);
        tasks.spawn(async move {
            let _ = answer.await;
        });
    }
}

/// Connects to the first of these addresses that answers.
pub(crate) async fn connect(addresses: &[SocketAddr]) -> Option<TcpStream> {
    let mut attempts = JoinSet::new();
    for address in addresses.iter().copied() {
        attempts.spawn(async move { tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(address)).await });
    }
    while let Some(attempt) = attempts.join_next().await {
        if let Ok(Ok(Ok(stream))) = attempt {
            let _ = stream.set_nodelay(true);
            return Some(stream);
        }
    }
    None
}

/// The addresses of this device, for the others on the same network.
pub(crate) fn own_addresses() -> Vec<IpAddr> {
    let interfaces = if_addrs::get_if_addrs().unwrap_or_default();
    let addresses = interfaces.iter().filter(|interface| !interface.is_loopback()).map(if_addrs::Interface::ip);
    addresses.filter(|address| matches!(address, IpAddr::V4(v4) if !v4.is_link_local())).take(8).collect()
}
