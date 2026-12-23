//! The notifications of Windows. None of them shows what was copied.

use crate::downloads;
use crate::integration::APP_ID;
use crate::session::Session;
use crate::ui::Texts;
use slint::{ComponentHandle as _, SharedString};
use std::path::PathBuf;
use tauri_winrt_notification::Toast;

/// Shows a title, and maybe a line under it. A click shows the file, if there is one.
pub(crate) fn tell(
    session: &Session,
    text: impl FnOnce(&Texts<'_>) -> (SharedString, Option<String>) + Send + 'static,
    file: Option<PathBuf>,
) {
    session.on_window(move |window| {
        let (title, detail) = text(&window.global::<Texts>());
        show(&title, detail.as_deref(), file);
    });
}

pub(crate) fn show(title: &str, detail: Option<&str>, file: Option<PathBuf>) {
    let mut toast = Toast::new(APP_ID).title(title).sound(None);
    if let Some(detail) = detail {
        toast = toast.text1(detail);
    }
    if let Some(file) = file {
        toast = toast.on_activated(move |_| {
            downloads::reveal(&file);
            Ok(())
        });
    }
    // The person may have turned the notifications off.
    let _ = toast.show();
}
