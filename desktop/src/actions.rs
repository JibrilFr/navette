//! Connects the buttons of the window, and the menu of the icon near the clock, to what they do.

use crate::first_steps::{Path as FirstSteps, default_name};
use crate::instance::Order;
use crate::problems::of_name;
use crate::session::Session;
use crate::ui::{Device, MainWindow, Model, Problem, Texts, Theme, Tray};
use crate::{integration, links, notify, outgoing, quick, relay, show, updates};
use navette_client::app::{App, Failure};
use navette_client::sheet::Sheet;
use slint::winit_030::{EventResult, WinitWindowAccessor as _, winit::event::WindowEvent};
use slint::{CloseRequestResponse, ComponentHandle as _, Model as _, SharedString};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use zeroize::Zeroizing;

/// Where an account is created.
const CLOUDFLARE_SIGN_UP: &str = "https://dash.cloudflare.com/sign-up";
const GITHUB_SIGN_UP: &str = "https://github.com/signup";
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
    relay::connect(&model, session);
    updates::connect(&model, session);
    connect_window(window, session);
}

/// Gives each callback its own handle to the session.
macro_rules! on {
    ($model:expr, $session:expr, $name:ident, |$handle:ident $(, $argument:ident)*| $body:expr) => {{
        let $handle = Arc::clone($session);
        $model.$name(move |$($argument),*| $body);
    }};
}
pub(crate) use on;

fn connect_start(window: &MainWindow, model: &Model<'_>, session: &Arc<Session>) {
    model.on_open_cloudflare_sign_up(|| links::open_page(CLOUDFLARE_SIGN_UP));
    model.on_open_github_sign_up(|| links::open_page(GITHUB_SIGN_UP));
    model.on_open_cloudflare(|| links::open_page(DEPLOY_URL));
    on!(model, session, on_copy_text, |session, text| session.copy_secret(text.into()));
    on!(model, session, on_create, |session, relay, code| session.create(relay.into(), code.into()));
    on!(model, session, on_create_local, |session| session.create_local());
    on!(model, session, on_words_kept, |session| session.words_kept());
    on!(model, session, on_name_device, |session, name| session.name_device(name.into()));
    connect_words(window, model, session);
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
    model.on_finish_recovery(move || {
        let Some(window) = weak.upgrade() else { return };
        let devices = window.global::<Model>().get_recovered();
        let kept: Vec<String> = devices.iter().filter(|device| device.is_kept).map(|device| device.id.into()).collect();
        session.run(move |session| session.finish_recovery(&kept, integration::device_kind()));
    });
}

/// Copies, prints and saves the recovery words.
fn connect_words(window: &MainWindow, model: &Model<'_>, session: &Arc<Session>) {
    let (weak, copier) = (window.as_weak(), Arc::clone(session));
    model.on_copy_recovery(move || {
        if let Some(window) = weak.upgrade() {
            copier.copy_secret(recovery_note(&window));
        }
    });
    let (weak, printer) = (window.as_weak(), Arc::clone(session));
    model.on_print_recovery(move || {
        if let Some(window) = weak.upgrade() {
            printer.print_sheet(recovery_pdf(&window));
        }
    });
    let (weak, saver) = (window.as_weak(), Arc::clone(session));
    model.on_save_recovery(move |is_pdf| {
        let Some(window) = weak.upgrade() else { return };
        let name = window.global::<Texts>().invoke_sheet_name().into();
        if is_pdf {
            saver.save_sheet(name, "pdf", recovery_pdf(&window));
        } else {
            saver.save_sheet(name, "txt", Zeroizing::new(recovery_note(&window).into_bytes()));
        }
    });
}

fn recovery_words(window: &MainWindow) -> String {
    window.global::<Model>().get_recovery_words().iter().collect::<Vec<SharedString>>().join(" ")
}

fn recovery_note(window: &MainWindow) -> String {
    let relay = window.global::<Model>().get_relay();
    window.global::<Texts>().invoke_recovery_note(relay, recovery_words(window).into()).into()
}

fn recovery_pdf(window: &MainWindow) -> Zeroizing<Vec<u8>> {
    let texts = window.global::<Texts>();
    Sheet {
        title: &texts.invoke_sheet_title(),
        explanation: &texts.invoke_sheet_text(),
        relay: &texts.invoke_sheet_relay(window.global::<Model>().get_relay()),
        words: &recovery_words(window),
    }
    .to_pdf()
}

