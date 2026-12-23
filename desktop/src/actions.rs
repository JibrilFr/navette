//! Connects the buttons of the window, and the menu of the icon near the clock, to what they do.

use crate::instance::Order;
use crate::session::Session;
use crate::show;
use crate::ui::{Device, MainWindow, Model, Problem, Texts, Theme, Tray};
use crate::{downloads, integration};
use navette_client::app::{App, Failure};
use slint::winit_030::{EventResult, WinitWindowAccessor as _, winit::event::WindowEvent};
use slint::{CloseRequestResponse, ComponentHandle as _, Model as _, SharedString};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const DEPLOY_URL: &str =
    "https://deploy.workers.cloudflare.com/?url=https://github.com/JibrilFr/navette/tree/main/server";

/// Files dropped together arrive one by one, and the Explorer starts Navette once for each file.
const GROUPING: Duration = Duration::from_millis(400);

/// Asks something to the core that only needs an answer when it fails.
fn ask(session: &Arc<Session>, action: impl FnOnce(&App) -> Result<(), Failure> + Send + 'static) {
    session.run(move |session| Ok(action(session.app()?)?));
}

pub(crate) fn connect(window: &MainWindow, session: &Arc<Session>, program: &Path) {
    let model = window.global::<Model>();
    connect_start(window, &model, session);
    connect_pairing(&model, session);
    connect_devices(&model, session);
    connect_exchanges(&model, session);
    connect_settings(window, &model, program);
    connect_window(window, session);
}

/// Gives each callback its own handle to the session.
macro_rules! on {
    ($model:expr, $session:expr, $name:ident, |$handle:ident $(, $argument:ident)*| $body:expr) => {{
        let $handle = Arc::clone($session);
        $model.$name(move |$($argument),*| $body);
    }};
}

fn connect_start(window: &MainWindow, model: &Model<'_>, session: &Arc<Session>) {
    model.on_open_cloudflare(|| {
        let _ = Command::new(downloads::windows().join("System32").join("rundll32.exe"))
            .args(["url.dll,FileProtocolHandler", DEPLOY_URL])
            .spawn();
    });
    on!(model, session, on_copy_text, |session, text| session.copy_secret(text.into()));
    on!(model, session, on_create, |session, relay, code, name| {
        session.create(relay.into(), code.into(), name.into());
    });
    on!(model, session, on_create_local, |session, name| session.create_local(name.into()));
    on!(model, session, on_words_kept, |session| session.words_kept());
    let (weak, copier) = (window.as_weak(), Arc::clone(session));
    model.on_copy_recovery(move || {
        let Some(window) = weak.upgrade() else { return };
        let model = window.global::<Model>();
        let words = model.get_recovery_words().iter().collect::<Vec<SharedString>>().join(" ");
        copier.copy_secret(window.global::<Texts>().invoke_recovery_note(model.get_relay(), words.into()).into());
    });
    on!(model, session, on_start_recovery, |session, relay, words| {
        session.run(move |session| {
            let devices = session.app()?.start_recovery(&relay, &words)?;
            session.on_window(move |window| {
                let devices: Vec<_> = devices.iter().filter(|device| !device.is_this).map(show::device).collect();
                let model = window.global::<Model>();
                model.set_recovered(devices.as_slice().into());
                model.set_is_choosing_devices(true);
            });
            Ok(())
        });
    });
    let weak = window.as_weak();
    model.on_keep(move |row, is_kept| {
        let Some(window) = weak.upgrade() else { return };
        let devices = window.global::<Model>().get_recovered();
        let row = usize::try_from(row).unwrap_or(usize::MAX);
        if let Some(device) = devices.row_data(row) {
            devices.set_row_data(row, Device { is_kept, ..device });
        }
    });
    let (weak, session) = (window.as_weak(), Arc::clone(session));
    model.on_finish_recovery(move |name| {
        let Some(window) = weak.upgrade() else { return };
        let devices = window.global::<Model>().get_recovered();
        let kept: Vec<String> = devices.iter().filter(|device| device.is_kept).map(|device| device.id.into()).collect();
        session.run(move |session| {
            let result = session.app()?.finish_recovery(&kept, &name, integration::device_kind());
            let is_done = result.is_ok();
            session.on_window(move |window| {
                // If it failed, the words are needed again.
                window.global::<Model>().set_is_choosing_devices(false);
                if is_done {
                    show::home(window);
                }
            });
            Ok(result?)
        });
    });
}

fn connect_pairing(model: &Model<'_>, session: &Arc<Session>) {
    on!(model, session, on_invite, |session| session.invite());
    on!(model, session, on_join, |session, code, name| {
        ask(&session, move |app| app.join(&code, &name, integration::device_kind()));
    });
    on!(model, session, on_answer_words, |session, are_same| {
        ask(&session, move |app| {
            app.answer_words(are_same);
            Ok(())
        });
    });
    on!(model, session, on_close_pairing, |session| {
        session.on_window(show::home);
        ask(&session, |app| {
            app.close_pairing();
            Ok(())
        });
    });
}

