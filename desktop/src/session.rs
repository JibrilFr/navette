//! Runs the core, and connects it to Windows and to the window.

use crate::arrivals::Arrivals;
use crate::calls::Calls;
use crate::first_steps::Path as FirstSteps;
use crate::instance::Order;
use crate::outgoing::Outgoing;
use crate::relay::RelayWork;
use crate::secrets::DpapiStore;
use crate::toast::{self, Board};
use crate::ui::{MainWindow, Model, Problem, Screen};
use crate::updates::{Moment, Updates};
use crate::{clipboard, first_try, passages, pause, phone, preparing, received, show};
use jiff::{ZonedDateTime, civil::Date};
use navette_client::app::{
    App, Config, Exchange, IncomingFile, LinkState, Platform, ReceivedCopy, ReceivedMessage, State,
};
use navette_client::engine::Clock;
use navette_client::storage::SecretStore;
use slint::{ComponentHandle as _, Weak};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const KEEP_ALIVE: Duration = Duration::from_secs(120);

/// What the core tells.
enum Event {
    Changed,
    Copy(ReceivedCopy),
    File(IncomingFile),
    NotDelivered(Option<Exchange>),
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

    fn not_delivered(&self, exchange: Option<Exchange>) {
        let _ = self.events.send(Event::NotDelivered(exchange));
    }
}

/// Everything that runs behind the window.
pub(crate) struct Session {
    app: OnceLock<App>,
    /// Where Navette keeps its data.
    pub(crate) directory: PathBuf,
    pub(crate) secrets: Arc<DpapiStore>,
    window: Weak<MainWindow>,
    /// What the window shows, to change only what changed.
    shown: Mutex<Option<Shown>>,
    /// What was asked before the core is open.
    early: Mutex<Option<Vec<Order>>>,
    pub(crate) outgoing: Outgoing,
    pub(crate) board: Board,
    pub(crate) arrivals: Mutex<Arrivals>,
    calls: Calls,
    /// When the pause ends.
    pub(crate) pause: Mutex<Option<u64>>,
    pub(crate) relay: RelayWork,
    pub(crate) updates: Updates,
    /// How this device entered its network, if it just did.
    pub(crate) path: Mutex<Option<FirstSteps>>,
}

/// What the window shows. The dates are written differently the next day.
#[derive(PartialEq, Eq)]
struct Shown {
    state: State,
    history: Vec<Exchange>,
    day: Date,
}

pub(crate) type Result<T> = std::result::Result<T, Problem>;

pub(crate) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Session {
    /// Prepares the storage. Nothing runs yet.
    pub(crate) fn new(directory: &Path, program: &Path, window: &MainWindow) -> std::io::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            app: OnceLock::new(),
            directory: directory.to_owned(),
            secrets: Arc::new(DpapiStore::new(directory.join("secrets"))?),
            window: window.as_weak(),
            shown: Mutex::default(),
            early: Mutex::new(Some(Vec::new())),
            outgoing: Outgoing::default(),
            board: Board::default(),
            arrivals: Mutex::default(),
            calls: Calls::default(),
            pause: Mutex::new(pause::last()),
            relay: RelayWork::default(),
            updates: Updates::new(program),
            path: Mutex::default(),
        }))
    }

    /// Opens the core, then follows it and the clipboard.
    pub(crate) fn start(self: &Arc<Self>, directory: PathBuf) {
        let this = Arc::clone(self);
        thread::spawn(move || {
            // If Navette crashed, it could not do it in time.
            clipboard::erase_one_time();
            toast::clean();
            received::clean(&this.directory);
            preparing::clean(&this.directory);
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
            this.show_installed();
            if this.app().is_ok_and(|app| app.state().network.is_some_and(|network| network.devices.len() > 1)) {
                first_try::forget();
            }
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
            let session = Arc::clone(&this);
            thread::spawn(move || {
                for message in waiting {
                    phone::receive(&session, &session.calls, message);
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
                    Event::NotDelivered(exchange) => self.not_delivered(exchange),
                }
            }
            if has_changed {
                self.refresh();
            }
        }
    }

    /// Shows what the core knows now.
    pub(crate) fn refresh(self: &Arc<Self>) {
        let Ok(app) = self.app() else { return };
        self.follow_phones(app);
        // Held until the end, so that an older state never comes after.
        let mut shown = lock(&self.shown);
        let (state, history, day) = (app.state(), app.history(), ZonedDateTime::now().date());
        let is_connected =
            |state: &State| state.network.as_ref().is_some_and(|network| network.link == LinkState::Connected);
        if is_connected(&state) && !shown.as_ref().is_some_and(|shown| is_connected(&shown.state)) {
            self.check_relay();
        }
        let same_day = shown.as_ref().filter(|shown| shown.day == day);
        let has_new_state = same_day.is_none_or(|shown| shown.state != state);
        let has_new_history = same_day.is_none_or(|shown| shown.history != history);
        let passages = shown.as_ref().map_or_default(|shown| passages::between(&shown.history, &history));
        *shown = Some(Shown { state: state.clone(), history: history.clone(), day });
        self.on_window(move |window| {
            if has_new_state {
                show::state(window, &state);
            }
            if has_new_history {
                show::passages(window, &passages);
                show::history(window, &history);
            }
        });
        self.show_sendings();
    }

    fn follow_phones(&self, app: &App) {
        let devices = app.state().network.map_or_default(|network| network.devices);
        let connected = devices.iter().filter(|device| device.is_connected).map(|device| device.id.as_str()).collect();
        self.calls.follow(&connected);
        self.board.keep_phones(&devices.iter().map(|device| device.id.as_str()).collect());
    }

    /// Connects again at once when the computer wakes up.
    fn watch_sleep(self: &Arc<Self>) {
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
            self.look_for_updates(Moment::Passing);
        }
    }

    /// The person looks at the window: what it shows must be right.
    pub(crate) fn look(self: &Arc<Self>) {
        self.look_for_updates(Moment::Opening);
        self.check_relay();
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

    /// Does what the command line asks.
    pub(crate) fn obey(self: &Arc<Self>, order: Order) {
        if matches!(order, Order::SendClipboard | Order::Send(_))
            && let Some(early) = lock(&self.early).as_mut()
        {
            early.push(order);
            return;
        }
        match order {
            // The small window and the end are not here.
            Order::Background | Order::Quick | Order::Quit => {}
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

/// The certificate of a relay that runs on the computer of a developer. The final version never reads it.
fn test_certificate() -> Vec<navette_client::app::CertificateDer<'static>> {
    if !cfg!(debug_assertions) {
        return Vec::new();
    }
    let pem = std::env::var_os("NAVETTE_TEST_CERTIFICATE").and_then(|path| std::fs::read(path).ok());
    pem.and_then(|pem| navette_client::app::certificate_from_pem(&pem)).into_iter().collect()
}