fn connect_pairing(model: &Model<'_>, session: &Arc<Session>) {
    on!(model, session, on_invite, |session, by_code| session.invite(by_code));
    on!(model, session, on_join, |session, code, relay| {
        ask(&session, move |app| app.join(&code, &relay, &default_name(), integration::device_kind()));
    });
    on!(model, session, on_answer_icons, |session, are_same| {
        ask(&session, move |app| {
            app.answer_icons(are_same);
            Ok(())
        });
    });
    on!(model, session, on_joined, |session| session.enter(FirstSteps::Joined));
    on!(model, session, on_close_pairing, |session| {
        session.on_window(show::home);
        ask(&session, |app| {
            app.close_pairing();
            Ok(())
        });
    });
    on!(model, session, on_stop_pairing, |session| {
        // What the new screen says stays.
        let session = Arc::clone(&session);
        thread::spawn(move || session.app().map(App::close_pairing));
    });
}

fn connect_devices(model: &Model<'_>, session: &Arc<Session>) {
    on!(model, session, on_rename, |session, device, name| {
        session.run(move |session| session.app()?.rename(&device, &name).map_err(of_name));
    });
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
    on!(model, session, on_send_link, |session, device, text| session.send_link(&text, device.into()));
    on!(model, session, on_ask_photo, |session, device| session.ask_photo(device.into()));
    on!(model, session, on_ring, |session, device, is_on| session.ring(device.into(), is_on));
    on!(model, session, on_send_clipboard, |session| session.send_clipboard());
    on!(model, session, on_resume, |session| set_paused(&session, false));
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
        session.run(|session| {
            session.app()?.forget_exchanges(None);
            session.forget_pictures();
            Ok(())
        });
    });
    on!(model, session, on_resend, |session, ids| session.resend(split(&ids)));
    on!(model, session, on_dismiss, |session, ids| session.dismiss(split(&ids)));
    on!(model, session, on_cancel, |session, ids| session.cancel(split(&ids)));
    on!(model, session, on_cancel_transfer, |session, id| session.cancel_transfer(id.into()));
    on!(model, session, on_forget_not_sent, |session| session.on_window(outgoing::forget_not_sent));
    on!(model, session, on_leave, |session| session.leave());
    on!(model, session, on_join_again, |session| session.join_again());
}

/// The exchanges of a line.
fn split(ids: &str) -> Vec<String> {
    ids.split(' ').map(str::to_owned).collect()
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
    model.on_set_shortcut(move |keys| {
        if let Some(window) = weak.upgrade() {
            update(&weak, quick::set_shortcut(&window, &keys));
        }
    });
    let weak = window.as_weak();
    model.on_set_notifies_copies(move |is_on| {
        update(&weak, integration::set_choice(integration::NOTIFIES_COPIES, is_on));
    });
    let weak = window.as_weak();
    model.on_set_opens_links(move |is_on| update(&weak, integration::set_choice(integration::OPENS_LINKS, is_on)));
    let weak = window.as_weak();
    model.on_set_checks_updates(move |is_on| {
        update(&weak, integration::set_choice(integration::CHECKS_UPDATES, is_on));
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
    let closer = Arc::clone(session);
    window.window().on_close_requested(move || {
        tell_once_that_it_stays(&closer);
        CloseRequestResponse::HideWindow
    });
    let weak = window.as_weak();
    window.on_bar_changed(move || {
        if let Some(window) = weak.upgrade() {
            show::paint_bar(&window);
        }
    });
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

/// Closing the window may look like the end of Navette: this is explained the first time.
fn tell_once_that_it_stays(session: &Arc<Session>) {
    if !integration::choice(integration::KNOWS_ICON) {
        // If it is not written, the person is only told again.
        let _ = integration::set_choice(integration::KNOWS_ICON, true);
        notify::tell(session, |texts| (texts.invoke_stays_open(), Some(texts.invoke_how_to_quit().into())));
    }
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

fn set_paused(session: &Arc<Session>, is_paused: bool) {
    session.set_paused(is_paused);
    let until = session.paused_until();
    session.on_window(move |window| show::pause(window, until));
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
    on!(tray, session, on_send_folder, |session| session.pick_folder());
    on!(tray, session, on_set_paused, |session, is_paused| set_paused(&session, is_paused));
    tray.on_quit(|| {
        let _ = slint::quit_event_loop();
    });
}
