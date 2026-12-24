//! Gives the state of the core to the window. Everything here runs in the thread of the window.

use crate::passages::Passages;
use crate::ui::{self, LinkStep, MainWindow, Model, PairingStep, Problem, Screen, Sharing, Texts, TryStep};
use crate::{first_try, integration, names, sent, shortcut, trial};
use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
use navette_client::app::{self, Exchange, ExchangeKind, LinkState, Network, Pairing, State};
use navette_core::device::DeviceKind;
use slint::winit_030::{
    WinitWindowAccessor as _, winit::platform::windows::Color, winit::platform::windows::WindowExtWindows as _,
};
use slint::{ComponentHandle as _, Image, Model as _, ModelRc, Rgb8Pixel, SharedPixelBuffer, SharedString, VecModel};

/// Shows the window, in front of the others.
pub(crate) fn open(window: &MainWindow) {
    // Without a window, the icon near the clock is still there.
    let _ = window.show();
    window.window().set_minimized(false);
    // A trial does not take the keyboard while its developer types elsewhere.
    if trial::directory().is_none() {
        window.window().with_winit_window(slint::winit_030::winit::window::Window::focus_window);
    }
    paint_bar(window);
}

/// Gives the title bar the color of the sky. Windows 10 keeps its own.
pub(crate) fn paint_bar(window: &MainWindow) {
    let sky = window.get_bar();
    window.window().with_winit_window(|bar| {
        bar.set_title_background_color(Some(Color::from_rgb(sky.red(), sky.green(), sky.blue())));
        bar.set_title_text_color(Color::from_rgb(u8::MAX, u8::MAX, u8::MAX));
    });
}

/// Goes back to the first screen, or to the recovery words if the person has not kept them yet.
pub(crate) fn home(window: &MainWindow) {
    let model = window.global::<Model>();
    let has_words = model.get_recovery_words().row_count() > 0;
    model.set_screen(if has_words { Screen::Words } else { Screen::Home });
}

/// Changes only the rows that differ: the others keep the focus of the keyboard.
pub(crate) fn update<T: Clone + PartialEq + 'static, K: PartialEq>(
    current: &ModelRc<T>,
    new: Vec<T>,
    key: impl Fn(&T) -> K,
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
        model.set_out(Problem::None);
        model.set_try_step(TryStep::None);
        model.set_recovery_words([].into());
        model.set_screen(Screen::Home);
    }
    let was_done = model.get_pairing() == PairingStep::Done;
    show_pairing(&model, &state.pairing);
    if !was_done && model.get_pairing() == PairingStep::Done {
        first_try::suggest(window);
    }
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
    let (out, problems): (Vec<_>, Vec<_>) = network
        .problems
        .iter()
        .copied()
        .map(Problem::from)
        .partition(|problem| matches!(problem, Problem::Removed | Problem::RelayRefused));
    // To be removed is certain: it comes first.
    model
        .set_out(out.iter().find(|problem| **problem == Problem::Removed).or(out.first()).copied().unwrap_or_default());
    model.set_problems(problems.as_slice().into());
    model.set_sharing(sharing(&network.devices));
    show_linked(model, &devices);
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

/// Remembers which device was just added, to show both of them.
fn show_linked(model: &Model<'_>, devices: &[ui::Device]) {
    let known: Vec<_> = model.get_devices().iter().map(|device| device.id).collect();
    let mut new: Vec<_> = devices.iter().filter(|device| !device.is_this && !known.contains(&device.id)).collect();
    // To join a network, any of its devices was near.
    new.sort_by_key(|device| !device.is_connected);
    if let Some(new) = new.first() {
        model.set_new_device((*new).clone());
    }
    if let Some(this) = devices.iter().find(|device| device.is_this) {
        model.set_this_device(this.clone());
    }
}

