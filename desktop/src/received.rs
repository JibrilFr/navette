//! Tells which files arrived, and what can be done with them at once.

use crate::arrivals::{Batch, QUIET};
use crate::session::{Session, lock};
use crate::toast::{Button, Group, Toast};
use crate::ui::{Model, PhotoStep, Texts};
use crate::{downloads, picture, trial};
use slint::ComponentHandle as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Instant;
use windows::Storage::StorageFile;
use windows::System::Launcher;
use windows::core::HSTRING;

const OPEN: &str = "open";
const REVEAL: &str = "reveal";
const COPY: &str = "copy";
/// Where the small pictures of the notifications are.
const THUMBNAILS: &str = "thumbnails";
/// How many names a notification has room for.
const NAMES: usize = 4;
/// What only shows something when it is opened. A program, a script or a page never is: they are shown in the Explorer.
const SAFE_TO_OPEN: [&str; 41] = [
    "jpg", "jpeg", "png", "gif", "webp", "bmp", "heic", "heif", "avif", "tif", "tiff", "mp4", "m4v", "mov", "mkv",
    "webm", "avi", "3gp", "mp3", "m4a", "aac", "ogg", "opus", "flac", "wav", "pdf", "txt", "md", "csv", "epub", "docx",
    "xlsx", "pptx", "odt", "ods", "odp", "rtf", "ics", "vcf", "zip", "json",
];

fn is_safe_to_open(path: &Path) -> bool {
    let extension = path.extension().map_or_default(|extension| extension.to_string_lossy().to_ascii_lowercase());
    SAFE_TO_OPEN.contains(&extension.as_str())
}

/// What the notification of these files offers.
fn offers(files: &[PathBuf], is_picture: bool) -> Vec<&'static str> {
    match files {
        [only] => {
            let open = is_safe_to_open(only).then_some(OPEN);
            open.into_iter().chain([REVEAL]).chain(is_picture.then_some(COPY)).collect()
        }
        _ => vec![REVEAL],
    }
}

/// The first names, then a sign that there are others.
fn names(files: &[PathBuf]) -> String {
    let name = |path: &PathBuf| path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut names: Vec<_> = files.iter().take(NAMES).map(name).collect();
    if files.len() > NAMES {
        names.push("…".to_owned());
    }
    names.join(", ")
}

impl Session {
    /// A file was saved. Those that come one after the other are told together.
    pub(crate) fn tell_file(self: &Arc<Self>, device: &str, path: PathBuf) {
        lock(&self.arrivals).add(device, path, Instant::now());
        let session = Arc::downgrade(self);
        thread::spawn(move || {
            thread::sleep(QUIET);
            let Some(session) = session.upgrade() else { return };
            let batches = lock(&session.arrivals).take(Instant::now());
            for batch in batches {
                show(&session, batch);
            }
        });
    }

    /// What was received must not be seen anymore: the notifications that show it go away, and their pictures.
    pub(crate) fn forget_pictures(&self) {
        self.board.remove_pictures();
        clean(&self.directory);
    }

    /// Puts a picture that was received on the clipboard.
    fn copy_picture(self: &Arc<Self>, path: &Path) {
        if self.place_picture(path).is_none() {
            crate::notify::tell(self, |texts| (texts.invoke_not_copied(), None));
        }
    }
}

fn show(session: &Arc<Session>, batch: Batch) {
    let Batch { device, files, number } = batch;
    let folder = session.directory.join(THUMBNAILS);
    // A new name each time: Windows keeps the picture of an old one.
    let small = folder.join(format!("{number}-{}.jpg", files.len()));
    let has_picture = files.last().is_some_and(|last| {
        let made = picture::thumbnail(last).ok();
        made.is_some_and(|bytes| fs::create_dir_all(&folder).and_then(|()| fs::write(&small, bytes)).is_ok())
    });
    let session = Arc::clone(session);
    session.clone().on_window(move |window| {
        window.global::<Model>().set_photo_step(PhotoStep::None);
        let texts = window.global::<Texts>();
        let count = i32::try_from(files.len()).unwrap_or(i32::MAX);
        let title = if count == 1 {
            texts.invoke_file_from(device.into())
        } else {
            texts.invoke_files_from(count, device.into())
        };
        let button = |offer| {
            let text = match offer {
                OPEN => texts.invoke_open(),
                COPY => texts.invoke_copy(),
                _ => texts.invoke_reveal(),
            };
            Button::new(text, offer)
        };
        let toast = Toast {
            title: title.into(),
            text: names(&files),
            picture: has_picture.then_some(small),
            buttons: offers(&files, has_picture).into_iter().map(button).collect(),
            ..Toast::default()
        };
        let weak = Arc::downgrade(&session);
        session.board.show((Group::Own, &format!("files{number}"), ""), &toast, move |pressed| {
            let (Some(session), Some(file)) = (weak.upgrade(), files.last().cloned()) else { return };
            // Windows waits for the end of this function.
            thread::spawn(move || match pressed.argument.as_str() {
                OPEN => open(&file),
                COPY => session.copy_picture(&file),
                _ => downloads::reveal(&file),
            });
        });
    });
}

/// Opens a file with the program that the person chose for it in Windows, which refuses to start one this way.
fn open(path: &Path) {
    if let Some(directory) = trial::directory() {
        return trial::note(directory, &format!("open {}", path.display()));
    }
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path)).and_then(|file| file.join());
    let is_open = file.and_then(|file| Launcher::LaunchFileAsync(&file)?.join()).unwrap_or(false);
    if !is_open {
        downloads::reveal(path);
    }
}

/// Erases the pictures of the notifications that are gone.
pub(crate) fn clean(directory: &Path) {
    // There may be none.
    let _ = fs::remove_dir_all(directory.join(THUMBNAILS));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(|name| Path::new(r"C:\Downloads").join(name)).collect()
    }

    #[test]
    fn a_program_is_shown_and_never_opened() {
        for name in
            ["setup.exe", "photo.jpg.scr", "page.html", "macro.docm", "link.lnk", "drawing.svg", "script", ".jpg"]
        {
            assert_eq!(offers(&paths(&[name]), false), [REVEAL], "{name}");
        }
    }

    #[test]
    fn what_is_offered_depends_on_the_files() {
        assert_eq!(offers(&paths(&["photo.JPG"]), true), [OPEN, REVEAL, COPY]);
        assert_eq!(offers(&paths(&["not a picture.jpg"]), false), [OPEN, REVEAL]);
        assert_eq!(offers(&paths(&["paper.pdf"]), false), [OPEN, REVEAL]);
        assert_eq!(offers(&paths(&["a.jpg", "b.jpg"]), true), [REVEAL]);
    }

    #[test]
    fn many_names_do_not_fill_the_screen() {
        assert_eq!(names(&paths(&["a.txt", "b.txt"])), "a.txt, b.txt");
        assert_eq!(names(&paths(&["1", "2", "3", "4", "5", "6"])), "1, 2, 3, 4, …");
    }
}
