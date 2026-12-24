//! A link that another device sent. It is only opened if the person asks for it here too.

use crate::session::Session;
use crate::toast::{Button, Group, Toast};
use crate::trial;
use crate::ui::Texts;
use navette_core::message::link;
use slint::ComponentHandle as _;
use std::sync::Arc;
use windows::Foundation::Uri;
use windows::System::Launcher;
use windows::core::HSTRING;

const OPEN: &str = "open";

/// Tells that a link arrived, with a button to open it.
pub(crate) fn show(session: &Arc<Session>, device: String, url: String) {
    // What is not a web address is never shown as one.
    let Some(address) = address(&url) else { return };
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

/// Opens it in the browser of the person.
fn open(address: &Uri) {
    if let Some(directory) = trial::directory() {
        return trial::note(directory, &format!("open {}", address.AbsoluteUri().unwrap_or_default()));
    }
    // Without a browser, Windows says it itself.
    let _ = Launcher::LaunchUriAsync(address);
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
}
