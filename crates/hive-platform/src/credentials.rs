//! A local model server's key in the Windows Credential Manager (Phase 7b.26, item 258; the spec's
//! pillar 1 amendment of 2026-11-11). Hive writes a generic credential under a target name of its
//! own, only on the user's act in Settings, and reads it as a local session is warmed or sent to
//! (off core's state lock) and on a Test. Off
//! Windows there is no store: saving fails and reading finds nothing.

use std::io;

/// The prefix of every target name Hive writes, so its credentials are told apart from others'.
pub const TARGET_PREFIX: &str = "Hive/local-server/";

/// The target name for server `id`.
pub fn target(id: &str) -> String {
    format!("{TARGET_PREFIX}{id}")
}

/// Saves `secret` as server `id`'s key, replacing one saved before.
pub fn save_key(id: &str, secret: &str) -> io::Result<()> {
    imp::save(&target(id), secret)
}

/// Server `id`'s key, or `None` when none is saved.
pub fn read_key(id: &str) -> io::Result<Option<String>> {
    imp::read(&target(id))
}

/// Removes server `id`'s key; removing one that is not there is not an error.
pub fn remove_key(id: &str) -> io::Result<()> {
    imp::remove(&target(id))
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::io;

    use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
        CredReadW, CredWriteW,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    pub fn save(target: &str, secret: &str) -> io::Result<()> {
        let mut name = wide(target);
        let mut user = wide("Hive");
        // The secret as UTF-16 without its NUL, as Windows' own tools store a generic secret.
        let mut blob: Vec<u16> = secret.encode_utf16().collect();
        let size = (blob.len() * 2) as u32;
        // SAFETY: an all-zero CREDENTIALW is a valid empty value; the fields set below point into
        // buffers that outlive the call.
        let mut cred: CREDENTIALW = unsafe { std::mem::zeroed() };
        cred.Type = CRED_TYPE_GENERIC;
        cred.TargetName = name.as_mut_ptr();
        cred.UserName = user.as_mut_ptr();
        cred.CredentialBlobSize = size;
        cred.CredentialBlob = blob.as_mut_ptr().cast();
        cred.Persist = CRED_PERSIST_LOCAL_MACHINE;
        // SAFETY: `cred` and the buffers it points into are valid for the call.
        let ok = unsafe { CredWriteW(&cred, 0) };
        // The copy of the secret is wiped before its buffer goes.
        blob.iter_mut().for_each(|c| *c = 0);
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn read(target: &str) -> io::Result<Option<String>> {
        let name = wide(target);
        let mut found: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `name` is NUL-terminated; on success `found` points to a credential CredFree frees.
        let ok = unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) };
        if ok == 0 {
            // SAFETY: reads this thread's last error, just set.
            let code = unsafe { GetLastError() };
            return if code == ERROR_NOT_FOUND {
                Ok(None)
            } else {
                Err(io::Error::from_raw_os_error(code as i32))
            };
        }
        // SAFETY: CredReadW succeeded, so `found` is a valid credential until CredFree.
        let secret = unsafe {
            let cred = &*found;
            // An empty secret comes back with no blob: a null pointer no slice may be made from.
            let secret = if cred.CredentialBlob.is_null() || cred.CredentialBlobSize < 2 {
                String::new()
            } else {
                // Read as the bytes it is (7b.43): nothing says the blob is aligned for a
                // u16, and a slice of them made from a pointer that is not is undefined.
                let bytes = std::slice::from_raw_parts(
                    cred.CredentialBlob.cast_const(),
                    cred.CredentialBlobSize as usize,
                );
                let units: Vec<u16> = bytes
                    .chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .collect();
                String::from_utf16_lossy(&units)
            };
            CredFree(found.cast());
            secret
        };
        Ok(Some(secret))
    }

    pub fn remove(target: &str) -> io::Result<()> {
        let name = wide(target);
        // SAFETY: `name` is NUL-terminated and outlives the call.
        if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
            // SAFETY: reads this thread's last error, just set.
            let code = unsafe { GetLastError() };
            if code != ERROR_NOT_FOUND {
                return Err(io::Error::from_raw_os_error(code as i32));
            }
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;

    pub fn save(_target: &str, _secret: &str) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "no credential store off Windows",
        ))
    }

    pub fn read(_target: &str) -> io::Result<Option<String>> {
        Ok(None)
    }

    pub fn remove(_target: &str) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_target_name_is_hives_own() {
        assert_eq!(target("qwen"), "Hive/local-server/qwen");
    }

    /// The store itself: a key saved, read back, replaced and removed, under a test's own id so
    /// the user's credentials are never touched.
    #[cfg(windows)]
    #[test]
    fn a_key_is_saved_read_replaced_and_removed() {
        let id = format!("hive-test-{}", std::process::id());
        assert_eq!(read_key(&id).unwrap(), None);
        save_key(&id, "first-secret").unwrap();
        assert_eq!(read_key(&id).unwrap().as_deref(), Some("first-secret"));
        save_key(&id, "second-secret").unwrap();
        assert_eq!(read_key(&id).unwrap().as_deref(), Some("second-secret"));
        remove_key(&id).unwrap();
        assert_eq!(read_key(&id).unwrap(), None);
        remove_key(&id).unwrap();
    }

    /// Review finding 8 (7b.26): a credential with an empty secret comes back with no blob, a null
    /// pointer no slice may be made from; it reads as an empty key.
    #[cfg(windows)]
    #[test]
    fn a_key_with_an_empty_secret_reads_as_empty() {
        let id = format!("hive-test-empty-{}", std::process::id());
        save_key(&id, "").unwrap();
        let read = read_key(&id);
        remove_key(&id).unwrap();
        assert_eq!(read.unwrap().as_deref(), Some(""));
    }
}
