//! The links: those that other devices send, those that the person sends, and the pages that Navette opens.

use crate::session::Session;
use crate::toast::{Button, Group, Toast};
use crate::ui::{Model, Problem, Texts};
use crate::{integration, trial};
use navette_core::message::link;
use slint::ComponentHandle as _;
use std::sync::Arc;
use std::thread;
use windows::Foundation::Uri;
use windows::System::Launcher;
use windows::core::HSTRING;
use winsafe::{HDESK, co};

const OPEN: &str = "open";

/// Opens a link that the person shared with this computer. Any other one is only opened if they ask for it here too.
pub(crate) fn receive(session: &Arc<Session>, device: String, url: String, is_shared: bool) {
    // What is not a web address is never shown as one.
    let Some(address) = address(&url) else { return };
    let opens = is_shared && !integration::is_turned_off(integration::OPENS_LINKS);
    if !(opens && is_someone_there() && open(&address)) {
        show(session, device, url, address);
    }
}

/// While the computer is locked, Windows shows another desktop, that only it can open.
fn is_someone_there() -> bool {
    HDESK::OpenInputDesktop(None, false, co::DESKTOP_RIGHTS::SWITCHDESKTOP).is_ok()
}

/// Tells that a link arrived, with a button to open it.
fn show(session: &Arc<Session>, device: String, url: String, address: Uri) {
    let session = Arc::clone(session);
    session.clone().on_window(move |window| {
        let texts = window.global::<Texts>();
        let toast = Toast {
            title: texts.invoke_link_from(device.into()).into(),
            text: url,
            buttons: vec![Button::new(texts.invoke_open(), OPEN)],
            ..Toast::default()
        };
        let board = &session.board;
        board.show((Group::Own, &board.new_tag(), ""), &toast, move |pressed| {
            if pressed.argument == OPEN {
                open(&address);
            }
        });
    });
}

/// A web address, read again here: the browser only gets one that Windows understands as such.
fn address(url: &str) -> Option<Uri> {
    let address = Uri::CreateUri(&HSTRING::from(link(url)?)).ok()?;
    let is_web = address.SchemeName().is_ok_and(|scheme| scheme == "https" || scheme == "http");
    (is_web && address.Host().is_ok_and(|host| !host.is_empty())).then_some(address)
}

/// What the person typed as a web address. They can leave out how it starts.
fn typed(text: &str) -> Option<String> {
    let text = text.trim();
    let start = text.split('/').next().unwrap_or_default();
    let is_short = start.contains('.') && !start.contains([':', '@', '\\']);
    let url = if is_short { format!("https://{text}") } else { text.to_owned() };
    let host = address(&url)?.Host().ok()?.to_string_lossy();
    // The end of a sentence is not an address.
    (!is_short || !(host.starts_with('.') || host.ends_with('.'))).then_some(url)
}

/// Opens it in the browser of the person. Returns whether Windows could.
fn open(address: &Uri) -> bool {
    if let Some(directory) = trial::directory() {
        trial::note(directory, &format!("open {}", address.AbsoluteUri().unwrap_or_default()));
        return true;
    }
    Launcher::LaunchUriAsync(address).and_then(|opening| opening.join()).unwrap_or(false)
}

/// Opens a page that Navette chose. Without a browser, Windows says it itself.
pub(crate) fn open_page(url: &'static str) {
    // The window does not wait for it.
    thread::spawn(move || address(url).is_some_and(|address| open(&address)));
}

impl Session {
    /// Sends a link that the person typed to a device, where it opens.
    pub(crate) fn send_link(self: &Arc<Self>, text: &str, device: String) {
        let url = typed(text);
        self.run(move |session| {
            let id = session.app()?.send_text(url.ok_or(Problem::InvalidLink)?, &[device])?;
            session.follow_copy(id);
            session.on_window(|window| window.global::<Model>().set_link_to_send("".into()));
            Ok(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_web_address_can_be_opened() {
        for url in ["https://example.org/a?b=c#d", " HTTP://EXAMPLE.org ", "https://example.fr/été"] {
            assert!(address(url).is_some(), "{url}");
        }
        for url in [
            "file:///C:/Windows/System32/calc.exe",
            "ms-settings:privacy",
            "javascript:alert(1)",
            "example.org",
            "https://",
            "https:///path",
            "see https://example.org",
            "",
        ] {
            assert!(address(url).is_none(), "{url}");
        }
    }

    #[test]
    fn a_page_of_navette_is_opened_as_it_is_written() {
        let page = navette_client::cloudflare::KEY_PAGE;
        assert_eq!(address(page).unwrap().RawUri().unwrap(), page);
    }

    #[test]
    fn the_start_of_an_address_can_be_left_out() {
        for (text, url) in [
            (" example.org/a?b=c ", "https://example.org/a?b=c"),
            ("example.org/@me:you", "https://example.org/@me:you"),
            ("http://example.org", "http://example.org"),
            ("https://localhost:8080/a", "https://localhost:8080/a"),
        ] {
            assert_eq!(typed(text).as_deref(), Some(url));
        }
        for text in ["", "hello", "see example.org", "me@example.org", "file:///C:/a.txt", "c:\\a.txt", "end.", "..."] {
            assert_eq!(typed(text), None, "{text}");
        }
    }
}
