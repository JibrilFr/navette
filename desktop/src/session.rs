//! Runs the core, and connects it to Windows and to the window.

use crate::clipboard::{self, Clip, Privacy, TripleCopy};
use crate::instance::Order;
use crate::phone::Phones;
use crate::secrets::DpapiStore;
use crate::ui::{MainWindow, Model, Problem, Screen};
use crate::{downloads, integration, notify, phone, print, show};
use jiff::{ZonedDateTime, civil::Date};
use navette_client::app::{
    App, Config, Exchange, ExchangeContent, ExchangeKind, IncomingFile, OutgoingFile, Platform, ReceivedCopy,
    ReceivedMessage, State,
};
use navette_client::engine::Clock;
use navette_client::storage::SecretStore;
use navette_core::message::Message;
use navette_core::words::Language;
use slint::{ComponentHandle as _, Weak};
use std::fs::{File, Metadata};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

/// The words of a network that was created, until the person says that they are kept.
const WORDS: &str = "words-to-keep";
const SETUP_CODE: &str = "setup-code";
/// How long a one-time copy stays on the clipboard.
const ONE_TIME_LIFE: Duration = Duration::from_secs(120);
/// Time left to the app that copies.
const SETTLING: Duration = Duration::from_millis(120);
const KEEP_ALIVE: Duration = Duration::from_secs(120);

/// What the core tells.
enum Event {
    Changed,
    Copy(ReceivedCopy),
    File(IncomingFile),
    NotDelivered,
}

/// The core calls it from its own threads, and must not wait.
struct Desktop {
    started: Instant,
    events: Sender<Event>,
    /// Apart from the others: pausing a player can take long.
    messages: Sender<ReceivedMessage>,
}

impl Platform for Desktop {
    fn clock(&self) -> Clock {
        let milliseconds = |time: Duration| u64::try_from(time.as_millis()).unwrap_or(u64::MAX);
        // On Windows, an `Instant` also counts the time asleep.
        let wall = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Clock { wall: milliseconds(wall), steady: milliseconds(self.started.elapsed()) }
    }

    fn changed(&self) {
        let _ = self.events.send(Event::Changed);
    }

    fn clipboard(&self, copy: ReceivedCopy) {
        let _ = self.events.send(Event::Copy(copy));
    }

    fn file(&self, file: IncomingFile) {
        let _ = self.events.send(Event::File(file));
    }

    fn message(&self, message: ReceivedMessage) {
        let _ = self.messages.send(message);
    }

    fn not_delivered(&self, _exchange: Option<Exchange>) {
        let _ = self.events.send(Event::NotDelivered);
    }
}

/// Everything that runs behind the window.
pub(crate) struct Session {
    app: OnceLock<App>,
    secrets: Arc<DpapiStore>,
    window: Weak<MainWindow>,
    /// What the window shows, to change only what changed.
    shown: Mutex<Option<Shown>>,
    /// The files that wait for the choice of a device.
    waiting: Mutex<Vec<PathBuf>>,
    /// What was asked before the core is open.
    early: Mutex<Option<Vec<Order>>>,
    pub(crate) phones: Phones,
}

/// What the window shows. The dates are written differently the next day.
#[derive(PartialEq, Eq)]
struct Shown {
    state: State,
    history: Vec<Exchange>,
    day: Date,
}

