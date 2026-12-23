//! The connection to the relay (`docs/protocol.md` §8.1): a WebSocket over TLS.

mod account;
mod pairing;
mod synchronise;

pub use account::{Recovery, set_up};
pub use pairing::{Arrival, Caller, Invited, Joining, Place, join, wait};
pub use synchronise::{Action, Command, Host, Link, synchronise};

use crate::Result;
use futures_util::{SinkExt as _, StreamExt as _};
use navette_core::relay_frame::close_code as close;
use navette_core::relay_url::RelayUrl;
use rustls::ClientConfig;
use rustls::pki_types::CertificateDer;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as WebSocketError, Message};
use tokio_tungstenite::{Connector as TlsConnector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config};

/// Larger than any frame of the relay.
const MAX_FRAME_LEN: usize = 4 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long the relay can take to answer, when it must.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);

/// Why the relay cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RelayError {
    /// There is no network, or no relay at this address.
    #[error("the relay cannot be reached")]
    Unreachable,
    /// There is a server, but it is not a relay.
    #[error("this server is not a Navette relay")]
    NotARelay,
    /// It was deployed without a long enough setup code.
    #[error("the relay has no setup code")]
    NoSetupCode,
    /// No network uses it yet.
    #[error("the relay was never set up")]
    NotSetUp,
    /// The setup code is wrong, or the relay does not know this device or these recovery words.
    #[error("the relay refused")]
    Refused,
    /// Another connection of the same device took its place.
    #[error("another connection replaced this one")]
    Replaced,
    /// The device was removed, or the relay was set up again.
    #[error("the relay does not allow this device anymore")]
    Revoked,
    /// Too many connections or frames: try again after a minute.
    #[error("the relay is busy")]
    Busy,
    /// The relay failed, for example because the free plan is used up for today.
    #[error("the relay is out of service")]
    OutOfService,
    /// The other device is not there, or left.
    #[error("the other device left")]
    PeerLeft,
    /// Nobody waits with this invitation.
    #[error("nobody waits with this invitation")]
    NobodyThere,
    /// The relay did not follow the protocol.
    #[error("the relay sent something unexpected")]
    Unexpected,
}

impl RelayError {
    fn from_close(code: u16) -> Self {
        match code {
            close::REFUSED => Self::Refused,
            close::REPLACED => Self::Replaced,
            close::REVOKED => Self::Revoked,
            close::TOO_MANY => Self::Busy,
            close::PEER_LEFT => Self::PeerLeft,
            close::FAILED => Self::OutOfService,
            _ => Self::Unreachable,
        }
    }

    fn from_status(status: u16) -> Self {
        match status {
            409 => Self::NotSetUp,
            429 => Self::Busy,
            503 => Self::NoSetupCode,
            500..=599 => Self::OutOfService,
            _ => Self::NotARelay,
        }
    }
}

/// Opens connections to relays.
#[derive(Clone)]
pub struct Connector(Arc<ClientConfig>);

impl std::fmt::Debug for Connector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Connector")
    }
}

impl Connector {
    /// Trusts the usual certificate authorities, plus `extra`: the certificate of a relay run on this computer, to test.
    ///
    /// # Errors
    /// If an extra certificate cannot be used.
    pub fn new(extra: impl IntoIterator<Item = CertificateDer<'static>>) -> Result<Self> {
        let mut roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        for certificate in extra {
            roots.add(certificate).map_err(|_| RelayError::NotARelay)?;
        }
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|_| RelayError::NotARelay)?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(Self(Arc::new(config)))
    }

    /// Opens a connection for one role: `setup`, `connect`, `recover` or `pair`.
    async fn open(&self, relay: &RelayUrl, role: &str) -> std::result::Result<Socket, RelayError> {
        let host = relay.as_str().strip_prefix("https://").ok_or(RelayError::NotARelay)?;
        let config =
            WebSocketConfig::default().max_message_size(Some(MAX_FRAME_LEN)).max_frame_size(Some(MAX_FRAME_LEN));
        let tls = TlsConnector::Rustls(Arc::clone(&self.0));
        let connecting =
            connect_async_tls_with_config(format!("wss://{host}/v1/{role}"), Some(config), true, Some(tls));
        match tokio::time::timeout(CONNECT_TIMEOUT, connecting).await {
            Ok(Ok((socket, _))) => Ok(Socket(socket)),
            Ok(Err(WebSocketError::Http(response))) => Err(RelayError::from_status(response.status().as_u16())),
            Ok(Err(WebSocketError::Protocol(_))) => Err(RelayError::NotARelay),
            Ok(Err(_)) | Err(_) => Err(RelayError::Unreachable),
        }
    }
}

type Stream = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Socket(Stream);

/// Something the relay sent.
enum Received {
    Frame(Vec<u8>),
    /// The answer to a `ping`.
    Pong,
}

/// Understands a message of the WebSocket. Returns nothing for those that do not matter.
fn read(
    message: Option<std::result::Result<Message, WebSocketError>>,
) -> std::result::Result<Option<Received>, RelayError> {
    match message {
        Some(Ok(Message::Binary(bytes))) => Ok(Some(Received::Frame(bytes.into()))),
        Some(Ok(Message::Text(text))) if text.as_str() == "pong" => Ok(Some(Received::Pong)),
        Some(Ok(Message::Close(close))) => {
            Err(close.map_or(RelayError::Unreachable, |close| RelayError::from_close(close.code.into())))
        }
        Some(Ok(Message::Ping(_) | Message::Pong(_))) => Ok(None),
        Some(Ok(_)) => Err(RelayError::Unexpected),
        Some(Err(_)) | None => Err(RelayError::Unreachable),
    }
}

impl Socket {
    async fn send(&mut self, frame: Vec<u8>) -> std::result::Result<(), RelayError> {
        let sending = self.0.send(Message::Binary(frame.into()));
        match tokio::time::timeout(ANSWER_TIMEOUT, sending).await {
            Ok(Ok(())) => Ok(()),
            // The relay may have said why it closed.
            Ok(Err(_)) => Err(self.receive().await.err().unwrap_or(RelayError::Unreachable)),
            Err(_) => Err(RelayError::Unreachable),
        }
    }

    /// Waits for the next frame, as long as the relay stays connected.
    async fn wait(&mut self) -> std::result::Result<Vec<u8>, RelayError> {
        loop {
            if let Some(Received::Frame(frame)) = read(self.0.next().await)? {
                return Ok(frame);
            }
        }
    }

    /// Waits for an answer.
    async fn receive(&mut self) -> std::result::Result<Vec<u8>, RelayError> {
        tokio::time::timeout(ANSWER_TIMEOUT, self.wait()).await.unwrap_or(Err(RelayError::Unreachable))
    }

    /// Closes the connection, once everything sent before has left.
    async fn close(mut self) {
        let closing = async {
            // Whether it was closed properly does not matter anymore.
            let _ = self.0.close(None).await;
            while let Some(Ok(message)) = self.0.next().await {
                if message.is_close() {
                    // Everything arrived. The server can be slow to close the rest.
                    return;
                }
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(5), closing).await;
    }
}
