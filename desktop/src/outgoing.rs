//! What the person sends: the clipboard, and files.

use crate::clipboard::{self, Clip};
use crate::moves::{self, Moves};
use crate::notices::{Found, Notices};
use crate::preparing::Preparing;
use crate::sendings::Sendings;
use crate::session::{Result, Session, lock};
use crate::ui::{MainWindow, Model, Problem};
use crate::{integration, notify, sent, show};
use navette_client::app::{Delivery, Exchange, OutgoingFile, Transfer};
use slint::ComponentHandle as _;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// What waits here.
#[derive(Default)]
pub(crate) struct Outgoing {
    /// The files that wait for the choice of a device.
    waiting: Mutex<Vec<PathBuf>>,
    pub(crate) sendings: Mutex<Sendings>,
    pub(crate) notices: Mutex<Notices>,
    pub(crate) moves: Mutex<Moves>,
    pub(crate) preparing: Mutex<Preparing>,
    /// When what is shown changes by itself.
    alarm: Mutex<Option<Instant>>,
    /// Held while the state is read and given to the window, so that an older one never comes after.
    showing: Mutex<()>,
}

impl Outgoing {
    /// The person sends `count` other things together: what was shown before does not matter anymore.
    fn start(&self, count: usize) {
        lock(&self.sendings).clear();
        lock(&self.notices).start(count);
    }
}

/// A file that did not leave, and why.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NotSent {
    pub(crate) name: String,
    pub(crate) problem: Problem,
}

