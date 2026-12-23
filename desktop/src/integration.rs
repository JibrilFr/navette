//! What Navette writes in the registry, always for this account only: its choices, and its place in Windows.

use navette_core::device::DeviceKind;
use std::path::Path;
use windows_registry::{CURRENT_USER, LOCAL_MACHINE, Result};

/// The name of Navette for the notifications.
pub(crate) const APP_ID: &str = "JibrilFr.Navette";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const MENU: &str = r"Software\Classes\*\shell\Navette";
const CHOICES: &str = r"Software\Navette";
const NAME: &str = "Navette";

/// The choices of the person.
pub(crate) const NOTIFIES_COPIES: &str = "NotifiesCopies";
pub(crate) const SYSTEM_COLORS: &str = "SystemColors";
/// The first start was done.
pub(crate) const IS_INSTALLED: &str = "IsInstalled";

pub(crate) fn choice(name: &str) -> bool {
    CURRENT_USER.open(CHOICES).and_then(|key| key.get_u32(name)).is_ok_and(|value| value != 0)
}

pub(crate) fn set_choice(name: &str, is_on: bool) -> Result<()> {
    CURRENT_USER.create(CHOICES)?.set_u32(name, u32::from(is_on))
}

/// The device that received the last files.
pub(crate) fn last_device() -> String {
    CURRENT_USER.open(CHOICES).and_then(|key| key.get_string("LastDevice")).unwrap_or_default()
}

pub(crate) fn set_last_device(id: &str) -> Result<()> {
    CURRENT_USER.create(CHOICES)?.set_string("LastDevice", id)
}

pub(crate) fn starts_with_windows() -> bool {
    CURRENT_USER.open(RUN).and_then(|key| key.get_string(NAME)).is_ok()
}

pub(crate) fn set_starts_with_windows(is_on: bool, program: &Path) -> Result<()> {
    let key = CURRENT_USER.create(RUN)?;
    if is_on {
        key.set_string(NAME, format!("\"{}\" --background", program.display()))
    } else if starts_with_windows() {
        key.remove_value(NAME)
    } else {
        Ok(())
    }
}

pub(crate) fn has_menu() -> bool {
    CURRENT_USER.open(MENU).is_ok()
}

/// Shows Navette when the person clicks on a file with the right button.
pub(crate) fn set_has_menu(is_on: bool, program: &Path, text: &str) -> Result<()> {
    if !is_on {
        return if has_menu() { CURRENT_USER.remove_tree(MENU) } else { Ok(()) };
    }
    let key = CURRENT_USER.create(MENU)?;
    key.set_string("", text)?;
    key.set_string("Icon", format!("\"{}\"", program.display()))?;
    // Otherwise the entry disappears with more than fifteen files.
    key.set_string("MultiSelectModel", "Player")?;
    key.create("command")?.set_string("", format!("\"{}\" --send \"%1\"", program.display()))
}

/// Gives the notifications their name and their icon.
pub(crate) fn declare(icon: &Path) -> Result<()> {
    let key = CURRENT_USER.create(format!(r"Software\Classes\AppUserModelId\{APP_ID}"))?;
    key.set_string("DisplayName", NAME)?;
    key.set_string("IconUri", icon.display().to_string())
}

/// What the maker of the computer says it is.
pub(crate) fn device_kind() -> DeviceKind {
    let enclosure =
        LOCAL_MACHINE.open(r"SYSTEM\HardwareConfig\Current").and_then(|key| key.get_u32("EnclosureType")).unwrap_or(0);
    match enclosure {
        8..=10 | 14 | 31 | 32 => DeviceKind::Laptop,
        11 | 30 => DeviceKind::Tablet,
        _ => DeviceKind::Desktop,
    }
}
