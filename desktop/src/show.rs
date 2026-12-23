//! Gives the state of the core to the window. Everything here runs in the thread of the window.

use crate::session::Session;
use crate::ui::{self, LinkStep, MainWindow, Model, PairingStep, Problem, Screen, Texts};
use crate::{integration, notify};
use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
use navette_client::app::{self, Exchange, ExchangeKind, Failure, LinkState, Network, Pairing, State};
use navette_core::device::DeviceKind;
use slint::{ComponentHandle as _, Image, Model as _, ModelRc, Rgb8Pixel, SharedPixelBuffer, SharedString, VecModel};
use std::time::Duration;

/// Shows the window, in front of the others.
pub(crate) fn open(window: &MainWindow) {
    use slint::winit_030::WinitWindowAccessor as _;
    // Without a window, the icon near the clock is still there.
    let _ = window.show();
    window.window().set_minimized(false);
    window.window().with_winit_window(slint::winit_030::winit::window::Window::focus_window);
}

/// Goes back to the first screen, or to the recovery words if the person has not kept them yet.
pub(crate) fn home(window: &MainWindow) {
    let model = window.global::<Model>();
    let has_words = model.get_recovery_words().row_count() > 0;
    model.set_screen(if has_words { Screen::Words } else { Screen::Home });
}

/// Changes only the rows that differ: the others keep the focus of the keyboard.
fn update<T: Clone + PartialEq + 'static>(
    current: &ModelRc<T>,
    new: Vec<T>,
    key: impl Fn(&T) -> SharedString,
) -> Option<ModelRc<T>> {
    let Some(rows) = current.as_any().downcast_ref::<VecModel<T>>() else {
        return Some(ModelRc::new(VecModel::from(new)));
    };
    let kept: Vec<_> = new.iter().map(&key).collect();
    for row in (0..rows.row_count()).rev() {
        if rows.row_data(row).is_none_or(|item| !kept.contains(&key(&item))) {
            rows.remove(row);
        }
    }
    for (row, item) in new.into_iter().enumerate() {
        let found =
            (row..rows.row_count()).find(|&at| rows.row_data(at).is_some_and(|other| key(&other) == key(&item)));
        match found {
            Some(at) if at == row => {
                if rows.row_data(row).as_ref() != Some(&item) {
                    rows.set_row_data(row, item);
                }
            }
            Some(at) => {
                rows.remove(at);
                rows.insert(row, item);
            }
            None => rows.insert(row, item),
        }
    }
    None
}

pub(crate) fn state(window: &MainWindow, state: &State) {
    let model = window.global::<Model>();
    let had_network = model.get_has_network();
    model.set_has_network(state.network.is_some());
    if let Some(network) = &state.network {
        show_network(window, &model, network);
    } else if had_network {
        model.set_devices([].into());
        model.set_connected_count(0);
        model.set_recovery_words([].into());
        model.set_screen(Screen::Home);
    }
    show_pairing(&model, &state.pairing);
}

fn show_network(window: &MainWindow, model: &Model<'_>, network: &Network) {
    let devices: Vec<_> = network.devices.iter().map(device).collect();
    let connected: Vec<_> = devices.iter().filter(|device| device.is_connected && !device.is_this).collect();
    model.set_connected_count(i32::try_from(connected.len()).unwrap_or(i32::MAX));
    model.set_connected_name(connected.first().map_or_default(|device| device.name.clone()));
    model.set_link(match network.link {
        LinkState::Local => LinkStep::Local,
        LinkState::Connecting => LinkStep::Connecting,
        LinkState::Connected => LinkStep::Connected,
        LinkState::Waiting(_) => LinkStep::Waiting,
    });
    model.set_relay(network.relay.clone().unwrap_or_default().into());
    let problems: Vec<_> = network.problems.iter().copied().map(Problem::from).collect();
    model.set_problems(problems.as_slice().into());
    let current = model.get_device().id;
    if let Some(device) = devices.iter().find(|device| device.id == current) {
        model.set_device(device.clone());
    } else if model.get_screen() == Screen::Device {
        home(window);
    }
    if let Some(devices) = update(&model.get_devices(), devices, |device| device.id.clone()) {
        model.set_devices(devices);
    }
}