pub(crate) type Result<T> = std::result::Result<T, Problem>;

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Session {
    /// Prepares the storage. Nothing runs yet.
    pub(crate) fn new(directory: &Path, window: &MainWindow) -> std::io::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            app: OnceLock::new(),
            secrets: Arc::new(DpapiStore::new(directory.join("secrets"))?),
            window: window.as_weak(),
            shown: Mutex::default(),
            waiting: Mutex::default(),
            early: Mutex::new(Some(Vec::new())),
            phones: Phones::default(),
        }))
    }

    /// Opens the core, then follows it and the clipboard.
    pub(crate) fn start(self: &Arc<Self>, directory: PathBuf) {
        let this = Arc::clone(self);
        thread::spawn(move || {
            // If Navette crashed, it could not do it in time.
            clipboard::erase_one_time();
            phone::clean();
            let (events, receiver) = channel();
            let (messages, waiting) = channel();
            let secrets: Arc<dyn SecretStore> = this.secrets.clone();
            let config = Config {
                directory,
                secrets,
                platform: Arc::new(Desktop { started: Instant::now(), events, messages }),
                keep_alive: KEEP_ALIVE,
                local_network: true,
                extra_certificates: test_certificate(),
            };
            let Ok(app) = App::open(config) else {
                this.on_window(|window| {
                    window.global::<Model>().set_is_broken(true);
                    show::open(window);
                });
                return;
            };
            let _ = this.app.set(app);
            this.restore_words();
            this.refresh();
            this.on_window(|window| window.global::<Model>().set_is_ready(true));
            let early = lock(&this.early).take();
            for order in early.into_iter().flatten() {
                this.obey(order);
            }
            let watcher = Arc::clone(&this);
            thread::spawn(move || watcher.watch_clipboard());
            let sleeper = Arc::clone(&this);
            thread::spawn(move || sleeper.watch_sleep());
            let phones = Arc::clone(&this);
            thread::spawn(move || {
                for message in waiting {
                    phones.phones.receive(&phones, message);
                }
            });
            this.follow(&receiver);
        });
    }

    pub(crate) fn app(&self) -> Result<&App> {
        self.app.get().ok_or(Problem::Busy)
    }

    /// Does something in the thread of the window.
    pub(crate) fn on_window(&self, action: impl FnOnce(&MainWindow) + Send + 'static) {
        // It only fails when Navette is closing.
        let _ = self.window.upgrade_in_event_loop(move |window| action(&window));
    }

    /// Does what the person asked, without blocking the window, then says what went wrong.
    pub(crate) fn run(self: &Arc<Self>, action: impl FnOnce(&Arc<Self>) -> Result<()> + Send + 'static) {
        self.on_window(|window| {
            let model = window.global::<Model>();
            model.set_is_busy(true);
            model.set_problem(Problem::None);
        });
        let this = Arc::clone(self);
        thread::spawn(move || {
            let result = action(&this);
            this.on_window(move |window| {
                let model = window.global::<Model>();
                model.set_is_busy(false);
                model.set_problem(result.err().unwrap_or(Problem::None));
            });
        });
    }

    /// Runs as long as the core does.
    fn follow(self: &Arc<Self>, events: &Receiver<Event>) {
        while let Ok(event) = events.recv() {
            let mut has_changed = false;
            // Many changes in a row are shown once.
            for event in std::iter::once(event).chain(events.try_iter()) {
                match event {
                    Event::Changed => has_changed = true,
                    Event::Copy(copy) => self.place(copy),
                    Event::File(file) => self.save(&file),
                    Event::NotDelivered => notify::tell(self, |texts| (texts.invoke_not_delivered(), None), None),
                }
            }
            if has_changed {
                self.refresh();
            }
        }
    }

    fn refresh(&self) {
        let Ok(app) = self.app() else { return };
        self.follow_phones(app);
        // Held until the end, so that an older state never comes after.
        let mut shown = lock(&self.shown);
        let (state, history, day) = (app.state(), app.history(), ZonedDateTime::now().date());
        let same_day = shown.as_ref().filter(|shown| shown.day == day);
        let has_new_state = same_day.is_none_or(|shown| shown.state != state);
        let has_new_history = same_day.is_none_or(|shown| shown.history != history);
        *shown = Some(Shown { state: state.clone(), history: history.clone(), day });
        self.on_window(move |window| {
            if has_new_state {
                show::state(window, &state);
            }
            if has_new_history {
                show::history(window, &history);
            }
        });
    }

    fn follow_phones(&self, app: &App) {
        let devices = app.state().network.map_or_default(|network| network.devices);
        self.phones
            .follow(&devices.iter().filter(|device| device.is_connected).map(|device| device.id.as_str()).collect());
        self.phones.keep(&devices.iter().map(|device| device.id.as_str()).collect());
    }

    /// Puts a copy that arrived on the clipboard.
    fn place(self: &Arc<Self>, copy: ReceivedCopy) {
        let ReceivedCopy { device, content, one_time, sensitive } = copy;
        let privacy = match (one_time, sensitive) {
            (true, _) => Privacy::OneTime,
            (false, true) => Privacy::Private,
            (false, false) => Privacy::None,
        };
        match clipboard::place(&content, privacy) {
            Ok(placed) => {
                if let Some(placed) = placed.filter(|_| one_time) {
                    // Windows does not say when it is pasted.
                    thread::spawn(move || {
                        thread::sleep(ONE_TIME_LIFE);
                        // Another app may be using the clipboard.
                        while clipboard::erase(placed).is_err() {
                            thread::sleep(Duration::from_secs(1));
                        }
                    });
                }
                if integration::choice(integration::NOTIFIES_COPIES) {
                    let device = device.into();
                    notify::tell(self, move |texts| (texts.invoke_copy_from(device), None), None);
                }
            }
            Err(_) => notify::tell(self, |texts| (texts.invoke_not_copied(), None), None),
        }
    }

    fn save(self: &Arc<Self>, file: &IncomingFile) {
        let folder = dirs::download_dir().map(|folder| folder.join("Navette"));
        let saved = folder.and_then(|folder| downloads::save(&file.path, &folder, &file.name, &file.id).ok());
        let name = file.name.clone();
        let Some(path) = saved else {
            // It stays in the core, and is given again at the next start.
            notify::tell(self, move |texts| (texts.invoke_file_not_saved(), Some(name)), None);
            return;
        };
        if let Ok(app) = self.app() {
            // If this fails, the file is given again: it is better there twice than lost.
            let _ = app.file_saved(&file.id, &path.to_string_lossy());
        }
        let device = file.device.clone().into();
        notify::tell(self, move |texts| (texts.invoke_file_from(device), Some(name)), Some(path));
    }

    /// Sends what is copied, as long as Navette runs.
    fn watch_clipboard(self: &Arc<Self>) {
        loop {
            if let Ok(monitor) = clipboard_win::Monitor::new() {
                self.follow_clipboard(monitor);
            }
            // Windows refused: this is tried again as long as Navette runs.
            thread::sleep(Duration::from_secs(5));
        }
    }

    fn follow_clipboard(self: &Arc<Self>, mut monitor: clipboard_win::Monitor) {
        let mut copies = TripleCopy::default();
        while let Ok(true) = monitor.recv() {
            // The other app often needs the clipboard again just after: reading at once would make its copy fail.
            let start = Instant::now();
            let mut times = vec![start];
            while start.elapsed() < SETTLING {
                thread::sleep(Duration::from_millis(10));
                while let Ok(true) = monitor.try_recv() {
                    times.push(Instant::now());
                }
            }
            if self.app().is_ok_and(|app| app.state().network.is_none()) {
                continue;
            }
            match clipboard::read() {
                Ok(Some(Clip::Files(files))) => {
                    let _ = self.app().map(App::clipboard_changed);
                    let is_third = times.into_iter().any(|time| copies.copied(&files, time));
                    if is_third {
                        self.send_files(files, None);
                    }
                }
                Ok(Some(Clip::Content { content, is_private: false, is_own: false })) => {
                    // The state of the connection already tells what does not work.
                    let _ = self.app().map(|app| app.copied(content, false));
                }
                Ok(Some(Clip::Content { is_private: true, is_own: false, .. })) => {
                    let _ = self.app().map(App::clipboard_changed);
                }
                Ok(_) | Err(_) => {}
            }
        }
    }

    /// Connects again at once when the computer wakes up.
    fn watch_sleep(&self) {
        const STEP: Duration = Duration::from_secs(10);
        let mut before = SystemTime::now();
        loop {
            thread::sleep(STEP);
            let now = SystemTime::now();
            if now.duration_since(before).is_ok_and(|time| time > 3 * STEP) {
                self.check_connection();
            }
            before = now;
            if let Ok(app) = self.app() {
                self.follow_phones(app);
            }
            let day = ZonedDateTime::now().date();
            if lock(&self.shown).as_ref().is_some_and(|shown| shown.day != day) {
                self.refresh();
            }
        }
    }

    /// The person looks at the window: what it shows must be right.
    pub(crate) fn look(self: &Arc<Self>) {
        let this = Arc::clone(self);
        thread::spawn(move || {
            this.check_connection();
            this.refresh();
        });
    }

    fn check_connection(&self) {
        if let Ok(app) = self.app() {
            app.check_connection();
        }
    }

    /// Sends the clipboard because the person asked.
    pub(crate) fn send_clipboard(self: &Arc<Self>) {
        self.run(|session| {
            let result = session.send_clipboard_now();
            match result {
                Ok(()) => show::copy_sent(session),
                Err(problem) => show::not_sent(session, problem),
            }
            result
        });
    }

    fn send_clipboard_now(&self) -> Result<()> {
        let Ok(Some(Clip::Content { content, is_private, .. })) = clipboard::read() else {
            return Err(Problem::NothingToSend);
        };
        self.app()?.send_clipboard(content, is_private, false)?;
        Ok(())
    }

    /// Lets the person choose files, then sends them.
    pub(crate) fn pick_files(self: &Arc<Self>, device: Option<String>) {
        let this = Arc::clone(self);
        thread::spawn(move || {
            if let Some(files) = rfd::FileDialog::new().pick_files() {
                this.send_files(files, device);
            }
        });
    }

    /// Sends files to a device. Without one, asks which one if there are several.
    pub(crate) fn send_files(self: &Arc<Self>, files: Vec<PathBuf>, device: Option<String>) {
        // The core may be busy with the disk.
        let this = Arc::clone(self);
        thread::spawn(move || this.choose_device(files, device));
    }

    fn choose_device(self: &Arc<Self>, files: Vec<PathBuf>, device: Option<String>) {
        let network = self.app().ok().and_then(|app| app.state().network);
        let mut others: Vec<_> =
            network.into_iter().flat_map(|network| network.devices).filter(|device| !device.is_this).collect();
        let target = match (device, others.as_slice()) {
            (Some(device), _) => Some(device),
            (None, [only]) => Some(only.id.clone()),
            (None, _) => None,
        };
        if let Some(target) = target {
            let name = others.iter().find(|device| device.id == target).map(|device| device.name.clone());
            self.run(move |session| {
                let result = session.send_now(files, &target);
                let name = name.unwrap_or_default();
                match result {
                    Ok(()) => show::files_sent(session, name),
                    Err(problem) => show::not_sent(session, problem),
                }
                result
            });
            return;
        }
        if others.is_empty() {
            self.on_window(|window| {
                show::open(window);
                window.global::<Model>().set_problem(Problem::NoRecipient);
            });
            return;
        }
        let last = integration::last_device();
        others.sort_by_key(|device| device.id != last);
        let names: Vec<_> =
            files.iter().filter_map(|file| file.file_name()).map(|name| name.to_string_lossy().into_owned()).collect();
        *lock(&self.waiting) = files;
        self.on_window(move |window| show::choose(window, &others, &names.join(", ")));
    }

    fn send_now(&self, files: Vec<PathBuf>, device: &str) -> Result<()> {
        let devices = [device.to_owned()];
        let limit = self.app()?.max_file_len(&devices)?;
        // All of them are checked first: either they all leave, or none does.
        let files = files
            .into_iter()
            .map(|path| {
                // A folder has no content of its own.
                let file = File::open(&path).ok().and_then(|file| file.metadata().ok()).filter(Metadata::is_file);
                let (Some(file), Some(name)) = (file, path.file_name()) else { return Err(Problem::FileNotRead) };
                if file.len() > limit {
                    return Err(Problem::TooLarge);
                }
                let name = name.to_string_lossy().into_owned();
                Ok(OutgoingFile { path, name, mime_type: None })
            })
            .collect::<Result<Vec<_>>>()?;
        let sent = self.app()?.send_files(files, &devices)?;
        if let Some(failed) = sent.failed.first() {
            return Err(failed.failure.into());
        }
        // Only the order of the next choice depends on it.
        let _ = integration::set_last_device(device);
        Ok(())
    }

    /// The person chose the device for the files that wait.
    pub(crate) fn send_waiting(self: &Arc<Self>, device: String) {
        let files = lock(&self.waiting).clone();
        self.send_files(files, Some(device));
    }

    pub(crate) fn forget_waiting(&self) {
        lock(&self.waiting).clear();
    }

    /// Copies an exchange again, or shows its file.
    pub(crate) fn use_exchange(self: &Arc<Self>, id: String) {
        self.run(move |session| {
            let app = session.app()?;
            let exchange = app.history().into_iter().find(|exchange| exchange.id == id).ok_or(Problem::NotFound)?;
            let privacy = match exchange.kind {
                ExchangeKind::File { location, .. } => {
                    let path = PathBuf::from(location);
                    if !path.is_file() {
                        return Err(Problem::NotFound);
                    }
                    downloads::reveal(&path);
                    return Ok(());
                }
                ExchangeKind::Text { preview } if preview.is_empty() => Privacy::Private,
                ExchangeKind::Text { .. } | ExchangeKind::Image => Privacy::None,
            };
            clipboard::place(&app.exchange_content(&id)?, privacy).map_err(|_| Problem::Unexpected)?;
            Ok(app.clipboard_changed()?)
        });
    }

    /// Copies a secret of Navette itself: it stays on this computer.
    pub(crate) fn copy_secret(self: &Arc<Self>, text: String) {
        self.run(|session| {
            clipboard::place(&ExchangeContent::Text(text), Privacy::Private).map_err(|_| Problem::Unexpected)?;
            // Before the first network, there is nothing to tell.
            let _ = session.app()?.clipboard_changed();
            Ok(())
        });
    }

    /// Creates a network, and keeps its words until the person did.
    pub(crate) fn create(self: &Arc<Self>, relay: String, code: String, name: String) {
        self.run(move |session| {
            let kind = integration::device_kind();
            let words = session.app()?.create(&relay, &code, &name, kind, language())?;
            // They would be lost for good if Navette was closed now.
            let _ = session.secrets.set(WORDS, words.as_bytes());
            let _ = session.secrets.delete(SETUP_CODE);
            session.show_words(&words);
            Ok(())
        });
    }

    /// Creates a network that only works on the local network.
    pub(crate) fn create_local(self: &Arc<Self>, name: String) {
        self.run(move |session| Ok(session.app()?.create_local(&name, integration::device_kind())?));
    }

    fn show_words(&self, words: &str) {
        let words: Vec<_> = words.split(' ').map(slint::SharedString::from).collect();
        self.on_window(move |window| {
            let model = window.global::<Model>();
            model.set_recovery_words(words.as_slice().into());
            model.set_screen(Screen::Words);
        });
    }

    fn restore_words(&self) {
        if let Ok(Some(words)) = self.secrets.get(WORDS) {
            self.show_words(&String::from_utf8_lossy(&words));
        }
    }

    /// Shows the printing window of Windows. It stays open as long as the person wants.
    pub(crate) fn print_sheet(self: &Arc<Self>, pdf: Zeroizing<Vec<u8>>) {
        let this = Arc::clone(self);
        thread::spawn(move || {
            if print::print(&pdf).is_err() {
                this.on_window(|window| window.global::<Model>().set_problem(Problem::NotPrinted));
            }
        });
    }

    /// Lets the person choose where to save the recovery words.
    pub(crate) fn save_sheet(self: &Arc<Self>, name: String, extension: &'static str, content: Zeroizing<Vec<u8>>) {
        let this = Arc::clone(self);
        thread::spawn(move || {
            let window = rfd::FileDialog::new().add_filter(extension, &[extension]);
            let Some(path) = window.set_file_name(format!("{name}.{extension}")).save_file() else { return };
            let is_saved = std::fs::write(path, &*content).is_ok();
            this.on_window(move |window| {
                let model = window.global::<Model>();
                model.set_was_saved(is_saved);
                model.set_problem(if is_saved { Problem::None } else { Problem::NotSaved });
            });
        });
    }

    pub(crate) fn words_kept(self: &Arc<Self>) {
        let _ = self.secrets.delete(WORDS);
        self.on_window(|window| window.global::<Model>().set_recovery_words([].into()));
        self.invite(false);
    }

    pub(crate) fn leave(self: &Arc<Self>) {
        self.run(|session| {
            session.app()?.leave()?;
            // They were those of this network.
            let _ = session.secrets.delete(WORDS);
            Ok(())
        });
    }

    pub(crate) fn invite(self: &Arc<Self>, by_code: bool) {
        self.on_window(|window| window.global::<Model>().set_screen(Screen::Invite));
        self.run(move |session| {
            let result = session.app()?.invite(by_code).map_err(Problem::from);
            if let Err(problem) = result {
                session.on_window(move |window| show::pairing_failed(window, problem));
            }
            result
        });
    }

    /// Makes a phone ring to find it, or stops it. It answers with a message.
    pub(crate) fn ring(self: &Arc<Self>, device: String, is_on: bool) {
        self.on_window(|window| window.global::<Model>().set_silent_device("".into()));
        self.run(move |session| {
            let result = session.app()?.send_message(Message::Ring { is_on }, &device);
            if !is_on {
                // It stops by itself after a minute, even if it was not reached.
                session.on_window(|window| window.global::<Model>().set_ringing_device("".into()));
            }
            Ok(result?)
        });
    }

    /// The code to give to Cloudflare. It is the same until a relay accepts it.
    pub(crate) fn setup_code(&self) -> String {
        if let Ok(Some(code)) = self.secrets.get(SETUP_CODE) {
            return String::from_utf8_lossy(&code).into_owned();
        }
        let code = new_setup_code();
        let _ = self.secrets.set(SETUP_CODE, code.as_bytes());
        code
    }

    /// Does what the command line asks.
    pub(crate) fn obey(self: &Arc<Self>, order: Order) {
        if matches!(order, Order::SendClipboard | Order::Send(_))
            && let Some(early) = lock(&self.early).as_mut()
        {
            early.push(order);
            return;
        }
        match order {
            Order::Background => {}
            Order::Open => self.on_window(show::open),
            Order::History => self.on_window(|window| {
                show::open(window);
                let model = window.global::<Model>();
                model.set_problem(Problem::None);
                model.set_screen(Screen::History);
            }),
            Order::SendClipboard => self.send_clipboard(),
            Order::Send(files) => self.send_files(files, None),
        }
    }
}

