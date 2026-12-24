//! Finds the new versions of the apps on GitHub, and downloads them.
//!
//! Each published version has a small file that says what it contains. It comes from GitHub over TLS, like the files:
//! what GitHub serves is trusted (`docs/threat-model.md`). Android also refuses an app that has another signature.

use crate::app::{Failure, Result};
use crate::web;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read as _, Write as _};
use std::path::Path;

/// Always the last version that was published, without those to try.
const LATEST: &str = "https://github.com/JibrilFr/navette/releases/latest/download";
const MAX_MANIFEST_LEN: u64 = 64 * 1024;
/// No version is that large.
const MAX_FILE_LEN: u64 = 512 * 1024 * 1024;

/// For which app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    /// The phones and the tablets.
    Android,
    /// The computers.
    Windows,
}

/// A version that is newer than this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    /// Its number, like `1.2.3`.
    pub version: String,
    /// Where its file is.
    pub address: String,
    /// The length of its file, in bytes.
    pub length: u64,
    /// The SHA-256 of its file, in hexadecimal.
    pub hash: String,
}

/// What a published version contains.
#[derive(Deserialize)]
struct Manifest {
    version: String,
    files: BTreeMap<String, Published>,
}

#[derive(Deserialize)]
struct Published {
    name: String,
    length: u64,
    sha256: String,
}

/// Asks GitHub whether there is a version newer than `current`. It waits for the answer.
///
/// # Errors
/// If GitHub cannot be reached, or if what it says makes no sense.
pub fn check(current: &str, system: System) -> Result<Option<Update>> {
    let response = web::agent().get(format!("{LATEST}/latest.json")).call().map_err(web::unreachable)?;
    let answer = web::read(response, MAX_MANIFEST_LEN)?;
    match answer.status {
        200 => newer(&answer.body, current, system),
        // Nothing was published yet.
        404 => Ok(None),
        _ => Err(Failure::Unreachable),
    }
}

fn newer(manifest: &[u8], current: &str, system: System) -> Result<Option<Update>> {
    let Manifest { version, mut files } = serde_json::from_slice(manifest).map_err(|_| Failure::Unexpected)?;
    let is_newer = numbers(&version).ok_or(Failure::Unexpected)? > numbers(current).ok_or(Failure::Unexpected)?;
    let key = match system {
        System::Android => "android",
        System::Windows => "windows",
    };
    let Some(Published { name, length, sha256 }) = files.remove(key).filter(|_| is_newer) else { return Ok(None) };
    let is_name = |letter: char| letter.is_ascii_alphanumeric() || "-._".contains(letter);
    let is_right = !name.is_empty() && name.chars().all(is_name) && length <= MAX_FILE_LEN && sha256.len() == 64;
    if !is_right {
        return Err(Failure::Unexpected);
    }
    // The file of this version, even if another one is published meanwhile.
    let address = format!("https://github.com/JibrilFr/navette/releases/download/v{version}/{name}");
    Ok(Some(Update { version, address, length, hash: sha256.to_ascii_lowercase() }))
}

/// `1.2.3` as numbers. What follows, as in `1.2.3-dev`, does not count.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('-').next()?.split('.').map(str::parse);
    let numbers = [parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?];
    parts.next().is_none().then_some(numbers)
}

/// Downloads an update to `path`, and checks that it is what was published. `progress` receives how many bytes are
/// there, and returns false to stop. Nothing is left at `path` if it fails.
///
/// # Errors
/// If GitHub cannot be reached, if the disk is full, if the file is not the right one, or if it was stopped.
pub fn download(update: &Update, path: &Path, progress: impl FnMut(u64) -> bool) -> Result<()> {
    let response = web::agent().get(&update.address).call().map_err(web::unreachable)?;
    if response.status().as_u16() != 200 {
        return Err(Failure::Unreachable);
    }
    let result = write(update, response.into_body().into_reader(), path, progress);
    if result.is_err() {
        // It may not even exist.
        let _ = std::fs::remove_file(path);
    }
    result
}

fn write(update: &Update, from: impl std::io::Read, path: &Path, mut progress: impl FnMut(u64) -> bool) -> Result<()> {
    let storage = |_| Failure::Storage;
    let mut file = File::create(path).map_err(storage)?;
    let mut from = from.take(update.length + 1);
    let (mut hash, mut done, mut buffer) = (Sha256::new(), 0_u64, vec![0; 64 * 1024]);
    loop {
        let count = from.read(&mut buffer).map_err(web::unreachable)?;
        let Some(bytes) = buffer.get(..count).filter(|bytes| !bytes.is_empty()) else { break };
        hash.update(bytes);
        file.write_all(bytes).map_err(storage)?;
        done += u64::try_from(count).map_err(|_| Failure::Unexpected)?;
        if !progress(done) {
            return Err(Failure::Cancelled);
        }
    }
    file.sync_all().map_err(storage)?;
    let hash = crate::app::hex(&hash.finalize());
    if done == update.length && hash == update.hash { Ok(()) } else { Err(Failure::Damaged) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(version: &str, name: &str) -> Vec<u8> {
        let hash = "AB".repeat(32);
        let file = format!(r#"{{"name":"{name}","length":10,"sha256":"{hash}","later":1}}"#);
        format!(r#"{{"version":"{version}","files":{{"windows":{file}}},"later":true}}"#).into_bytes()
    }

    fn found(version: &str, current: &str) -> Option<String> {
        newer(&manifest(version, "Navette.exe"), current, System::Windows).unwrap().map(|update| update.version)
    }

    #[test]
    fn only_a_newer_version_is_proposed() {
        assert_eq!(found("0.10.0", "0.9.9").as_deref(), Some("0.10.0"));
        assert_eq!(found("1.0.0", "0.9.9-dev").as_deref(), Some("1.0.0"));
        for current in ["0.1.0", "0.1.1", "0.1.0-dev", "1.0.0"] {
            assert_eq!(found("0.1.0", current), None, "{current}");
        }
    }

    #[test]
    fn it_says_where_the_file_is() {
        let update = newer(&manifest("0.2.0", "Navette-0.2.0.exe"), "0.1.0", System::Windows).unwrap().unwrap();
        let address = "https://github.com/JibrilFr/navette/releases/download/v0.2.0/Navette-0.2.0.exe";
        assert_eq!((update.address.as_str(), update.length, update.hash), (address, 10, "ab".repeat(32)));
        assert_eq!(newer(&manifest("0.2.0", "a"), "0.1.0", System::Android), Ok(None), "not for this system");
    }

    #[test]
    fn what_makes_no_sense_is_refused() {
        for (version, name) in [("0.2", "a"), ("x.y.z", "a"), ("0.2.0", "../a"), ("0.2.0", "a?b"), ("0.2.0", "")] {
            assert!(newer(&manifest(version, name), "0.1.0", System::Windows).is_err(), "{version} {name}");
        }
        assert!(newer(b"<html>", "0.1.0", System::Windows).is_err());
    }

    #[test]
    fn only_the_right_file_is_kept() {
        let path = tempfile::tempdir().unwrap().path().join("update");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let hash = crate::app::hex(&Sha256::digest(b"the update"));
        let update = Update { version: String::new(), address: String::new(), length: 10, hash };
        assert_eq!(write(&update, &b"the update"[..], &path, |_| true), Ok(()));
        for wrong in [&b"the updatf"[..], b"the updat", b"the update!"] {
            assert_eq!(write(&update, wrong, &path, |_| true), Err(Failure::Damaged));
        }
        assert_eq!(write(&update, &b"the update"[..], &path, |_| false), Err(Failure::Cancelled));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