pub(crate) fn device(device: &app::Device) -> ui::Device {
    ui::Device {
        id: device.id.as_str().into(),
        name: device.name.as_str().into(),
        kind: match device.kind {
            DeviceKind::Phone => ui::DeviceKind::Phone,
            DeviceKind::Tablet => ui::DeviceKind::Tablet,
            DeviceKind::Laptop => ui::DeviceKind::Laptop,
            DeviceKind::Desktop => ui::DeviceKind::Desktop,
            DeviceKind::Other => ui::DeviceKind::Other,
        },
        is_this: device.is_this,
        is_connected: device.is_connected,
        seen: device.last_seen.map_or_default(moment).into(),
        receives_copies: device.receives_copies,
        sends_copies: device.sends_copies,
        is_kept: false,
    }
}

fn show_pairing(model: &Model<'_>, pairing: &Pairing) {
    let step = match pairing {
        Pairing::None => PairingStep::None,
        Pairing::Opening => PairingStep::Opening,
        Pairing::Showing { link } => {
            model.set_qr(qr_image(link));
            PairingStep::Showing
        }
        Pairing::ShowingCode { code } => {
            model.set_code(code.as_str().into());
            PairingStep::ShowingCode
        }
        Pairing::Comparing { icons } => {
            let icons: Vec<_> = icons.iter().map(|icon| i32::from(*icon)).collect();
            model.set_icons(icons.as_slice().into());
            PairingStep::Comparing
        }
        Pairing::Finishing => PairingStep::Finishing,
        Pairing::Done => PairingStep::Done,
        Pairing::Failed(failure) => {
            model.set_pairing_problem((*failure).into());
            PairingStep::Failed
        }
    };
    if step != PairingStep::Showing {
        model.set_qr(Image::default());
    }
    if step != PairingStep::ShowingCode {
        model.set_code(SharedString::new());
    }
    model.set_pairing(step);
}

/// It failed before the core could start it.
pub(crate) fn pairing_failed(window: &MainWindow, problem: Problem) {
    let model = window.global::<Model>();
    model.set_pairing_problem(problem);
    model.set_pairing(PairingStep::Failed);
}

fn qr_image(code: &str) -> Image {
    let rows = app::qr_code(code);
    let side = u32::try_from(rows.len()).unwrap_or_default();
    let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(side, side);
    for (pixel, is_dark) in pixels.make_mut_slice().iter_mut().zip(rows.into_iter().flatten()) {
        let light = if is_dark { 0 } else { 255 };
        *pixel = Rgb8Pixel::new(light, light, light);
    }
    Image::from_rgb8(pixels)
}

pub(crate) fn history(window: &MainWindow, exchanges: &[Exchange]) {
    let exchanges: Vec<_> = exchanges
        .iter()
        .map(|exchange| {
            let (kind, text) = match &exchange.kind {
                ExchangeKind::Text { preview } if preview.is_empty() => (ui::ExchangeKind::Secret, String::new()),
                ExchangeKind::Text { preview } => {
                    (ui::ExchangeKind::Text, preview.split_whitespace().collect::<Vec<_>>().join(" "))
                }
                ExchangeKind::Image => (ui::ExchangeKind::Image, String::new()),
                ExchangeKind::File { name, .. } => (ui::ExchangeKind::File, name.clone()),
            };
            ui::Exchange {
                id: exchange.id.as_str().into(),
                kind,
                text: text.into(),
                device: exchange.device.as_str().into(),
                is_sent: exchange.is_sent,
                time: moment(exchange.time).into(),
            }
        })
        .collect();
    let model = window.global::<Model>();
    if let Some(exchanges) = update(&model.get_exchanges(), exchanges, |exchange| exchange.id.clone()) {
        model.set_exchanges(exchanges);
    }
}

/// Asks which device receives the files.
pub(crate) fn choose(window: &MainWindow, devices: &[app::Device], files: &str) {
    let model = window.global::<Model>();
    let devices: Vec<_> = devices.iter().map(device).collect();
    model.set_choices(devices.as_slice().into());
    model.set_files_to_send(files.into());
    model.set_problem(Problem::None);
    model.set_screen(Screen::Choose);
    open(window);
}

/// Says it in the window, or in a notification if the window is closed.
pub(crate) fn files_sent(session: &Session, device: String) {
    session.on_window(move |window| {
        let model = window.global::<Model>();
        if model.get_screen() == Screen::Choose {
            home(window);
        }
        model.set_files_sent_to(device.into());
        let window = window.as_weak();
        slint::Timer::single_shot(Duration::from_secs(4), move || {
            if let Some(window) = window.upgrade() {
                window.global::<Model>().set_files_sent_to(SharedString::new());
            }
        });
    });
    tell_if_hidden(session, |window| {
        window.global::<Texts>().invoke_sent_to(window.global::<Model>().get_files_sent_to())
    });
}

