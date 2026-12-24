//! Puts together the files that arrive one after the other, to tell it once.

use std::path::PathBuf;
use std::time::{Duration, Instant};

/// It is told once nothing arrives during this time.
pub(crate) const QUIET: Duration = Duration::from_millis(1500);
/// What arrives later than that is something else.
const TOGETHER: Duration = Duration::from_mins(1);

/// The files of a device to tell about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Batch {
    pub(crate) device: String,
    pub(crate) files: Vec<PathBuf>,
    /// The same as long as files are added: the new notification replaces the previous one.
    pub(crate) number: u64,
}

struct Open {
    batch: Batch,
    last: Instant,
    is_told: bool,
}

/// The files that arrived.
#[derive(Default)]
pub(crate) struct Arrivals {
    open: Vec<Open>,
    count: u64,
}

impl Arrivals {
    /// A file was saved.
    pub(crate) fn add(&mut self, device: &str, file: PathBuf, now: Instant) {
        self.open.retain(|open| now.duration_since(open.last) < TOGETHER);
        if let Some(open) = self.open.iter_mut().find(|open| open.batch.device == device) {
            open.batch.files.push(file);
            (open.last, open.is_told) = (now, false);
            return;
        }
        self.count += 1;
        let batch = Batch { device: device.to_owned(), files: vec![file], number: self.count };
        self.open.push(Open { batch, last: now, is_told: false });
    }

    /// What can be told now, once.
    pub(crate) fn take(&mut self, now: Instant) -> Vec<Batch> {
        let is_due = |open: &&mut Open| !open.is_told && now.duration_since(open.last) >= QUIET;
        self.open
            .iter_mut()
            .filter(is_due)
            .map(|open| {
                open.is_told = true;
                open.batch.clone()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTHING: [Batch; 0] = [];

    #[test]
    fn files_in_a_row_are_told_once() {
        let start = Instant::now();
        let mut arrivals = Arrivals::default();
        for (at, file) in ["a", "b", "c"].into_iter().enumerate() {
            let now = start + Duration::from_secs(u64::try_from(at).unwrap());
            arrivals.add("Phone", PathBuf::from(file), now);
            assert_eq!(arrivals.take(now), NOTHING);
        }
        let told = arrivals.take(start + Duration::from_secs(4));
        assert_eq!(told.iter().map(|batch| batch.files.len()).collect::<Vec<_>>(), [3]);
        assert_eq!(arrivals.take(start + Duration::from_secs(9)), NOTHING);
        // One more: the same notification, with all of them.
        arrivals.add("Phone", PathBuf::from("d"), start + Duration::from_secs(20));
        let again = arrivals.take(start + Duration::from_secs(22));
        assert_eq!((again[0].number, again[0].files.len()), (told[0].number, 4));
    }

    #[test]
    fn each_device_and_each_moment_has_its_own() {
        let start = Instant::now();
        let mut arrivals = Arrivals::default();
        arrivals.add("Phone", PathBuf::from("a"), start);
        arrivals.add("Tablet", PathBuf::from("b"), start);
        assert_eq!(arrivals.take(start + QUIET).len(), 2);
        arrivals.add("Phone", PathBuf::from("c"), start + TOGETHER);
        let later = arrivals.take(start + 2 * TOGETHER);
        assert_eq!((later.len(), later[0].files.len(), later[0].number), (1, 1, 3));
    }
}
