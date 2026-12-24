//! What Navette writes in the registry, always for this account only: its choices, and its place in Windows.

use crate::trial;
use navette_core::device::DeviceKind;
use std::path::Path;
use windows_registry::{CURRENT_USER, LOCAL_MACHINE, Result};

/// The name of Navette for the notifications.
pub(crate) const APP_ID: &str = "JibrilFr.Navette";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// The menus of the files and of the folders.
const MENUS: [&str; 2] = [r"Software\Classes\*\shell\Navette", r"Software\Classes\Directory\shell\Navette"];
const CHOICES: &str = r"Software\Navette";
const NAME: &str = "Navette";
/// Where the installer wrote this program: see `installer/navette.iss`.
const INSTALLED: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{7B0E3C52-6C0B-4B0E-9C55-2B7F0E5A4D11}_is1";
/// What a trial would have written elsewhere, and how it writes a yes.
const TRIAL_RUN: &str = "StartsWithWindows";
const TRIAL_MENU: &str = "HasMenu";
const ON: &str = "1";

/// The choices of the person.
pub(crate) const NOTIFIES_COPIES: &str = "NotifiesCopies";
/// The links that the person shares with this computer open by themselves.
pub(crate) const OPENS_LINKS: &str = "OpensLinks";
pub(crate) const SYSTEM_COLORS: &str = "SystemColors";
/// The person was told that closing the window does not stop Navette.
pub(crate) const KNOWS_ICON: &str = "KnowsIcon";
/// The device that received the last files.
pub(crate) const LAST_DEVICE: &str = "LastDevice";
/// Navette looks for its new versions.
pub(crate) const CHECKS_UPDATES: &str = "ChecksUpdates";
/// The first start was done.
const IS_INSTALLED: &str = "IsInstalled";

/// A choice written as a text.
pub(crate) fn text(name: &str) -> Option<String> {
    match trial::directory() {
        Some(directory) => trial::choice(directory, name),
        None => CURRENT_USER.open(CHOICES).and_then(|key| key.get_string(name)).ok(),
    }
}

pub(crate) fn set_text(name: &str, value: &str) -> Result<()> {
    match trial::directory() {
        Some(directory) => Ok(trial::set_choice(directory, name, value)?),
        None => CURRENT_USER.create(CHOICES)?.set_string(name, value),
    }
}

/// What the person chose, if they did.
fn chosen(name: &str) -> Option<bool> {
    match trial::directory() {
        Some(directory) => trial::choice(directory, name).map(|value| value == ON),
        None => CURRENT_USER.open(CHOICES).and_then(|key| key.get_u32(name)).ok().map(|value| value != 0),
    }
}

pub(crate) fn choice(name: &str) -> bool {
    chosen(name) == Some(true)
}

/// For what is on until the person turns it off.
pub(crate) fn is_turned_off(name: &str) -> bool {
    chosen(name) == Some(false)
}

pub(crate) fn set_choice(name: &str, is_on: bool) -> Result<()> {
    match trial::directory() {
        Some(directory) => Ok(trial::set_choice(directory, name, if is_on { ON } else { "" })?),
        None => CURRENT_USER.create(CHOICES)?.set_u32(name, u32::from(is_on)),
    }
}

pub(crate) fn starts_with_windows() -> bool {
    if trial::directory().is_some() {
        return choice(TRIAL_RUN);
    }
    CURRENT_USER.open(RUN).and_then(|key| key.get_string(NAME)).is_ok()
}

pub(crate) fn set_starts_with_windows(is_on: bool, program: &Path) -> Result<()> {
    if trial::directory().is_some() {
        return set_choice(TRIAL_RUN, is_on);
    }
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
    if trial::directory().is_some() {
        return choice(TRIAL_MENU);
    }
    MENUS.iter().any(|menu| CURRENT_USER.open(menu).is_ok())
}

/// Shows Navette when the person clicks on a file or a folder with the right button.
pub(crate) fn set_has_menu(is_on: bool, program: &Path, text: &str) -> Result<()> {
    if trial::directory().is_some() {
        return set_choice(TRIAL_MENU, is_on);
    }
    for menu in MENUS {
        if !is_on {
            if CURRENT_USER.open(menu).is_ok() {
                CURRENT_USER.remove_tree(menu)?;
            }
            continue;
        }
        let key = CURRENT_USER.create(menu)?;
        key.set_string("", text)?;
        key.set_string("Icon", format!("\"{}\"", program.display()))?;
        // Otherwise the entry disappears with more than fifteen files.
        key.set_string("MultiSelectModel", "Player")?;
        key.create("command")?.set_string("", format!("\"{}\" --send \"%1\"", program.display()))?;
    }
    Ok(())
}

/// Takes its place in Windows, but for a trial. The first start of a final version also turns on what the settings can
/// turn off. Everything here is a comfort: Navette works without it.
pub(crate) fn install(directory: &Path, program: &Path, menu_text: &str) {
    if trial::directory().is_some() {
        return;
    }
    let icon = directory.join("navette.ico");
    if icon.exists() || std::fs::write(&icon, include_bytes!("../ui/images/navette.ico")).is_ok() {
        let _ = declare(&icon);
    }
    let is_new = !cfg!(debug_assertions) && !choice(IS_INSTALLED);
    // The program may have moved since the last time.
    if is_new || starts_with_windows() {
        let _ = set_starts_with_windows(true, program);
    }
    if is_new || has_menu() {
        let _ = set_has_menu(true, program, menu_text);
    }
    if is_new {
        let _ = set_choice(IS_INSTALLED, true);
    }
    // There is nothing to change for a portable one.
    let _ = tell_version(program);
}

/// Navette updates itself without the installer: Windows then shows the version of the installer in its settings.
fn tell_version(program: &Path) -> Result<()> {
    let key = CURRENT_USER.options().read().write().open(INSTALLED)?;
    let place = key.get_string("InstallLocation")?;
    if program.parent() == Some(Path::new(place.trim_end_matches('\\'))) {
        key.set_string("DisplayVersion", env!("CARGO_PKG_VERSION"))?;
    }
    Ok(())
}

/// Gives the notifications their name and their icon.
fn declare(icon: &Path) -> Result<()> {
    let key = CURRENT_USER.create(format!(r"Software\Classes\AppUserModelId\{APP_ID}"))?;
    key.set_string("DisplayName", NAME)?;
    key.set_string("IconUri", icon.display().to_string())
}

/// What the maker of the computer says it is.
pub(crate) fn device_kind() -> DeviceKind {
    if trial::is_phone() {
        return DeviceKind::Phone;
    }
    let enclosure =
        LOCAL_MACHINE.open(r"SYSTEM\HardwareConfig\Current").and_then(|key| key.get_u32("EnclosureType")).unwrap_or(0);
    match enclosure {
        8..=10 | 14 | 31 | 32 => DeviceKind::Laptop,
        11 | 30 => DeviceKind::Tablet,
        _ => DeviceKind::Desktop,
    }
}
