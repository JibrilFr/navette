//! Bridge between Navette and its Android app.
//!
//! UniFFI generates the Kotlin side from what is exported here. Only thin wrappers live in this crate: all the logic is
//! in `navette-client` and `navette-core`.

mod types;

pub use types::*;

use navette_client::app::{App, Config, Platform, ReceivedCopy, ReceivedMessage};
use navette_client::engine::Clock;
use navette_client::storage::SecretStore;
use navette_client::{cloudflare, updates};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use zeroize::Zeroizing;

uniffi::setup_scaffolding!();

/// Returns the version of the Navette core linked into the app.
#[uniffi::export]
#[must_use]
pub fn core_version() -> String {
    navette_core::crate_version().to_owned()
}

/// The protected storage could not do its work.
#[derive(Debug, uniffi::Error)]
pub enum StorageProblem {
    /// Why, for the logs. It must not contain a secret.
    Failed {
        /// The name of the error.
        reason: String,
    },
}

impl std::fmt::Display for StorageProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self::Failed { reason } = self;
        f.write_str(reason)
    }
}

impl std::error::Error for StorageProblem {}

impl From<uniffi::UnexpectedUniFFICallbackError> for StorageProblem {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed { reason: error.reason }
    }
}

/// The protected storage of keys, made with the Android Keystore.
#[uniffi::export(with_foreign)]
pub trait ProtectedStorage: Send + Sync {
    /// Reads a secret, if it exists.
    ///
    /// # Errors
    /// If the storage does not work.
    fn read(&self, name: String) -> Result<Option<Vec<u8>>, StorageProblem>;
    /// Writes a secret, instead of the previous one.
    ///
    /// # Errors
    /// If the storage does not work.
    fn write(&self, name: String, secret: Vec<u8>) -> Result<(), StorageProblem>;
    /// Erases a secret for good.
    ///
    /// # Errors
    /// If the storage does not work.
    fn erase(&self, name: String) -> Result<(), StorageProblem>;
}

struct Secrets(Arc<dyn ProtectedStorage>);

fn failed(problem: StorageProblem) -> navette_client::Error {
    let StorageProblem::Failed { reason } = problem;
    navette_client::Error::ProtectedStorage(reason)
}

impl SecretStore for Secrets {
    fn get(&self, name: &str) -> navette_client::Result<Option<Zeroizing<Vec<u8>>>> {
        Ok(self.0.read(name.to_owned()).map_err(failed)?.map(Zeroizing::new))
    }
    fn set(&self, name: &str, secret: &[u8]) -> navette_client::Result<()> {
        self.0.write(name.to_owned(), secret.to_vec()).map_err(failed)
    }
    fn delete(&self, name: &str) -> navette_client::Result<()> {
        self.0.erase(name.to_owned()).map_err(failed)
    }
}

/// What Android does for the app. These functions return quickly and never call [`Navette`].
#[uniffi::export(with_foreign)]
pub trait AndroidPlatform: Send + Sync {
    /// Unix time, in milliseconds.
    fn wall_clock(&self) -> u64;
    /// Milliseconds since the phone started, asleep or not.
    fn steady_clock(&self) -> u64;
    /// Something to show changed: read [`Navette::state`] again.
    fn changed(&self);
    /// Puts something on the clipboard.
    fn clipboard(&self, device: String, content: ExchangeContent, one_time: bool, sensitive: bool);
    /// Does what another device asks, if the person allowed it.
    fn message(&self, device_id: String, message: Message);
    /// Saves a file, then calls [`Navette::file_saved`] from another thread.
    fn file(&self, file: IncomingFile);
    /// Something sent will not reach every device. Without an exchange, it was an answer to a notification.
    fn not_delivered(&self, exchange: Option<Exchange>);
}

struct Android(Arc<dyn AndroidPlatform>);

impl Platform for Android {
    fn clock(&self) -> Clock {
        Clock { wall: self.0.wall_clock(), steady: self.0.steady_clock() }
    }
    fn changed(&self) {
        self.0.changed();
    }
    fn clipboard(&self, copy: ReceivedCopy) {
        self.0.clipboard(copy.device, copy.content, copy.one_time, copy.sensitive);
    }
    fn message(&self, message: ReceivedMessage) {
        self.0.message(message.device_id, message.message);
    }
    fn file(&self, file: navette_client::app::IncomingFile) {
        self.0.file(file.into());
    }
    fn not_delivered(&self, exchange: Option<Exchange>) {
        self.0.not_delivered(exchange);
    }
}

/// The app, without its screens. Its functions can wait for the storage or the network: never call them from the main
/// thread.
#[derive(Debug, uniffi::Object)]
pub struct Navette(App);

