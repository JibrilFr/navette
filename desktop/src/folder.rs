//! A folder is sent as one `.zip` file: it is prepared here, and erased once the core has it.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// What is read at once.
const CHUNK: usize = 128 * 1024;
/// From this length, the zip format needs to know it before.
const LARGE: u64 = 0xF000_0000;
/// To compress them again would only take time.
const COMPRESSED: [&str; 31] = [
    "jpg", "jpeg", "png", "gif", "webp", "heic", "heif", "avif", "mp4", "m4v", "mov", "mkv", "webm", "avi", "3gp",
    "mp3", "m4a", "aac", "ogg", "opus", "flac", "zip", "7z", "rar", "gz", "xz", "zst", "docx", "xlsx", "pptx", "apk",
];

/// Why a folder could not be prepared.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PackError {
    /// The person stopped it.
    Stopped,
    TooLarge,
    /// Nothing in it can be read.
    Empty,
    /// The file could not be written: often, the disk is full.
    Storage,
}

/// What a folder has.
#[derive(Debug, Default)]
pub(crate) struct Content {
    /// The folders and the files, each folder before what it has. The names start with the one of the folder.
    entries: Vec<Entry>,
    /// How many bytes its files have.
    pub(crate) length: u64,
    /// How many were left out: what cannot be read, and the links, which can lead anywhere.
    pub(crate) skipped: usize,
}

#[derive(Debug)]
struct Entry {
    path: PathBuf,
    name: String,
    is_folder: bool,
    length: u64,
}

/// The name of a folder, also for a whole disk: `D:\` has none.
pub(crate) fn name(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy();
    let name: String = name.chars().filter(|character| !matches!(character, '\\' | '/' | ':')).collect();
    if name.is_empty() { "Navette".to_owned() } else { name }
}

/// Looks at everything that a folder has. `goes_on` answers whether to go on: it can take long too.
pub(crate) fn list(folder: &Path, mut goes_on: impl FnMut() -> bool) -> Result<Content, PackError> {
    let mut content = Content::default();
    // Not one call inside another: a folder can be very deep.
    let mut waiting = vec![(folder.to_owned(), name(folder))];
    while let Some((path, name)) = waiting.pop() {
        let Ok(children) = fs::read_dir(&path) else {
            content.skipped += 1;
            continue;
        };
        content.entries.push(Entry { path, name: name.clone(), is_folder: true, length: 0 });
        for child in children {
            if !goes_on() {
                return Err(PackError::Stopped);
            }
            // On Windows, this also recognises the folders that lead to another one.
            let Some((kind, child)) = child.ok().and_then(|child| Some((child.file_type().ok()?, child))) else {
                content.skipped += 1;
                continue;
            };
            let name = format!("{name}/{}", child.file_name().to_string_lossy());
            if kind.is_dir() {
                waiting.push((child.path(), name));
            } else if kind.is_file() {
                let length = child.metadata().map_or(0, |file| file.len());
                content.length += length;
                content.entries.push(Entry { path: child.path(), name, is_folder: false, length });
            } else {
                content.skipped += 1;
            }
        }
    }
    Ok(content)
}

/// Writes everything in one file. `follow` is told how many bytes were read, and answers whether to go on.
pub(crate) fn pack(
    content: &mut Content,
    to: File,
    longest: u64,
    mut follow: impl FnMut(u64) -> bool,
) -> Result<(), PackError> {
    let mut zip = ZipWriter::new(Limited { file: to, longest });
    let (mut done, mut files) = (0, 0_usize);
    for entry in &content.entries {
        // An empty file has nothing to copy, and there can be many.
        if !follow(done) {
            return Err(PackError::Stopped);
        }
        if entry.is_folder {
            zip.add_directory(entry.name.as_str(), dated(SimpleFileOptions::default(), &entry.path))
                .map_err(failure)?;
            continue;
        }
        // Another program can hold it: the others are still sent.
        let Ok(mut file) = File::open(&entry.path) else {
            content.skipped += 1;
            continue;
        };
        zip.start_file(entry.name.as_str(), options(entry)).map_err(failure)?;
        let start = done;
        let is_whole = copy(&mut file, &mut zip, |read| {
            done += read;
            follow(done)
        })?;
        if is_whole {
            files += 1;
        } else {
            zip.abort_file().map_err(failure)?;
            content.skipped += 1;
            done = start;
        }
    }
    if files == 0 {
        return Err(PackError::Empty);
    }
    zip.finish().map_err(failure)?.file.sync_all().map_err(|_| PackError::Storage)
}

