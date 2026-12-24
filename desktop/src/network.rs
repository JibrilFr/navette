//! Creates a network, joins one, leaves it, and keeps what the person must write down.

use crate::first_steps::{Path, default_name};
use crate::session::{Result, Session};
use crate::ui::{Model, PhotoStep, Problem, Screen};
use crate::{integration, print, show, trial};
use navette_client::storage::SecretStore as _;
use navette_core::message::Message;
use navette_core::words::Language;
use slint::ComponentHandle as _;
use std::sync::Arc;
use std::thread;
use zeroize::Zeroizing;

/// The words of a network that was created, until the person says that they are kept.
const WORDS: &str = "words-to-keep";
const SETUP_CODE: &str = "setup-code";
/// A key of Cloudflare was used, that the person should delete.
const HAS_KEY: &str = "HasKeyToDelete";

impl Session {
    /// Creates a network, and keeps its words until the person did.
    pub(crate) fn create(self: &Arc<Self>, relay: String, code: String) {
        self.run(move |session| session.create_now(&relay, &code));
    }

    pub(crate) fn create_now(self: &Arc<Self>, relay: &str, code: &str) -> Result<()> {
        let words = self.app()?.create(relay, code, &default_name(), integration::device_kind(), language())?;
        // They would be lost for good if Navette was closed now.
        let _ = self.secrets.set(WORDS, words.as_bytes());
        let _ = self.secrets.delete(SETUP_CODE);
        self.show_words(&words);
        self.enter(Path::Relay);
        Ok(())
    }

    /// Creates a network that only works on the local network.
    pub(crate) fn create_local(self: &Arc<Self>) {
        self.run(|session| {
            session.app()?.create_local(&default_name(), integration::device_kind())?;
            session.enter(Path::Local);
            Ok(())
        });
    }

    fn show_words(&self, words: &str) {
        let words: Vec<_> = words.split(' ').map(slint::SharedString::from).collect();
        self.on_window(move |window| {
            window.global::<Model>().set_recovery_words(words.as_slice().into());
        });
    }

    /// It stays as long as the words do: the person reads both on the same screen.
    pub(crate) fn remind_key(&self) {
        let _ = integration::set_choice(HAS_KEY, true);
        self.on_window(|window| window.global::<Model>().set_has_key_to_delete(true));
    }

    fn forget_words(&self) {
        let _ = self.secrets.delete(WORDS);
        let _ = integration::set_choice(HAS_KEY, false);
        self.on_window(|window| window.global::<Model>().set_has_key_to_delete(false));
    }

    pub(crate) fn restore_words(self: &Arc<Self>) {
        if integration::choice(HAS_KEY) {
            self.remind_key();
        }
        if let Ok(Some(words)) = self.secrets.get(WORDS) {
            self.show_words(&String::from_utf8_lossy(&words));
            self.enter(Path::WordsAgain);
        }
    }

    /// Shows the printing window of Windows. It stays open as long as the person wants.
    pub(crate) fn print_sheet(self: &Arc<Self>, pdf: Zeroizing<Vec<u8>>) {
        let this = Arc::clone(self);
        thread::spawn(move || {
            if print::print(&pdf).is_err() {
                this.on_window(|window| window.global::<Model>().set_problem(Problem::NotPrinted));
            }
        });
    }

    /// Lets the person choose where to save the recovery words.
    pub(crate) fn save_sheet(self: &Arc<Self>, name: String, extension: &'static str, content: Zeroizing<Vec<u8>>) {
        let this = Arc::clone(self);
        thread::spawn(move || {
            let window = rfd::FileDialog::new().add_filter(extension, &[extension]);
            let Some(path) = window.set_file_name(format!("{name}.{extension}")).save_file() else { return };
            let is_saved = std::fs::write(path, &*content).is_ok();
            this.on_window(move |window| {
                let model = window.global::<Model>();
                model.set_was_saved(is_saved);
                model.set_problem(if is_saved { Problem::None } else { Problem::NotSaved });
            });
        });
    }

