//! The notifications of Navette itself. None of them shows what was copied.

use crate::downloads;
use crate::session::Session;
use crate::toast::{Board, Group, Toast};
use crate::ui::Texts;
use slint::{ComponentHandle as _, SharedString};
use std::path::PathBuf;
use std::sync::Arc;

/// Shows a title, and maybe a line under it.
pub(crate) fn tell(
    session: &Arc<Session>,
    text: impl FnOnce(&Texts<'_>) -> (SharedString, Option<String>) + Send + 'static,
) {
    let session = Arc::clone(session);
    session.clone().on_window(move |window| {
        let (title, detail) = text(&window.global::<Texts>());
        show(&session.board, &title, detail.as_deref().unwrap_or_default());
    });
}

pub(crate) fn show(board: &Board, title: &str, text: &str) {
    let toast = Toast { title: title.to_owned(), text: text.to_owned(), ..Toast::default() };
    board.show((Group::Own, &board.new_tag(), ""), &toast, |_| {});
}

/// Tells that a file arrived. A click shows it.
pub(crate) fn file(session: &Arc<Session>, device: String, name: String, path: PathBuf) {
    let session = Arc::clone(session);
    session.clone().on_window(move |window| {
        let title = window.global::<Texts>().invoke_file_from(device.into()).into();
        let toast = Toast { title, text: name, ..Toast::default() };
        let board = &session.board;
        board.show((Group::Own, &board.new_tag(), ""), &toast, move |_| downloads::reveal(&path));
    });
}
