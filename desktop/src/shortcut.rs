//! The shortcut that opens the recent exchanges from anywhere in Windows.

use crate::trial;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::cell::Cell;

/// What the settings offer, the usual one first. Windows itself uses none of them.
pub(crate) const OFFERED: [&str; 3] = ["Ctrl+Alt+V", "Ctrl+Alt+H", "Ctrl+Alt+J"];

/// It belongs to the thread of the window.
pub(crate) struct Shortcut {
    /// Without it, Windows did not let Navette have any shortcut.
    manager: Option<GlobalHotKeyManager>,
    current: Cell<Option<HotKey>>,
}

impl Shortcut {
    /// `pressed` runs in the thread of the window.
    pub(crate) fn new(pressed: impl Fn() + Send + Sync + 'static) -> Self {
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state == HotKeyState::Pressed {
                pressed();
            }
        }));
        Self { manager: GlobalHotKeyManager::new().ok(), current: Cell::new(None) }
    }

    /// Listens to these keys instead of the ones before, or to nothing. Returns whether it works: another program may
    /// already use them.
    pub(crate) fn listen(&self, keys: &str) -> bool {
        let Some(manager) = &self.manager else { return keys.is_empty() };
        if let Some(before) = self.current.take() {
            // If Windows refuses, nothing better can be done.
            let _ = manager.unregister(before);
        }
        if keys.is_empty() {
            return true;
        }
        // A trial does not take keys from the person.
        if let Some(directory) = trial::directory() {
            trial::note(directory, &format!("shortcut {keys}"));
            return true;
        }
        let Ok(hotkey) = keys.parse::<HotKey>() else { return false };
        let is_free = manager.register(hotkey).is_ok();
        self.current.set(is_free.then_some(hotkey));
        is_free
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_offered_can_be_understood() {
        for keys in OFFERED {
            assert!(keys.parse::<HotKey>().is_ok(), "{keys}");
        }
    }

    #[test]
    fn a_shortcut_that_is_already_used_is_refused() {
        /// Nobody has this key.
        const KEYS: &str = "Ctrl+Alt+Shift+F23";
        let shortcut = || Shortcut { manager: GlobalHotKeyManager::new().ok(), current: Cell::new(None) };
        let (first, second) = (shortcut(), shortcut());
        assert!(first.listen(KEYS));
        assert!(!second.listen(KEYS));
        assert!(first.listen(""), "it gives it back");
        assert!(second.listen(KEYS));
        assert!(!first.listen("Ctrl+Nothing"));
        assert!(second.listen(""));
    }
}
