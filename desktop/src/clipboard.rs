//! The clipboard of Windows.

use crate::{picture, trial};
use clipboard_win::options::NoClear;
use clipboard_win::{ErrorCode, SysResult, formats, raw};
use navette_client::app::ExchangeContent;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Put with everything that Navette places, to recognise it.
const OWN: &str = "Navette";
/// Put with a copy that must not stay, to find it again even after a crash.
const ONE_TIME: &str = "Navette one-time copy";
const PNG: &str = "PNG";
/// With this one, whatever it contains, password managers ask every app to look away.
const EXCLUDED: [&str; 2] = ["ExcludeClipboardContentFromMonitorProcessing", "Clipboard Viewer Ignore"];
/// With these ones, zero means no.
const ALLOWED: [&str; 2] = ["CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"];

/// What is on the clipboard.
#[derive(PartialEq, Eq)]
pub(crate) enum Clip {
    /// Files, copied in the Explorer.
    Files(Vec<PathBuf>),
    /// A text or an image.
    Content {
        content: ExchangeContent,
        /// Another app asked not to keep it.
        is_private: bool,
        /// Navette placed it.
        is_own: bool,
    },
}

/// How to place something.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Privacy {
    /// Like any copy.
    None,
    /// Kept out of the history of Windows and of its cloud.
    Private,
    /// The same, and it does not stay on the clipboard.
    OneTime,
}

/// Closes the clipboard when it is dropped: no other app can use it meanwhile.
struct Opened;

impl Opened {
    /// Another app may be using it: this is tried for a while.
    fn new() -> SysResult<Self> {
        let mut left = 20;
        loop {
            match raw::open() {
                Ok(()) => return Ok(Self),
                Err(error) if left == 0 => return Err(error),
                Err(_) => left -= 1,
            }
            sleep(Duration::from_millis(25));
        }
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        let _ = raw::close();
    }
}

/// Reads the clipboard. It is `None` if it has nothing that Navette can send.
pub(crate) fn read() -> SysResult<Option<Clip>> {
    enum Found {
        Text(String),
        Png(Vec<u8>),
        Bitmap(Vec<u8>),
    }
    if let Some(directory) = trial::directory() {
        let copied = trial::copied(directory);
        return Ok(copied.map(|(content, is_own)| Clip::Content { content, is_private: false, is_own }));
    }
    let opened = Opened::new()?;
    if raw::is_format_avail(formats::CF_HDROP) {
        let mut files = Vec::new();
        raw::get_file_list_path(&mut files)?;
        return Ok(Some(Clip::Files(files)));
    }
    let is_private = EXCLUDED.iter().any(|name| has(name)) || ALLOWED.iter().any(|name| is_zero(name));
    let is_own = has(OWN);
    let png = raw::register_format(PNG).map_or(0, NonZeroU32::get);
    let mut bytes = Vec::new();
    // Many apps copy a text and its picture: the text is what the person wants.
    let found = if raw::is_format_avail(formats::CF_UNICODETEXT) {
        raw::get_string(&mut bytes)?;
        Found::Text(String::from_utf8_lossy(&bytes).into_owned())
    } else if raw::is_format_avail(png) {
        raw::get_vec(png, &mut bytes)?;
        Found::Png(bytes)
    } else if raw::is_format_avail(formats::CF_BITMAP) {
        raw::get_bitmap(&mut bytes)?;
        Found::Bitmap(bytes)
    } else {
        return Ok(None);
    };
    // Converting an image takes time.
    drop(opened);
    let image = |bytes| ExchangeContent::Image { mime_type: "image/png".to_owned(), bytes };
    let content = match found {
        Found::Text(text) if text.is_empty() => return Ok(None),
        Found::Text(text) => ExchangeContent::Text(text),
        Found::Png(bytes) => image(bytes),
        Found::Bitmap(bytes) => match picture::png_from_bitmap(&bytes) {
            Ok(png) => image(png),
            Err(_) => return Ok(None),
        },
    };
    Ok(Some(Clip::Content { content, is_private, is_own }))
}

/// Replaces the clipboard. The number changes when anything else is copied.
pub(crate) fn place(content: &ExchangeContent, privacy: Privacy) -> SysResult<Option<NonZeroU32>> {
    let image = match content {
        ExchangeContent::Image { bytes, .. } => {
            Some(picture::place(bytes.clone()).map_err(|_| ErrorCode::new_system(ERROR_INVALID_DATA))?)
        }
        ExchangeContent::Text(_) => None,
    };
    if let Some(directory) = trial::directory() {
        trial::place(directory, content)?;
        return Ok(Some(NonZeroU32::MIN));
    }
    let opened = Opened::new()?;
    raw::empty()?;
    if privacy != Privacy::None {
        // Before the content, so that it is never there without them.
        for name in EXCLUDED {
            set(name, &[1])?;
        }
        for name in ALLOWED {
            set(name, &0_u32.to_le_bytes())?;
        }
    }
    set(OWN, &[1])?;
    if privacy == Privacy::OneTime {
        set(ONE_TIME, &[1])?;
    }
    if let Some(image) = image {
        set(PNG, &image.png)?;
        raw::set_bitmap_with(&image.bitmap, NoClear)?;
    } else if let ExchangeContent::Text(text) = content {
        // The line endings of Windows, which old apps need.
        raw::set_string_with(&text.replace("\r\n", "\n").replace('\n', "\r\n"), NoClear)?;
    }
    drop(opened);
    Ok(raw::seq_num())
}

