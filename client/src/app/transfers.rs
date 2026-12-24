//! The large files that are on their way, as they are shown.

use super::delivery::{Sending, Step};
use super::{App, Failure, Inner, Result, hex, item_id};
use crate::engine;
use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io::{Error, ErrorKind, Read};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Over how long the speed is measured, in milliseconds.
const MEASURED_OVER: u64 = 4_000;
/// How often the screens are told that a file goes on.
const TELL_EVERY: Duration = Duration::from_millis(200);
/// Smaller files are ready before anyone can read how far they are.
const SHOWN_FROM: u64 = 8 * 1024 * 1024;

/// What happens to a file now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferStage {
    /// It is encrypted before it leaves.
    Preparing,
    /// It travels.
    Moving,
    /// Everything has travelled: it is verified.
    Checking,
}

/// A file on its way.
#[derive(Clone, PartialEq, Eq)]
pub struct Transfer {
    /// Its identifier, for [`App::cancel`]. For a file that is sent, it is the one of its exchange.
    pub id: String,
    /// This device sends it.
    pub is_sent: bool,
    /// The device it comes from, or those it goes to.
    pub device: String,
    /// Its name.
    pub name: String,
    /// What happens to it.
    pub stage: TransferStage,
    /// How many bytes were treated.
    pub done: u64,
    /// How many there are.
    pub length: u64,
    /// How many bytes are treated each second, or 0 if it is not known yet.
    pub speed: u64,
}

impl std::fmt::Debug for Transfer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Transfer({}, {:?}, {} of {} bytes)", self.id, self.stage, self.done, self.length)
    }
}

/// How fast each transfer goes.
#[derive(Debug, Default)]
pub(super) struct Meters(BTreeMap<String, VecDeque<(u64, u64)>>);

impl Meters {
    /// Measures the speed of these transfers, and forgets the others.
    pub(super) fn measure(&mut self, transfers: &mut [Transfer], now: u64) {
        self.0.retain(|id, _| transfers.iter().any(|transfer| transfer.id == *id));
        for transfer in transfers {
            let samples = self.0.entry(transfer.id.clone()).or_default();
            if samples.back().is_some_and(|(_, done)| *done > transfer.done) {
                samples.clear();
            }
            samples.push_back((now, transfer.done));
            while samples.len() > 2
                && samples.front().is_some_and(|(time, _)| now.saturating_sub(*time) > MEASURED_OVER)
            {
                samples.pop_front();
            }
            let (since, before) = samples.front().copied().unwrap_or((now, transfer.done));
            let bytes = transfer.done.saturating_sub(before).saturating_mul(1_000);
            transfer.speed = bytes.checked_div(now.saturating_sub(since)).unwrap_or(0);
        }
    }
}

/// A file that is encrypted before it leaves.
#[derive(Debug)]
pub(super) struct Preparing {
    pub(super) id: String,
    pub(super) device: String,
    pub(super) name: String,
    pub(super) length: u64,
    done: AtomicU64,
    is_cancelled: AtomicBool,
}

impl Preparing {
    pub(super) fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
    }

    fn transfer(&self) -> Transfer {
        Transfer {
            id: self.id.clone(),
            is_sent: true,
            device: self.device.clone(),
            name: self.name.clone(),
            stage: TransferStage::Preparing,
            done: self.done.load(Ordering::Relaxed),
            length: self.length,
            speed: 0,
        }
    }
}

/// Reads a file that is encrypted, and tells how far it is.
struct Watched<'a> {
    file: File,
    preparing: &'a Preparing,
    inner: &'a Inner,
    told_at: Instant,
}

impl Read for Watched<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.preparing.is_cancelled.load(Ordering::Relaxed) {
            return Err(Error::from(ErrorKind::Other));
        }
        let read = self.file.read(buffer)?;
        self.preparing.done.fetch_add(u64::try_from(read).unwrap_or(0), Ordering::Relaxed);
        if self.told_at.elapsed() >= TELL_EVERY {
            self.told_at = Instant::now();
            self.inner.config.platform.changed();
        }
        Ok(read)
    }
}

impl Inner {
    /// Encrypts a file on this thread. It stays among the files that are prepared until [`Self::end_preparing`].
    pub(super) fn seal(
        &self,
        preparation: engine::Preparation,
        path: &Path,
        (id, device, name): (String, String, String),
    ) -> Result<(Arc<Preparing>, engine::Prepared)> {
        let (done, is_cancelled) = (AtomicU64::new(0), AtomicBool::new(false));
        let preparing = Arc::new(Preparing { id, device, name, length: preparation.total(), done, is_cancelled });
        if preparing.length >= SHOWN_FROM {
            self.shared().preparing.push(Arc::clone(&preparing));
            self.config.platform.changed();
        }
        let sealed = preparation.seal(|| {
            Ok(Watched { file: File::open(path)?, preparing: &preparing, inner: self, told_at: Instant::now() })
        });
        match sealed {
            Ok(prepared) => Ok((preparing, prepared)),
            Err(error) => {
                let was_wanted = self.end_preparing(&preparing);
                self.config.platform.changed();
                Err(if was_wanted { error.into() } else { Failure::Cancelled })
            }
        }
    }

