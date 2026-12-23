//! Pairing a new device, through the relay or directly (`docs/protocol.md` §9.2).

use super::{Connector, RelayError, Socket};
use crate::lan::{Counts, Permit, connect, meeting, own_addresses, read_message, write_message};
use crate::{Error, Result};
use navette_core::Error as CoreError;
use navette_core::device::{DeviceKeys, DeviceRecord};
use navette_core::icons::CheckIcons;
use navette_core::invitation::{Invitation, Rendezvous};
use navette_core::pairing::{Inviter, InviterEnd, InviterReady, InviterStep, Joined, Joiner, JoinerReady};
use navette_core::relay_frame::{self, FromRelay};
use navette_core::relay_url::RelayUrl;
use navette_core::rng::system_rng;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt as _;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

/// The relay closes a pairing after this time.
const LIFETIME: Duration = Duration::from_secs(120);
const FIRST_WORD: Duration = Duration::from_secs(3);
/// How many of those that call are listened to at the same time.
const MAX_CALLERS: usize = 16;
/// The handshake must finish this soon, and the other device must answer the first message this soon.
const HANDSHAKE: Duration = Duration::from_secs(30);
const FIRST_ANSWER: Duration = Duration::from_secs(10);
/// How long the new device can take to say that it joined: the person confirms on it too.
const CONFIRMATION: Duration = Duration::from_secs(75);
/// Before the relay is tried again, when the connection was lost while waiting.
const RETRY: Duration = Duration::from_secs(3);
/// The relay closes a connection after 120 seconds. A waiting one is replaced before: a device that comes then still has the
/// time to pair, and the person to compare.
const WAITING: Duration = Duration::from_secs(45);
/// The device that shows the invitation may be replacing its connection: how long to try again.
const PATIENCE: Duration = Duration::from_secs(6);
const PAUSE: Duration = Duration::from_millis(700);
/// How long the device that shows a code is searched on the local network.
const SEARCH: Duration = Duration::from_secs(8);
/// The same, when the relay can be tried next.
const SHORT_SEARCH: Duration = Duration::from_secs(4);

/// The messages exchanged between the two devices.
enum Meeting {
    /// At a meeting point of the relay.
    Relay {
        socket: Box<Socket>,
        rendezvous: [u8; 16],
    },
    Local(TcpStream),
}

impl Meeting {
    async fn open(connector: &Connector, invitation: &Invitation, relay: &RelayUrl) -> Result<Self> {
        let socket = Box::new(connector.open(relay, "pair").await?);
        Ok(Self::Relay { socket, rendezvous: invitation.rendezvous_id() })
    }

    /// Opens the meeting point, for the device that shows the invitation.
    async fn wait_at(connector: &Connector, invitation: &Invitation, relay: &RelayUrl) -> Result<Self> {
        let mut meeting = Self::open(connector, invitation, relay).await?;
        meeting.send(&[]).await?;
        Ok(meeting)
    }

    async fn send(&mut self, message: &[u8]) -> Result<()> {
        match self {
            Self::Relay { socket, rendezvous } => socket.send(relay_frame::pairing(*rendezvous, message)).await?,
            Self::Local(stream) => {
                write_message(stream, message).await.map_err(|_| RelayError::PeerLeft)?;
            }
        }
        Ok(())
    }

    async fn receive(&mut self) -> Result<Vec<u8>> {
        let receive = async {
            match self {
                Self::Relay { socket, .. } => match FromRelay::decode(&socket.wait().await?)? {
                    FromRelay::Pairing(message) => Ok(message),
                    _ => Err(RelayError::Unexpected.into()),
                },
                Self::Local(stream) => Ok(read_message(stream).await.map_err(|_| RelayError::PeerLeft)?),
            }
        };
        tokio::time::timeout(LIFETIME, receive).await.unwrap_or(Err(RelayError::PeerLeft.into()))
    }

    async fn close(self) {
        match self {
            Self::Relay { socket, .. } => socket.close().await,
            Self::Local(mut stream) => {
                let _ = stream.shutdown().await;
            }
        }
    }
}

/// Where to invite.
pub enum Place {
    /// At a meeting point of this relay.
    Relay(RelayUrl),
    /// On the local network.
    Local(TcpListener),
}

impl std::fmt::Debug for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Relay(_) => "Relay",
            Self::Local(_) => "Local",
        })
    }
}

