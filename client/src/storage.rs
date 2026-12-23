//! What a device keeps across restarts. Secrets go to the protected storage of the platform; everything else goes to
//! files, encrypted with a key that is in that storage.

use crate::{Error, Result};
use chacha20poly1305::aead::{Aead as _, KeyInit as _, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use navette_core::rng;
use std::fs::{self, File};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// The protected storage of the platform: keys wrapped by the Android Keystore, or by DPAPI on Windows.
///
/// Deleting a secret MUST make it impossible to read again, even from an old copy of the files.
pub trait SecretStore: Send + Sync {
    /// Reads a secret, or returns `None` if there is none with this name.
    ///
    /// # Errors
    /// If the storage does not work.
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>>;
    /// Writes a secret, instead of the previous one.
    ///
    /// # Errors
    /// If the storage does not work.
    fn set(&self, name: &str, secret: &[u8]) -> Result<()>;
    /// Erases a secret for good. Nothing happens if there is none.
    ///
    /// # Errors
    /// If the storage does not work.
    fn delete(&self, name: &str) -> Result<()>;
}

impl SecretStore for std::sync::Arc<dyn SecretStore> {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        (**self).get(name)
    }
    fn set(&self, name: &str, secret: &[u8]) -> Result<()> {
        (**self).set(name, secret)
    }
    fn delete(&self, name: &str) -> Result<()> {
        (**self).delete(name)
    }
}

const FILE_KEY: &str = "file-key";
const NONCE_LEN: usize = 24;

/// The files and the secrets of a device.
pub struct Storage {
    secrets: Box<dyn SecretStore>,
    directory: PathBuf,
    file_key: Zeroizing<[u8; 32]>,
}

impl Storage {
    /// Opens the storage in this directory, which belongs to Navette only.
    ///
    /// # Errors
    /// If the directory or the protected storage cannot be used.
    pub fn open(secrets: Box<dyn SecretStore>, directory: PathBuf) -> Result<Self> {
        fs::create_dir_all(&directory)?;
        let file_key = if let Some(key) = secrets.get(FILE_KEY)? {
            Zeroizing::new(key.as_slice().try_into().map_err(|_| Error::Damaged)?)
        } else {
            let key: Zeroizing<[u8; 32]> = Zeroizing::new(random()?);
            secrets.set(FILE_KEY, key.as_slice())?;
            key
        };
        Ok(Self { secrets, directory, file_key })
    }

    /// The secrets.
    #[must_use]
    pub fn secrets(&self) -> &dyn SecretStore {
        &*self.secrets
    }

    /// Reads a file, or returns `None` if it does not exist.
    ///
    /// # Errors
    /// If it cannot be read, or was changed.
    pub fn read(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let bytes = match fs::read(self.directory.join(name)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let (nonce, sealed) = bytes.split_first_chunk::<NONCE_LEN>().ok_or(Error::Damaged)?;
        let payload = Payload { msg: sealed, aad: name.as_bytes() };
        let opened = self.cipher().decrypt(&XNonce::from(*nonce), payload).map_err(|_| Error::Damaged)?;
        Ok(Some(Zeroizing::new(opened)))
    }

    /// Deletes a file, if it exists.
    ///
    /// # Errors
    /// If it cannot be deleted.
    pub fn remove(&self, name: &str) -> Result<()> {
        match fs::remove_file(self.directory.join(name)) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    /// Writes a file, instead of the previous one. After a crash, either the old or the new content is there.
    ///
    /// # Errors
    /// If it cannot be written.
    pub fn write(&self, name: &str, content: &[u8]) -> Result<()> {
        let nonce: [u8; NONCE_LEN] = random()?;
        let payload = Payload { msg: content, aad: name.as_bytes() };
        let sealed = self.cipher().encrypt(&XNonce::from(nonce), payload).map_err(|_| Error::Damaged)?;
        let temporary = self.directory.join(format!("{name}.new"));
        let mut file = File::create(&temporary)?;
        file.write_all(&nonce)?;
        file.write_all(&sealed)?;
        file.sync_all()?;
        drop(file);
        fs::rename(temporary, self.directory.join(name))?;
        sync_directory(&self.directory)
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new((&*self.file_key).into())
    }
}

/// Makes sure that the files created or renamed in a directory are still there after a power cut.
#[cfg(unix)]
pub(crate) fn sync_directory(directory: &Path) -> Result<()> {
    Ok(File::open(directory)?.sync_all()?)
}

/// Windows has no such operation: NTFS keeps a journal of these changes.
#[cfg(not(unix))]
#[expect(clippy::unnecessary_wraps, reason = "it can fail on the other systems")]
pub(crate) fn sync_directory(_directory: &Path) -> Result<()> {
    Ok(())
}

impl std::fmt::Debug for Storage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Storage(<redacted>)")
    }
}

fn random<const N: usize>() -> Result<[u8; N]> {
    Ok(rng::random(&mut rng::system_rng()?))
}

/// Secrets kept in memory only, for tests.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    pub(crate) struct MemorySecrets(pub(crate) Arc<Mutex<BTreeMap<String, Vec<u8>>>>);

    impl SecretStore for MemorySecrets {
        fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
            Ok(self.0.lock().unwrap().get(name).cloned().map(Zeroizing::new))
        }
        fn set(&self, name: &str, secret: &[u8]) -> Result<()> {
            self.0.lock().unwrap().insert(name.to_owned(), secret.to_vec());
            Ok(())
        }
        fn delete(&self, name: &str) -> Result<()> {
            self.0.lock().unwrap().remove(name);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::MemorySecrets;
    use super::*;

    #[test]
    fn files_are_encrypted_and_bound_to_their_name() {
        let directory = tempfile::tempdir().unwrap();
        let secrets = MemorySecrets::default();
        let open = || Storage::open(Box::new(secrets.clone()), directory.path().to_owned()).unwrap();
        open().write("book", b"a readable content").unwrap();
        assert_eq!(open().read("book").unwrap().unwrap().as_slice(), b"a readable content");
        assert!(open().read("other").unwrap().is_none());

        let path = directory.path().join("book");
        let bytes = fs::read(&path).unwrap();
        assert!(!bytes.windows(8).any(|window| window == b"readable"));
        fs::write(directory.path().join("other"), &bytes).unwrap();
        assert!(matches!(open().read("other"), Err(Error::Damaged)));
        fs::write(&path, &bytes[..10]).unwrap();
        assert!(matches!(open().read("book"), Err(Error::Damaged)));
    }
}
