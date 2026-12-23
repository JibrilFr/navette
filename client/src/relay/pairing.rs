//! Pairing a new device through the relay (`docs/protocol.md` §9.2).

use super::{Connector, RelayError, Socket};
use crate::Result;
use navette_core::Error as CoreError;
use navette_core::device::{DeviceKeys, DeviceRecord};
use navette_core::invitation::{Invitation, Rendezvous};
use navette_core::pairing::{CheckWords, Inviter, InviterReady, Joined, Joiner, JoinerReady};
use navette_core::relay_frame::{self, FromRelay};
use navette_core::relay_url::RelayUrl;
use std::time::Duration;

/// The relay closes a pairing after this time.
const LIFETIME: Duration = Duration::from_secs(120);

/// The messages exchanged at a meeting point.
struct Meeting {
    socket: Socket,
    rendezvous: [u8; 16],
}

impl Meeting {
    async fn open(connector: &Connector, invitation: &Invitation) -> Result<Self> {
        let relay = relay(invitation)?;
        Ok(Self { socket: connector.open(relay, "pair").await?, rendezvous: invitation.rendezvous_id() })
    }

    async fn send(&mut self, message: &[u8]) -> Result<()> {
        Ok(self.socket.send(relay_frame::pairing(self.rendezvous, message)).await?)
    }

    async fn receive(&mut self) -> Result<Vec<u8>> {
        let frame = tokio::time::timeout(LIFETIME, self.socket.wait()).await.unwrap_or(Err(RelayError::PeerLeft))?;
        match FromRelay::decode(&frame)? {
            FromRelay::Pairing(message) => Ok(message),
            _ => Err(RelayError::Unexpected.into()),
        }
    }
}

fn relay(invitation: &Invitation) -> Result<&RelayUrl> {
    match invitation.rendezvous() {
        Rendezvous::Relay(relay) => Ok(relay),
        Rendezvous::Local { .. } => Err(CoreError::Handshake.into()),
    }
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
    inviter: Inviter,
    keys: &DeviceKeys,
    now: impl Fn() -> u64,
    is_open: impl FnOnce(),
) -> Result<Invited> {
    let mut meeting = Meeting::open(connector, inviter.invitation()).await?;
    meeting.send(&[]).await?;
    is_open();
    let message = meeting.receive().await?;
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
        self.0.socket.close().await;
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
    let mut meeting = Meeting::open(connector, &invitation).await?;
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
        self.meeting.socket.close().await;
        Ok(self.ready.finish()?)
    }
}