impl Place {
    /// Listens on the local network. Returns what to write in the invitation too.
    ///
    /// # Errors
    /// If this device is not on a network.
    pub async fn local() -> Result<(Self, Rendezvous)> {
        let addresses: Vec<_> = own_addresses().iter().map(ToString::to_string).collect();
        if addresses.is_empty() {
            return Err(RelayError::Unreachable.into());
        }
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
        let port = listener.local_addr()?.port();
        Ok((Self::Local(listener), Rendezvous::Local { addresses, port }))
    }

    /// Waits for a device that says something.
    async fn meet(
        self,
        connector: &Connector,
        invitation: &Invitation,
        is_open: impl FnOnce(),
    ) -> Result<(Meeting, Vec<u8>)> {
        match self {
            Self::Relay(relay) => {
                let mut meeting = Meeting::wait_at(connector, invitation, &relay).await?;
                is_open();
                loop {
                    if let Ok(Ok(message)) = tokio::time::timeout(WAITING, meeting.receive()).await {
                        return Ok((meeting, message));
                    }
                    // It must be gone before the next one opens: the relay accepts two connections only.
                    let _ = tokio::time::timeout(RETRY, meeting.close()).await;
                    meeting = loop {
                        if let Ok(meeting) = Meeting::wait_at(connector, invitation, &relay).await {
                            break meeting;
                        }
                        tokio::time::sleep(RETRY).await;
                    };
                }
            }
            Self::Local(listener) => {
                // A QR code gives the address.
                let _announcement = match invitation.rendezvous() {
                    None => meeting::announce(&invitation.local_name(), listener.local_addr()?.port()),
                    Some(_) => None,
                };
                is_open();
                listen(listener, invitation.rendezvous_id()).await
            }
        }
    }
}

async fn listen(listener: TcpListener, meeting_point: [u8; 16]) -> Result<(Meeting, Vec<u8>)> {
    let mut callers = JoinSet::new();
    let (room, counts) = (Arc::new(Semaphore::new(MAX_CALLERS)), Counts::default());
    loop {
        tokio::select! {
            caller = listener.accept(), if callers.len() < MAX_CALLERS => {
                let (stream, address) = caller?;
                let Ok(any) = Arc::clone(&room).try_acquire_owned() else { continue };
                // One device cannot take all the places.
                let Some(permit) = Permit::new(any, address.ip(), &counts) else { continue };
                callers.spawn(tokio::time::timeout(FIRST_WORD, async move {
                    let _permit = permit;
                    first_word(stream, meeting_point).await
                }));
            }
            // Only who has the invitation knows the meeting point: the others do not end it.
            Some(caller) = callers.join_next() => if let Ok(Ok(Some((stream, message)))) = caller {
                return Ok((Meeting::Local(stream), message));
            },
        }
    }
}

/// Reads the first message of a device that knows the meeting point.
async fn first_word(mut stream: TcpStream, meeting_point: [u8; 16]) -> Option<(TcpStream, Vec<u8>)> {
    if read_message(&mut stream).await.ok()? != meeting_point {
        return None;
    }
    let message = read_message(&mut stream).await.ok()?;
    Some((stream, message))
}

/// A device that has the invitation, and that waits for the answer.
pub struct Caller {
    meeting: Meeting,
    inviter: Inviter,
    message: Vec<u8>,
}

impl std::fmt::Debug for Caller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Caller(<redacted>)")
    }
}

/// A new device that has the invitation of this one: the person compares the icons.
pub struct Invited {
    meeting: Meeting,
    /// To give to [`crate::engine::Engine::add_device`] once the person has confirmed.
    pub ready: InviterReady,
}

impl std::fmt::Debug for Invited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Invited(<redacted>)")
    }
}

/// Waits for the new device, until the invitation ends. `is_open` is called once the invitation can be shown. Dropping
/// the future cancels the invitation.
///
/// # Errors
/// If the relay cannot be reached, or if nobody came.
pub async fn wait(
    connector: &Connector,
    place: Place,
    inviter: Inviter,
    now: u64,
    is_open: impl FnOnce(),
) -> Result<Caller> {
    let time = Duration::from_millis(inviter.expires_at().saturating_sub(now));
    let meet = tokio::time::timeout(time, place.meet(connector, inviter.invitation(), is_open));
    let (meeting, message) = meet.await.map_err(|_| CoreError::TooOld)??;
    Ok(Caller { meeting, inviter, message })
}

