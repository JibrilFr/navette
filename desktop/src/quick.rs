//! The small window of the recent exchanges, near the mouse. It only reads what the main window already shows.

use crate::session::Session;
use crate::shortcut::Shortcut;
use crate::ui::{Exchange, ExchangeKind, MainWindow, Model, QuickWindow, Theme};
use crate::{integration, show, trial};
use slint::winit_030::winit::dpi::{LogicalSize, LogicalUnit, PhysicalSize};
use slint::winit_030::winit::platform::windows::{CornerPreference, WindowAttributesExtWindows as _};
use slint::winit_030::winit::window::{Window, WindowAttributes};
use slint::winit_030::{EventResult, WinitWindowAccessor as _, winit::event::WindowEvent};
use slint::{ComponentHandle as _, Model as _, ModelRc, PhysicalPosition, VecModel};
use std::cell::RefCell;
use std::sync::Arc;
use winsafe::{GetCursorPos, HMONITOR, co};

/// The choice that remembers the keys. It is empty without a shortcut.
const SHORTCUT: &str = "Shortcut";
/// As many as can be seen at once.
const MAX_ROWS: usize = 6;
/// Between the mouse and the window.
const GAP: LogicalUnit<f64> = LogicalUnit(10.0);

thread_local! {
    /// It only exists in the thread of the windows.
    static QUICK: RefCell<Option<Quick>> = const { RefCell::new(None) };
}

struct Quick {
    window: QuickWindow,
    main: slint::Weak<MainWindow>,
    shortcut: Shortcut,
}

/// A window without a frame is this one: it has round corners and a shadow, but no place in the taskbar.
pub(crate) fn attributes(attributes: WindowAttributes) -> WindowAttributes {
    if attributes.decorations {
        return attributes;
    }
    attributes.with_skip_taskbar(true).with_undecorated_shadow(true).with_corner_preference(CornerPreference::Round)
}

/// Prepares it, and listens to the shortcut if the person wants one.
pub(crate) fn connect(main: &MainWindow, session: &Arc<Session>) -> Result<(), slint::PlatformError> {
    let window = QuickWindow::new()?;
    window.on_leave(close);
    window.on_search(|text| {
        QUICK.with_borrow(|quick| {
            if let Some(quick) = quick
                && let Some(main) = quick.main.upgrade()
            {
                fill(&quick.window, &main, &text);
            }
        });
    });
    let session = Arc::clone(session);
    window.on_choose(move |id| {
        close();
        session.use_from_quick(id.into());
    });
    window.window().on_winit_window_event(|_, event| {
        // The person went elsewhere.
        if matches!(event, WindowEvent::Focused(false)) {
            close();
        }
        EventResult::Propagate
    });
    let shortcut = Shortcut::new(|| {
        let _ = slint::invoke_from_event_loop(toggle);
    });
    QUICK.set(Some(Quick { window, main: main.as_weak(), shortcut }));
    listen(main, &integration::text(SHORTCUT).unwrap_or_default());
    Ok(())
}

/// Opens it, or closes it.
pub(crate) fn toggle() {
    QUICK.with_borrow(|quick| {
        let Some(quick) = quick else { return };
        let Some(main) = quick.main.upgrade() else { return };
        if quick.window.window().is_visible() {
            close();
        } else if main.global::<Model>().get_has_network() {
            open(&quick.window, &main);
        } else {
            show::open(&main);
        }
    });
}

fn close() {
    QUICK.with_borrow(|quick| {
        // It also loses the keyboard because it is hidden.
        if let Some(quick) = quick.as_ref().filter(|quick| quick.window.window().is_visible()) {
            let _ = quick.window.hide();
        }
    });
}

/// Changes the shortcut. An empty one turns it off.
pub(crate) fn set_shortcut(main: &MainWindow, keys: &str) -> windows_registry::Result<()> {
    integration::set_text(SHORTCUT, keys)?;
    listen(main, keys);
    Ok(())
}

fn listen(main: &MainWindow, keys: &str) {
    let works = QUICK.with_borrow(|quick| quick.as_ref().is_some_and(|quick| quick.shortcut.listen(keys)));
    let model = main.global::<Model>();
    model.set_shortcut(keys.into());
    model.set_is_shortcut_taken(!works);
}

fn open(window: &QuickWindow, main: &MainWindow) {
    let (theme, main_theme) = (window.global::<Theme>(), main.global::<Theme>());
    theme.set_uses_system_colors(main_theme.get_uses_system_colors());
    theme.invoke_force(main_theme.get_is_dark());
    let count = fill(window, main, "");
    window.set_rows(i32::try_from(count.clamp(1, MAX_ROWS)).unwrap_or(1));
    window.invoke_begin();
    let screen = Screen::with_mouse();
    let scale = screen.as_ref().and_then(|screen| screen.scale(window, main)).unwrap_or(1.0);
    let place = |scale| {
        if let Some(screen) = &screen {
            let size = LogicalSize::new(window.get_full_width(), window.get_full_height()).to_physical(scale);
            let (x, y) = beside(screen.mouse, size, GAP.to_physical::<i32>(scale).0, screen.free);
            window.window().set_position(PhysicalPosition::new(x, y));
        }
    };
    place(scale);
    if window.show().is_err() {
        return;
    }
    // Before any window was shown, the scale of the screen could not be known.
    let real = window.window().with_winit_window(Window::scale_factor).unwrap_or(scale);
    if (real - scale).abs() > f64::EPSILON {
        place(real);
    }
    // A trial does not take the keyboard while its developer types elsewhere.
    if trial::directory().is_none() {
        window.window().with_winit_window(Window::focus_window);
    }
}