/// Empties the clipboard, unless something else was copied since.
pub(crate) fn erase(placed: NonZeroU32) -> SysResult<()> {
    if let Some(directory) = trial::directory() {
        return Ok(trial::erase(directory)?);
    }
    let _opened = Opened::new()?;
    if raw::seq_num() == Some(placed) { raw::empty() } else { Ok(()) }
}

/// Empties the clipboard if it has a one-time copy. Only for when Navette starts or closes.
pub(crate) fn erase_one_time() {
    if trial::directory().is_some() || !has(ONE_TIME) {
        return;
    }
    if let Ok(_opened) = Opened::new()
        && has(ONE_TIME)
    {
        let _ = raw::empty();
    }
}

const ERROR_INVALID_DATA: i32 = 13;

/// Tells when something is copied.
pub(crate) enum Watcher {
    Windows(clipboard_win::Monitor),
    Trial(&'static Path),
}

impl Watcher {
    /// Time left to the app that copies.
    const SETTLING: Duration = Duration::from_millis(120);

    pub(crate) fn new() -> SysResult<Self> {
        match trial::directory() {
            Some(directory) => Ok(Self::Trial(directory)),
            None => clipboard_win::Monitor::new().map(Self::Windows),
        }
    }

    /// Waits for the next copy, or for several in a row. Returns when each one was made, or nothing if Windows does not
    /// tell anymore.
    pub(crate) fn wait(&mut self) -> Option<Vec<Instant>> {
        let monitor = match self {
            Self::Windows(monitor) => monitor,
            Self::Trial(directory) => {
                trial::wait_for_copy(directory);
                return Some(vec![Instant::now()]);
            }
        };
        if !matches!(monitor.recv(), Ok(true)) {
            return None;
        }
        // The other app often needs the clipboard again just after: reading at once would make its copy fail.
        let start = Instant::now();
        let mut times = vec![start];
        while start.elapsed() < Self::SETTLING {
            sleep(Duration::from_millis(10));
            while let Ok(true) = monitor.try_recv() {
                times.push(Instant::now());
            }
        }
        Some(times)
    }
}

fn has(name: &str) -> bool {
    raw::register_format(name).is_some_and(|format| raw::is_format_avail(format.get()))
}

/// What cannot be read counts as a no.
fn is_zero(name: &str) -> bool {
    let mut value = Vec::new();
    has(name)
        && (raw::register_format(name).is_none_or(|format| raw::get_vec(format.get(), &mut value).is_err())
            || value.iter().all(|byte| *byte == 0))
}

fn set(name: &str, data: &[u8]) -> SysResult<()> {
    let format = raw::register_format(name).ok_or_else(ErrorCode::last_system)?;
    raw::set_without_clear(format.get(), data)
}

/// Copying the same files three times in a row sends them.
#[derive(Default)]
pub(crate) struct TripleCopy {
    files: Vec<PathBuf>,
    count: u32,
    first: Option<Instant>,
    last: Option<Instant>,
}

impl TripleCopy {
    /// Three quick presses of Ctrl+C fit in it.
    const WINDOW: Duration = Duration::from_millis(1500);
    /// Windows sometimes tells the same copy twice.
    const REBOUND: Duration = Duration::from_millis(60);

    /// Files were copied. Returns whether it was the third time.
    pub(crate) fn copied(&mut self, files: &[PathBuf], now: Instant) -> bool {
        let since = |then: Option<Instant>| then.map(|then| now.duration_since(then));
        if self.files == files && since(self.last).is_some_and(|time| time < Self::REBOUND) {
            return false;
        }
        if self.files != files || since(self.first).is_none_or(|time| time > Self::WINDOW) {
            *self = Self { files: files.to_vec(), count: 0, first: Some(now), last: None };
        }
        self.last = Some(now);
        self.count += 1;
        if self.count < 3 {
            return false;
        }
        *self = Self::default();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_quick_copies_of_the_same_files_send_them() {
        let start = Instant::now();
        let at = |milliseconds| start + Duration::from_millis(milliseconds);
        let (one, two) = ([PathBuf::from("one")], [PathBuf::from("two")]);
        let mut copies = TripleCopy::default();
        assert!(!copies.copied(&one, at(0)));
        assert!(!copies.copied(&one, at(20)), "told twice");
        assert!(!copies.copied(&one, at(300)));
        assert!(copies.copied(&one, at(600)));
        assert!(!copies.copied(&one, at(800)), "starts again");
        assert!(!copies.copied(&two, at(900)), "other files");
        assert!(!copies.copied(&two, at(1100)));
        assert!(!copies.copied(&two, at(5000)), "too slow");
    }
}
