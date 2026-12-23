//! Keeps an engine connected to its relay, for as long as the app runs.

use super::{Connector, Received, RelayError, Socket, Stream, read};
use crate::Error;
use crate::engine::{Clock, Engine, Event, LargeItem, Output, Transfer};
use crate::lan::{Lan, LanEvent};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt as _, StreamExt as _};
use navette_core::id::DeviceId;
use navette_core::relay_url::RelayUrl;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;

/// The answer to a `ping` takes less than this on any usable network.
const PONG_TIMEOUT: Duration = Duration::from_secs(15);
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_mins(5);
/// Limits of the relay are counted by minute.
const BUSY_RETRY: Duration = Duration::from_mins(1);
/// When trying again is useless most of the time.
const REFUSED_RETRY: Duration = Duration::from_mins(30);

/// After this long, a connection has worked: the next failure is a new one.
const STABLE_AFTER: Duration = Duration::from_mins(1);
/// How long to wait for a relay to confirm the last changes, before leaving it for another one.
const LEAVE_TIMEOUT: Duration = Duration::from_secs(10);
/// How often to tell how far the files are, while they move and when they do not.
const TELL_EVERY: Duration = Duration::from_millis(200);
const TELL_STILL_EVERY: Duration = Duration::from_secs(1);

/// The state of the connection, to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// The network has no relay.
    NoRelay,
    /// It is being opened.
    Connecting,
    /// The relay accepted this device.
    Connected,
    /// It is closed, and will be opened again later.
    Waiting(RelayError),
}

/// What the platform provides.
pub trait Host: Send {
    /// The time now.
    fn clock(&self) -> Clock;
    /// Something happened.
    fn event(&mut self, event: Event);
    /// The connection changed.
    fn link(&mut self, link: Link);
    /// How far the large files are. It is called a few times per second while there are some, then once without any.
    fn transfers(&mut self, _transfers: Vec<Transfer>) {}
    /// The storage failed: what was being done will be done again after the next connection.
    fn storage_failed(&mut self, error: Error);
}

/// Something to do with the engine.
pub type Action = Box<dyn FnOnce(&mut Engine, Clock) + Send>;

/// What the app asks.
pub enum Command {
    /// Does something with the engine, between two frames.
    Run(Action),
    /// The network of the device changed, or it was woken up: checks the connection, or opens it at once.
    CheckConnection,
    /// Uses the local network, or stops.
    LocalNetwork(bool),
    /// Calls the device at this address of the local network, when it does not find it by itself.
    Call(SocketAddr),
    /// Asks on which port the other devices of the local network can call.
    LocalPort(oneshot::Sender<Option<u16>>),
    /// Closes the connections and gives the engine back.
    Stop,
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Run(_) => "Run",
            Self::CheckConnection => "CheckConnection",
            Self::LocalNetwork(_) => "LocalNetwork",
            Self::Call(_) => "Call",
            Self::LocalPort(_) => "LocalPort",
            Self::Stop => "Stop",
        })
    }
}

type Opening = JoinHandle<Result<Box<Socket>, RelayError>>;

struct Open {
    receiver: SplitStream<Stream>,
    sender: mpsc::UnboundedSender<Message>,
    writer: JoinHandle<()>,
    /// When to send a `ping`, or until when to wait for its answer.
    check_at: Instant,
    is_waiting_for_pong: bool,
    accepted_at: Option<Instant>,
}

impl Drop for Open {
    fn drop(&mut self) {
        self.writer.abort();
    }
}

enum Connection {
    None,
    Opening(Opening),
    Open(Box<Open>),
    Closed(Instant),
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Self::Opening(opening) = self {
            opening.abort();
        }
    }
}

enum Happened {
    Command(Option<Command>),
    Opened(Result<Box<Socket>, RelayError>),
    Received(Result<Option<Received>, RelayError>),
    /// It is time to check the connection, or to open it.
    ConnectionTime,
    EngineTime,
    Lan(LanEvent),
    /// A large item was opened, or could not be.
    ItemOpened(Box<LargeItem>),
}