/// The recovery words are in the language of Windows.
fn language() -> Language {
    if sys_locale::get_locale().is_some_and(|locale| locale.starts_with("fr")) {
        Language::French
    } else {
        Language::English
    }
}

/// Without letters that look alike, as it may be typed.
fn new_setup_code() -> String {
    const LETTERS: &[u8; 32] = b"abcdefghjkmnpqrstuvwxyz234567899";
    let mut random = [0_u8; 20];
    if getrandom::fill(&mut random).is_err() {
        // The person can still write one.
        return String::new();
    }
    let letters: Vec<char> = random
        .iter()
        .filter_map(|byte| LETTERS.get(usize::from(byte % 32)))
        .map(|letter| char::from(*letter))
        .collect();
    letters.chunks(4).map(|group| group.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

/// The certificate of a relay that runs on the computer of a developer. The final version never reads it.
fn test_certificate() -> Vec<navette_client::app::CertificateDer<'static>> {
    if !cfg!(debug_assertions) {
        return Vec::new();
    }
    let pem = std::env::var_os("NAVETTE_TEST_CERTIFICATE").and_then(|path| std::fs::read(path).ok());
    pem.and_then(|pem| navette_client::app::certificate_from_pem(&pem)).into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setup_code_is_long_and_new() {
        let code = new_setup_code();
        assert_eq!((code.len(), code.split('-').count()), (24, 5));
        assert_ne!(code, new_setup_code());
    }
}