/// Copies a file. Returns false if it could not be read until its end.
fn copy(from: &mut File, to: &mut impl Write, mut follow: impl FnMut(u64) -> bool) -> Result<bool, PackError> {
    let mut chunk = vec![0; CHUNK];
    loop {
        let read = match from.read(&mut chunk) {
            Ok(0) => return Ok(true),
            Ok(read) => read,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return Ok(false),
        };
        to.write_all(chunk.get(..read).unwrap_or_default()).map_err(|error| write_failure(&error))?;
        if !follow(u64::try_from(read).unwrap_or_default()) {
            return Err(PackError::Stopped);
        }
    }
}

fn options(entry: &Entry) -> SimpleFileOptions {
    let extension = entry.path.extension().and_then(OsStr::to_str).unwrap_or_default().to_ascii_lowercase();
    let is_compressed = COMPRESSED.contains(&extension.as_str());
    let method = if is_compressed { CompressionMethod::Stored } else { CompressionMethod::Deflated };
    dated(SimpleFileOptions::default().compression_method(method).large_file(entry.length >= LARGE), &entry.path)
}

/// Keeps the date of the last change.
fn dated(options: SimpleFileOptions, path: &Path) -> SimpleFileOptions {
    let changed = fs::metadata(path).and_then(|file| file.modified()).ok().and_then(moment);
    changed.map_or(options, |changed| options.last_modified_time(changed))
}

/// The zip format has local times, from 1980.
fn moment(time: std::time::SystemTime) -> Option<zip::DateTime> {
    let time = jiff::Timestamp::try_from(time).ok()?.to_zoned_datetime(jiff::tz::TimeZone::system()).datetime();
    zip::DateTime::try_from(time).ok()
}

fn failure(error: zip::result::ZipError) -> PackError {
    match error {
        zip::result::ZipError::Io(error) => write_failure(&error),
        _ => PackError::Storage,
    }
}

fn write_failure(error: &io::Error) -> PackError {
    if error.kind() == ErrorKind::FileTooLarge { PackError::TooLarge } else { PackError::Storage }
}

/// A file that refuses to be longer than what can be sent: the rest would be prepared for nothing.
struct Limited {
    file: File,
    longest: u64,
}