/// Sends the frames in order. It works apart, since sending a large frame can take long.
async fn write(mut sender: SplitSink<Stream, Message>, mut messages: mpsc::UnboundedReceiver<Message>) {
    while let Some(message) = messages.recv().await {
        if sender.send(message).await.is_err() {
            // The reader notices it too, and knows why.
            return;
        }
    }
    let _ = sender.close().await;
}

struct Synchronisation<H> {
    engine: Engine,
    connector: Connector,
    host: H,
    /// How long the connection can stay silent before it is checked.
    keep_alive: Duration,
    connection: Connection,
    /// The relay of the current connection.
    relay: Option<RelayUrl>,
    /// When to leave this relay at the latest, once the book gives another one.
    leave_at: Option<Instant>,
    failures: u32,
    lan: Option<Lan>,
    /// The large items that are being opened.
    opening: JoinSet<Box<LargeItem>>,
    /// How far the files are, as it was last told, and when, if there are some.
    told: Vec<Transfer>,
    told_at: Option<Instant>,
    /// They did not move since.
    is_still: bool,
    /// What the engine last said: a device that was removed almost stops trying.
    is_removed: bool,
}

/// Runs until [`Command::Stop`], or until every sender of commands is dropped, and gives the engine back.
///
/// `keep_alive` is how long the connection can stay silent before it is checked: short enough that the routers on the
/// way do not forget it, long enough to save the battery.
pub async fn synchronise<H: Host>(
    engine: Engine,
    connector: Connector,
    host: H,
    keep_alive: Duration,
    mut commands: mpsc::UnboundedReceiver<Command>,
) -> Engine {
    let connection = Connection::None;
    let (relay, leave_at) = (None, None);
    let mut this = Synchronisation {
        engine,
        connector,
        host,
        keep_alive,
        connection,
        relay,
        leave_at,
        failures: 0,
        lan: None,
        opening: JoinSet::new(),
        told: Vec::new(),
        told_at: None,
        is_still: false,
        is_removed: false,
    };
    if this.engine.relay().is_none() {
        this.host.link(Link::NoRelay);
    }
    this.follow_relay();
    loop {
        this.flush();
        let clock = this.host.clock();
        this.tell_transfers(clock);
        match this.next(&mut commands, clock).await {
            Happened::Command(Some(Command::Run(run))) => {
                let clock = this.host.clock();
                run(&mut this.engine, clock);
                this.follow_relay();
                this.follow_lan();
            }
            Happened::Command(Some(Command::CheckConnection)) => {
                this.check_connection();
                if let Some(lan) = &mut this.lan {
                    lan.look_again();
                }
                this.follow_lan();
            }
            Happened::Command(Some(Command::LocalNetwork(is_used))) => this.use_lan(is_used).await,
            Happened::Command(Some(Command::Call(address))) => {
                if let Some(lan) = &mut this.lan {
                    lan.call(address);
                }
            }
            Happened::Command(Some(Command::LocalPort(answer))) => {
                let _ = answer.send(this.lan.as_ref().and_then(Lan::port));
            }
            Happened::Command(Some(Command::Stop) | None) => break,
            Happened::Opened(Ok(socket)) => this.opened(*socket),
            Happened::Received(Ok(received)) => this.received(received),
            Happened::Opened(Err(error)) | Happened::Received(Err(error)) => this.closed(error),
            Happened::ConnectionTime => this.connection_time(),
            Happened::EngineTime => {
                let clock = this.host.clock();
                let result = this.engine.tick(clock);
                this.check(result);
                this.follow_relay();
                this.follow_lan();
            }
            Happened::Lan(event) => this.lan_event(event),
            Happened::ItemOpened(item) => {
                let clock = this.host.clock();
                let result = this.engine.opened(*item, clock);
                this.check_storage(result);
            }
        }
    }
    this.engine.stop_opening();
    while this.opening.join_next().await.is_some() {}
    this.use_lan(false).await;
    this.engine.disconnected();
    this.flush();
    this.engine
}

