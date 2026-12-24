//! Several Navettes on one computer, to try them together during development. Each one has its own directory, and must
//! not touch what belongs to the real one or to the person: its place in Windows, its choices, the clipboard, the
//! downloads and the rest are files of that directory instead. The final version has nothing of this.

use navette_client::app::ExchangeContent;
use slint::winit_030::winit::window::WindowAttributes;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread::sleep;
use std::time::{Duration, SystemTime};

/// Where this Navette is, if it is not the real one.
const DIRECTORY: &str = "NAVETTE_DIRECTORY";
/// `en` or `fr`, instead of the language of Windows.
const LANGUAGE: &str = "NAVETTE_LANGUAGE";
/// `dark` or `light`, instead of the choice made in Windows.
const COLORS: &str = "NAVETTE_COLORS";
/// `phone`, to see what is only offered with one.
const KIND: &str = "NAVETTE_KIND";
/// Really shows the notifications, which are only written in a file otherwise.
const TOASTS: &str = "NAVETTE_TOASTS";
/// The address of a relay and its setup code, instead of installing one on Cloudflare.
const RELAY: &str = "NAVETTE_RELAY";
/// `old`, as if the app contained a more recent relay.
const RELAY_AGE: &str = "NAVETTE_RELAY_AGE";
/// A program that plays the next version. If it is missing, GitHub cannot be reached.
const UPDATE: &str = "NAVETTE_UPDATE";

const CLIPBOARD: &str = "clipboard.txt";
const PICTURE: &str = "clipboard.png";

static PLACE: OnceLock<PathBuf> = OnceLock::new();
/// What Navette itself put on the clipboard.
static PLACED: Mutex<Option<String>> = Mutex::new(None);

/// Looks once whether this is a trial, before anything else.
pub(crate) fn begin() -> Option<&'static Path> {
    let directory = std::env::var_os(DIRECTORY).filter(|_| cfg!(debug_assertions))?;
    Some(PLACE.get_or_init(|| PathBuf::from(directory)))
}

/// The directory of this trial.
pub(crate) fn directory() -> Option<&'static Path> {
    PLACE.get().map(PathBuf::as_path)
}

fn option(name: &str) -> Option<String> {
    directory().and_then(|_| std::env::var(name).ok())
}

pub(crate) fn language() -> Option<String> {
    option(LANGUAGE)
}

pub(crate) fn is_dark() -> Option<bool> {
    option(COLORS).map(|colors| colors == "dark")
}

pub(crate) fn is_phone() -> bool {
    option(KIND).is_some_and(|kind| kind == "phone")
}

pub(crate) fn relay() -> Option<(String, String)> {
    option(RELAY)?.split_once(' ').map(|(relay, code)| (relay.to_owned(), code.to_owned()))
}

pub(crate) fn is_relay_old() -> bool {
    option(RELAY_AGE).is_some_and(|age| age == "old")
}

pub(crate) fn update() -> Option<PathBuf> {
    option(UPDATE).map(PathBuf::from)
}

/// The window of a trial does not take the keyboard when it appears.
pub(crate) fn keep_behind(attributes: WindowAttributes) -> WindowAttributes {
    if directory().is_none() { attributes } else { attributes.with_active(false) }
}

/// Whether notifications are really shown.
pub(crate) fn shows_toasts() -> bool {
    directory().is_none() || option(TOASTS).is_some()
}

/// Writes a line about something that the real one would do outside.
pub(crate) fn note(directory: &Path, text: &str) {
    let file = OpenOptions::new().create(true).append(true).open(directory.join("outside.log"));
    let _ = file.and_then(|mut file| writeln!(file, "{text}"));
}

fn choice_path(directory: &Path, name: &str) -> PathBuf {
    directory.join("choices").join(name)
}

pub(crate) fn choice(directory: &Path, name: &str) -> Option<String> {
    fs::read_to_string(choice_path(directory, name)).ok()
}

pub(crate) fn set_choice(directory: &Path, name: &str, value: &str) -> io::Result<()> {
    fs::create_dir_all(directory.join("choices"))?;
    fs::write(choice_path(directory, name), value)
}

fn last_placed() -> Option<String> {
    PLACED.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// What is on the clipboard of this trial, and whether Navette placed it.
pub(crate) fn copied(directory: &Path) -> Option<(ExchangeContent, bool)> {
    let text = fs::read_to_string(directory.join(CLIPBOARD)).ok().filter(|text| !text.is_empty())?;
    let is_own = last_placed().is_some_and(|placed| placed == text);
    Some((ExchangeContent::Text(text), is_own))
}

pub(crate) fn place(directory: &Path, content: &ExchangeContent) -> io::Result<()> {
    match content {
        ExchangeContent::Text(text) => {
            *PLACED.lock().unwrap_or_else(PoisonError::into_inner) = Some(text.clone());
            fs::write(directory.join(CLIPBOARD), text)
        }
        ExchangeContent::Image { bytes, .. } => fs::write(directory.join(PICTURE), bytes),
    }
}

/// Empties the clipboard of this trial, if it still has what Navette placed.
pub(crate) fn erase(directory: &Path) -> io::Result<()> {
    if copied(directory).is_some_and(|(_, is_own)| is_own) {
        fs::write(directory.join(CLIPBOARD), "")?;
    }
    Ok(())
}

/// Waits until something is copied.
pub(crate) fn wait_for_copy(directory: &Path) {
    let changed_at = || fs::metadata(directory.join(CLIPBOARD)).and_then(|file| file.modified()).ok();
    let before: Option<SystemTime> = changed_at();
    while changed_at() == before {
        sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trial_has_its_own_choices() {
        let directory = tempfile::tempdir().unwrap();
        assert_eq!(choice(directory.path(), "Name"), None);
        set_choice(directory.path(), "Name", "value").unwrap();
        assert_eq!(choice(directory.path(), "Name").as_deref(), Some("value"));
    }

    #[test]
    fn a_trial_has_its_own_clipboard() {
        let directory = tempfile::tempdir().unwrap();
        let text = |text: &str| ExchangeContent::Text(text.to_owned());
        assert!(copied(directory.path()).is_none());
        fs::write(directory.path().join(CLIPBOARD), "copied by the person").unwrap();
        assert_eq!(copied(directory.path()), Some((text("copied by the person"), false)));
        erase(directory.path()).unwrap();
        assert!(copied(directory.path()).is_some(), "it is not the one of Navette");
        place(directory.path(), &text("placed")).unwrap();
        assert_eq!(copied(directory.path()), Some((text("placed"), true)));
        erase(directory.path()).unwrap();
        assert!(copied(directory.path()).is_none());
    }
}