impl Caller {
    /// Checks that the device has the invitation. It is the only attempt: any other invitation shown must be dropped
    /// before.
    ///
    /// # Errors
    /// If it does not have it, or if it is too slow.
    pub async fn greet(self, keys: &DeviceKeys, now: impl Fn() -> u64) -> Result<Invited> {
        tokio::time::timeout(HANDSHAKE, self.shake(keys, now)).await.unwrap_or(Err(RelayError::PeerLeft.into()))
    }

    /// Whether it came once the invitation was over: this device may have been asleep.
    #[must_use]
    pub fn is_late(&self, now: u64) -> bool {
        now >= self.inviter.expires_at()
    }

    async fn shake(self, keys: &DeviceKeys, now: impl Fn() -> u64) -> Result<Invited> {
        let Self { mut meeting, inviter, message } = self;
        let (mut handshake, answer) = inviter.answer(&mut system_rng()?, keys, &message, now())?;
        meeting.send(&answer).await?;
        loop {
            let message = meeting.receive().await?;
            match handshake.receive(&message, now())? {
                InviterStep::Wait => {}
                InviterStep::Send(messages) => {
                    for message in messages {
                        meeting.send(&message).await?;
                    }
                }
                InviterStep::Ready(ready) => return Ok(Invited { meeting, ready: *ready }),
            }
        }
    }
}

impl Invited {
    /// Separates the device to add from the connection that will send it the book.
    #[must_use]
    pub fn split(self) -> (InviterReady, Welcoming) {
        (self.ready, Welcoming(self.meeting))
    }
}

/// The connection to a new device.
pub struct Welcoming(Meeting);

impl std::fmt::Debug for Welcoming {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Welcoming")
    }
}

impl Welcoming {
    /// Sends the messages given by [`crate::engine::Engine::add_device`], and waits until the new device has joined.
    ///
    /// # Errors
    /// If the new device is not there anymore, or if the person refused on it. It is in the book already: it must be
    /// removed.
    pub async fn finish(mut self, end: InviterEnd, messages: Vec<Vec<u8>>) -> Result<()> {
        for message in messages {
            self.0.send(&message).await?;
        }
        let answer = tokio::time::timeout(CONFIRMATION, self.0.receive()).await;
        end.confirm(&answer.map_err(|_| RelayError::PeerLeft)??)?;
        self.0.close().await;
        Ok(())
    }
}

/// This device has an invitation: the person compares the icons.
pub struct Joining {
    meeting: Meeting,
    ready: JoinerReady,
}

impl std::fmt::Debug for Joining {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Joining(<redacted>)")
    }
}

/// Meets the device that shows the invitation. With a code, it is searched on the local network, then on `relay`.
///
/// # Errors
/// If the relay cannot be reached, or if the other device is not the one that showed the invitation.
pub async fn join(
    connector: &Connector,
    invitation: Invitation,
    relay: Option<&RelayUrl>,
    keys: &DeviceKeys,
    record: &DeviceRecord,
) -> Result<Joining> {
    let relay = match invitation.rendezvous() {
        Some(Rendezvous::Relay(relay)) => Some(relay),
        Some(Rendezvous::Local { addresses, port }) => {
            let addresses = addresses.iter().filter_map(|address| Some(SocketAddr::new(address.parse().ok()?, *port)));
            return shake(call(&addresses.collect::<Vec<_>>(), &invitation).await?, &invitation, keys, record).await;
        }
        None => {
            let time = if relay.is_some() { SHORT_SEARCH } else { SEARCH };
            // Anyone around can announce this name: if it does not work, the relay may.
            if let Ok(Some(addresses)) = tokio::time::timeout(time, meeting::find(&invitation.local_name())).await
                && let Ok(meeting) = call(&addresses, &invitation).await
                && let Ok(joining) = shake(meeting, &invitation, keys, record).await
            {
                return Ok(joining);
            }
            relay
        }
    };
    let relay = relay.ok_or(RelayError::NobodyThere)?;
    let start = Instant::now();
    loop {
        let meeting = Meeting::open(connector, &invitation, relay).await?;
        match shake(meeting, &invitation, keys, record).await {
            Err(Error::Relay(RelayError::NobodyThere)) if start.elapsed() < PATIENCE => {
                tokio::time::sleep(PAUSE).await;
            }
            end => return end,
        }
    }
}