impl Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if self.file.stream_position()?.saturating_add(length) > self.longest {
            return Err(ErrorKind::FileTooLarge.into());
        }
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Seek for Limited {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt as _;
    use zip::ZipArchive;

    fn packed(folder: &Path, longest: u64) -> (Result<(), PackError>, Content, File) {
        let file = tempfile::tempfile().unwrap();
        let mut content = list(folder, || true).unwrap();
        let result = pack(&mut content, file.try_clone().unwrap(), longest, |_| true);
        (result, content, file)
    }

    fn names(file: File) -> Vec<String> {
        let mut names: Vec<_> =
            ZipArchive::new(file).unwrap().file_names().map(|name| name.unwrap().into_owned()).collect();
        names.sort();
        names
    }

    fn example() -> tempfile::TempDir {
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("Été 2026");
        fs::create_dir_all(folder.join("plage").join("vide")).unwrap();
        fs::write(folder.join("liste.txt"), "crème solaire ".repeat(20_000)).unwrap();
        fs::write(folder.join("plage").join("photo.jpg"), [7; 1000]).unwrap();
        place
    }

    #[test]
    fn a_folder_comes_back_as_it_was() {
        let place = example();
        let folder = place.path().join("Été 2026");
        let (result, content, file) = packed(&folder, u64::MAX);
        assert_eq!((result, content.skipped), (Ok(()), 0));
        assert!(file.metadata().unwrap().len() < content.length / 10, "the text is compressed");
        let year = |file: &File| {
            let mut zip = ZipArchive::new(file.try_clone().unwrap()).unwrap();
            zip.by_name("Été 2026/plage/").unwrap().last_modified().unwrap().year()
        };
        assert!(year(&file) > 2000, "a folder has its date too");
        let back = place.path().join("back");
        ZipArchive::new(file).unwrap().extract(&back).unwrap();
        let text = fs::read_to_string(back.join("Été 2026").join("liste.txt")).unwrap();
        assert_eq!(text, "crème solaire ".repeat(20_000));
        assert_eq!(fs::read(back.join("Été 2026").join("plage").join("photo.jpg")).unwrap(), [7; 1000]);
        assert!(back.join("Été 2026").join("plage").join("vide").is_dir());
    }

    #[test]
    fn what_another_program_holds_is_left_out() {
        let place = example();
        let folder = place.path().join("Été 2026");
        fs::write(folder.join("held.txt"), "held").unwrap();
        let _held = File::options().read(true).share_mode(0).open(folder.join("held.txt")).unwrap();
        let (result, content, file) = packed(&folder, u64::MAX);
        assert_eq!((result, content.skipped), (Ok(()), 1));
        assert_eq!(names(file).iter().filter(|name| name.contains("held")).count(), 0);
    }

    #[test]
    fn a_link_to_another_folder_is_never_followed() {
        let place = example();
        let (folder, outside) = (place.path().join("Été 2026"), place.path().join("outside"));
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("secret.txt"), "secret").unwrap();
        // Unlike the other links, a junction needs no special right.
        let status = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([folder.join("link"), outside])
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        let (result, content, file) = packed(&folder, u64::MAX);
        assert_eq!((result, content.skipped), (Ok(()), 1));
        assert_eq!(names(file).iter().filter(|name| name.contains("secret") || name.contains("link")).count(), 0);
    }

    #[test]
    fn what_cannot_be_sent_stops_early() {
        let place = example();
        let folder = place.path().join("Été 2026");
        assert_eq!(packed(&folder, 500).0, Err(PackError::TooLarge));
        assert_eq!(packed(&folder.join("plage").join("vide"), u64::MAX).0, Err(PackError::Empty));
        assert_eq!(packed(&folder.join("missing"), u64::MAX).0, Err(PackError::Empty));
    }

    #[test]
    fn the_person_can_stop_it_at_any_time() {
        let place = tempfile::tempdir().unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            // Nothing is ever read from them.
            fs::write(place.path().join(name), "").unwrap();
        }
        // The first times, it goes on.
        let until = |last: usize| {
            let mut count = 0;
            move || {
                count += 1;
                count < last
            }
        };
        assert_eq!(list(place.path(), until(3)).unwrap_err(), PackError::Stopped);
        let mut content = list(place.path(), until(4)).unwrap();
        let mut stopped = |last| {
            let mut goes_on = until(last);
            pack(&mut content, tempfile::tempfile().unwrap(), u64::MAX, |_| goes_on())
        };
        assert_eq!((stopped(1), stopped(4)), (Err(PackError::Stopped), Err(PackError::Stopped)));
        assert_eq!(stopped(5), Ok(()));
    }

    #[test]
    fn a_whole_disk_has_a_name() {
        assert_eq!(name(Path::new(r"D:\")), "D");
        assert_eq!(name(Path::new(r"C:\Mes photos\Été")), "Été");
    }
}