#[uniffi::export]
impl Navette {
    /// Opens what is stored in this directory, and connects if this device has a network.
    ///
    /// `test_certificate` is the certificate of a relay that runs on the computer of a developer.
    ///
    /// # Errors
    /// If the storage does not work.
    #[uniffi::constructor]
    pub fn open(
        directory: String,
        secrets: Arc<dyn ProtectedStorage>,
        platform: Arc<dyn AndroidPlatform>,
        test_certificate: Option<Vec<u8>>,
    ) -> Result<Self, Failure> {
        let certificate = test_certificate.and_then(|pem| navette_client::app::certificate_from_pem(&pem));
        let config = Config {
            directory: directory.into(),
            secrets: Arc::new(Secrets(secrets)),
            platform: Arc::new(Android(platform)),
            // Mobile networks forget a silent connection after five minutes or more.
            keep_alive: Duration::from_mins(4),
            // Android may have to ask the person first.
            local_network: false,
            extra_certificates: certificate.into_iter().collect(),
        };
        App::open(config).map(Self)
    }

    /// What to show now.
    #[must_use]
    pub fn state(&self) -> State {
        self.0.state()
    }

    /// See [`App::check_connection`].
    pub fn check_connection(&self) {
        self.0.check_connection();
    }

    /// See [`App::create`].
    ///
    /// # Errors
    /// If the relay cannot be used.
    pub fn create(
        &self,
        relay: &str,
        code: &str,
        name: &str,
        kind: DeviceKind,
        language: Language,
    ) -> Result<String, Failure> {
        self.0.create(relay, code, name, kind, language)
    }

    /// See [`App::create_local`].
    ///
    /// # Errors
    /// If this device already has a network, or if the name is not valid.
    pub fn create_local(&self, name: &str, kind: DeviceKind) -> Result<(), Failure> {
        self.0.create_local(name, kind)
    }

    /// See [`App::use_local_network`].
    pub fn use_local_network(&self, is_used: bool) {
        self.0.use_local_network(is_used);
    }

    /// See [`App::start_recovery`].
    ///
    /// # Errors
    /// If the relay cannot be used, or if the words are wrong.
    pub fn start_recovery(&self, relay: &str, words: &str) -> Result<Vec<Device>, Failure> {
        self.0.start_recovery(relay, words)
    }

    /// See [`App::finish_recovery`].
    ///
    /// # Errors
    /// If the relay cannot be used anymore.
    pub fn finish_recovery(&self, kept: &[String], name: &str, kind: DeviceKind) -> Result<(), Failure> {
        self.0.finish_recovery(kept, name, kind)
    }

    /// See [`App::leave`].
    ///
    /// # Errors
    /// If the storage fails.
    pub fn leave(&self) -> Result<(), Failure> {
        self.0.leave()
    }

    /// See [`App::invite`].
    ///
    /// # Errors
    /// If this device cannot invite.
    pub fn invite(&self, by_code: bool) -> Result<(), Failure> {
        self.0.invite(by_code)
    }

    /// See [`App::join`].
    ///
    /// # Errors
    /// If the code is not valid.
    pub fn join(&self, code: &str, relay: &str, name: &str, kind: DeviceKind) -> Result<(), Failure> {
        self.0.join(code, relay, name, kind)
    }

    /// See [`App::answer_icons`].
    pub fn answer_icons(&self, are_same: bool) {
        self.0.answer_icons(are_same);
    }

    /// See [`App::close_pairing`].
    pub fn close_pairing(&self) {
        self.0.close_pairing();
    }

    /// See [`App::rename`].
    ///
    /// # Errors
    /// If the name is not valid.
    pub fn rename(&self, device: &str, name: &str) -> Result<(), Failure> {
        self.0.rename(device, name)
    }

    /// See [`App::remove`].
    ///
    /// # Errors
    /// If it is not allowed.
    pub fn remove(&self, device: &str) -> Result<(), Failure> {
        self.0.remove(device)
    }

    /// See [`App::share_clipboard`].
    ///
    /// # Errors
    /// If there is no such device.
    pub fn share_clipboard(&self, from: &str, to: &str, is_shared: bool) -> Result<(), Failure> {
        self.0.share_clipboard(from, to, is_shared)
    }

    /// See [`App::copied`].
    ///
    /// # Errors
    /// If it cannot be sent.
    pub fn copied(&self, content: ExchangeContent, is_sensitive: bool) -> Result<bool, Failure> {
        self.0.copied(content, is_sensitive)
    }

    /// See [`App::send_clipboard`].
    ///
    /// # Errors
    /// If it cannot be sent.
    pub fn send_clipboard(
        &self,
        content: ExchangeContent,
        is_sensitive: bool,
        one_time: bool,
    ) -> Result<String, Failure> {
        self.0.send_clipboard(content, is_sensitive, one_time)
    }

    /// See [`App::send_text`].
    ///
    /// # Errors
    /// If it cannot be sent.
    pub fn send_text(&self, text: String, devices: &[String]) -> Result<String, Failure> {
        self.0.send_text(text, devices)
    }

    /// See [`App::tell_computers`].
    ///
    /// # Errors
    /// If this device has no network.
    pub fn tell_computers(&self, message: Message) -> Result<bool, Failure> {
        self.0.tell_computers(message)
    }