    pub(crate) fn words_kept(self: &Arc<Self>) {
        self.forget_words();
        self.on_window(|window| window.global::<Model>().set_recovery_words([].into()));
        self.words_were_kept();
    }

    pub(crate) fn leave(self: &Arc<Self>) {
        self.run(Self::leave_now);
    }

    /// Leaves a network that does not want this device anymore, to join it as a new device.
    pub(crate) fn join_again(self: &Arc<Self>) {
        self.run(|session| {
            session.leave_now()?;
            // The first screen is shown before.
            session.refresh();
            session.on_window(|window| window.global::<Model>().set_screen(Screen::Join));
            Ok(())
        });
    }

    fn leave_now(self: &Arc<Self>) -> Result<()> {
        self.app()?.leave()?;
        self.forget_pictures();
        // They were those of this network.
        self.forget_words();
        Ok(())
    }

    pub(crate) fn invite(self: &Arc<Self>, by_code: bool) {
        self.on_window(|window| window.global::<Model>().set_screen(Screen::Invite));
        self.run(move |session| {
            let result = session.app()?.invite(by_code).map_err(Problem::from);
            if let Err(problem) = result {
                session.on_window(move |window| show::pairing_failed(window, problem));
            }
            result
        });
    }

    /// Makes a phone ring to find it, or stops it. It answers with a message.
    pub(crate) fn ring(self: &Arc<Self>, device: String, is_on: bool) {
        self.on_window(|window| window.global::<Model>().set_silent_device("".into()));
        self.run(move |session| {
            let result = session.app()?.send_message(Message::Ring { is_on }, &device);
            if !is_on {
                // It stops by itself after a minute, even if it was not reached.
                session.on_window(|window| window.global::<Model>().set_ringing_device("".into()));
            }
            Ok(result?)
        });
    }

    /// Asks a phone for a photo, which arrives as any file. The person says yes on the phone.
    pub(crate) fn ask_photo(self: &Arc<Self>, device: String) {
        let this = Arc::clone(self);
        thread::spawn(move || {
            let is_asked = this.app().is_ok_and(|app| app.send_message(Message::AskPhoto, &device).is_ok());
            this.on_window(move |window| {
                let model = window.global::<Model>();
                // It was only told to a phone that is there.
                model.set_photo_device(device.into());
                model.set_photo_step(if is_asked { PhotoStep::Asked } else { PhotoStep::Away });
            });
        });
    }

    /// The code to give to Cloudflare. It is the same until a relay accepts it.
    pub(crate) fn setup_code(&self) -> String {
        if let Ok(Some(code)) = self.secrets.get(SETUP_CODE) {
            return String::from_utf8_lossy(&code).into_owned();
        }
        let code = new_setup_code();
        let _ = self.secrets.set(SETUP_CODE, code.as_bytes());
        code
    }
}

/// The recovery words are in the language of Windows.
fn language() -> Language {
    if trial::language().or_else(sys_locale::get_locale).is_some_and(|locale| locale.starts_with("fr")) {
        Language::French
    } else {
        Language::English
    }
}

/// Without letters that look alike, as it may be typed.
fn new_setup_code() -> String {
    const LETTERS: &[u8; 32] = b"abcdefghjkmnpqrstuvwxyz234567899";
    let mut random = [0_u8; 20];
    if getrandom::fill(&mut random).is_err() {
        // The person can still write one.
        return String::new();
    }
    let letters: Vec<char> = random
        .iter()
        .filter_map(|byte| LETTERS.get(usize::from(byte % 32)))
        .map(|letter| char::from(*letter))
        .collect();
    letters.chunks(4).map(|group| group.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setup_code_is_long_and_new() {
        let code = new_setup_code();
        assert_eq!((code.len(), code.split('-').count()), (24, 5));
        assert_ne!(code, new_setup_code());
    }
}