/// Whether what is copied here leaves by itself, and whether what is copied elsewhere arrives.
fn sharing(devices: &[app::Device]) -> Sharing {
    let others = || devices.iter().filter(|device| !device.is_this);
    match (others().any(|device| device.receives_copies), others().any(|device| device.sends_copies)) {
        (true, true) => Sharing::Both,
        (true, false) => Sharing::Leaving,
        (false, true) => Sharing::Arriving,
        (false, false) => Sharing::Nothing,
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

/// Tells the shuttle what just went from one device to another.
pub(crate) fn passages(window: &MainWindow, passages: &Passages) {
    let model = window.global::<Model>();
    if passages.has_moved {
        model.set_passages(model.get_passages().wrapping_add(1));
        first_try::succeed(window);
    } else if passages.is_waiting {
        model.set_departures(model.get_departures().wrapping_add(1));
    }
    if let Some(newest) = &passages.newest {
        model.set_newest(newest.into());
        model.set_arrivals(model.get_arrivals().wrapping_add(1));
    }
}

pub(crate) fn history(window: &MainWindow, exchanges: &[Exchange]) {
    let texts = window.global::<Texts>();
    let exchanges: Vec<_> = exchanges.iter().map(|exchange| one_exchange(&texts, exchange)).collect();
    let model = window.global::<Model>();
    if let Some(exchanges) = update(&model.get_exchanges(), exchanges, |exchange| exchange.id.clone()) {
        model.set_exchanges(exchanges);
    }
}

fn one_exchange(texts: &Texts<'_>, exchange: &Exchange) -> ui::Exchange {
    let (kind, name, end) = match &exchange.kind {
        ExchangeKind::Text { preview } if preview.is_empty() => (ui::ExchangeKind::Secret, String::new(), ""),
        ExchangeKind::Text { preview } => {
            (ui::ExchangeKind::Text, preview.split_whitespace().collect::<Vec<_>>().join(" "), "")
        }
        ExchangeKind::Image => (ui::ExchangeKind::Image, String::new(), ""),
        ExchangeKind::File { name, .. } => {
            let (start, end) = names::split(name);
            (ui::ExchangeKind::File, start.to_owned(), end)
        }
    };
    ui::Exchange {
        id: exchange.id.as_str().into(),
        kind,
        name_start: name.into(),
        name_end: end.into(),
        device: exchange.device.as_str().into(),
        is_sent: exchange.is_sent,
        time: moment(exchange.time).into(),
        delivery: sent::delivery(texts, &exchange.delivery),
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

/// Whether the person is choosing a device for files.
pub(crate) fn is_choosing(window: &MainWindow) -> bool {
    window.global::<Model>().get_screen() == Screen::Choose
}

/// The person chose a device: the first screen shows how far the files go.
pub(crate) fn leave_choice(window: &MainWindow) {
    if is_choosing(window) {
        home(window);
    }
}

/// The person cannot see the window.
pub(crate) fn is_hidden(window: &MainWindow) -> bool {
    !window.window().is_visible() || window.window().is_minimized()
}

/// Tells until when the clipboard rests, if it does. It is soon: the time is enough, even after midnight.
pub(crate) fn pause(window: &MainWindow, until: Option<u64>) {
    let time = until.and_then(local).map_or_default(|time| write_time(&time));
    window.global::<Model>().set_paused_until(time.into());
}

/// What does not come from the core.
pub(crate) fn settings(window: &MainWindow) {
    let model = window.global::<Model>();
    model.set_starts_with_windows(integration::starts_with_windows());
    model.set_has_menu(integration::has_menu());
    model.set_shortcuts(ModelRc::new(VecModel::from(shortcut::OFFERED.map(SharedString::from).to_vec())));
    model.set_notifies_copies(integration::choice(integration::NOTIFIES_COPIES));
    model.set_opens_links(!integration::is_turned_off(integration::OPENS_LINKS));
    model.set_checks_updates(!integration::is_turned_off(integration::CHECKS_UPDATES));
    window.global::<ui::Theme>().set_uses_system_colors(integration::choice(integration::SYSTEM_COLORS));
}

/// A short date: only the time today.
fn moment(milliseconds: u64) -> String {
    local(milliseconds).map_or_default(|time| write_moment(&time, &ZonedDateTime::now()))
}

fn local(milliseconds: u64) -> Option<ZonedDateTime> {
    let time = Timestamp::from_millisecond(i64::try_from(milliseconds).ok()?).ok()?;
    Some(time.to_zoned_datetime(TimeZone::system()))
}

fn write_moment(time: &ZonedDateTime, now: &ZonedDateTime) -> String {
    if time.date() == now.date() { write_time(time) } else { time.strftime("%d/%m, %H:%M").to_string() }
}

fn write_time(time: &ZonedDateTime) -> String {
    time.strftime("%H:%M").to_string()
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
    fn a_clipboard_that_nobody_shares_is_not_shared() {
        let device = |is_this, receives_copies, sends_copies| app::Device {
            id: String::new(),
            name: String::new(),
            kind: DeviceKind::Phone,
            is_this,
            is_connected: true,
            last_seen: None,
            receives_copies,
            sends_copies,
        };
        let this = device(true, true, true);
        assert_eq!(sharing(std::slice::from_ref(&this)), Sharing::Nothing);
        assert_eq!(sharing(&[this.clone(), device(false, false, false)]), Sharing::Nothing);
        assert_eq!(sharing(&[this.clone(), device(false, true, false)]), Sharing::Leaving);
        assert_eq!(sharing(&[this.clone(), device(false, false, true)]), Sharing::Arriving);
        assert_eq!(sharing(&[this, device(false, false, true), device(false, true, false)]), Sharing::Both);
    }

    #[test]
    fn the_date_is_only_written_for_another_day() {
        let now: ZonedDateTime = "2026-03-04T18:30[UTC]".parse().unwrap();
        let time = |text: &str| write_moment(&text.parse().unwrap(), &now);
        assert_eq!(time("2026-03-04T08:05[UTC]"), "08:05");
        assert_eq!(time("2026-03-03T08:05[UTC]"), "03/03, 08:05");
        assert_eq!(write_time(&"2026-03-05T00:15[UTC]".parse().unwrap()), "00:15", "a pause can end after midnight");
    }
}
