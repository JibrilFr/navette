//! The folders that become a file, before the core has anything to send.

use crate::folder::{self, PackError};
use crate::sent;
use crate::session::{Result, Session, lock};
use crate::ui::Problem;
use navette_client::app::{Transfer, TransferStage};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Where these files are, for a short time.
const FOLDERS: &str = "folders";
/// How often its progress is shown. What takes less is not shown at all.
const STEP: Duration = Duration::from_millis(250);

/// The folders being prepared, shown like the files on their way.
#[derive(Default)]
pub(crate) struct Preparing {
    transfers: Vec<Transfer>,
    count: u64,
}

impl Preparing {
    fn start(&mut self, name: &str, device: &str, length: u64) -> String {
        self.count += 1;
        let id = format!("folder-{}", self.count);
        self.transfers.push(Transfer {
            id: id.clone(),
            is_sent: true,
            device: device.to_owned(),
            name: name.to_owned(),
            stage: TransferStage::Preparing,
            done: 0,
            length,
            speed: 0,
        });
        id
    }

    /// Returns false once the person stopped it.
    fn follow(&mut self, id: &str, done: u64) -> bool {
        let found = self.transfers.iter_mut().find(|transfer| transfer.id == id);
        found.map(|transfer| transfer.done = done).is_some()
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

impl Session {
    /// Sends everything that a folder has, as one file.
    pub(crate) fn send_folder(self: &Arc<Self>, folder: &Path, device: &str, device_name: &str) -> Result<()> {
        let longest = self.app()?.max_file_len(&[device.to_owned()])?;
        let mut content = folder::list(folder);
        let folder_name = folder::name(folder);
        let name = format!("{folder_name}.zip");
        let id = lock(&self.outgoing.preparing).start(&name, device_name, content.length);
        let place = self.directory.join(FOLDERS).join(&id);
        let result = self.pack(&mut content, &place, longest, (&id, &name)).and_then(|file| {
            self.end_preparing(&id);
            self.send_file(&file, name, device)
        });
        self.end_preparing(&id);
        // The core has its own copy.
        let _ = fs::remove_dir_all(&place);
        match result {
            // The person stopped it, and knows it.
            Err(Problem::None) => Ok(()),
            Ok(has_left) => {
                if has_left && content.skipped > 0 {
                    sent::show_left_out(self, folder_name, content.skipped);
                }
                Ok(())
            }
            Err(problem) => Err(problem),
        }
    }

    fn pack(
        self: &Arc<Self>,
        content: &mut folder::Content,
        place: &Path,
        longest: u64,
        (id, name): (&str, &str),
    ) -> Result<PathBuf> {
        // The name of the folder can be too long for this one.
        let path = place.join("folder.zip");
        let file = fs::create_dir_all(place)
            .and_then(|()| File::options().read(true).write(true).create_new(true).open(&path));
        let (mut shown, mut is_told) = (Instant::now(), false);
        folder::pack(content, file.map_err(|_| Problem::Storage)?, longest, |done| {
            let goes_on = lock(&self.outgoing.preparing).follow(id, done);
            if goes_on && shown.elapsed() >= STEP {
                shown = Instant::now();
                self.show_sendings();
                if !std::mem::replace(&mut is_told, true) {
                    sent::tell_preparing(self, id, name);
                }
            }
            goes_on
        })?;
        Ok(path)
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_prepared_until_it_is_stopped() {
        let mut preparing = Preparing::default();
        let (one, two) = (preparing.start("one.zip", "Phone", 100), preparing.start("two.zip", "Phone", 100));
        assert!(preparing.follow(&one, 40));
        assert_eq!(preparing.transfers().iter().map(|transfer| transfer.done).collect::<Vec<_>>(), [40, 0]);
        assert!(preparing.end(&one));
        assert!(!preparing.follow(&one, 50), "it stops there");
        assert!(!preparing.end(&one), "only once");
        assert!(preparing.follow(&two, 10));
    }
}