fn connect_devices(model: &Model<'_>, session: &Arc<Session>) {
    on!(model, session, on_rename, |session, device, name| ask(&session, move |app| app.rename(&device, &name)));
    on!(model, session, on_remove, |session, device| ask(&session, move |app| app.remove(&device)));
    on!(model, session, on_share, |session, device, is_receiver, is_shared| {
        ask(&session, move |app| {
            let network = app.state().network.ok_or(Failure::NoNetwork)?;
            let own = network.devices.iter().find(|device| device.is_this).ok_or(Failure::NoNetwork)?;
            let (from, to) =
                if is_receiver { (own.id.as_str(), device.as_str()) } else { (device.as_str(), own.id.as_str()) };
            app.share_clipboard(from, to, is_shared)
        });
    });
    on!(model, session, on_ring, |session, device, is_on| session.ring(device.into(), is_on));
    on!(model, session, on_send_clipboard, |session| session.send_clipboard());
    on!(model, session, on_pick_files, |session, device| {
        session.pick_files(Some(String::from(device)).filter(|device| !device.is_empty()));
    });
    on!(model, session, on_send_files_to, |session, device| session.send_waiting(device.into()));
    on!(model, session, on_cancel_files, |session| {
        session.forget_waiting();
        session.on_window(|window| {
            window.global::<Model>().set_problem(Problem::None);
            show::home(window);
        });
    });
}

fn connect_exchanges(model: &Model<'_>, session: &Arc<Session>) {
    on!(model, session, on_use_exchange, |session, id| session.use_exchange(id.into()));
    on!(model, session, on_forget, |session, id| {
        ask(&session, move |app| {
            app.forget_exchanges(Some(&id));
            Ok(())
        });
    });
    on!(model, session, on_forget_all, |session| {
        ask(&session, |app| {
            app.forget_exchanges(None);
            Ok(())
        });
    });
    on!(model, session, on_leave, |session| session.leave());
}

/// The settings that belong to Windows. They are read again after each change: Windows may refuse one.
fn connect_settings(window: &MainWindow, model: &Model<'_>, program: &Path) {
    let update = |window: &slint::Weak<MainWindow>, result: windows_registry::Result<()>| {
        let Some(window) = window.upgrade() else { return };
        let problem = if result.is_ok() { Problem::None } else { Problem::NotAllowed };
        window.global::<Model>().set_problem(problem);
        show::settings(&window);
    };
    let (weak, path) = (window.as_weak(), program.to_owned());
    model.on_set_starts_with_windows(move |is_on| update(&weak, integration::set_starts_with_windows(is_on, &path)));
    let (weak, path) = (window.as_weak(), program.to_owned());
    model.on_set_has_menu(move |is_on| {
        let Some(window) = weak.upgrade() else { return };
        let text = window.global::<Texts>().invoke_menu_entry();
        update(&weak, integration::set_has_menu(is_on, &path, &text));
    });
    let weak = window.as_weak();
    model.on_set_notifies_copies(move |is_on| {
        update(&weak, integration::set_choice(integration::NOTIFIES_COPIES, is_on));
    });
    let weak = window.as_weak();
    model.on_set_system_colors(move |is_on| {
        update(&weak, integration::set_choice(integration::SYSTEM_COLORS, is_on));
        if let Some(window) = weak.upgrade() {
            window.global::<Theme>().set_uses_system_colors(is_on);
        }
    });
}

/// Closing the window leaves the icon, and files can be dropped on it.
fn connect_window(window: &MainWindow, session: &Arc<Session>) {
    window.window().on_close_requested(|| CloseRequestResponse::HideWindow);
    let files = Gatherer::new(session);
    let (weak, session) = (window.as_weak(), Arc::clone(session));
    window.window().on_winit_window_event(move |_, event| {
        let set_dropping = |is_dropping| {
            if let Some(window) = weak.upgrade() {
                window.set_is_dropping(is_dropping);
            }
        };
        match event {
            WindowEvent::HoveredFile(_) => set_dropping(true),
            WindowEvent::HoveredFileCancelled => set_dropping(false),
            WindowEvent::DroppedFile(path) => {
                set_dropping(false);
                files.add([path.clone()]);
            }
            // The person looks at it: the state of the devices must be right.
            WindowEvent::Focused(true) => session.look(),
            _ => {}
        }
        EventResult::Propagate
    });
}

/// Puts together the files that arrive one after the other.
#[derive(Clone)]
pub(crate) struct Gatherer {
    files: Rc<RefCell<Vec<PathBuf>>>,
    timer: Rc<slint::Timer>,
    session: Arc<Session>,
}

impl Gatherer {
    pub(crate) fn new(session: &Arc<Session>) -> Self {
        Self { files: Rc::default(), timer: Rc::default(), session: Arc::clone(session) }
    }

    pub(crate) fn add(&self, files: impl IntoIterator<Item = PathBuf>) {
        self.files.borrow_mut().extend(files);
        let (files, session) = (Rc::clone(&self.files), Arc::clone(&self.session));
        self.timer.start(slint::TimerMode::SingleShot, GROUPING, move || {
            let files = files.take();
            if !files.is_empty() {
                session.obey(Order::Send(files));
            }
        });
    }
}

pub(crate) fn connect_tray(tray: &Tray, window: &MainWindow, session: &Arc<Session>) {
    let weak = window.as_weak();
    tray.on_open(move || {
        if let Some(window) = weak.upgrade() {
            show::open(&window);
        }
    });
    on!(tray, session, on_history, |session| session.obey(Order::History));
    on!(tray, session, on_send_clipboard, |session| session.obey(Order::SendClipboard));
    on!(tray, session, on_send_files, |session| session.pick_files(None));
    tray.on_quit(|| {
        let _ = slint::quit_event_loop();
    });
}