    /// See [`App::send_message`].
    ///
    /// # Errors
    /// If the device is not connected.
    pub fn send_message(&self, message: Message, device: &str) -> Result<(), Failure> {
        self.0.send_message(message, device)
    }

    /// See [`App::max_file_len`].
    ///
    /// # Errors
    /// If this device has no network.
    pub fn max_file_len(&self, devices: &[String]) -> Result<u64, Failure> {
        self.0.max_file_len(devices)
    }

    /// See [`App::send_files`].
    ///
    /// # Errors
    /// If there is no such device.
    pub fn send_files(&self, files: Vec<OutgoingFile>, devices: &[String]) -> Result<SentFiles, Failure> {
        self.0.send_files(files.into_iter().map(Into::into).collect(), devices)
    }

    /// See [`App::resend`].
    ///
    /// # Errors
    /// If it is not there anymore.
    pub fn resend(&self, id: &str) -> Result<String, Failure> {
        self.0.resend(id)
    }

    /// See [`App::cancel`].
    ///
    /// # Errors
    /// If there is nothing to stop anymore.
    pub fn cancel(&self, id: &str) -> Result<(), Failure> {
        self.0.cancel(id)
    }

    /// See [`App::exchange`].
    #[must_use]
    pub fn exchange(&self, id: &str) -> Option<Exchange> {
        self.0.exchange(id)
    }

    /// See [`App::file_saved`].
    ///
    /// # Errors
    /// If the storage fails.
    pub fn file_saved(&self, id: &str, location: &str) -> Result<(), Failure> {
        self.0.file_saved(id, location)
    }

    /// See [`App::history`].
    #[must_use]
    pub fn history(&self) -> Vec<Exchange> {
        self.0.history()
    }

    /// See [`App::exchange_content`].
    ///
    /// # Errors
    /// If it was forgotten.
    pub fn exchange_content(&self, id: &str) -> Result<ExchangeContent, Failure> {
        self.0.exchange_content(id)
    }

    /// See [`App::forget_exchanges`].
    #[expect(clippy::needless_pass_by_value, reason = "UniFFI has no optional reference")]
    pub fn forget_exchanges(&self, id: Option<String>) {
        self.0.forget_exchanges(id.as_deref());
    }
}

/// Draws a text as a QR code: its rows, where `true` is dark. It is empty if the text is too long.
#[uniffi::export]
#[must_use]
pub fn qr_code(text: &str) -> Vec<Vec<bool>> {
    navette_client::app::qr_code(text)
}

/// Writes the page with the recovery words as a PDF file. The texts are already translated.
#[uniffi::export]
#[must_use]
pub fn recovery_sheet(title: &str, explanation: &str, relay: &str, words: &str) -> Vec<u8> {
    navette_client::sheet::Sheet { title, explanation, relay, words }.to_pdf().to_vec()
}

/// The page of Cloudflare that creates a key to install a relay.
#[uniffi::export]
#[must_use]
pub fn relay_key_page() -> String {
    cloudflare::KEY_PAGE.to_owned()
}

/// See [`cloudflare::install`].
///
/// # Errors
/// If the key cannot do that, or if Cloudflare cannot be reached.
#[uniffi::export]
pub fn install_relay(key: String, setup_code: &str) -> Result<String, Failure> {
    cloudflare::install(&Zeroizing::new(key), setup_code)
}

/// See [`cloudflare::update`].
///
/// # Errors
/// If the key cannot do that, or if Cloudflare cannot be reached.
#[uniffi::export]
pub fn update_relay(key: String, relay: &str) -> Result<(), Failure> {
    cloudflare::update(&Zeroizing::new(key), relay)
}

/// See [`cloudflare::is_old`].
///
/// # Errors
/// If the relay cannot be reached.
#[uniffi::export]
pub fn is_relay_old(relay: &str) -> Result<bool, Failure> {
    cloudflare::is_old(relay)
}

/// See [`updates::check`].
///
/// # Errors
/// If GitHub cannot be reached.
#[uniffi::export]
pub fn check_update(current: &str) -> Result<Option<Update>, Failure> {
    updates::check(current, updates::System::Android)
}

/// Follows a download.
#[uniffi::export(with_foreign)]
pub trait DownloadProgress: Send + Sync {
    /// This number of bytes is there. Returns false to stop.
    fn on_bytes(&self, done: u64) -> bool;
}

/// See [`updates::download`].
///
/// # Errors
/// If GitHub cannot be reached, if the disk is full, if the file is not the right one, or if it was stopped.
#[uniffi::export]
#[expect(clippy::needless_pass_by_value, reason = "UniFFI gives these by value")]
pub fn download_update(update: Update, path: &str, progress: Arc<dyn DownloadProgress>) -> Result<(), Failure> {
    updates::download(&update, Path::new(path), |done| progress.on_bytes(done))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_the_core_version() {
        assert_eq!(core_version(), navette_core::crate_version());
    }
}