async fn call(addresses: &[SocketAddr], invitation: &Invitation) -> Result<Meeting> {
    let mut meeting = Meeting::Local(connect(addresses).await.ok_or(RelayError::Unreachable)?);
    meeting.send(&invitation.rendezvous_id()).await?;
    Ok(meeting)
}

/// The whole handshake of the new device.
async fn shake(
    mut meeting: Meeting,
    invitation: &Invitation,
    keys: &DeviceKeys,
    record: &DeviceRecord,
) -> Result<Joining> {
    let (joiner, first) = Joiner::new(invitation.clone(), keys)?;
    let answer = async {
        meeting.send(&first).await?;
        meeting.receive().await
    };
    let answer = match tokio::time::timeout(FIRST_ANSWER, answer).await {
        Ok(Ok(answer)) => answer,
        // The invitation has ended, or the code is another one.
        Err(_) | Ok(Err(Error::Relay(RelayError::PeerLeft | RelayError::Refused))) => {
            return Err(RelayError::NobodyThere.into());
        }
        Ok(Err(error)) => return Err(error),
    };
    let rest = async {
        let (check, messages) = joiner.read_answer(&mut system_rng()?, keys, record, &answer)?;
        for message in messages {
            meeting.send(&message).await?;
        }
        let (ready, messages) = check.reveal(&meeting.receive().await?)?;
        for message in messages {
            meeting.send(&message).await?;
        }
        Ok::<_, Error>(ready)
    };
    let ready = tokio::time::timeout(HANDSHAKE, rest).await.unwrap_or(Err(RelayError::PeerLeft.into()))?;
    Ok(Joining { meeting, ready })
}

impl Joining {
    /// The icons to compare with those of the other screen.
    #[must_use]
    pub fn icons(&self) -> CheckIcons {
        self.ready.icons()
    }

    /// Receives the book. Only call this once the person has confirmed the icons on this device.
    ///
    /// # Errors
    /// If the person refused on the other device, or if the book is not valid.
    pub async fn finish(mut self) -> Result<(Joined, Arrival)> {
        while !self.ready.receive(&self.meeting.receive().await?)? {}
        let (joined, messages) = self.ready.finish()?;
        Ok((joined, Arrival { meeting: self.meeting, messages }))
    }
}

/// This device joined: the other one waits for this news.
pub struct Arrival {
    meeting: Meeting,
    messages: Vec<Vec<u8>>,
}

impl std::fmt::Debug for Arrival {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Arrival")
    }
}

impl Arrival {
    /// Tells it, once the network is saved.
    ///
    /// # Errors
    /// If the other device is not there anymore: it will remove this one.
    pub async fn confirm(mut self) -> Result<()> {
        for message in &self.messages {
            self.meeting.send(message).await?;
        }
        // The other device closes first, so that nothing is lost.
        let _ = tokio::time::timeout(RETRY, self.meeting.receive()).await;
        self.meeting.close().await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navette_core::device::DeviceKind;

    #[tokio::test]
    async fn a_stranger_does_not_end_the_invitation() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut rng = system_rng().unwrap();
        let (inviter, joiner) = (DeviceKeys::generate(&mut rng), DeviceKeys::generate(&mut rng));
        let place = Rendezvous::Local { addresses: vec!["127.0.0.1".into()], port };
        let invitation = Invitation::new(&mut rng, inviter.device_id(), place);
        let mut strangers = Vec::new();
        for bytes in [&[][..], &[0, 0], &[0, 16, 1, 2, 3], &[0, 1, 5, 0, 0]] {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
            stream.write_all(bytes).await.unwrap();
            strangers.push(stream);
        }
        let connector = Connector::new([]).unwrap();
        let record = joiner.record(DeviceKind::Phone, "Phone").unwrap();
        let waiting = Inviter::new(invitation.clone(), 90_000);
        let welcome = async {
            let caller = wait(&connector, Place::Local(listener), waiting, 1_000, || ()).await?;
            caller.greet(&inviter, || 1_000).await
        };
        let (welcomed, joining) = tokio::join!(welcome, join(&connector, invitation, None, &joiner, &record));
        assert_eq!(welcomed.unwrap().ready.icons(), joining.unwrap().icons());
    }
}