pub(crate) fn copy_sent(session: &Session) {
    session.on_window(|window| {
        window.global::<Model>().set_was_sent(true);
        let window = window.as_weak();
        slint::Timer::single_shot(Duration::from_secs(2), move || {
            if let Some(window) = window.upgrade() {
                window.global::<Model>().set_was_sent(false);
            }
        });
    });
    tell_if_hidden(session, |window| window.global::<Texts>().invoke_copy_sent());
}

pub(crate) fn not_sent(session: &Session, problem: Problem) {
    tell_if_hidden(session, move |window| window.global::<Texts>().invoke_problem(problem));
}

fn tell_if_hidden(session: &Session, text: impl FnOnce(&MainWindow) -> SharedString + Send + 'static) {
    session.on_window(move |window| {
        if !window.window().is_visible() || window.window().is_minimized() {
            notify::show(&text(window), None, None);
        }
    });
}

/// What does not come from the core.
pub(crate) fn settings(window: &MainWindow) {
    let model = window.global::<Model>();
    model.set_starts_with_windows(integration::starts_with_windows());
    model.set_has_menu(integration::has_menu());
    model.set_notifies_copies(integration::choice(integration::NOTIFIES_COPIES));
    window.global::<ui::Theme>().set_uses_system_colors(integration::choice(integration::SYSTEM_COLORS));
}

/// A short date: only the time today.
fn moment(milliseconds: u64) -> String {
    let time = i64::try_from(milliseconds).ok().and_then(|time| Timestamp::from_millisecond(time).ok());
    time.map_or_default(|time| write_moment(&time.to_zoned_datetime(TimeZone::system()), &ZonedDateTime::now()))
}

fn write_moment(time: &ZonedDateTime, now: &ZonedDateTime) -> String {
    let format = if time.date() == now.date() { "%H:%M" } else { "%d/%m, %H:%M" };
    time.strftime(format).to_string()
}

impl From<Failure> for Problem {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Unreachable => Self::Unreachable,
            Failure::NoLocalNetwork => Self::NoLocalNetwork,
            Failure::NotARelay => Self::NotARelay,
            Failure::InvalidAddress => Self::InvalidAddress,
            Failure::NoSetupCode => Self::NoSetupCode,
            Failure::NotSetUp => Self::NotSetUp,
            Failure::Refused => Self::Refused,
            Failure::Removed => Self::Removed,
            Failure::Busy => Self::Busy,
            Failure::OtherDeviceLeft => Self::OtherDeviceLeft,
            Failure::InvalidCode => Self::InvalidCode,
            Failure::ExpiredCode => Self::ExpiredCode,
            Failure::CodeNotFound => Self::CodeNotFound,
            Failure::InvalidWords => Self::InvalidWords,
            Failure::InvalidName => Self::InvalidName,
            Failure::TooLarge => Self::TooLarge,
            Failure::TooManyItems => Self::TooManyItems,
            Failure::NoRecipient => Self::NoRecipient,
            Failure::NoNetwork => Self::NoNetwork,
            Failure::NotFound => Self::NotFound,
            Failure::NotAllowed => Self::NotAllowed,
            Failure::Storage => Self::Storage,
            // The person knows it.
            Failure::Cancelled => Self::None,
            Failure::Unexpected => Self::Unexpected,
        }
    }
}

impl From<app::Problem> for Problem {
    fn from(problem: app::Problem) -> Self {
        match problem {
            app::Problem::Conflict => Self::Conflict,
            app::Problem::Removed => Self::Removed,
            app::Problem::Refused => Self::RelayRefused,
            app::Problem::WrongRecoveryKey => Self::WrongRecoveryKey,
            app::Problem::RelayFull => Self::RelayFull,
            app::Problem::NeedsUpdate => Self::NeedsUpdate,
            app::Problem::Storage => Self::Storage,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_changes_without_being_replaced() {
        let rows = |text: &str| text.chars().map(SharedString::from).collect::<Vec<_>>();
        let model = ModelRc::new(VecModel::from(rows("abc")));
        for text in ["abc", "zabc", "zac", "caz", "", "xy"] {
            assert!(update(&model, rows(text), Clone::clone).is_none());
            assert_eq!(model.iter().collect::<Vec<_>>(), rows(text));
        }
    }

    #[test]
    fn the_date_is_only_written_for_another_day() {
        let now: ZonedDateTime = "2026-03-04T18:30[UTC]".parse().unwrap();
        let time = |text: &str| write_moment(&text.parse().unwrap(), &now);
        assert_eq!(time("2026-03-04T08:05[UTC]"), "08:05");
        assert_eq!(time("2026-03-03T08:05[UTC]"), "03/03, 08:05");
    }
}
