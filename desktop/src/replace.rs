//! Puts a new version in the place of this program. Windows does not let a program that runs be erased, but it lets it
//! have another name: the new one takes its place, and erases it the next time.

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::{self, sleep};
use std::time::Duration;

/// The first argument of a version that replaces another one.
pub(crate) const UPDATED: &str = "--updated";
/// How long the new version waits for the previous one.
pub(crate) const CLOSING_TIME: Duration = Duration::from_secs(20);
/// A program that cannot work stops before.
const FIRST_STEPS: Duration = Duration::from_millis(1500);

fn beside(program: &Path, end: &str) -> PathBuf {
    let mut path = program.as_os_str().to_owned();
    path.push(end);
    path.into()
}

fn new_one(program: &Path) -> PathBuf {
    beside(program, ".new")
}

fn old_one(program: &Path) -> PathBuf {
    beside(program, ".old")
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Where to download the new version: next to this one, so that it only has to change its name.
///
/// # Errors
/// If nothing can be written there.
pub(crate) fn prepare(program: &Path) -> io::Result<PathBuf> {
    let path = new_one(program);
    File::create(&path)?;
    Ok(path)
}

/// Puts the version that was downloaded in the place of this one, then starts it. If anything fails, this one is back.
pub(crate) fn install(program: &Path, start: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    let (new, old) = (new_one(program), old_one(program));
    remove(&old)?;
    fs::rename(program, &old)?;
    let result = fs::rename(&new, program).and_then(|()| start(program));
    if result.is_err() {
        // The new one may not even be there. Changing the name replaces it otherwise.
        let _ = remove(program);
        fs::rename(&old, program)?;
        let _ = remove(&new);
    }
    result
}

/// Starts the new version, which waits until this one is closed.
pub(crate) fn start(program: &Path, is_hidden: bool) -> io::Result<()> {
    let order = is_hidden.then_some("--background");
    let mut started = Command::new(program).arg(UPDATED).args(order).spawn()?;
    sleep(FIRST_STEPS);
    match started.try_wait()? {
        Some(_) => Err(ErrorKind::Other.into()),
        None => Ok(()),
    }
}

/// Erases what an update left. The previous version may still be closing.
pub(crate) fn clean(program: &Path) {
    let left = [new_one(program), old_one(program)];
    if left.iter().any(|path| path.exists()) {
        thread::spawn(move || {
            for _ in 0..CLOSING_TIME.as_secs() {
                if left.iter().all(|path| remove(path).is_ok()) {
                    return;
                }
                sleep(Duration::from_secs(1));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    fn installed() -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let program = directory.path().join("Navette é.exe");
        fs::write(&program, "one").unwrap();
        (directory, program)
    }

    fn count(directory: &tempfile::TempDir) -> usize {
        fs::read_dir(directory.path()).unwrap().count()
    }

    #[test]
    fn the_new_version_takes_the_place() {
        let (directory, program) = installed();
        // Left by a previous update.
        fs::write(old_one(&program), "zero").unwrap();
        fs::write(prepare(&program).unwrap(), "two").unwrap();
        install(&program, |started| {
            assert_eq!(read(started), "two");
            Ok(())
        })
        .unwrap();
        assert_eq!((read(&program), read(&old_one(&program))), ("two".to_owned(), "one".to_owned()));
        clean(&program);
        for _ in 0..100 {
            if count(&directory) == 1 {
                break;
            }
            sleep(Duration::from_millis(50));
        }
        assert_eq!((count(&directory), read(&program)), (1, "two".to_owned()));
    }

    #[test]
    fn this_version_is_back_if_the_new_one_does_not_start() {
        let (directory, program) = installed();
        fs::write(prepare(&program).unwrap(), "two").unwrap();
        assert!(install(&program, |_| Err(ErrorKind::Other.into())).is_err());
        assert_eq!((read(&program), count(&directory)), ("one".to_owned(), 1));
    }

    #[test]
    fn this_version_stays_if_there_is_no_new_one() {
        let (directory, program) = installed();
        assert!(install(&program, |_| unreachable!("there is nothing to start")).is_err());
        assert_eq!((read(&program), count(&directory)), ("one".to_owned(), 1));
    }

    #[test]
    fn a_file_that_is_no_program_does_not_start() {
        let (_directory, program) = installed();
        assert!(start(&program, true).is_err());
    }

    #[test]
    fn a_folder_that_is_not_there_cannot_be_changed() {
        assert!(prepare(Path::new(r"C:\navette-missing\Navette.exe")).is_err());
    }
}