impl<H: Host> Synchronisation<H> {
    async fn next(&mut self, commands: &mut mpsc::UnboundedReceiver<Command>, clock: Clock) -> Happened {
        let longest = match (self.told_at, self.leave_at) {
            (Some(_), _) if !self.is_still => 200,
            (Some(_), _) | (None, Some(_)) => 1_000,
            (None, None) => 60_000,
        };
        // The timers of the system can stop while the device sleeps: a long wait is cut, and the clock read again.
        let wait = self.engine.next_time(clock).saturating_sub(clock.steady).min(longest);
        let engine_time = tokio::time::sleep(Duration::from_millis(wait));
        let connection = async {
            match &mut self.connection {
                Connection::None => std::future::pending().await,
                Connection::Opening(opening) => Happened::Opened(opening.await.unwrap_or(Err(RelayError::Unreachable))),
                Connection::Closed(until) => {
                    tokio::time::sleep_until(*until).await;
                    Happened::ConnectionTime
                }
                Connection::Open(open) => tokio::select! {
                    message = open.receiver.next() => Happened::Received(read(message)),
                    () = tokio::time::sleep_until(open.check_at) => Happened::ConnectionTime,
                },
            }
        };
        let lan = async {
            match &mut self.lan {
                Some(lan) => Happened::Lan(lan.next().await),
                None => std::future::pending().await,
            }
        };
        let opened = async {
            loop {
                match self.opening.join_next().await {
                    Some(Ok(item)) => return Happened::ItemOpened(item),
                    Some(Err(_)) => {}
                    None => return std::future::pending().await,
                }
            }
        };
        tokio::select! {
            command = commands.recv() => Happened::Command(command),
            happened = opened => happened,
            happened = connection => happened,
            happened = lan => happened,
            () = engine_time => Happened::EngineTime,
        }
    }

    /// Sends the frames of the engine, and tells its events.
    fn flush(&mut self) {
        while let Some(output) = self.engine.next_output() {
            match (output, &mut self.connection) {
                (Output::Event(event), _) => self.host.event(event),
                (Output::Send(frame), Connection::Open(open)) => {
                    // If the writer has stopped, the reader is about to say why.
                    let _ = open.sender.send(Message::Binary(frame.into()));
                }
                (Output::Send(_), _) => {}
                (Output::CloseLink(device), _) => self.close_link(device),
                (Output::Open(mut item), _) => {
                    self.opening.spawn_blocking(move || {
                        item.run();
                        item
                    });
                }
            }
        }
        self.feed_links();
    }

    fn tell_transfers(&mut self, clock: Clock) {
        if self.told_at.is_some_and(|time| time.elapsed() < TELL_EVERY) {
            return;
        }
        let transfers = self.engine.transfers(clock);
        self.is_still = transfers == self.told;
        if self.is_still && self.told_at.is_none_or(|time| time.elapsed() < TELL_STILL_EVERY) {
            return;
        }
        self.told_at = (!transfers.is_empty()).then(Instant::now);
        self.told.clone_from(&transfers);
        self.host.transfers(transfers);
    }

    /// Gives frames to the direct connections, as many as they can take.
    fn feed_links(&mut self) {
        let Some(lan) = &self.lan else { return };
        let clock = self.host.clock();
        let mut failed = Vec::new();
        for link in lan.links() {
            while let Ok(permit) = link.frames.try_reserve() {
                match self.engine.link_next(link.device, clock) {
                    Ok(Some(frame)) => permit.send(frame),
                    Ok(None) => break,
                    Err(error) => {
                        failed.push((link.device, error));
                        break;
                    }
                }
            }
        }
        for (device, error) in failed {
            self.link_failed(device, error);
        }
    }

    fn close_link(&mut self, device: DeviceId) {
        if let Some(lan) = &mut self.lan {
            lan.close(device);
        }
        let result = self.engine.link_closed(device, self.host.clock());
        self.check_storage(result);
    }

    fn link_failed(&mut self, device: DeviceId, error: Error) {
        self.check_storage(Err(error));
        self.close_link(device);
    }

