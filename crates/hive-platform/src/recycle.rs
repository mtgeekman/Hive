//! Moving files to the Recycle Bin (item 169), through the shell's own delete with undo. Where a
//! drive has no Recycle Bin or a file is too large for one, Windows asks first rather than deleting
//! outright. Off Windows, where v1 does not ship, it refuses, so nothing is ever deleted there.

use std::io;
use std::path::PathBuf;

/// Moves `paths`, files or folders, each absolute, to the Recycle Bin. Blocks until done, and for
/// as long as Windows's question stands if it asks one, so call it off the async threads.
pub fn recycle(paths: &[PathBuf]) -> io::Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    if let Some(path) = paths.iter().find(|path| !path.is_absolute()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a whole path", path.display()),
        ));
    }
    imp::recycle(paths)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;

    use windows_sys::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
        FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW,
    };

    pub fn recycle(paths: &[PathBuf]) -> io::Result<()> {
        // The list the call takes: each path ended by a NUL, and the whole by one more.
        let mut from: Vec<u16> = Vec::new();
        for path in paths {
            from.extend(path.as_os_str().encode_wide());
            from.push(0);
        }
        from.push(0);
        let mut operation = SHFILEOPSTRUCTW {
            hwnd: std::ptr::null_mut(),
            wFunc: FO_DELETE,
            pFrom: from.as_ptr(),
            pTo: std::ptr::null(),
            // No question for an ordinary move, which the user asked for already; the one for a
            // file that would be gone for good stays (`FOF_WANTNUKEWARNING`).
            fFlags: (FOF_ALLOWUNDO
                | FOF_NOCONFIRMATION
                | FOF_NOERRORUI
                | FOF_SILENT
                | FOF_WANTNUKEWARNING) as u16,
            fAnyOperationsAborted: 0,
            hNameMappings: std::ptr::null_mut(),
            lpszProgressTitle: std::ptr::null(),
        };
        // SAFETY: `from` is double-NUL-terminated and outlives the call; the other pointers are
        // null, which the call allows for a delete with no window.
        let code = unsafe { SHFileOperationW(&mut operation) };
        if code != 0 {
            return Err(io::Error::other(format!(
                "Windows could not move them to the Recycle Bin (code {code})"
            )));
        }
        if operation.fAnyOperationsAborted != 0 {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "the move to the Recycle Bin was stopped, so some may remain",
            ));
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;
    use std::path::PathBuf;

    pub fn recycle(_paths: &[PathBuf]) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "there is no Recycle Bin on this system",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_to_move_asks_nothing_of_the_system() {
        recycle(&[]).unwrap();
    }

    #[test]
    fn a_relative_path_is_refused_before_the_system_sees_it() {
        let dir = std::env::temp_dir().join(format!("hive-recycle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let name = dir.join("kept.txt");
        std::fs::write(&name, b"kept").unwrap();
        let err = recycle(&[PathBuf::from("kept.txt")]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(name.is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Puts a real file in the real Recycle Bin, so it runs only by hand:
    /// `cargo test -p hive-platform recycle::tests::a_file -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore = "leaves a small file in the user's Recycle Bin"]
    fn a_file_and_a_folder_leave_their_place() {
        let dir = std::env::temp_dir().join(format!("hive-recycle-real-{}", std::process::id()));
        let folder = dir.join("session");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("inside.txt"), b"x").unwrap();
        let file = dir.join("session.jsonl");
        std::fs::write(&file, b"{}").unwrap();
        recycle(&[file.clone(), folder.clone()]).unwrap();
        assert!(!file.exists());
        assert!(!folder.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
