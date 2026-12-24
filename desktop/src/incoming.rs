//! What is copied here, what arrives, and what was exchanged.

use crate::clipboard::{self, Clip, Privacy, TripleCopy};
use crate::instance::Order;
use crate::passages::Passages;
use crate::session::{Result, Session, lock};
use crate::toast::{Button, Group, Toast};
use crate::ui::{Model, Problem, Texts};
use crate::{downloads, integration, notify, show};
use navette_client::app::{App, ExchangeContent, ExchangeKind, IncomingFile, ReceivedCopy};
use slint::ComponentHandle as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// How long a one-time copy stays on the clipboard.
const ONE_TIME_LIFE: Duration = Duration::from_secs(120);
const COPY: &str = "copy";

impl Session {
    /// Puts a copy that arrived on the clipboard.
    pub(crate) fn place(self: &Arc<Self>, copy: ReceivedCopy) {
        let ReceivedCopy { device, content, one_time, sensitive } = copy;
        let privacy = match (one_time, sensitive) {
            (true, _) => Privacy::OneTime,
            (false, true) => Privacy::Private,
            (false, false) => Privacy::None,
        };
        if one_time {
            // It is not in the recent exchanges, but the shuttle brought it.
            self.on_window(|window| show::passages(window, &Passages { has_moved: true, ..Passages::default() }));
        }
        if self.paused_until().is_some() {
            // It is in the recent exchanges, but for what never goes there.
            if one_time {
                self.offer(device, content);
            }
        } else if place_for_a_while(&content, privacy).is_err() {
            notify::tell(self, |texts| (texts.invoke_not_copied(), None));
        } else if integration::choice(integration::NOTIFIES_COPIES) {
            let device = device.into();
            notify::tell(self, move |texts| (texts.invoke_copy_from(device), None));
        }
    }

    /// During the pause, a one-time copy only goes on the clipboard if the person asks for it, and soon.
    fn offer(self: &Arc<Self>, device: String, content: ExchangeContent) {
        let session = Arc::clone(self);
        self.on_window(move |window| {
            let texts = window.global::<Texts>();
            let toast = Toast {
                title: texts.invoke_code_from(device.into()).into(),
                text: texts.invoke_paused().into(),
                buttons: vec![Button::new(texts.invoke_copy(), COPY)],
                ..Toast::default()
            };
            let (weak, tag) = (Arc::downgrade(&session), session.board.new_tag());
            let offered = Instant::now();
            session.board.show((Group::Own, &tag, ""), &toast, move |pressed| {
                // Windows can still have it for a moment once it was removed.
                let is_valid = offered.elapsed() < ONE_TIME_LIFE;
                if let Some(session) = weak.upgrade().filter(|_| is_valid && pressed.argument == COPY) {
                    session.copy_code(&content);
                }
            });
            let weak = Arc::downgrade(&session);
            thread::spawn(move || {
                thread::sleep(ONE_TIME_LIFE);
                if let Some(session) = weak.upgrade() {
                    session.board.remove(&tag);
                }
            });
        });
    }

    pub(crate) fn save(self: &Arc<Self>, file: &IncomingFile) {
        lock(&self.outgoing.moves).stop(&file.id);
        let saved =
            downloads::folder().and_then(|folder| downloads::save(&file.path, &folder, &file.name, &file.id).ok());
        let Some(path) = saved else {
            let name = file.name.clone();
            // It stays in the core, and is given again at the next start.
            notify::tell(self, move |texts| (texts.invoke_file_not_saved(), Some(name)));
            return;
        };
        if let Ok(app) = self.app() {
            // If this fails, the file is given again: it is better there twice than lost.
            let _ = app.file_saved(&file.id, &path.to_string_lossy());
        }
        self.tell_file(&file.device, path);
    }

