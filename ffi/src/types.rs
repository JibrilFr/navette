//! The types of the app layer, described again for UniFFI. The compiler checks that they are the same.

use navette_client::app;

pub use navette_client::app::{
    Delivery, Device, Exchange, ExchangeContent, ExchangeKind, FailedFile, Failure, LinkState, Message, Network,
    Notification, Pairing, Problem, Ringing, SentFiles, State, Transfer, TransferStage,
};
pub use navette_client::updates::Update;
pub use navette_core::device::DeviceKind;
pub use navette_core::words::Language;

#[uniffi::remote(Enum)]
pub enum Language {
    English,
    French,
}

#[uniffi::remote(Enum)]
pub enum DeviceKind {
    Phone,
    Tablet,
    Laptop,
    Desktop,
    Other,
}

#[uniffi::remote(Error)]
pub enum Failure {
    Unreachable,
    NoLocalNetwork,
    NotARelay,
    InvalidAddress,
    NoSetupCode,
    NotSetUp,
    Refused,
    Removed,
    Busy,
    OtherDeviceLeft,
    InvalidCode,
    ExpiredCode,
    CodeNotFound,
    InvalidWords,
    InvalidName,
    TooLarge,
    TooManyItems,
    NoRecipient,
    NoNetwork,
    NotFound,
    NotAllowed,
    Storage,
    Cancelled,
    InvalidKey,
    KeyRights,
    SeveralAccounts,
    OtherAccount,
    Damaged,
    Unexpected,
}

#[uniffi::remote(Record)]
pub struct Update {
    pub version: String,
    pub address: String,
    pub length: u64,
    pub hash: String,
}

#[uniffi::remote(Record)]
pub struct State {
    pub network: Option<Network>,
    pub pairing: Pairing,
    pub transfers: Vec<Transfer>,
}

#[uniffi::remote(Enum)]
pub enum TransferStage {
    Preparing,
    Moving,
    Checking,
}

#[uniffi::remote(Record)]
pub struct Transfer {
    pub id: String,
    pub is_sent: bool,
    pub device: String,
    pub name: String,
    pub stage: TransferStage,
    pub done: u64,
    pub length: u64,
    pub speed: u64,
}

#[uniffi::remote(Record)]
pub struct Network {
    pub link: LinkState,
    pub relay: Option<String>,
    pub devices: Vec<Device>,
    pub problems: Vec<Problem>,
}

#[uniffi::remote(Enum)]
pub enum LinkState {
    Local,
    Connecting,
    Connected,
    Waiting(Failure),
}

#[uniffi::remote(Record)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub is_this: bool,
    pub is_connected: bool,
    pub last_seen: Option<u64>,
    pub receives_copies: bool,
    pub sends_copies: bool,
}

#[uniffi::remote(Enum)]
pub enum Problem {
    Conflict,
    Removed,
    Refused,
    WrongRecoveryKey,
    RelayFull,
    NeedsUpdate,
    Storage,
}

#[uniffi::remote(Enum)]
pub enum Pairing {
    None,
    Opening,
    Showing { link: String },
    ShowingCode { code: String },
    Comparing { icons: Vec<u8> },
    Finishing,
    Done,
    Failed(Failure),
}

#[uniffi::remote(Enum)]
pub enum ExchangeContent {
    Text(String),
    Image { mime_type: String, bytes: Vec<u8> },
}

#[uniffi::remote(Enum)]
pub enum ExchangeKind {
    Text { preview: String },
    Image,
    File { name: String, location: String },
}

#[uniffi::remote(Record)]
pub struct Exchange {
    pub id: String,
    pub time: u64,
    pub is_sent: bool,
    pub device: String,
    pub kind: ExchangeKind,
    pub delivery: Delivery,
}

#[uniffi::remote(Enum)]
pub enum Delivery {
    Unknown,
    Sending { devices: Vec<String> },
    Waiting { devices: Vec<String>, is_stored: bool },
    Arrived,
    Replaced,
    Missed { devices: Vec<String>, can_resend: bool },
    Refused { devices: Vec<String> },
    Cancelled,
}

#[uniffi::remote(Record)]
pub struct SentFiles {
    pub exchanges: Vec<String>,
    pub failed: Vec<FailedFile>,
}

#[uniffi::remote(Record)]
pub struct FailedFile {
    pub name: String,
    pub failure: Failure,
}

#[uniffi::remote(Record)]
pub struct Notification {
    pub key: String,
    pub app: String,
    pub app_name: String,
    pub title: String,
    pub text: String,
    pub can_reply: bool,
}

#[uniffi::remote(Enum)]
pub enum Ringing {
    Stopped,
    Started,
    NotAllowed,
}

#[uniffi::remote(Enum)]
pub enum Message {
    Call { is_active: bool },
    Ring { is_on: bool },
    Ringing(Ringing),
    Notification(Notification),
    NotificationGone { key: String },
    Reply { key: String, text: String },
    MuteApp { app: String },
    ReplyFailed { key: String },
    Link { url: String, is_shared: bool },
    AskPhoto,
}

/// A file to save where the person finds it.
#[derive(uniffi::Record)]
pub struct IncomingFile {
    /// Its identifier, for [`crate::Navette::file_saved`].
    pub id: String,
    /// The device it comes from.
    pub device: String,
    /// Its name, already safe.
    pub name: String,
    /// Its MIME type, if known.
    pub mime_type: Option<String>,
    /// Where it is now.
    pub path: String,
}

impl From<app::IncomingFile> for IncomingFile {
    fn from(file: app::IncomingFile) -> Self {
        let path = file.path.to_string_lossy().into_owned();
        Self { id: file.id, device: file.device, name: file.name, mime_type: file.mime_type, path }
    }
}

/// A file to send.
#[derive(uniffi::Record)]
pub struct OutgoingFile {
    /// Where it is.
    pub path: String,
    /// Its name.
    pub name: String,
    /// Its MIME type, if known.
    pub mime_type: Option<String>,
}

impl From<OutgoingFile> for app::OutgoingFile {
    fn from(file: OutgoingFile) -> Self {
        Self { path: file.path.into(), name: file.name, mime_type: file.mime_type }
    }
}
