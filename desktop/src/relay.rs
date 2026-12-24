//! Installs the relay on the Cloudflare account of the person, and updates it, with a key that they create for it.
//!
//! The key is only in the memory of Navette, and only as long as it is used.

use crate::actions::on;
use crate::integration;
use crate::links;
use crate::problems::of_cloudflare;
use crate::session::{Result, Session, lock};
use crate::trial;
use crate::ui::{Model, Problem, RelayStep};
use crate::updates::{is_due, now};
use navette_client::app::{ExchangeContent, LinkState};
use navette_client::cloudflare;
use navette_client::storage::SecretStore as _;
use slint::ComponentHandle as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use zeroize::Zeroizing;

/// Where the person deletes the key.
const KEYS_PAGE: &str = "https://dash.cloudflare.com/profile/api-tokens";
/// The name of a relay that was installed, until a network uses it.
const INSTALLED: &str = "installed-relay";
/// When the relay was last asked for its version.
const CHECKED: &str = "RelayChecked";
const CHECK_PAUSE: Duration = Duration::from_hours(24);

/// What happens to the relay.
#[derive(Default)]
pub(crate) struct RelayWork {
    /// It is being installed or updated.
    is_working: AtomicBool,
    is_checking: AtomicBool,
    /// The person went to create a key: they are about to copy it.
    expects_key: AtomicBool,
    installed: Mutex<Option<Installed>>,
}

/// A relay that works, but that no network uses yet.
#[derive(Clone, PartialEq, Eq)]
struct Installed {
    relay: String,
    code: Zeroizing<String>,
}

impl std::fmt::Debug for Installed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Installed({}, <redacted>)", self.relay)
    }
}

impl Installed {
    fn write(&self) -> Zeroizing<String> {
        Zeroizing::new(format!("{}\n{}", self.relay, *self.code))
    }

    fn read(written: &[u8]) -> Option<Self> {
        let (relay, code) = std::str::from_utf8(written).ok()?.split_once('\n')?;
        Some(Self { relay: relay.to_owned(), code: Zeroizing::new(code.to_owned()) })
    }
}

/// How the keys of Cloudflare are written, now and before.
fn is_key(text: &str) -> bool {
    let text = text.trim();
    let is_plain = text.bytes().all(|letter| letter.is_ascii_alphanumeric() || b"-_".contains(&letter));
    is_plain && (text.len() == 40 || (text.len() > 40 && text.starts_with("cf")))
}

impl Session {
    /// Installs a relay, then creates a network with it. If only the second part fails, the next try starts there: no
    /// other relay is installed.
    fn install_relay(self: &Arc<Self>, key: Zeroizing<String>, name: String) {
        self.work_on_relay(move |session| {
            if session.app()?.state().network.is_some() {
                return Err(Problem::NotAllowed);
            }
            let known = lock(&session.relay.installed).clone();
            let installed = if let Some(known) = known { known } else { session.install_on_cloudflare(&key)? };
            drop(key);
            session.create_now(&installed.relay, &installed.code, &name)?;
            session.remind_key();
            session.forget_installed();
            Ok(RelayStep::None)
        });
    }

    fn install_on_cloudflare(&self, key: &str) -> Result<Installed> {
        let installed = if let Some((relay, code)) = trial::relay() {
            thread::sleep(Duration::from_secs(3));
            Installed { relay, code: Zeroizing::new(code) }
        } else {
            let code = Zeroizing::new(self.setup_code());
            Installed { relay: cloudflare::install(key, &code).map_err(of_cloudflare)?, code }
        };
        // If it is not written, it is only lost if Navette stops before the network is created.
        let _ = self.secrets.set(INSTALLED, installed.write().as_bytes());
        *lock(&self.relay.installed) = Some(installed.clone());
        self.show_installed();
        Ok(installed)
    }

    /// Tells the window whether a relay waits for its network. The first time, it reads what was written.
    pub(crate) fn show_installed(&self) {
        let mut installed = lock(&self.relay.installed);
        if installed.is_none() {
            *installed = self.secrets.get(INSTALLED).ok().flatten().and_then(|written| Installed::read(&written));
        }
        let relay = installed.as_ref().map_or_default(|installed| installed.relay.clone());
        drop(installed);
        self.on_window(move |window| window.global::<Model>().set_installed_relay(relay.into()));
    }

    fn forget_installed(&self) {
        let _ = self.secrets.delete(INSTALLED);
        *lock(&self.relay.installed) = None;
        self.show_installed();
    }

