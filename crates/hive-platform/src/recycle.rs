//! Moving files to the Recycle Bin (item 169), through the shell's own delete with undo. Where a
//! drive has no Recycle Bin or a file is too large for one, Windows asks first rather than deleting
//! outright. Off Windows, where v1 does not ship, it refuses, so nothing is ever deleted there.

use std::io;
use std::path::{Path, PathBuf};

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
    let paths = paths
        .iter()
        .map(|path| plain(path))
        .collect::<io::Result<Vec<PathBuf>>>()?;
    imp::recycle(&paths)
}

/// Whether Windows reads `name` as another name once it is not in a `\\?\` path: one ending in
/// a dot or a space loses it, and a device's name (`nul`, `con`, `com1`..., with any extension)
/// is the device.
fn renamed_when_plain(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let device = ["con", "prn", "aux", "nul"]
        .iter()
        .any(|d| stem.eq_ignore_ascii_case(d))
        || (stem.len() == 4
            && stem.get(..3).is_some_and(|port| {
                port.eq_ignore_ascii_case("com") || port.eq_ignore_ascii_case("lpt")
            })
            && stem.as_bytes()[3].is_ascii_digit());
    name.ends_with(['.', ' ']) || device
}

/// `path` as the shell's delete takes it: a resolved path's `\\?\C:\...` as `C:\...`, and its
/// `\\?\UNC\server\...` as `\\server\...`. The call refuses the first forms (code 124), and
/// `canonicalize` answers them, so the file pane's every path is one (7b.42). Any other path is
/// left as it is, a `\\?\Volume{...}` one included: it has no plain form to give.
///
/// Refused when the plain form would name another entry (7b.42 review finding 7): a `\\?\` path
/// is taken letter for letter, a plain one is not, so `notes.` made plain is `notes`, and the
/// file moved would not be the one the caller checked.
fn plain(path: &Path) -> io::Result<PathBuf> {
    let Some(text) = path.to_str() else {
        return Ok(path.to_owned());
    };
    // What comes before the names, by its parts: a drive (`C:`), or a share's two empty parts,
    // its server and its share, none of which Windows reads as a file's name.
    let (rest, before) = if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        (format!(r"\\{share}"), 4)
    } else {
        match text.strip_prefix(r"\\?\") {
            // A drive's path: its letter, then the colon.
            Some(rest) if rest.as_bytes().get(1) == Some(&b':') => (rest.to_owned(), 1),
            _ => return Ok(path.to_owned()),
        }
    };
    if let Some(name) = rest
        .split('\\')
        .skip(before)
        .find(|name| renamed_when_plain(name))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "Windows reads the name \"{name}\" as another, so Hive cannot move it to the \
                 Recycle Bin by name; delete it in a terminal"
            ),
        ));
    }
    Ok(PathBuf::from(rest))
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

    #[test]
    fn a_resolved_path_is_handed_over_plain() {
        let plain = |text: &str| {
            plain(Path::new(text))
                .unwrap()
                .to_string_lossy()
                .into_owned()
        };
        assert_eq!(plain(r"\\?\C:\work\notes.txt"), r"C:\work\notes.txt");
        assert_eq!(
            plain(r"\\?\UNC\server\share\notes.txt"),
            r"\\server\share\notes.txt"
        );
        // A path that was plain already, and one with no plain form, go as they came.
        assert_eq!(plain(r"C:\work\notes.txt"), r"C:\work\notes.txt");
        assert_eq!(
            plain(r"\\server\share\notes.txt"),
            r"\\server\share\notes.txt"
        );
        let volume = r"\\?\Volume{26a21bda-a627-11d7-9931-806e6f6e6963}\notes.txt";
        assert_eq!(plain(volume), volume);
    }

    /// 7b.42 review finding 7: a name Windows reads as another once the path is plain is not
    /// handed over, or the file moved would be its neighbour.
    #[test]
    fn a_name_windows_would_read_as_another_is_refused() {
        for odd in [
            r"\\?\C:\work\notes.",
            r"\\?\C:\work\notes ",
            r"\\?\C:\work\inner.\notes.txt",
            r"\\?\C:\work\nul",
            r"\\?\C:\work\NUL.txt",
            r"\\?\C:\work\com1",
            r"\\?\C:\work\Lpt9.log",
            r"\\?\UNC\server\share\con",
        ] {
            let refused = plain(Path::new(odd)).unwrap_err();
            assert_eq!(refused.kind(), io::ErrorKind::InvalidInput, "{odd}");
        }
        // Names that only look like those are the user's own.
        for fine in [
            r"\\?\C:\work\notes.txt",
            r"\\?\C:\work\.gitignore",
            r"\\?\C:\work\console",
            r"\\?\C:\work\com10",
            r"\\?\C:\work\null.txt",
            r"\\?\C:\work\a b\c.d",
            // A share's server and share are not files' names (re-review nit 2).
            r"\\?\UNC\aux\share\a.txt",
            r"\\?\UNC\nas\con\a.txt",
            // Four bytes whose third is inside a letter: read as a name, not cut as a port's.
            "\\\\?\\C:\\work\\ab\u{e9}",
        ] {
            assert!(plain(Path::new(fine)).is_ok(), "{fine}");
        }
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

    /// The file pane's paths are resolved ones, which Windows writes `\\?\C:\...` (7b.42: every
    /// Delete there answered code 124). Runs by hand, as the one above:
    /// `cargo test -p hive-platform recycle::tests::a_resolved -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore = "leaves a small file in the user's Recycle Bin"]
    fn a_resolved_path_leaves_its_place_too() {
        let dir =
            std::env::temp_dir().join(format!("hive-recycle-resolved-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.canonicalize().unwrap().join("notes.txt");
        assert!(
            file.to_string_lossy().starts_with(r"\\?\"),
            "{}",
            file.display()
        );
        std::fs::write(&file, b"x").unwrap();
        recycle(std::slice::from_ref(&file)).unwrap();
        assert!(!file.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