    /// Returns whether the file must still leave. After this, the person can only stop its exchange.
    pub(super) fn end_preparing(&self, preparing: &Preparing) -> bool {
        let mut shared = self.shared();
        shared.preparing.retain(|other| other.id != preparing.id);
        !preparing.is_cancelled.load(Ordering::Relaxed)
    }

    /// The files that are on their way now, as the engine says it.
    pub(super) fn moving(&self, transfers: Vec<engine::Transfer>, meters: &mut Meters) {
        let mut shown: Vec<Transfer> = Vec::new();
        for engine::Transfer { item, is_sent, device, name, done, length } in transfers {
            let transfer = if is_sent {
                let Some((id, device, name)) = self.shared().history.file_of(item) else { continue };
                // The same file can go to several devices.
                if let Some(same) = shown.iter_mut().find(|transfer| transfer.id == id) {
                    same.done = same.done.saturating_add(done);
                    same.length = same.length.saturating_add(length);
                    continue;
                }
                (id, device, name)
            } else {
                let id = hex(item.as_bytes());
                // It can come both ways.
                if let Some(same) = shown.iter_mut().find(|transfer| transfer.id == id) {
                    if done > same.done {
                        (same.done, same.length) = (done, length);
                    }
                    continue;
                }
                let name = super::host::safe_name(name.as_deref().unwrap_or_default());
                (id, device.map_or_else(String::new, |device| self.name_of(device)), name)
            };
            let (id, device, name) = transfer;
            shown.push(Transfer { id, is_sent, device, name, stage: TransferStage::Moving, done, length, speed: 0 });
        }
        for transfer in &mut shown {
            transfer.done = transfer.done.min(transfer.length);
            if transfer.done == transfer.length {
                transfer.stage = TransferStage::Checking;
            }
        }
        meters.measure(&mut shown, self.config.platform.clock().steady);
        self.shared().moving = shown;
        self.config.platform.changed();
    }
}

impl App {
    /// The large files on their way.
    pub(super) fn transfers(&self) -> Vec<Transfer> {
        let shared = self.inner.shared();
        let preparing = shared.preparing.iter().map(|preparing| preparing.transfer());
        preparing.chain(shared.moving.iter().cloned()).collect()
    }

    /// Stops a transfer, or something that waits for a device: its sender or its recipients are told. The devices that
    /// already have it keep it.
    ///
    /// # Errors
    /// If there is nothing to stop anymore.
    pub fn cancel(&self, id: &str) -> Result<()> {
        if let Some(preparing) = self.inner.shared().preparing.iter().find(|preparing| preparing.id == id) {
            preparing.cancel();
            return Ok(());
        }
        let (exchange, inner) = (id.to_owned(), Arc::clone(&self.inner));
        // The main loop looks for it: a file that was just prepared is recorded there.
        let is_sent = self.inner.run(move |engine, clock| {
            let items = inner.shared().history.sending(&exchange).map_or_else(Vec::new, Sending::awaited);
            for item in &items {
                engine.cancel(*item, clock)?;
                inner.followed(*item, Step::Cancelled);
            }
            Ok(!items.is_empty())
        })?;
        if is_sent {
            return Ok(());
        }
        let item = item_id(id)?;
        self.inner.run(move |engine, clock| engine.refuse(item, clock)).map_err(|_| Failure::NotFound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_speed_is_the_one_of_the_last_seconds() {
        let mut meters = Meters::default();
        let mut measure = |done, now| {
            let (id, device, name) = ("a".to_owned(), String::new(), String::new());
            let stage = TransferStage::Moving;
            let mut transfers = [Transfer { id, is_sent: true, device, name, stage, done, length: 100_000, speed: 0 }];
            meters.measure(&mut transfers, now);
            transfers[0].speed
        };
        assert_eq!(measure(0, 0), 0);
        assert_eq!(measure(1_000, 500), 2_000);
        for second in 1..=10 {
            measure(1_000 + 100 * second, 1_000 * second);
        }
        assert_eq!(measure(2_100, 11_000), 100);
        // It started again.
        assert_eq!(measure(50, 12_000), 0);
        assert_eq!(measure(100, 12_050), 1_000);
    }
}
