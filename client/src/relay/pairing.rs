//! Pairing a new device, through the relay or directly (`docs/protocol.md` §9.2).

use super::{Connector, RelayError, Socket};
use crate::Result;
use crate::lan::{Counts, Permit, connect, own_addresses, read_message, write_message};
use navette_core::device::{DeviceKeys, DeviceRecord};
use navette_core::invitation::{Invitation, Rendezvous};
use navette_core::pairing::{CheckWords, Inviter, InviterReady, Joined, Joiner, JoinerReady};
use navette_core::relay_frame::{self, FromRelay};
use navette_core::relay_url::RelayUrl;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt as _;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

/// The relay closes a pairing after this time.
const LIFETIME: Duration = Duration::from_secs(120);
const FIRST_WORD: Duration = Duration::from_secs(3);
/// How many of those that call are listened to at the same time.
const MAX_CALLERS: usize = 16;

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
                let mut meeting = Meeting::open(connector, invitation, &relay).await?;
                meeting.send(&[]).await?;
                is_open();
                let message = meeting.receive().await?;
                Ok((meeting, message))
            }
            Self::Local(listener) => {
                is_open();
                let meeting_point = invitation.rendezvous_id();
                let wait = async {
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
                            // Only who scanned the code knows the meeting point: the others do not end the invitation.
                            Some(caller) = callers.join_next() => if let Ok(Ok(Some((stream, message)))) = caller {
                                return Ok((Meeting::Local(stream), message));
                            },
                        }
                    }
                };
                tokio::time::timeout(LIFETIME, wait).await.unwrap_or(Err(RelayError::PeerLeft.into()))
            }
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

/// A new device that scanned the QR code of this one: the person compares the words.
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

/// Waits for the new device. `is_open` is called once the QR code can be shown. Dropping the future cancels the
/// invitation.
///
/// # Errors
/// If the relay cannot be reached, or if another device than the one that scanned the code came: the invitation is over.
pub async fn invite(
    connector: &Connector,
    place: Place,
    inviter: Inviter,
    keys: &DeviceKeys,
    now: impl Fn() -> u64,
    is_open: impl FnOnce(),
) -> Result<Invited> {
    let (mut meeting, message) = place.meet(connector, inviter.invitation(), is_open).await?;
    let (mut handshake, answer) = inviter.answer(keys, &message, now())?;
    meeting.send(&answer).await?;
    loop {
        let message = meeting.receive().await?;
        if let Some(ready) = handshake.receive(&message, now())? {
            return Ok(Invited { meeting, ready });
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
    /// Sends the messages given by [`crate::engine::Engine::add_device`].
    ///
    /// # Errors
    /// If the new device is not there anymore. It is in the book already: the person should remove it and try again.
    pub async fn finish(mut self, messages: Vec<Vec<u8>>) -> Result<()> {
        for message in messages {
            self.0.send(&message).await?;
        }
        self.0.close().await;
        Ok(())
    }
}

/// This device scanned a QR code: the person compares the words.
pub struct Joining {
    meeting: Meeting,
    ready: JoinerReady,
}

impl std::fmt::Debug for Joining {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Joining(<redacted>)")
    }
}

/// Meets the device that shows the QR code.
///
/// # Errors
/// If the relay cannot be reached, or if the other device is not the one that showed the code.
pub async fn join(
    connector: &Connector,
    invitation: Invitation,
    keys: &DeviceKeys,
    record: &DeviceRecord,
) -> Result<Joining> {
    let mut meeting = match invitation.rendezvous() {
        Rendezvous::Relay(relay) => Meeting::open(connector, &invitation, relay).await?,
        Rendezvous::Local { addresses, port } => {
            let addresses: Vec<_> =
                addresses.iter().filter_map(|address| Some(SocketAddr::new(address.parse().ok()?, *port))).collect();
            let mut meeting = Meeting::Local(connect(&addresses).await.ok_or(RelayError::Unreachable)?);
            meeting.send(&invitation.rendezvous_id()).await?;
            meeting
        }
    };
    let (joiner, first) = Joiner::new(invitation, keys)?;
    meeting.send(&first).await?;
    let answer = meeting.receive().await?;
    let (ready, messages) = joiner.read_answer(keys, record, &answer)?;
    for message in messages {
        meeting.send(&message).await?;
    }
    Ok(Joining { meeting, ready })
}

impl Joining {
    /// The words to compare with those of the other screen.
    #[must_use]
    pub fn words(&self) -> CheckWords {
        self.ready.words()
    }

    /// Receives the book. Only call this once the person has confirmed the words on this device.
    ///
    /// # Errors
    /// If the person refused on the other device, or if the book is not valid.
    pub async fn finish(mut self) -> Result<Joined> {
        while !self.ready.receive(&self.meeting.receive().await?)? {}
        self.meeting.close().await;
        Ok(self.ready.finish()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navette_core::device::DeviceKind;
    use navette_core::rng::system_rng;
    use navette_core::words::Language;

    #[tokio::test]
    async fn a_stranger_does_not_end_the_invitation() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut rng = system_rng().unwrap();
        let (inviter, joiner) = (DeviceKeys::generate(&mut rng), DeviceKeys::generate(&mut rng));
        let place = Rendezvous::Local { addresses: vec!["127.0.0.1".into()], port };
        let invitation = Invitation::new(&mut rng, inviter.device_id(), place, Language::English, 1_000);
        let mut strangers = Vec::new();
        for bytes in [&[][..], &[0, 0], &[0, 16, 1, 2, 3], &[0, 1, 5, 0, 0]] {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
            stream.write_all(bytes).await.unwrap();
            strangers.push(stream);
        }
        let connector = Connector::new([]).unwrap();
        let record = joiner.record(DeviceKind::Phone, "Phone").unwrap();
        let (welcomed, joining) = tokio::join!(
            invite(&connector, Place::Local(listener), Inviter::new(invitation.clone()), &inviter, || 1_000, || ()),
            join(&connector, invitation, &joiner, &record),
        );
        assert_eq!(welcomed.unwrap().ready.words(), joining.unwrap().words());
    }
}
