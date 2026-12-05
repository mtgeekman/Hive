//! Whether another process holds a file open (7b.46 re-review): a WebView2 browser holds its
//! profile's `lockfile` for as long as it runs, so a profile is copied only once it lets go.

use std::path::Path;

/// True while another handle holds `path` open: an open asking to share nothing fails with a
/// sharing violation. False when it opens, or is not there, or fails for any other reason.
pub fn held_open(path: &Path) -> bool {
    imp::held_open(path)
}

#[cfg(windows)]
mod imp {
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::Path;

    /// `ERROR_SHARING_VIOLATION`.
    const SHARING_VIOLATION: i32 = 32;

    pub(super) fn held_open(path: &Path) -> bool {
        match std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)
        {
            Ok(_) => false,
            Err(e) => e.raw_os_error() == Some(SHARING_VIOLATION),
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    pub(super) fn held_open(_path: &Path) -> bool {
        false
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn a_file_held_open_by_another_handle_reads_held() {
        let dir = std::env::temp_dir().join(format!("hive-held-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lock = dir.join("lockfile");
        std::fs::write(&lock, "").unwrap();
        assert!(!held_open(&lock));
        let holder = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&lock)
            .unwrap();
        assert!(held_open(&lock));
        drop(holder);
        assert!(!held_open(&lock));
        assert!(!held_open(&dir.join("not-there")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
