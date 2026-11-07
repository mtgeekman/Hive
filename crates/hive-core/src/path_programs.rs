//! The programs on the user's PATH, by name (Phase 7b.23, item 232): a reply's code block with
//! no label gets Run when each of its lines starts with one, so the UI needs the names. PATH's
//! folders are listed when first asked and kept; asked again after a miss, they are listed again
//! at most once a minute (decided 2026-11-06). Reading only: nothing is run or written.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a listing stands before a miss may list PATH again.
pub const RELIST_AFTER: Duration = Duration::from_secs(60);

/// The endings a program on PATH has on Windows; a name with no ending counts too, as a program
/// elsewhere has none.
const ENDINGS: [&str; 5] = ["exe", "cmd", "bat", "ps1", "com"];

/// PATH's programs as last listed, and when.
#[derive(Default)]
pub struct PathPrograms {
    listed: Mutex<Option<(Instant, Arc<Vec<String>>)>>,
}

impl PathPrograms {
    /// The names, lowercase and without their ending, sorted: listed now when never listed, or
    /// when `missed` and the last listing is older than [`RELIST_AFTER`]; else as kept.
    pub fn names(&self, missed: bool, now: Instant) -> Arc<Vec<String>> {
        let mut listed = self.listed.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, names)) = listed.as_ref()
            && !(missed && now.duration_since(*at) >= RELIST_AFTER)
        {
            return names.clone();
        }
        let names = Arc::new(list(std::env::var_os("PATH").as_deref()));
        *listed = Some((now, names.clone()));
        names
    }
}

/// The program names in the folders `path` lists, as [`PathPrograms::names`] gives them. A folder
/// that does not list is passed over.
pub fn list(path: Option<&OsStr>) -> Vec<String> {
    let mut names = BTreeSet::new();
    for dir in path.map(std::env::split_paths).into_iter().flatten() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if !entry
                .file_type()
                .is_ok_and(|t| t.is_file() || t.is_symlink())
            {
                continue;
            }
            if let Some(name) = program_name(&entry.file_name()) {
                names.insert(name);
            }
        }
    }
    names.into_iter().collect()
}

/// A file's name as a program's, lowercase without its ending; `None` for a file with another
/// ending (a `.dll`, a `.txt`).
fn program_name(file: &OsStr) -> Option<String> {
    let path = Path::new(file);
    let stem = path.file_stem()?.to_str()?;
    match path.extension() {
        None => Some(stem.to_lowercase()),
        Some(ext) => {
            let ext = ext.to_str()?.to_lowercase();
            ENDINGS.contains(&ext.as_str()).then(|| stem.to_lowercase())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn programs_in_each_folder_are_named_without_their_ending() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        for f in [
            "Git.exe",
            "npm.cmd",
            "build.ps1",
            "notes.txt",
            "lib.dll",
            "rg",
        ] {
            fs::write(a.join(f), "").unwrap();
        }
        fs::write(b.join("git.EXE"), "").unwrap();
        fs::create_dir_all(b.join("folder.exe")).unwrap();
        let path = std::env::join_paths([a, b, tmp.path().join("gone")]).unwrap();
        assert_eq!(list(Some(&path)), ["build", "git", "npm", "rg"]);
        assert!(list(None).is_empty());
    }

    #[test]
    fn a_miss_lists_again_only_after_a_minute() {
        let programs = PathPrograms::default();
        let start = Instant::now();
        let first = programs.names(false, start);
        // Kept: not missed, or missed too soon.
        assert!(Arc::ptr_eq(
            &first,
            &programs.names(false, start + RELIST_AFTER * 2)
        ));
        assert!(Arc::ptr_eq(
            &first,
            &programs.names(true, start + RELIST_AFTER / 2)
        ));
        assert!(!Arc::ptr_eq(
            &first,
            &programs.names(true, start + RELIST_AFTER)
        ));
    }
}
