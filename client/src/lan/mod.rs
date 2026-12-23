//! Direct connections on the local network (`docs/protocol.md` §10).
//!
//! Devices that hear each other through multicast DNS connect over TCP. Everything that needs the keys or the book is
//! asked to the engine, in the loop of [`crate::relay::synchronise`].

mod discovery;
mod link;
mod wire;

pub(crate) use wire::{read_message, write_message};

use crate::engine::{Clock, Engine};
use discovery::Discovery;
use link::Handle;
use navette_core::id::DeviceId;
use navette_core::lan::{Frame, Hello};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinSet;
use tokio::time::Instant;

/// How long reaching a device can take: they are next to each other.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
/// Strangers can open connections: only a few at a time.
const MAX_HANDSHAKES: usize = 16;
const FIRST_RETRY: Duration = Duration::from_secs(3);
const LAST_RETRY: Duration = Duration::from_mins(5);
/// One of the two devices waits a little, so that they do not call each other at the same moment.
const POLITENESS: Duration = Duration::from_millis(1_500);
/// Two connections opened within this time crossed each other. A later one replaces the first, which must be dead.
const CROSSING: Duration = Duration::from_secs(10);

/// Something that only the engine can answer.
pub(crate) type Question = Box<dyn FnOnce(&Engine) + Send>;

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
    failures: u32,
    is_calling: bool,
    /// The other device had the time to call first.
    has_waited: bool,
}

/// The local network, while it is used.
pub(crate) struct Lan {
    events: mpsc::Receiver<LanEvent>,
    sender: mpsc::Sender<LanEvent>,
    tasks: JoinSet<()>,
    port: Option<u16>,
    discovery: Option<Discovery>,
    services: BTreeMap<String, Service>,
    links: BTreeMap<DeviceId, Handle>,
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
        Self { events, sender, tasks, port, discovery, services, links, keep_alive, next_link: 1 << 32 }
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
            () = call => LanEvent::Ask(Box::new(|_| {})),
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
        let Ok(secrets) = engine.lan_secrets() else { return };
        let own = engine.membership().keys().device_id();
        if let (Some(discovery), Some(port), Some(secret)) = (&mut self.discovery, self.port, secrets.first()) {
            discovery.announce(&secret.name(own, clock.wall), port);
        }
        let state = engine.membership().book().state();
        for (name, service) in &mut self.services {
            if service.is_calling {
                continue;
            }
            let device = secrets.iter().enumerate().find_map(|(position, secret)| {
                let mut devices = state.active().map(|device| device.device_id()).filter(|device| *device != own);
                Some((position, devices.find(|device| secret.is_name_of(name, *device, clock.wall))?))
            });
            let Some((position, device)) = device.filter(|(_, device)| !self.links.contains_key(device)) else {
                // A stranger, or a device that is connected: to be looked at again after a change, or soon.
                service.call_at = Instant::now() + Duration::from_secs(30);
                continue;
            };
            if own > device && !service.has_waited {
                service.has_waited = true;
                service.call_at = service.call_at.max(Instant::now() + POLITENESS);
            }
            if service.call_at > Instant::now() {
                continue;
            }
            service.is_calling = true;
            let growing = FIRST_RETRY.saturating_mul(2_u32.saturating_pow(service.failures)).min(LAST_RETRY);
            service.failures = service.failures.saturating_add(1);
            service.call_at = Instant::now() + growing;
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
        let now = Instant::now();
        let service = self.services.entry(name).or_insert_with(|| Service {
            addresses: Vec::new(),
            call_at: now,
            failures: 0,
            is_calling: false,
            has_waited: false,
        });
        if service.addresses != addresses {
            service.addresses = addresses;
            service.failures = 0;
            service.has_waited = false;
            service.call_at = now;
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
        for service in self.services.values_mut() {
            service.failures = 0;
        }
        self.links.insert(handle.device, handle);
    }

    pub(crate) fn device(&self, link: u64) -> Option<DeviceId> {
        self.links.values().find(|handle| handle.id == link).map(|handle| handle.device)
    }

    /// Closes the connection to this device.
    pub(crate) fn close(&mut self, device: DeviceId) {
        self.links.remove(&device);
    }

    /// The connections, to give them frames.
    pub(crate) fn links(&self) -> impl Iterator<Item = &Handle> {
        self.links.values()
    }
}

/// Answers the devices that call.
async fn listen(listener: TcpListener, events: mpsc::Sender<LanEvent>, keep_alive: Duration) {
    let handshakes = Arc::new(Semaphore::new(MAX_HANDSHAKES));
    let mut tasks = JoinSet::new();
    let mut id = 0;
    loop {
        while tasks.try_join_next().is_some() {}
        let Ok(permit) = Arc::clone(&handshakes).acquire_owned().await else { return };
        let Ok((stream, _)) = listener.accept().await else {
            // Too many open files, for example.
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        };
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
