//! The journal data key, sealed for the scheduler service.
//!
//! The journal is encrypted with a key that the user unlocks with a password.
//! The service runs in its own account and never sees a password, yet it has
//! to write a journal row for every scheduled run. So the application seals
//! the *same* data key with DPAPI (machine scope, bound to this machine and
//! its boot key) and stores the blob next to the data folder:
//!
//! ```text
//! data/service/journal.secret
//! ```
//!
//! The service unprotects it on start and after the file changes (the key is
//! replaced when the user resets the journal).
//!
//! **What the seal means.** Machine scope is readable by any process on this
//! machine that can read the file, and an administrator can always read it.
//! The blob does not survive a copy to another computer, so the password
//! keeps protecting offline copies of the folder; it does not protect the
//! journal from another local account that already has access to the folder
//! (see SECURITY.md). Deleting the file only disables scheduled-run records:
//! the rest of the journal is untouched.

use deck_history::JournalKey;
use std::path::{Path, PathBuf};

/// Where the sealed data key of the service lives, relative to the root.
pub fn path(root: &Path) -> PathBuf {
    root.join("data").join("service").join("journal.secret")
}

/// True when the service has a sealed key it can use.
pub fn exists(root: &Path) -> bool {
    path(root).exists()
}

/// Removes the sealed key. Scheduled runs stop writing the journal until the
/// application writes the key again (unlock, password change, reset).
pub fn remove(root: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path(root)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::io::Error;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_LOCAL_MACHINE, CRYPT_INTEGER_BLOB,
    };

    /// Seals the key for this machine. `CRYPTPROTECT_LOCAL_MACHINE` makes the
    /// blob readable by the service account without any user profile.
    fn seal(key: &JournalKey) -> Result<Vec<u8>, String> {
        unsafe {
            let input = CRYPT_INTEGER_BLOB {
                cbData: key.as_bytes().len() as u32,
                pbData: key.as_bytes().as_ptr() as *mut u8,
            };
            let mut output = CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: std::ptr::null_mut(),
            };
            let ok = CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_LOCAL_MACHINE,
                &mut output,
            );
            if ok == 0 {
                return Err(Error::last_os_error().to_string());
            }
            let blob =
                std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            let _ = LocalFree(output.pbData as *mut std::ffi::c_void);
            Ok(blob)
        }
    }

    fn unseal(blob: &[u8]) -> Result<JournalKey, String> {
        if blob.is_empty() {
            return Err("Ключ службы пуст".into());
        }
        unsafe {
            let input = CRYPT_INTEGER_BLOB {
                cbData: blob.len() as u32,
                pbData: blob.as_ptr() as *mut u8,
            };
            let mut output = CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: std::ptr::null_mut(),
            };
            let ok = CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_LOCAL_MACHINE,
                &mut output,
            );
            if ok == 0 {
                return Err(Error::last_os_error().to_string());
            }
            let bytes =
                std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            let _ = LocalFree(output.pbData as *mut std::ffi::c_void);
            JournalKey::from_bytes(&bytes).map_err(|e| e.to_string())
        }
    }

    /// Writes the sealed key for the service (called after the journal is
    /// unlocked or its password is changed or reset).
    pub fn write(root: &Path, key: &JournalKey) -> Result<(), String> {
        let blob = seal(key)?;
        let target = path(root);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "Не удалось создать папку ключа службы {}: {e}",
                    parent.display()
                )
            })?;
        }
        // A temporary file plus a rename: the service never reads a half
        // written key and cannot fail a run because of a partial write.
        let tmp = target.with_extension(format!("secret.{}.tmp", std::process::id()));
        std::fs::write(&tmp, &blob)
            .map_err(|e| format!("Не удалось записать ключ службы: {e}"))?;
        std::fs::rename(&tmp, &target).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("Не удалось сохранить ключ службы: {e}")
        })
    }

    /// Reads the sealed key: used by the service on start and after a change.
    pub fn read(root: &Path) -> Result<JournalKey, String> {
        let target = path(root);
        let blob = std::fs::read(&target).map_err(|e| {
            format!(
                "Ключ службы недоступен ({}): {e}. Задайте пароль журнала в настройках ScriptDeck.",
                target.display()
            )
        })?;
        unseal(&blob)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_sealed_key_is_readable_back_and_does_not_contain_the_key() {
            let dir = tempfile::tempdir().unwrap();
            let key = JournalKey::generate();
            write(dir.path(), &key).unwrap();
            assert!(exists(dir.path()));
            let read_back = read(dir.path()).unwrap();
            assert_eq!(read_back.as_bytes(), key.as_bytes());
            let blob = std::fs::read(path(dir.path())).unwrap();
            assert!(
                !blob
                    .windows(key.as_bytes().len())
                    .any(|window| window == key.as_bytes()),
                "the sealed blob must not contain the raw key"
            );
            remove(dir.path()).unwrap();
            assert!(!exists(dir.path()));
            assert!(read(dir.path()).is_err());
        }
    }
}

#[cfg(windows)]
pub use platform::{read, write};

/// Sealing is a Windows feature: elsewhere the service does not exist, and
/// the journal stays password-only.
#[cfg(not(windows))]
pub fn write(_: &Path, _: &JournalKey) -> Result<(), String> {
    Err("Запечатывание ключа для службы поддерживается только в Windows".into())
}

#[cfg(not(windows))]
pub fn read(_: &Path) -> Result<JournalKey, String> {
    Err("Служба планировщика поддерживается только в Windows".into())
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn sealing_is_reported_as_windows_only() {
        let dir = tempfile::tempdir().unwrap();
        let key = JournalKey::generate();
        assert!(write(dir.path(), &key).is_err());
        assert!(!exists(dir.path()));
        assert!(read(dir.path()).is_err());
        // Removal of a key that was never written is not an error.
        remove(dir.path()).unwrap();
    }
}