    fn update_relay(self: &Arc<Self>, key: Zeroizing<String>) {
        self.work_on_relay(move |session| {
            let network = session.app()?.state().network.ok_or(Problem::NoNetwork)?;
            let relay = network.relay.ok_or(Problem::NoNetwork)?;
            if trial::is_relay_old() && key.as_str() == "trial" {
                thread::sleep(Duration::from_secs(3));
            } else {
                cloudflare::update(&key, &relay).map_err(of_cloudflare)?;
            }
            session.on_window(|window| {
                let model = window.global::<Model>();
                model.set_is_relay_old(false);
                model.set_has_relay_notice(false);
            });
            Ok(RelayStep::Done)
        });
    }

    /// Does one thing at a time: it can take a few minutes, and the person can look at something else meanwhile.
    fn work_on_relay(self: &Arc<Self>, action: impl FnOnce(&Arc<Self>) -> Result<RelayStep> + Send + 'static) {
        if self.relay.is_working.swap(true, Ordering::AcqRel) {
            return;
        }
        let show = |session: &Self, step, problem| {
            session.on_window(move |window| {
                let model = window.global::<Model>();
                model.set_relay_step(step);
                model.set_relay_problem(problem);
            });
        };
        show(self, RelayStep::Working, Problem::None);
        let this = Arc::clone(self);
        thread::spawn(move || {
            let (step, problem) = match action(&this) {
                Ok(step) => (step, Problem::None),
                Err(problem) => (RelayStep::None, problem),
            };
            show(&this, step, problem);
            this.relay.is_working.store(false, Ordering::Release);
        });
    }

    /// Asks the relay once a day whether it is older than the one that this Navette contains.
    pub(crate) fn check_relay(self: &Arc<Self>) {
        if !is_due(CHECKED, CHECK_PAUSE) {
            return;
        }
        let network = self.app().ok().and_then(|app| app.state().network);
        let relay = network.filter(|network| network.link == LinkState::Connected).and_then(|network| network.relay);
        let Some(relay) = relay else { return };
        if self.relay.is_checking.swap(true, Ordering::AcqRel) {
            return;
        }
        let this = Arc::clone(self);
        thread::spawn(move || {
            let answer = if trial::is_relay_old() { Ok(true) } else { cloudflare::is_old(&relay) };
            // The next time that the person looks, it is asked again.
            if let Ok(is_old) = answer {
                let _ = integration::set_text(CHECKED, &now().to_string());
                this.on_window(move |window| {
                    let model = window.global::<Model>();
                    model.set_is_relay_old(is_old);
                    model.set_has_relay_notice(is_old);
                });
            }
            this.relay.is_checking.store(false, Ordering::Release);
        });
    }

    /// Whether the person just copied the key that Navette asked for: the other devices must not have it.
    pub(crate) fn is_expected_key(&self, content: &ExchangeContent) -> bool {
        self.relay.expects_key.load(Ordering::Acquire) && matches!(content, ExchangeContent::Text(text) if is_key(text))
    }

    fn expect_key(&self, is_expected: bool) {
        self.relay.expects_key.store(is_expected, Ordering::Release);
    }
}

pub(crate) fn connect(model: &Model<'_>, session: &Arc<Session>) {
    on!(model, session, on_open_key_page, |session| {
        session.expect_key(true);
        links::open_page(cloudflare::KEY_PAGE);
    });
    model.on_open_keys(|| links::open_page(KEYS_PAGE));
    on!(model, session, on_leave_key, |session| session.expect_key(false));
    on!(model, session, on_install_relay, |session, key, name| {
        session.install_relay(Zeroizing::new(key.into()), name.into());
    });
    on!(model, session, on_update_relay, |session, key| session.update_relay(Zeroizing::new(key.into())));
    on!(model, session, on_forget_installed, |session| {
        let session = Arc::clone(&session);
        thread::spawn(move || session.forget_installed());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installed_relay_is_found_again() {
        let installed =
            Installed { relay: "https://a.example.org".to_owned(), code: Zeroizing::new("abcd-efgh".to_owned()) };
        assert_eq!(Installed::read(installed.write().as_bytes()), Some(installed.clone()));
        assert_eq!(Installed::read(b"https://a.example.org"), None, "without its code, it is useless");
        assert!(!format!("{installed:?}").contains("abcd"));
    }

    #[test]
    fn a_key_is_recognised() {
        for key in ["a".repeat(40), format!(" cfut_{}\n", "aB3".repeat(15)), format!("{}-_", "a".repeat(38))] {
            assert!(is_key(&key), "{key}");
        }
        for text in ["", "hello", &"a".repeat(39), &"a".repeat(60), &"a b ".repeat(10)] {
            assert!(!is_key(text), "{text}");
        }
    }
}