    /// What goes wrong between two devices does not concern the relay.
    fn check_storage(&mut self, result: crate::Result<()>) {
        match result {
            Ok(()) | Err(Error::Core(_) | Error::Relay(_)) => {}
            Err(error) => self.host.storage_failed(error),
        }
    }

    async fn use_lan(&mut self, is_used: bool) {
        if is_used == self.lan.is_some() {
            return;
        }
        if is_used {
            self.lan = Some(Lan::start(self.keep_alive).await);
            self.follow_lan();
        } else if let Some(lan) = self.lan.take() {
            let devices: Vec<_> = lan.links().map(|link| link.device).collect();
            drop(lan);
            for device in devices {
                self.close_link(device);
            }
        }
    }

    fn follow_lan(&mut self) {
        let clock = self.host.clock();
        if let Some(lan) = &mut self.lan {
            lan.follow(&self.engine, clock);
        }
    }

    fn lan_event(&mut self, event: LanEvent) {
        let clock = self.host.clock();
        let Some(lan) = &mut self.lan else { return };
        match event {
            LanEvent::Ask(question) => question(&self.engine, clock),
            LanEvent::Frame(link, frame) => {
                let Some(device) = lan.device(link) else { return };
                if let Err(error) = self.engine.link_received(device, frame, clock) {
                    self.link_failed(device, error);
                }
                self.follow_relay();
                return;
            }
            // `flush` uses it.
            LanEvent::Room => return,
            LanEvent::Opened(link, hello) => {
                let device = link.device;
                // A connection that is not used must not close the one that works.
                if self.engine.can_link(&hello, clock)
                    && lan.accepts(&link, self.engine.membership().keys().device_id())
                {
                    match self.engine.link_opened(hello, clock) {
                        Ok(()) => lan.opened(link),
                        Err(error) => self.link_failed(device, error),
                    }
                }
            }
            LanEvent::Closed(link) => {
                if let Some(device) = lan.device(link) {
                    self.close_link(device);
                }
            }
            LanEvent::Found(name, addresses) => lan.found(name, addresses),
            LanEvent::Lost(name) => lan.lost(&name),
            LanEvent::Called(name) => lan.called(&name),
        }
        self.follow_lan();
    }

    /// Connects to the relay of the book, which may just have changed.
    fn follow_relay(&mut self) {
        let was_removed = std::mem::replace(&mut self.is_removed, self.engine.is_removed());
        if self.engine.relay() == self.relay.as_ref() {
            self.leave_at = None;
            if was_removed && !self.is_removed && matches!(self.connection, Connection::Closed(_)) {
                self.failures = 0;
                self.open();
            }
            return;
        }
        // The other devices learn the change from the old relay: it must have it first.
        if matches!(&self.connection, Connection::Open(open) if open.accepted_at.is_some()) && !self.engine.is_settled()
        {
            let leave_at = *self.leave_at.get_or_insert_with(|| Instant::now() + LEAVE_TIMEOUT);
            if Instant::now() < leave_at {
                return;
            }
        }
        self.leave_at = None;
        if self.relay.is_some() {
            self.engine.disconnected();
        }
        self.relay = self.engine.relay().cloned();
        self.failures = 0;
        if self.relay.is_some() && self.is_removed {
            // The relay most likely refuses it, but someone may undo it.
            self.connection = Connection::Closed(Instant::now() + REFUSED_RETRY);
            self.host.link(Link::Waiting(RelayError::Revoked));
        } else if self.relay.is_some() {
            self.open();
        } else {
            self.connection = Connection::None;
            self.host.link(Link::NoRelay);
        }
    }

    fn open(&mut self) {
        let Some(relay) = self.relay.clone() else { return };
        let connector = self.connector.clone();
        self.connection =
            Connection::Opening(tokio::spawn(async move { connector.open(&relay, "connect").await.map(Box::new) }));
        self.host.link(Link::Connecting);
    }

