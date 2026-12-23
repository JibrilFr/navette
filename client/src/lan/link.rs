//! One direct connection: the handshake, then encrypted frames in both directions.

use super::{LanEvent, Permit, connect, read_message, write_message};
use crate::engine::{Clock, Engine};
use crate::{Error, Result};
use navette_core::Error as CoreError;
use navette_core::id::DeviceId;
use navette_core::lan::{Channel, Frame, Hello, Initiator, Responder};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::{AsyncWriteExt as _, BufReader};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const FIRST_WORD: Duration = Duration::from_secs(3);
/// How long to wait for a sign of life after having sent something.
const ASK_AFTER: Duration = Duration::from_secs(2);
const DEAD_AFTER: Duration = Duration::from_secs(20);
/// Few frames wait here, so that an urgent one leaves soon.
const QUEUE: usize = 4;

/// An open connection. Dropping it closes the connection.
pub(crate) struct Handle {
    pub(crate) id: u64,
    pub(crate) device: DeviceId,
    /// This device opened it.
    pub(crate) is_caller: bool,
    pub(crate) opened: Instant,
    pub(crate) frames: mpsc::Sender<Vec<u8>>,
}

type Events = mpsc::Sender<LanEvent>;

/// Asks something to the engine.
async fn ask<T: Send + 'static>(
    events: &Events,
    question: impl FnOnce(&Engine, Clock) -> Result<T> + Send + 'static,
) -> Result<T> {
    let (sender, answer) = oneshot::channel();
    let question = LanEvent::Ask(Box::new(move |engine, clock| {
        let _ = sender.send(question(engine, clock));
    }));
    events.send(question).await.map_err(|_| CoreError::Handshake)?;
    answer.await.map_err(|_| CoreError::Handshake)?
}

/// Calls a device, with the secret at this position, and keeps the connection until its end.
pub(super) async fn call(
    addresses: Vec<SocketAddr>,
    secret: usize,
    id: u64,
    events: Events,
    keep_alive: Duration,
) -> Result<()> {
    let mut stream = connect(&addresses).await.ok_or(CoreError::Handshake)?;
    let handshake = async {
        let (initiator, first) = ask(&events, move |engine, clock| {
            let secrets = engine.lan_secrets(clock)?;
            let secret = secrets.get(secret).ok_or(CoreError::Handshake)?;
            Ok(Initiator::new(secret, engine.membership().keys())?)
        })
        .await?;
        write_message(&mut stream, &first).await?;
        let (channel, last) = initiator.finish(&read_message(&mut stream).await?)?;
        write_message(&mut stream, &last).await?;
        greet(&mut stream, channel, &events).await
    };
    let (channel, hello) = timeout(HANDSHAKE_TIMEOUT, handshake).await.map_err(|_| CoreError::Handshake)??;
    Link { id, channel, events, keep_alive }.open(stream, hello, true).await
}

/// Answers a device, and keeps the connection until its end.
pub(super) async fn answer(
    mut stream: TcpStream,
    id: u64,
    events: Events,
    keep_alive: Duration,
    permit: Permit,
) -> Result<()> {
    let _ = stream.set_nodelay(true);
    let handshake = async {
        // The other device has it ready.
        let first = timeout(FIRST_WORD, read_message(&mut stream)).await.map_err(|_| CoreError::Handshake)??;
        let (responder, answer) = ask(&events, move |engine, clock| {
            Ok(Responder::answer(&engine.lan_secrets(clock)?, engine.membership().keys(), &first)?)
        })
        .await?;
        write_message(&mut stream, &answer).await?;
        let channel = responder.finish(&read_message(&mut stream).await?)?;
        greet(&mut stream, channel, &events).await
    };
    let (channel, hello) = timeout(HANDSHAKE_TIMEOUT, handshake).await.map_err(|_| CoreError::Handshake)??;
    drop(permit);
    Link { id, channel, events, keep_alive }.open(stream, hello, false).await
}