impl NotSent {
    fn new(path: &Path, problem: Problem) -> Self {
        Self { name: name_of(path), problem }
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// Adds files to those that wait for a device. Without the screen, the person does not want the previous ones anymore.
/// Returns the names of all of them.
fn wait(waiting: &mut Vec<PathBuf>, files: Vec<PathBuf>, is_choosing: bool) -> String {
    if !is_choosing {
        waiting.clear();
    }
    for file in files {
        if !waiting.contains(&file) {
            waiting.push(file);
        }
    }
    waiting.iter().map(|file| name_of(file)).collect::<Vec<_>>().join(", ")
}

/// Puts apart the files and the folders that can never be sent.
fn check(files: Vec<PathBuf>) -> (Vec<PathBuf>, Vec<NotSent>) {
    let is_file = |path: &Path| File::open(path).and_then(|file| file.metadata()).is_ok_and(|file| file.is_file());
    let is_readable = |path: &PathBuf| if path.is_dir() { fs::read_dir(path).is_ok() } else { is_file(path) };
    let (ready, others): (Vec<_>, Vec<_>) = files.into_iter().partition(is_readable);
    (ready, others.iter().map(|path| NotSent::new(path, Problem::FileNotRead)).collect())
}

/// Does something for all of them, then tells the first problem.
fn for_each<T>(all: Vec<T>, action: impl FnMut(T) -> Result<()>) -> Result<()> {
    all.into_iter().map(action).fold(Ok(()), Result::and)
}

impl Session {
    /// Sends the clipboard because the person asked.
    pub(crate) fn send_clipboard(self: &Arc<Self>) {
        self.run(|session| {
            let result = session.send_clipboard_now();
            if let Err(problem) = result {
                sent::tell_problem(session, problem);
            }
            result
        });
    }

    fn send_clipboard_now(self: &Arc<Self>) -> Result<()> {
        let Ok(Some(Clip::Content { content, is_private, .. })) = clipboard::read() else {
            return Err(Problem::NothingToSend);
        };
        let id = self.app()?.send_clipboard(content, is_private, false)?;
        self.follow_copy(id);
        Ok(())
    }

    /// Shows how far a copy or a link goes, instead of what was sent before.
    pub(crate) fn follow_copy(self: &Arc<Self>, id: String) {
        self.outgoing.start(1);
        self.follow_sending(id);
    }

    /// Shows how far something goes, from now on.
    fn follow_sending(self: &Arc<Self>, id: String) {
        lock(&self.outgoing.sendings).add(id.clone());
        lock(&self.outgoing.notices).add(id, Instant::now());
        self.show_sendings();
    }

    /// Shows how far everything that the person sent went.
    pub(crate) fn show_sendings(self: &Arc<Self>) {
        let Ok(app) = self.app() else { return };
        let _showing = lock(&self.outgoing.showing);
        let now = Instant::now();
        let is_over = |transfer: &Transfer| {
            let delivery = app.exchange(&transfer.id).map(|exchange| exchange.delivery);
            delivery.is_some_and(|delivery| !matches!(delivery, Delivery::Sending { .. } | Delivery::Waiting { .. }))
        };
        let mut transfers = lock(&self.outgoing.preparing).transfers().to_vec();
        transfers.append(&mut app.state().transfers);
        let (transfers, first) = lock(&self.outgoing.moves).update(now, transfers, is_over);
        let (mut lines, second) = lock(&self.outgoing.sendings).lines(now, |id| app.exchange(id));
        // A large file has its own place, with its progress.
        lines.retain(|(_, line)| !line.ids.iter().all(|id| transfers.iter().any(|transfer| transfer.id == *id)));
        let found: Found = lock(&self.outgoing.notices).ids().map(|id| (id.clone(), app.exchange(id))).collect();
        let session = Arc::clone(self);
        self.on_window(move |window| {
            moves::show(window, &transfers);
            sent::show(window, &lines);
            sent::tell(&session, window, &found);
        });
        if let Some(next) = first.into_iter().chain(second).min() {
            self.show_sendings_after(next);
        }
    }

    pub(crate) fn show_sendings_after(self: &Arc<Self>, delay: Duration) {
        let now = Instant::now();
        let mut alarm = lock(&self.outgoing.alarm);
        if alarm.is_some_and(|alarm| alarm > now && alarm <= now + delay) {
            return;
        }
        *alarm = Some(now + delay);
        let session = Arc::downgrade(self);
        thread::spawn(move || {
            thread::sleep(delay);
            if let Some(session) = session.upgrade() {
                session.show_sendings();
            }
        });
    }

    /// Stops what the person sent, for the devices that do not have it yet.
    pub(crate) fn cancel(self: &Arc<Self>, ids: Vec<String>) {
        self.run(move |session| {
            for id in ids {
                // It may have arrived meanwhile: its line tells it.
                let _ = session.app()?.cancel(&id);
            }
            session.refresh();
            Ok(())
        });
    }

    /// Stops a large file, here and on the other device.
    pub(crate) fn cancel_transfer(self: &Arc<Self>, id: String) {
        let this = Arc::clone(self);
        thread::spawn(move || {
            if !this.end_preparing(&id) {
                lock(&this.outgoing.moves).stop(&id);
                this.cancel(vec![id]);
            }
        });
    }

    /// The person saw it.
    pub(crate) fn dismiss(self: &Arc<Self>, ids: Vec<String>) {
        // The core may be busy with the disk.
        let this = Arc::clone(self);
        thread::spawn(move || {
            lock(&this.outgoing.sendings).forget(&ids);
            lock(&this.outgoing.notices).forget(&ids);
            this.show_sendings();
        });
    }

    /// Sends again to the devices that did not get it.
    pub(crate) fn resend(self: &Arc<Self>, ids: Vec<String>) {
        self.run(move |session| {
            let app = session.app()?;
            lock(&session.outgoing.notices).start(ids.len());
            let result = for_each(ids, |id| {
                let new = app.resend(&id)?;
                lock(&session.outgoing.sendings).replace(&id, &new);
                lock(&session.outgoing.notices).add(new, Instant::now());
                session.show_sendings();
                Ok(())
            });
            lock(&session.outgoing.notices).expect(0);
            session.show_sendings();
            result.inspect_err(|problem| sent::tell_problem(session, *problem))
        });
    }

    /// Something will not arrive. Without an exchange, it was an answer to a notification.
    pub(crate) fn not_delivered(self: &Arc<Self>, exchange: Option<Exchange>) {
        if let Some(exchange) = exchange {
            lock(&self.outgoing.notices).add_failed(exchange, Instant::now());
            self.show_sendings();
        } else {
            notify::tell(self, |texts| (texts.invoke_reply_failed(), None));
        }
    }

    /// Lets the person choose a folder, then sends it.
    pub(crate) fn pick_folder(self: &Arc<Self>) {
        let this = Arc::clone(self);
        thread::spawn(move || {
            if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                this.send_files(vec![folder], None);
            }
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

    /// Sends files and folders to a device. Without one, asks which one if there are several.
    pub(crate) fn send_files(self: &Arc<Self>, files: Vec<PathBuf>, device: Option<String>) {
        // The core may be busy with the disk.
        let this = Arc::clone(self);
        thread::spawn(move || {
            this.on_window(|window| window.global::<Model>().set_problem(Problem::None));
            let (files, failed) = check(files);
            // The previous ones do not matter anymore.
            sent::show_not_sent(&this, "", failed, true);
            if !files.is_empty() {
                this.choose_device(files, device);
            }
        });
    }

    fn choose_device(self: &Arc<Self>, files: Vec<PathBuf>, device: Option<String>) {
        let network = self.app().ok().and_then(|app| app.state().network);
        let mut others: Vec<_> =
            network.into_iter().flat_map(|network| network.devices).filter(|device| !device.is_this).collect();
        let target = match (device, others.as_slice()) {
            (Some(id), _) => others.iter().find(|device| device.id == id),
            (None, [only]) => Some(only),
            (None, _) => None,
        };
        if let Some(target) = target {
            self.send_to(&files, &target.id, &target.name);
        } else if others.is_empty() {
            self.on_window(|window| {
                show::open(window);
                window.global::<Model>().set_problem(Problem::NoRecipient);
            });
        } else {
            let last = integration::text(integration::LAST_DEVICE).unwrap_or_default();
            others.sort_by_key(|device| device.id != last);
            let session = Arc::clone(self);
            self.on_window(move |window| {
                let names = wait(&mut lock(&session.outgoing.waiting), files, show::is_choosing(window));
                show::choose(window, &others, &names);
            });
        }
    }

    /// Sends files one by one: each one is shown as soon as it leaves, and one that fails does not stop the others.
    fn send_to(self: &Arc<Self>, files: &[PathBuf], device: &str, device_name: &str) {
        self.outgoing.start(files.len());
        for (index, path) in files.iter().enumerate() {
            // Some of the previous ones may not have left.
            lock(&self.outgoing.notices).expect(files.len() - index);
            let result = if path.is_dir() {
                self.send_folder(path, device, device_name)
            } else {
                self.send_file(path, name_of(path), device).map(drop)
            };
            if let Err(problem) = result {
                sent::show_not_sent(self, device_name, vec![NotSent::new(path, problem)], false);
            }
        }
        lock(&self.outgoing.notices).expect(0);
        self.show_sendings();
        // Only the order of the next choice depends on it.
        let _ = integration::set_text(integration::LAST_DEVICE, device);
    }

    /// Sends one file. Returns whether it left.
    pub(crate) fn send_file(self: &Arc<Self>, path: &Path, name: String, device: &str) -> Result<bool> {
        let (app, devices) = (self.app()?, [device.to_owned()]);
        let length = path.metadata().map_err(|_| Problem::FileNotRead)?.len();
        // Encrypting it for nothing would take long.
        if length > app.max_file_len(&devices)? {
            return Err(Problem::TooLarge);
        }
        let file = OutgoingFile { path: path.to_owned(), name, mime_type: None };
        let sent = app.send_files(vec![file], &devices)?;
        // Without any, the person stopped it.
        let has_left = !sent.exchanges.is_empty();
        sent.exchanges.into_iter().for_each(|id| self.follow_sending(id));
        sent.failed.first().map_or(Ok(has_left), |failed| Err(failed.failure.into()))
    }

    /// The person chose the device for the files that wait.
    pub(crate) fn send_waiting(self: &Arc<Self>, device: String) {
        let files = std::mem::take(&mut *lock(&self.outgoing.waiting));
        // At once: files that come now need another choice.
        self.on_window(show::leave_choice);
        self.send_files(files, Some(device));
    }

    pub(crate) fn forget_waiting(&self) {
        lock(&self.outgoing.waiting).clear();
    }
}

/// The person closed what could not be sent.
pub(crate) fn forget_not_sent(window: &MainWindow) {
    window.global::<Model>().set_not_sent([].into());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_bad_file_does_not_stop_the_others() {
        let directory = tempfile::tempdir().unwrap();
        let (good, missing) = (directory.path().join("good.txt"), directory.path().join("missing.txt"));
        fs::write(&good, "content").unwrap();
        let (ready, failed) = check(vec![missing, good.clone(), directory.path().to_owned()]);
        assert_eq!(ready, [good, directory.path().to_owned()], "a folder is sent too");
        assert_eq!(failed, [NotSent { name: "missing.txt".to_owned(), problem: Problem::FileNotRead }]);
    }

    #[test]
    fn files_that_come_during_the_choice_wait_too() {
        let files = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
        let mut waiting = Vec::new();
        assert_eq!(wait(&mut waiting, files(&["a", "b"]), false), "a, b");
        assert_eq!(wait(&mut waiting, files(&["b", "c"]), true), "a, b, c", "none is sent twice");
        assert_eq!(wait(&mut waiting, files(&["d"]), false), "d", "the person left the screen");
    }

    #[test]
    fn a_failure_does_not_stop_what_comes_after() {
        let mut done = Vec::new();
        let result = for_each(vec![1, 2, 3, 4], |number| {
            done.push(number);
            match number {
                2 => Err(Problem::NotFound),
                3 => Err(Problem::Storage),
                _ => Ok(()),
            }
        });
        assert_eq!((done.len(), result), (4, Err(Problem::NotFound)));
        assert_eq!(for_each(vec![1], |_| Ok(())), Ok(()));
    }
}