    fn opened(&mut self, socket: Socket) {
        let (sink, receiver) = socket.0.split();
        let (sender, messages) = mpsc::unbounded_channel();
        let writer = tokio::spawn(write(sink, messages));
        let check_at = Instant::now() + super::ANSWER_TIMEOUT;
        let (is_waiting_for_pong, accepted_at) = (false, None);
        let open = Open { receiver, sender, writer, check_at, is_waiting_for_pong, accepted_at };
        self.connection = Connection::Open(Box::new(open));
    }

    fn received(&mut self, received: Option<Received>) {
        let Connection::Open(open) = &mut self.connection else { return };
        // Whatever it is, the connection works.
        open.is_waiting_for_pong = false;
        if open.accepted_at.is_some() {
            open.check_at = Instant::now() + self.keep_alive;
        }
        let Some(Received::Frame(frame)) = received else { return };
        let clock = self.host.clock();
        let result = self.engine.receive(&frame, clock);
        self.check(result);
        if let Connection::Open(open) = &mut self.connection
            && open.accepted_at.is_none()
            && self.engine.is_connected()
        {
            open.accepted_at = Some(Instant::now());
            open.check_at = Instant::now() + self.keep_alive;
            self.host.link(Link::Connected);
        }
        self.follow_relay();
    }

    /// Closes the connection if the engine failed.
    fn check(&mut self, result: crate::Result<()>) {
        match result {
            Ok(()) => {}
            Err(Error::Core(_) | Error::Relay(_)) => self.closed(RelayError::Unexpected),
            Err(error) => {
                self.host.storage_failed(error);
                self.closed(RelayError::Unreachable);
            }
        }
    }

    fn connection_time(&mut self) {
        match &mut self.connection {
            Connection::Closed(_) => self.open(),
            Connection::Open(open) if open.accepted_at.is_some() && !open.is_waiting_for_pong => {
                open.is_waiting_for_pong = true;
                open.check_at = Instant::now() + PONG_TIMEOUT;
                let _ = open.sender.send(Message::text("ping"));
            }
            Connection::Open(_) => self.closed(RelayError::Unreachable),
            Connection::None | Connection::Opening(_) => {}
        }
    }

    fn check_connection(&mut self) {
        self.failures = 0;
        if let Connection::Open(open) = &self.connection
            && (open.is_waiting_for_pong || open.accepted_at.is_none())
        {
            return;
        }
        self.connection_time();
    }

    fn closed(&mut self, error: RelayError) {
        if matches!(self.connection, Connection::None | Connection::Closed(_)) {
            return;
        }
        // The events first: they do not depend on the connection.
        self.flush();
        self.engine.disconnected();
        if let Connection::Open(open) = &self.connection
            && open.accepted_at.is_some_and(|time| time.elapsed() >= STABLE_AFTER)
        {
            self.failures = 0;
        }
        let growing = FIRST_RETRY.saturating_mul(2_u32.saturating_pow(self.failures));
        let exponential = growing.min(LAST_RETRY);
        self.failures = self.failures.saturating_add(1);
        let wait = match error {
            _ if self.engine.is_removed() => REFUSED_RETRY,
            RelayError::Busy | RelayError::Replaced | RelayError::OutOfService => exponential.max(BUSY_RETRY),
            RelayError::Refused
            | RelayError::Revoked
            | RelayError::NotSetUp
            | RelayError::NoSetupCode
            // A device that was just paired can come before the relay knows it.
            | RelayError::NotARelay => growing.min(REFUSED_RETRY),
            RelayError::Unreachable | RelayError::PeerLeft | RelayError::NobodyThere | RelayError::Unexpected => exponential,
        };
        // So that all the devices do not come back at the same moment.
        self.connection = Connection::Closed(Instant::now() + wait.mul_f64(1.0 + jitter() / 4.0));
        self.host.link(Link::Waiting(error));
    }
}

/// A random number between 0 and 1.
fn jitter() -> f64 {
    let byte = navette_core::rng::system_rng().map_or(128, |mut rng| navette_core::rng::random::<1>(&mut rng)[0]);
    f64::from(byte) / 255.0
}
