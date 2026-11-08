//! The `hive://` link scheme for the user (Phase 7b.24, item 244): `HKCU\Software\Classes\hive`,
//! whose open command starts Hive with the link, which the running Hive is then handed
//! ([`crate::hand_over`]). Written and removed only by the Settings switch, the user's own act
//! (spec amendment 2026-11-07); the key routes Hive's own scheme and nothing else. Off Windows,
//! where v1 does not ship, it refuses.

use std::io;
use std::path::{Path, PathBuf};

/// Where Windows looks up the scheme for the user, under `HKEY_CURRENT_USER`.
pub const SCHEME_KEY: &str = r"Software\Classes\hive";

/// The open command for `exe`: the program quoted, then the link (`%1`) quoted.
pub fn open_command(exe: &Path) -> String {
    format!("\"{}\" \"%1\"", exe.display())
}

/// Registers `hive://` to start `exe`, under `key` (below `HKEY_CURRENT_USER`; [`SCHEME_KEY`]
/// but in tests), replacing what was there.
pub fn register_scheme(key: &str, exe: &Path) -> io::Result<()> {
    imp::register(key, exe)
}

/// Takes `key` and everything below it away; nothing to do when it is not there.
pub fn unregister_scheme(key: &str) -> io::Result<()> {
    imp::unregister(key)
}

/// The program `key`'s open command starts, when the scheme is registered there.
pub fn registered_program(key: &str) -> Option<PathBuf> {
    let command = imp::open_command_of(key)?;
    let rest = command.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(PathBuf::from(&rest[..end]))
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
    };

    fn wide(text: &str) -> Vec<u16> {
        std::ffi::OsStr::new(text)
            .encode_wide()
            .chain(Some(0))
            .collect()
    }

    /// Sets the string `value` (none: the key's default) of `key`, making the key when missing.
    fn set(key: &str, value: Option<&str>, data: &str) -> io::Result<()> {
        let key = wide(key);
        let name = value.map(wide);
        let data = wide(data);
        // SAFETY: every string is NUL-terminated and outlives the call; the size is the data's,
        // NUL included, in bytes.
        let code = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            )
        };
        if code == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(code as i32))
        }
    }

    pub fn register(key: &str, exe: &Path) -> io::Result<()> {
        set(key, None, "URL:Hive link")?;
        set(key, Some("URL Protocol"), "")?;
        set(
            &format!(r"{key}\shell\open\command"),
            None,
            &super::open_command(exe),
        )
    }

    pub fn unregister(key: &str) -> io::Result<()> {
        let key = wide(key);
        // SAFETY: `key` is NUL-terminated and outlives the call.
        let code = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
        if code == ERROR_SUCCESS || code == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(code as i32))
        }
    }

    pub fn open_command_of(key: &str) -> Option<String> {
        let key = wide(&format!(r"{key}\shell\open\command"));
        let mut buf = vec![0u16; 2048];
        let mut size = (buf.len() * 2) as u32;
        // SAFETY: `key` is NUL-terminated; `buf` holds `size` bytes, which the call may fill.
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                std::ptr::null(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if code != ERROR_SUCCESS {
            return None;
        }
        let len = (size as usize / 2).saturating_sub(1);
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;
    use std::path::Path;

    fn refused() -> io::Error {
        io::Error::new(io::ErrorKind::Unsupported, "hive:// links need Windows")
    }

    pub fn register(_key: &str, _exe: &Path) -> io::Result<()> {
        Err(refused())
    }

    pub fn unregister(_key: &str) -> io::Result<()> {
        Err(refused())
    }

    pub fn open_command_of(_key: &str) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_open_command_quotes_the_program_and_the_link() {
        assert_eq!(
            open_command(Path::new(r"C:\Program Files\Hive\hive-app.exe")),
            r#""C:\Program Files\Hive\hive-app.exe" "%1""#
        );
    }

    /// On a scratch key of the test's own under HKCU\Software, taken away after, never the real
    /// one ([`SCHEME_KEY`]).
    #[cfg(windows)]
    #[test]
    fn the_scheme_is_registered_read_back_and_taken_away() {
        let key = format!(r"Software\Hive-tests-{}\hive", std::process::id());
        let exe = Path::new(r"C:\Users\me\AppData\Local\Programs\Hive\hive-app.exe");
        assert_eq!(registered_program(&key), None);
        register_scheme(&key, exe).unwrap();
        assert_eq!(registered_program(&key).as_deref(), Some(exe));
        unregister_scheme(&key).unwrap();
        assert_eq!(registered_program(&key), None);
        // Again: nothing there is no failure.
        unregister_scheme(&key).unwrap();
        unregister_scheme(&format!(r"Software\Hive-tests-{}", std::process::id())).unwrap();
    }
}