    /// Sends what is copied, as long as Navette runs.
    pub(crate) fn watch_clipboard(self: &Arc<Self>) {
        loop {
            if let Ok(watcher) = clipboard::Watcher::new() {
                self.follow_clipboard(watcher);
            }
            // Windows refused: this is tried again as long as Navette runs.
            thread::sleep(Duration::from_secs(5));
        }
    }

    fn follow_clipboard(self: &Arc<Self>, mut watcher: clipboard::Watcher) {
        let mut copies = TripleCopy::default();
        while let Some(times) = watcher.wait() {
            let Ok(app) = self.app() else { continue };
            if app.state().network.is_none() {
                continue;
            }
            match clipboard::read() {
                Ok(Some(Clip::Files(files))) => {
                    let _ = app.clipboard_changed();
                    let is_third = times.into_iter().any(|time| copies.copied(&files, time));
                    if is_third {
                        self.send_files(files, None);
                    }
                }
                Ok(Some(Clip::Content { is_own: false, .. })) if self.paused_until().is_some() => {
                    let _ = app.clipboard_changed();
                }
                // The key of Cloudflare stays on this computer.
                Ok(Some(Clip::Content { content, is_own: false, .. })) if self.is_expected_key(&content) => {
                    let _ = app.clipboard_changed();
                }
                Ok(Some(Clip::Content { content, is_private: false, is_own: false })) => {
                    // The state of the connection already tells what does not work.
                    let _ = app.copied(content, false);
                }
                Ok(Some(Clip::Content { is_private: true, is_own: false, .. })) => {
                    let _ = app.clipboard_changed();
                }
                Ok(_) | Err(_) => {}
            }
        }
    }

    /// Copies an exchange again, or shows its file.
    pub(crate) fn use_exchange(self: &Arc<Self>, id: String) {
        self.run(move |session| session.take(&id));
    }

    /// The same, from the small window: the main one only appears to say what went wrong.
    pub(crate) fn use_from_quick(self: &Arc<Self>, id: String) {
        let this = Arc::clone(self);
        thread::spawn(move || {
            if let Err(problem) = this.take(&id) {
                this.obey(Order::History);
                this.on_window(move |window| window.global::<Model>().set_problem(problem));
            }
        });
    }

    fn take(&self, id: &str) -> Result<()> {
        let app = self.app()?;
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
        clipboard::place(&app.exchange_content(id)?, privacy).map_err(|_| Problem::Unexpected)?;
        Ok(app.clipboard_changed()?)
    }

    /// Puts a picture on the clipboard. It was received: the other devices do not need it.
    pub(crate) fn place_picture(&self, path: &Path) -> Option<()> {
        let bytes = fs::read(path).ok()?;
        clipboard::place(&ExchangeContent::Image { mime_type: String::new(), bytes }, Privacy::None).ok()?;
        let _ = self.app().map(App::clipboard_changed);
        Some(())
    }

    /// Copies a code that a notification contains: it stays on this computer, and not for long.
    pub(crate) fn copy_code(self: &Arc<Self>, code: &ExchangeContent) {
        if place_for_a_while(code, Privacy::OneTime).is_ok() {
            // Without a network, there is nothing to tell.
            let _ = self.app().map(App::clipboard_changed);
        } else {
            notify::tell(self, |texts| (texts.invoke_not_copied(), None));
        }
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
}

/// Puts something on the clipboard. What must not stay is erased later.
fn place_for_a_while(content: &ExchangeContent, privacy: Privacy) -> Result<()> {
    let placed = clipboard::place(content, privacy).map_err(|_| Problem::Unexpected)?;
    if let Some(placed) = placed.filter(|_| privacy == Privacy::OneTime) {
        // Windows does not say when it is pasted.
        thread::spawn(move || {
            thread::sleep(ONE_TIME_LIFE);
            // Another app may be using the clipboard.
            while clipboard::erase(placed).is_err() {
                thread::sleep(Duration::from_secs(1));
            }
        });
    }
    Ok(())
}
