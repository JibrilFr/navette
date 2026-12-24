//! Looks for the new versions of Navette, and installs the one that the person wants.

use crate::actions::on;
use crate::instance::Order;
use crate::problems::of_github;
use crate::session::{Session, lock};
use crate::toast::{Group, Toast};
use crate::ui::{CheckStep, MainWindow, Model, Problem, Texts, UpdateStep};
use crate::{integration, links, replace, show, trial};
use navette_client::app::Failure;
use navette_client::updates::{self, System, Update};
use slint::ComponentHandle as _;
use std::fs::File;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread::{self, sleep};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Where the person can always find the last version.
const RELEASES_PAGE: &str = "https://github.com/JibrilFr/navette/releases/latest";
/// When GitHub last answered.
const CHECKED: &str = "UpdateChecked";
/// The version that was found, until the person closes the message.
const FOUND: &str = "UpdateFound";
/// The last version that a notification told.
const TOLD: &str = "UpdateTold";
/// How long an answer is good when the person opens Navette, and when they do not.
const OPENING_PAUSE: Duration = Duration::from_hours(4);
const PASSING_PAUSE: Duration = Duration::from_hours(24);
/// Without the person, how long to wait before looking at the time again, even after a failure.
const RETRY_PAUSE: Duration = Duration::from_mins(30);

/// Why Navette looks for a new version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Moment {
    /// The person looks at the window.
    Opening,
    /// Navette runs in the background.
    Passing,
    /// The person asked.
    Asked,
}

/// The new version, and what happens to it.
pub(crate) struct Updates {
    program: PathBuf,
    found: Mutex<Option<Update>>,
    /// GitHub is being asked, or the new version is being installed.
    is_busy: AtomicBool,
    is_stopped: AtomicBool,
    tried: Mutex<Option<Instant>>,
}

impl Updates {
    pub(crate) fn new(program: &Path) -> Self {
        Self {
            program: program.to_owned(),
            found: Mutex::default(),
            is_busy: AtomicBool::default(),
            is_stopped: AtomicBool::default(),
            tried: Mutex::default(),
        }
    }
}

