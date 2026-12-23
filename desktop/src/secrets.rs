//! The keys, encrypted by Windows for the account of the person (DPAPI).
//!
//! Erasing is best effort: Windows has no key that can be destroyed alone, and a disk can keep old sectors.

use navette_client::Error;
use navette_client::storage::SecretStore;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::path::PathBuf;
use windows_dpapi::{Scope, decrypt_data, encrypt_data};
use zeroize::Zeroizing;

type Result<T> = navette_client::Result<T>;

/// One file for each secret.
pub(crate) struct DpapiStore {
    directory: PathBuf,
}

impl DpapiStore {
    pub(crate) fn new(directory: PathBuf) -> std::io::Result<Self> {
        fs::create_dir_all(&directory)?;
        Ok(Self { directory })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.join(name)
    }
}

impl SecretStore for DpapiStore {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let stored = match fs::read(self.path(name)) {
            Ok(stored) => stored,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        // The name is part of the encryption: a file cannot take the place of another one.
        let secret = decrypt_data(&stored, Scope::User, Some(name.as_bytes())).map_err(|_| Error::Damaged)?;
        Ok(Some(Zeroizing::new(secret)))
    }

    fn set(&self, name: &str, secret: &[u8]) -> Result<()> {
        let stored = encrypt_data(secret, Scope::User, Some(name.as_bytes())).map_err(std::io::Error::other)?;
        let temporary = self.path(&format!("{name}.new"));
        let mut file = File::create(&temporary)?;
        file.write_all(&stored)?;
        file.sync_all()?;
        drop(file);
        fs::rename(temporary, self.path(name))?;
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<()> {
        let path = self.path(name);
        match OpenOptions::new().write(true).open(&path) {
            Ok(mut file) => {
                let length = usize::try_from(file.metadata()?.len()).unwrap_or_default();
                file.write_all(&vec![0; length])?;
                file.sync_all()?;
            }
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        }
        fs::remove_file(path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_read_back_then_erased() {
        let directory = tempfile::tempdir().unwrap();
        let store = DpapiStore::new(directory.path().join("secrets")).unwrap();
        assert!(store.get("one").unwrap().is_none());
        store.set("one", b"first").unwrap();
        store.set("one", b"second").unwrap();
        assert_eq!(store.get("one").unwrap().unwrap().as_slice(), b"second");
        assert!(!fs::read(store.path("one")).unwrap().windows(6).any(|part| part == b"second"));
        store.delete("one").unwrap();
        store.delete("one").unwrap();
        assert!(store.get("one").unwrap().is_none());
    }

    #[test]
    fn a_secret_cannot_take_the_place_of_another() {
        let directory = tempfile::tempdir().unwrap();
        let store = DpapiStore::new(directory.path().to_owned()).unwrap();
        store.set("one", b"first").unwrap();
        fs::copy(store.path("one"), store.path("two")).unwrap();
        assert!(store.get("two").is_err());
    }
}