/// Each device says who it is.
async fn greet(stream: &mut TcpStream, channel: Channel, events: &Events) -> Result<(Channel, Hello)> {
    let (mut channel, message, network) = ask(events, move |engine, _| {
        let mut channel = channel;
        let book = engine.membership().book();
        let hello = channel.hello(engine.membership().keys(), book);
        let message = channel.seal(&hello)?;
        Ok((channel, message, book.network_id()))
    })
    .await?;
    write_message(stream, &message).await?;
    let hello = channel.open(&read_message(stream).await?)?;
    let hello = channel.read_hello(&hello, network)?;
    Ok((channel, hello))
}

struct Link {
    id: u64,
    channel: Channel,
    events: Events,
    keep_alive: Duration,
}

impl Link {
    async fn open(mut self, stream: TcpStream, hello: Hello, is_caller: bool) -> Result<()> {
        let (frames, outgoing) = mpsc::channel(QUEUE);
        let handle = Handle { id: self.id, device: hello.device(), is_caller, opened: Instant::now(), frames };
        self.say(LanEvent::Opened(handle, hello)).await?;
        let result = self.run(stream, outgoing).await;
        self.say(LanEvent::Closed(self.id)).await?;
        result
    }

    async fn say(&self, event: LanEvent) -> Result<()> {
        self.events.send(event).await.map_err(|_| Error::from(CoreError::Handshake))
    }

    /// Reading and writing work apart: a device that sends a lot must still read.
    async fn run(&mut self, stream: TcpStream, mut outgoing: mpsc::Receiver<Vec<u8>>) -> Result<()> {
        let (reader, mut writer) = stream.into_split();
        let (received, mut incoming) = mpsc::channel(QUEUE);
        let (to_write, mut messages) = mpsc::channel::<Vec<u8>>(QUEUE);
        // They stop when it is dropped.
        let mut tasks = JoinSet::new();
        tasks.spawn(async move {
            let mut reader = BufReader::with_capacity(128 * 1024, reader);
            while let Ok(message) = read_message(&mut reader).await {
                if received.send(message).await.is_err() {
                    return;
                }
            }
        });
        tasks.spawn(async move {
            while let Some(message) = messages.recv().await {
                if write_message(&mut writer, &message).await.is_err() {
                    return;
                }
            }
            let _ = writer.shutdown().await;
        });

        let mut next: Option<Vec<u8>> = None;
        // Pings and pongs.
        let mut urgent: Option<Vec<u8>> = None;
        let mut heard = Instant::now();
        let mut asked: Option<Instant> = None;
        // The first thing sent since something was heard.
        let mut waits_since: Option<Instant> = None;
        loop {
            let check_at = match (asked, waits_since) {
                (Some(asked), _) => asked + DEAD_AFTER,
                (None, Some(since)) => since + ASK_AFTER,
                (None, None) => heard + self.keep_alive,
            };
            tokio::select! {
                message = incoming.recv() => {
                    let Some(message) = message else { return Ok(()) };
                    let data = self.channel.open(&message)?;
                    heard = Instant::now();
                    (asked, waits_since) = (None, None);
                    if let Some(frame) = Frame::decode(&data)? {
                        if frame == Frame::Ping {
                            urgent = Some(Frame::Pong.encode());
                        }
                        self.say(LanEvent::Frame(self.id, frame)).await?;
                    }
                }
                frame = outgoing.recv(), if next.is_none() => match frame {
                    Some(frame) => {
                        next = Some(frame);
                        self.say(LanEvent::Room).await?;
                    }
                    // The engine does not want this connection anymore.
                    None => return Ok(()),
                },
                permit = to_write.reserve(), if urgent.is_some() || next.is_some() => {
                    let Ok(permit) = permit else { return Ok(()) };
                    if let Some(frame) = urgent.take().or_else(|| next.take()) {
                        permit.send(self.channel.seal(&frame)?);
                        waits_since.get_or_insert_with(Instant::now);
                    }
                }
                () = tokio::time::sleep_until(check_at) => {
                    if asked.is_some() {
                        return Ok(());
                    }
                    asked = Some(Instant::now());
                    urgent = Some(Frame::Ping.encode());
                }
            }
        }
    }
}
