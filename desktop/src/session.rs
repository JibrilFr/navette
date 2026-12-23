//! Runs the core, and connects it to Windows and to the window.

use crate::clipboard::{self, Clip, Privacy, TripleCopy};
use crate::instance::Order;
use crate::secrets::DpapiStore;
use crate::ui::{MainWindow, Model, Problem, Screen};
use crate::{downloads, integration, notify, show};
use navette_client::app::{
    App, Config, Exchange, ExchangeContent, ExchangeKind, IncomingFile, OutgoingFile, Platform, ReceivedCopy, State,
};
use navette_client::engine::Clock;
use navette_client::storage::SecretStore;
use navette_core::words::Language;
use slint::{ComponentHandle as _, Weak};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

    fn not_delivered(&self) {
        let _ = self.events.send(Event::NotDelivered);
    }
}

/// Everything that runs behind the window.
pub(crate) struct Session {
    app: OnceLock<App>,
    secrets: Arc<DpapiStore>,
    window: Weak<MainWindow>,
    /// What the window shows, to change only what changed.
    shown: Mutex<Option<(State, Vec<Exchange>)>>,
    /// The files that wait for the choice of a device.
    waiting: Mutex<Vec<PathBuf>>,
}

pub(crate) use navette_client::app::Failure;

pub(crate) type Result<T> = std::result::Result<T, Failure>;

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
        }))
    }

    /// Opens the core, then follows it and the clipboard.
    pub(crate) fn start(self: &Arc<Self>, directory: PathBuf) {
        let this = Arc::clone(self);
        thread::spawn(move || {
            let (events, receiver) = channel();
            let secrets: Arc<dyn SecretStore> = this.secrets.clone();
            let config = Config {
                directory,
                secrets,
                platform: Arc::new(Desktop { started: Instant::now(), events }),
                keep_alive: KEEP_ALIVE,
                extra_certificates: test_certificate(),
            };
            let Ok(app) = App::open(config) else {
                this.on_window(|window| window.global::<Model>().set_is_broken(true));
                return;
            };
            let _ = this.app.set(app);
            this.restore_words();
            this.refresh();
            this.on_window(|window| window.global::<Model>().set_is_ready(true));
            let watcher = Arc::clone(&this);
            thread::spawn(move || watcher.watch_clipboard());
            let sleeper = Arc::clone(&this);
            thread::spawn(move || sleeper.watch_sleep());
            this.follow(&receiver);
        });
    }

    pub(crate) fn app(&self) -> Result<&App> {
        self.app.get().ok_or(Failure::Busy)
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
                model.set_problem(result.err().map_or(Problem::None, Problem::from));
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
        let (state, history) = (app.state(), app.history());
        let before = lock(&self.shown).replace((state.clone(), history.clone()));
        self.on_window(move |window| {
            let (old_state, old_history) = before.map_or((None, None), |(state, history)| (Some(state), Some(history)));
            if old_state.as_ref() != Some(&state) {
                show::state(window, &state);
            }
            if old_history.as_ref() != Some(&history) {
                show::history(window, &history);
            }
        });
    }

    /// Puts a copy that arrived on the clipboard.
    fn place(self: &Arc<Self>, copy: ReceivedCopy) {
        let ReceivedCopy { device, content, one_time, sensitive } = copy;
        let privacy = if one_time || sensitive { Privacy::Private } else { Privacy::None };
        match clipboard::place(&content, privacy) {
            Ok(placed) => {
                if let Some(placed) = placed.filter(|_| one_time) {
                    // Windows does not say when it is pasted.
                    thread::spawn(move || {
                        thread::sleep(ONE_TIME_LIFE);
                        let _ = clipboard::erase(placed);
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
        let saved = folder.and_then(|folder| downloads::save(&file.path, &folder, &file.name).ok());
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
        let Ok(mut monitor) = clipboard_win::Monitor::new() else { return };
        let mut copies = TripleCopy::default();
        while let Ok(true) = monitor.recv() {
            // The other app often needs the clipboard again just after: reading at once would make its copy fail.
            thread::sleep(SETTLING);
            while let Ok(true) = monitor.try_recv() {}
            if self.app().is_ok_and(|app| app.state().network.is_none()) {
                continue;
            }
            match clipboard::read() {
                Ok(Some(Clip::Files(files))) => {
                    if copies.copied(&files, Instant::now()) {
                        self.send_files(files, None);
                    }
                }
                Ok(Some(Clip::Content { content, is_private: false, is_own: false })) => {
                    // The state of the connection already tells what does not work.
                    let _ = self.app().and_then(|app| app.copied(content, false));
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
        }
    }

    pub(crate) fn check_connection(&self) {
        if let Ok(app) = self.app() {
            app.check_connection();
        }
    }

    /// Sends the clipboard because the person asked.
    pub(crate) fn send_clipboard(self: &Arc<Self>) {
        self.run(|session| {
            let Ok(Some(Clip::Content { content, is_private, .. })) = clipboard::read() else {
                session.on_window(|window| {
                    // After the end of the action, which clears it.
                    let window = window.as_weak();
                    slint::Timer::single_shot(Duration::from_millis(50), move || {
                        if let Some(window) = window.upgrade() {
                            window.global::<Model>().set_problem(Problem::NothingToSend);
                        }
                    });
                });
                return Ok(());
            };
            session.app()?.send_clipboard(content, is_private, false)?;
            session.on_window(|window| {
                window.global::<Model>().set_was_sent(true);
                let window = window.as_weak();
                slint::Timer::single_shot(Duration::from_secs(2), move || {
                    if let Some(window) = window.upgrade() {
                        window.global::<Model>().set_was_sent(false);
                    }
                });
            });
            Ok(())
        });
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
                    Err(problem) => show::files_not_sent(session, problem.into()),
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
        let files = files
            .into_iter()
            .map(|path| {
                // A folder has no content of its own.
                let name = path.file_name().filter(|_| path.is_file()).ok_or(Failure::NotFound)?;
                let name = name.to_string_lossy().into_owned();
                Ok(OutgoingFile { path, name, mime_type: None })
            })
            .collect::<Result<Vec<_>>>()?;
        self.app()?.send_files(files, &[device.to_owned()])?;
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
            let exchange = app.history().into_iter().find(|exchange| exchange.id == id).ok_or(Failure::NotFound)?;
            let privacy = match exchange.kind {
                ExchangeKind::File { location, .. } => {
                    let path = PathBuf::from(location);
                    if !path.is_file() {
                        return Err(Failure::NotFound);
                    }
                    downloads::reveal(&path);
                    return Ok(());
                }
                ExchangeKind::Text { preview } if preview.is_empty() => Privacy::Private,
                ExchangeKind::Text { .. } | ExchangeKind::Image => Privacy::None,
            };
            clipboard::place(&app.exchange_content(&id)?, privacy).map_err(|_| Failure::Unexpected)?;
            Ok(())
        });
    }

    /// Copies a secret of Navette itself: it stays on this computer.
    pub(crate) fn copy_secret(self: &Arc<Self>, text: String) {
        self.run(|_| {
            clipboard::place(&ExchangeContent::Text(text), Privacy::Private).map_err(|_| Failure::Unexpected)?;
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

    pub(crate) fn words_kept(self: &Arc<Self>) {
        let _ = self.secrets.delete(WORDS);
        self.invite();
    }

    pub(crate) fn invite(self: &Arc<Self>) {
        self.on_window(|window| window.global::<Model>().set_screen(Screen::Invite));
        self.run(|session| {
            let result = session.app()?.invite(language());
            if let Err(problem) = result {
                session.on_window(move |window| show::pairing_failed(window, problem));
            }
            result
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
        match order {
            Order::Background => {}
            Order::Open => self.on_window(show::open),
            Order::History => self.on_window(|window| {
                show::open(window);
                window.global::<Model>().set_screen(Screen::History);
            }),
            Order::SendClipboard => self.send_clipboard(),
            Order::Send(files) => self.send_files(files, None),
        }
    }
}

/// The recovery words and the four words of a pairing are in the language of Windows.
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