/// Shows what matches the search. Returns how many there are.
fn fill(window: &QuickWindow, main: &MainWindow, search: &str) -> usize {
    let exchanges = main.global::<Model>().get_exchanges();
    let found: Vec<_> = exchanges.iter().filter(|exchange| is_useful(exchange) && matches(exchange, search)).collect();
    let count = found.len();
    window.set_is_searching(!search.trim().is_empty());
    window.set_exchanges(ModelRc::new(VecModel::from(found)));
    count
}

/// A file that was sent is already on this computer.
fn is_useful(exchange: &Exchange) -> bool {
    exchange.kind != ExchangeKind::File || !exchange.is_sent
}

/// Whether every word is in the text, or in the name of the file or of the device.
fn matches(exchange: &Exchange, search: &str) -> bool {
    let text = format!("{}{} {}", exchange.name_start, exchange.name_end, exchange.device).to_lowercase();
    search.to_lowercase().split_whitespace().all(|word| text.contains(word))
}

/// A place on the screens, in real pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Area {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// The screen where the mouse is.
struct Screen {
    mouse: (i32, i32),
    corner: (i32, i32),
    /// Without the taskbar.
    free: Area,
}

impl Screen {
    fn with_mouse() -> Option<Self> {
        let mouse = GetCursorPos().ok()?;
        let info = HMONITOR::MonitorFromPoint(mouse, co::MONITOR::DEFAULTTONEAREST).GetMonitorInfo().ok()?;
        let free = info.rcWork;
        Some(Self {
            mouse: (mouse.x, mouse.y),
            corner: (info.rcMonitor.left, info.rcMonitor.top),
            free: Area { left: free.left, top: free.top, right: free.right, bottom: free.bottom },
        })
    }

    /// How many pixels its points have, as soon as Navette showed one of its windows.
    fn scale(&self, window: &QuickWindow, main: &MainWindow) -> Option<f64> {
        let find = |shown: &Window| {
            let mut screens = shown.available_monitors();
            screens.find(|screen| screen.position() == self.corner.into()).map(|screen| screen.scale_factor())
        };
        let found = window.window().with_winit_window(find).or_else(|| main.window().with_winit_window(find));
        found.flatten()
    }
}

/// Under the mouse and on its right, or on the other side where there is no room. It never leaves the screen.
fn beside(mouse: (i32, i32), size: PhysicalSize<i32>, gap: i32, free: Area) -> (i32, i32) {
    let along = |mouse: i32, size: i32, start: i32, end: i32| {
        let after = mouse + gap;
        let place = if after + size <= end { after } else { mouse - gap - size };
        place.min(end - size).max(start)
    };
    (along(mouse.0, size.width, free.left, free.right), along(mouse.1, size.height, free.top, free.bottom))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stays_near_the_mouse_and_on_its_screen() {
        // On the left of the main one, with a taskbar at the bottom.
        let free = Area { left: -1920, top: 0, right: 0, bottom: 1040 };
        let place = |mouse| beside(mouse, PhysicalSize::new(400, 300), 10, free);
        assert_eq!(place((-1000, 100)), (-990, 110));
        assert_eq!(place((-20, 100)), (-430, 110), "on the left of the mouse");
        assert_eq!(place((-1000, 1000)), (-990, 690), "above the mouse");
        assert_eq!(place((-1, 1079)), (-411, 740), "the mouse is on the taskbar");
        assert_eq!(beside((-1000, 500), PhysicalSize::new(400, 2000), 10, free).1, 0, "the search is always seen");
    }

    fn exchange(kind: ExchangeKind, name: (&str, &str), is_sent: bool) -> Exchange {
        Exchange {
            kind,
            name_start: name.0.into(),
            name_end: name.1.into(),
            device: "Pixel de Jade".into(),
            is_sent,
            ..Exchange::default()
        }
    }

    #[test]
    fn the_search_looks_for_every_word() {
        let file = exchange(ExchangeKind::File, ("Vacances d’É", "té.zip"), false);
        for search in ["", "  ", "vacances", "ÉTÉ", "zip vac", "jade zip"] {
            assert!(matches(&file, search), "{search}");
        }
        assert!(!matches(&file, "vacances jpg"));
    }

    #[test]
    fn only_what_can_be_used_is_shown() {
        let is_shown = |kind, is_sent| is_useful(&exchange(kind, ("a", ""), is_sent));
        assert!(is_shown(ExchangeKind::File, false) && is_shown(ExchangeKind::Text, true));
        assert!(!is_shown(ExchangeKind::File, true));
    }
}
