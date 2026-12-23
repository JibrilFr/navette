//! The folders that become a file, before the core has anything to send.

use crate::folder::{self, PackError};
use crate::session::{Result, Session, lock};
use crate::ui::Problem;
use crate::{random, sent};
use navette_client::app::{Transfer, TransferStage};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Where these files are, for a short time.
const FOLDERS: &str = "folders";
/// How often its progress is shown. What takes less is hardly shown.
const STEP: Duration = Duration::from_millis(250);

/// The folders being prepared, shown like the files on their way.
#[derive(Default)]
pub(crate) struct Preparing {
    transfers: Vec<Transfer>,
    /// Navette is closing: nothing starts anymore.
    is_closed: bool,
}

impl Preparing {
    /// Its length is not known yet.
    fn start(&mut self, name: &str, device: &str) -> Result<String> {
        if self.is_closed {
            return Err(Problem::None);
        }
        // The core remembers where a file was, to send it again: another folder must never be there.
        let id = format!("folder-{}", random::name().map_err(|_| Problem::Storage)?);
        self.transfers.push(Transfer {
            id: id.clone(),
            is_sent: true,
            device: device.to_owned(),
            name: name.to_owned(),
            stage: TransferStage::Preparing,
            done: 0,
            length: 0,
            speed: 0,
        });
        Ok(id)
    }

    /// Returns false once the person stopped it.
    fn follow(&mut self, id: &str, (done, length): (u64, u64)) -> bool {
        let found = self.transfers.iter_mut().find(|transfer| transfer.id == id);
        found.map(|transfer| (transfer.done, transfer.length) = (done, length)).is_some()
    }

    /// It is ready, or the person stopped it. Returns whether it was one of them.
    pub(crate) fn end(&mut self, id: &str) -> bool {
        let before = self.transfers.len();
        self.transfers.retain(|transfer| transfer.id != id);
        self.transfers.len() < before
    }

    pub(crate) fn transfers(&self) -> &[Transfer] {
        &self.transfers
    }

    fn close(&mut self) {
        self.is_closed = true;
        self.transfers.clear();
    }
}

impl From<PackError> for Problem {
    fn from(error: PackError) -> Self {
        match error {
            PackError::Stopped => Self::None,
            PackError::TooLarge => Self::TooLarge,
            PackError::Empty => Self::NothingToSend,
            PackError::Storage => Self::Storage,
        }
    }
}

/// What Navette did not have the time to erase.
pub(crate) fn clean(directory: &Path) {
    // There may be none.
    let _ = fs::remove_dir_all(directory.join(FOLDERS));
}

/// Sends what was prepared. `end` tells whether the person still wants it.
fn send_ready<T>(ready: Result<T>, end: impl FnOnce() -> bool, send: impl FnOnce(T) -> Result<bool>) -> Result<bool> {
    // The person can stop it until the last moment.
    if end() { send(ready?) } else { Err(Problem::None) }
}

impl Session {
    /// Sends everything that a folder has, as one file.
    pub(crate) fn send_folder(self: &Arc<Self>, folder: &Path, device: &str, device_name: &str) -> Result<()> {
        let longest = self.app()?.max_file_len(&[device.to_owned()])?;
        let folder_name = folder::name(folder);
        let name = format!("{folder_name}.zip");
        let started = lock(&self.outgoing.preparing).start(&name, device_name);
        let Ok(id) = started else { return started.map(drop).or_else(unless_stopped) };
        // Only to look at everything can take long.
        self.show_sendings_after(STEP);
        let place = self.directory.join(FOLDERS).join(&id);
        let mut skipped = 0;
        let ready = self.pack(folder, &place, longest, (&id, &name)).map(|(file, count)| {
            skipped = count;
            file
        });
        let result = send_ready(ready, || self.end_preparing(&id), |file| self.send_file(&file, name, device));
        // The core has its own copy.
        let _ = fs::remove_dir_all(&place);
        if result == Ok(true) && skipped > 0 {
            sent::show_left_out(self, folder_name, skipped);
        }
        result.map(drop).or_else(unless_stopped)
    }

    /// Returns the file, and how many were left out.
    fn pack(
        self: &Arc<Self>,
        folder: &Path,
        place: &Path,
        longest: u64,
        (id, name): (&str, &str),
    ) -> Result<(PathBuf, usize)> {
        let (mut shown, mut is_told) = (Instant::now(), false);
        let mut follow = |done, length| {
            let goes_on = lock(&self.outgoing.preparing).follow(id, (done, length));
            if goes_on && shown.elapsed() >= STEP {
                shown = Instant::now();
                self.show_sendings();
                if !std::mem::replace(&mut is_told, true) {
                    sent::tell_preparing(self, id, name);
                }
            }
            goes_on
        };
        let mut content = folder::list(folder, || follow(0, 0))?;
        // The name of the folder can be too long for this one.
        let path = place.join("folder.zip");
        let file = fs::create_dir_all(place)
            .and_then(|()| File::options().read(true).write(true).create_new(true).open(&path));
        let length = content.length;
        folder::pack(&mut content, file.map_err(|_| Problem::Storage)?, longest, |done| follow(done, length))?;
        Ok((path, content.skipped))
    }

    /// It is ready, or the person does not want it anymore. Returns whether it was a folder being prepared.
    pub(crate) fn end_preparing(self: &Arc<Self>, id: &str) -> bool {
        let was_preparing = lock(&self.outgoing.preparing).end(id);
        if was_preparing {
            lock(&self.outgoing.moves).stop(id);
            sent::forget_preparing(self, id);
            self.show_sendings();
        }
        was_preparing
    }

    /// Navette is closing: what a folder has must not stay in a file.
    pub(crate) fn stop_preparing(&self) {
        lock(&self.outgoing.preparing).close();
        clean(&self.directory);
    }
}

/// The person who stopped it knows it.
fn unless_stopped(problem: Problem) -> Result<()> {
    if problem == Problem::None { Ok(()) } else { Err(problem) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_prepared_until_it_is_stopped() {
        let mut preparing = Preparing::default();
        let mut start = |name| preparing.start(name, "Phone").unwrap();
        let (one, two) = (start("one.zip"), start("two.zip"));
        assert!(preparing.follow(&one, (40, 100)));
        let shown: Vec<_> = preparing.transfers().iter().map(|transfer| (transfer.done, transfer.length)).collect();
        assert_eq!(shown, [(40, 100), (0, 0)]);
        assert!(preparing.end(&one));
        assert!(!preparing.follow(&one, (50, 100)), "it stops there");
        assert!(!preparing.end(&one), "only once");
        assert!(preparing.follow(&two, (10, 100)));
        preparing.close();
        assert!(!preparing.follow(&two, (20, 100)));
        assert_eq!(preparing.start("three.zip", "Phone"), Err(Problem::None));
    }

    #[test]
    fn the_place_of_a_folder_is_never_used_again() {
        // The second one is after a restart.
        let start = || Preparing::default().start("folder.zip", "Phone").unwrap();
        assert_ne!(start(), start());
    }

    #[test]
    fn a_folder_that_the_person_stopped_never_leaves() {
        // It was stopped while the file was being finished.
        let send = |()| panic!("it was sent");
        assert_eq!(send_ready(Ok(()), || false, send), Err(Problem::None));
        assert_eq!(send_ready(Err(Problem::Storage), || true, send), Err(Problem::Storage));
        assert_eq!(send_ready(Ok(3), || true, |given| Ok(given == 3)), Ok(true));
    }
}