/// The time, in milliseconds since 1970.
pub(crate) fn now() -> u64 {
    let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// Whether something was last done long enough ago. A time in the future means that the clock was wrong.
fn is_old(last: Option<u64>, now: u64, pause: Duration) -> bool {
    let pause = u64::try_from(pause.as_millis()).unwrap_or(u64::MAX);
    last.is_none_or(|last| now.checked_sub(last).is_none_or(|time| time >= pause))
}

/// The same for the time that is kept under this name.
pub(crate) fn is_due(name: &str, pause: Duration) -> bool {
    is_old(integration::text(name).and_then(|time| time.parse().ok()), now(), pause)
}

fn check() -> Result<Option<Update>, Failure> {
    let Some(path) = trial::update() else { return updates::check(env!("CARGO_PKG_VERSION"), System::Windows) };
    sleep(Duration::from_secs(1));
    let length = path.metadata().map_err(|_| Failure::Unreachable)?.len();
    let address = path.to_string_lossy().into_owned();
    Ok(Some(Update { version: "0.2.0".to_owned(), address, length, hash: String::new() }))
}

fn download(update: &Update, path: &Path, mut progress: impl FnMut(u64) -> bool) -> Result<(), Failure> {
    let Some(from) = trial::update() else { return updates::download(update, path, progress) };
    // As slow as a real one.
    let steps = 60;
    let part = usize::try_from(update.length / steps + 1).map_err(|_| Failure::Unexpected)?;
    let (mut from, mut to) = File::open(from).and_then(|from| Ok((from, File::create(path)?))).map_err(storage)?;
    let mut buffer = vec![0; part];
    let mut done = 0;
    loop {
        let count = from.read(&mut buffer).map_err(storage)?;
        let Some(bytes) = buffer.get(..count).filter(|bytes| !bytes.is_empty()) else { return Ok(()) };
        to.write_all(bytes).map_err(storage)?;
        done += u64::try_from(bytes.len()).unwrap_or_default();
        if !progress(done) {
            return Err(Failure::Cancelled);
        }
        sleep(Duration::from_millis(60));
    }
}

fn storage(_: std::io::Error) -> Failure {
    Failure::Storage
}

/// From 0 to 100.
fn percent(done: u64, length: u64) -> u8 {
    u8::try_from(done.saturating_mul(100) / length.max(1)).unwrap_or(100).min(100)
}

impl Session {
    /// Asks GitHub whether there is a new version, if it is the moment.
    pub(crate) fn look_for_updates(self: &Arc<Self>, moment: Moment) {
        if !self.must_look(moment) || self.updates.is_busy.swap(true, Ordering::AcqRel) {
            return;
        }
        *lock(&self.updates.tried) = Some(Instant::now());
        let is_asked = moment == Moment::Asked;
        if is_asked {
            self.on_window(|window| window.global::<Model>().set_check_step(CheckStep::Checking));
        }
        let this = Arc::clone(self);
        thread::spawn(move || {
            let answer = check();
            this.updates.is_busy.store(false, Ordering::Release);
            let step = match answer {
                Ok(found) => {
                    let step = if found.is_some() { CheckStep::None } else { CheckStep::Latest };
                    this.keep_found(found);
                    step
                }
                Err(failure) => {
                    this.on_window(move |window| window.global::<Model>().set_check_problem(of_github(failure)));
                    CheckStep::Failed
                }
            };
            if is_asked {
                this.on_window(move |window| window.global::<Model>().set_check_step(step));
            }
        });
    }

    fn must_look(&self, moment: Moment) -> bool {
        if moment == Moment::Asked {
            return true;
        }
        // The program of a developer is not one that was published.
        let is_published = !cfg!(debug_assertions) || trial::update().is_some();
        if !is_published || integration::is_turned_off(integration::CHECKS_UPDATES) {
            return false;
        }
        if moment == Moment::Passing {
            let mut tried = lock(&self.updates.tried);
            let is_time = tried.is_none_or(|tried| tried.elapsed() >= RETRY_PAUSE);
            if is_time {
                *tried = Some(Instant::now());
            }
            return is_time && is_due(CHECKED, PASSING_PAUSE);
        }
        // Navette was closed since: only the number of the version was kept.
        let was_found = integration::text(FOUND).is_some_and(|version| !version.is_empty());
        (was_found && lock(&self.updates.found).is_none()) || is_due(CHECKED, OPENING_PAUSE)
    }

    fn keep_found(self: &Arc<Self>, found: Option<Update>) {
        let version = found.as_ref().map_or_default(|update| update.version.clone());
        *lock(&self.updates.found) = found;
        // If this is not written, GitHub is only asked again.
        let _ = integration::set_text(CHECKED, &now().to_string());
        let _ = integration::set_text(FOUND, &version);
        let session = Arc::clone(self);
        self.on_window(move |window| {
            let model = window.global::<Model>();
            model.set_update_version(version.as_str().into());
            model.set_is_update_closed(false);
            model.set_update_problem(Problem::None);
            if !version.is_empty() {
                tell(&session, window, &version);
            }
        });
    }

    /// The person closed the message: it comes back with the next answer of GitHub.
    fn close_update(&self) {
        let _ = integration::set_text(FOUND, "");
        let _ = integration::set_text(CHECKED, &now().to_string());
        self.on_window(|window| window.global::<Model>().set_is_update_closed(true));
    }

    /// Downloads the new version, puts it in the place of this one, and starts it.
    fn install_update(self: &Arc<Self>) {
        let Some(update) = lock(&self.updates.found).clone() else { return };
        if self.updates.is_busy.swap(true, Ordering::AcqRel) {
            return;
        }
        self.updates.is_stopped.store(false, Ordering::Release);
        self.show_update(UpdateStep::Downloading, Problem::None);
        let this = Arc::clone(self);
        thread::spawn(move || {
            if let Err(problem) = this.install_now(&update) {
                if problem == Problem::NotReplaced {
                    links::open_page(RELEASES_PAGE);
                }
                this.show_update(UpdateStep::None, problem);
                this.updates.is_busy.store(false, Ordering::Release);
            }
        });
    }

    fn install_now(self: &Arc<Self>, update: &Update) -> Result<(), Problem> {
        let program = &self.updates.program;
        let path = replace::prepare(program).map_err(|_| Problem::NotReplaced)?;
        let mut shown = None;
        let progress = |done| {
            let percent = percent(done, update.length);
            if shown.replace(percent) != Some(percent) {
                self.on_window(move |window| window.global::<Model>().set_update_percent(percent.into()));
            }
            !self.updates.is_stopped.load(Ordering::Acquire)
        };
        let downloaded = download(update, &path, progress);
        if downloaded.is_err() {
            // The client already did it, but for a trial.
            let _ = std::fs::remove_file(&path);
        }
        downloaded.map_err(of_github)?;
        self.show_update(UpdateStep::Installing, Problem::None);
        let is_hidden = self.is_window_hidden();
        replace::install(program, |program| replace::start(program, is_hidden)).map_err(|_| Problem::NotReplaced)?;
        // The new one waits for this one to end.
        let _ = slint::quit_event_loop();
        Ok(())
    }

    fn is_window_hidden(&self) -> bool {
        let (sender, receiver) = channel();
        self.on_window(move |window| {
            let _ = sender.send(show::is_hidden(window));
        });
        receiver.recv().unwrap_or(true)
    }

    fn show_update(&self, step: UpdateStep, problem: Problem) {
        self.on_window(move |window| {
            let model = window.global::<Model>();
            model.set_update_step(step);
            model.set_update_problem(problem);
            if step == UpdateStep::Downloading {
                model.set_update_percent(0);
            }
        });
    }
}

/// Tells each version once, and only if the window does not show it.
fn tell(session: &Arc<Session>, window: &MainWindow, version: &str) {
    if integration::text(TOLD).is_some_and(|told| told == version) {
        return;
    }
    let _ = integration::set_text(TOLD, version);
    if !show::is_hidden(window) {
        return;
    }
    let title = window.global::<Texts>().invoke_new_version(version.into()).into();
    let (weak, board) = (Arc::downgrade(session), &session.board);
    board.show((Group::Own, &board.new_tag(), ""), &Toast { title, ..Toast::default() }, move |_| {
        if let Some(session) = weak.upgrade() {
            session.obey(Order::Open);
        }
    });
}

pub(crate) fn connect(model: &Model<'_>, session: &Arc<Session>) {
    on!(model, session, on_check_updates, |session| session.look_for_updates(Moment::Asked));
    on!(model, session, on_install_update, |session| session.install_update());
    on!(model, session, on_stop_update, |session| session.updates.is_stopped.store(true, Ordering::Release));
    on!(model, session, on_close_update, |session| session.close_update());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_good_for_a_while() {
        let pause = Duration::from_secs(10);
        for (last, is_expected) in [
            (None, true),
            (Some(100_000), false),
            (Some(90_001), false),
            (Some(90_000), true),
            (Some(0), true),
            (Some(100_001), true),
        ] {
            assert_eq!(is_old(last, 100_000, pause), is_expected, "{last:?}");
        }
    }

    #[test]
    fn the_progress_is_a_percentage() {
        assert_eq!([(0, 10), (5, 10), (10, 10), (11, 10), (1, 0)].map(|(a, b)| percent(a, b)), [0, 50, 100, 100, 100]);
    }
}
