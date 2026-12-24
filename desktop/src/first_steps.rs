//! What comes next when this device enters a network. If Navette is closed on the way, the device keeps the name that it
//! has, and is not asked for another one.

use crate::problems::of_name;
use crate::session::{Result, Session, lock};
use crate::show;
use crate::ui::{Model, Problem, Screen};
use navette_core::device::DeviceKind;
use slint::ComponentHandle as _;
use std::sync::Arc;

/// How this device enters its network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Path {
    /// It is the first one, with a relay.
    Relay,
    /// It is the first one, without a relay.
    Local,
    /// The recovery words were not kept yet when Navette was closed.
    WordsAgain,
    /// It joined other devices.
    Joined,
    /// It came back with the recovery words.
    Recovered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Words,
    Name,
    /// The first pairing, that can wait.
    Invite,
}

/// In their order. Then comes the first screen.
const fn steps(path: Path) -> &'static [Step] {
    match path {
        Path::Relay => &[Step::Words, Step::Name, Step::Invite],
        Path::Local => &[Step::Name, Step::Invite],
        Path::WordsAgain => &[Step::Words, Step::Invite],
        Path::Joined | Path::Recovered => &[Step::Name],
    }
}

/// The step after this one, or the first screen if there is none.
fn after(path: Path, step: Step) -> Option<Step> {
    steps(path).iter().copied().skip_while(|other| *other != step).nth(1)
}

/// The name that this device has until the person gives it another one: the one that it has in Windows.
pub(crate) fn default_name() -> String {
    std::env::var("COMPUTERNAME").ok().filter(|name| !name.trim().is_empty()).unwrap_or_else(|| "Windows".to_owned())
}

/// What the person typed, if it is another name.
fn new_name<'a>(typed: &'a str, current: &str) -> Option<&'a str> {
    let typed = typed.trim();
    (typed != current).then_some(typed)
}

impl Session {
    /// This device just entered a network.
    pub(crate) fn enter(self: &Arc<Self>, path: Path) {
        *lock(&self.path) = Some(path);
        self.go_to(steps(path).first().copied());
    }

    pub(crate) fn words_were_kept(self: &Arc<Self>) {
        self.leave_step(Step::Words);
    }

    fn leave_step(self: &Arc<Self>, step: Step) {
        let path = *lock(&self.path);
        self.go_to(path.and_then(|path| after(path, step)));
    }

    fn go_to(self: &Arc<Self>, step: Option<Step>) {
        match step {
            Some(Step::Words) => self.on_window(|window| window.global::<Model>().set_screen(Screen::Words)),
            Some(Step::Name) => self.on_window(|window| window.global::<Model>().set_screen(Screen::Name)),
            Some(Step::Invite) => {
                self.on_window(|window| window.global::<Model>().set_can_pair_later(true));
                self.invite(false);
            }
            None => self.on_window(show::home),
        }
    }

    /// Gives this device the name that the person chose, then shows what comes next.
    pub(crate) fn name_device(self: &Arc<Self>, name: String) {
        self.run(move |session| {
            let app = session.app()?;
            let network = app.state().network.ok_or(Problem::NoNetwork)?;
            let device = network.devices.iter().find(|device| device.is_this).ok_or(Problem::NoNetwork)?;
            if let Some(name) = new_name(&name, &device.name) {
                app.rename(&device.id, name).map_err(of_name)?;
            }
            session.leave_step(Step::Name);
            Ok(())
        });
    }

    /// Takes the network back with the words that the person typed, and the devices that they still have.
    pub(crate) fn finish_recovery(self: &Arc<Self>, kept: &[String], kind: DeviceKind) -> Result<()> {
        let app = self.app()?;
        // A device that is still in the network keeps its name.
        let devices = app.state().network.map(|network| network.devices);
        let name = devices.iter().flatten().find(|device| device.is_this).map(|device| device.name.clone());
        let result = app.finish_recovery(kept, &name.clone().unwrap_or_else(default_name), kind);
        // If it failed, the words are needed again.
        self.on_window(|window| window.global::<Model>().set_is_choosing_devices(false));
        result?;
        if name.is_some() {
            self.on_window(show::home);
        } else {
            self.enter(Path::Recovered);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every screen of a path, until the first screen of Navette.
    fn walk(path: Path) -> Vec<Step> {
        std::iter::successors(steps(path).first().copied(), |step| after(path, *step)).collect()
    }

    #[test]
    fn the_name_comes_once_everything_else_is_ready() {
        assert_eq!(walk(Path::Relay), [Step::Words, Step::Name, Step::Invite]);
        assert_eq!(walk(Path::Local), [Step::Name, Step::Invite]);
        assert_eq!(walk(Path::Joined), [Step::Name]);
        assert_eq!(walk(Path::Recovered), [Step::Name]);
    }

    #[test]
    fn the_name_is_not_asked_after_a_restart() {
        assert_eq!(walk(Path::WordsAgain), [Step::Words, Step::Invite]);
    }

    #[test]
    fn a_device_is_only_renamed_with_another_name() {
        assert_eq!(new_name(" Office ", "PC"), Some("Office"));
        assert_eq!(new_name(" PC ", "PC"), None);
        assert_eq!(new_name("  ", "PC"), Some(""), "the core says that it is not valid");
    }

    #[test]
    fn a_device_always_has_a_name() {
        assert_ne!(default_name().trim(), "");
    }
}
