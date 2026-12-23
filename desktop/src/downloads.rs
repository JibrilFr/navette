//! The files received, saved in `Downloads\Navette`.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_COPIES: u32 = 10_000;

/// Saves a file under this name, or a close one: nothing is replaced.
pub(crate) fn save(from: &Path, folder: &Path, name: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let (path, mut output) = create(folder, name)?;
    let result = File::open(from).and_then(|mut input| io::copy(&mut input, &mut output));
    if let Err(error) = result.and_then(|_| output.sync_all()) {
        drop(output);
        let _ = fs::remove_file(&path);
        return Err(error);
    }
    drop(output);
    mark(&path);
    Ok(path)
}

/// As a browser does: Windows then warns before it opens a program. Some disks cannot keep it.
fn mark(path: &Path) {
    let mut stream = OsString::from(path);
    stream.push(":Zone.Identifier");
    let _ = File::create(stream).and_then(|mut file| file.write_all(b"[ZoneTransfer]\r\nZoneId=3\r\n"));
}

fn create(folder: &Path, name: &str) -> io::Result<(PathBuf, File)> {
    let given = Path::new(name);
    let stem = given.file_stem().unwrap_or_default().to_string_lossy();
    let extension = given.extension().map_or_default(|extension| format!(".{}", extension.to_string_lossy()));
    for copy in 1..MAX_COPIES {
        let name = if copy == 1 { name.to_owned() } else { format!("{stem} ({copy}){extension}") };
        let path = folder.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// Shows a file in the Explorer. It is never opened: it may be a program.
pub(crate) fn reveal(path: &Path) {
    use std::os::windows::process::CommandExt as _;
    // A path cannot contain a quote.
    let _ = Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_never_replaces_another() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source");
        fs::write(&source, b"content").unwrap();
        let folder = directory.path().join("Navette");
        let names: Vec<_> = (0..3)
            .map(|_| save(&source, &folder, "photo.jpg").unwrap().file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["photo.jpg", "photo (2).jpg", "photo (3).jpg"]);
        assert_eq!(fs::read(folder.join("photo (3).jpg")).unwrap(), b"content");
        let mark = fs::read_to_string(folder.join("photo.jpg:Zone.Identifier")).unwrap();
        assert!(mark.contains("ZoneId=3"));
    }

    #[test]
    fn nothing_stays_when_the_source_is_missing() {
        let directory = tempfile::tempdir().unwrap();
        assert!(save(&directory.path().join("missing"), directory.path(), "file").is_err());
        assert!(!directory.path().join("file").exists());
    }
}
