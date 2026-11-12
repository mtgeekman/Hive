//! The only module that names Codex's data directory (the spec's pillar 1 amendment of 2026-11-11;
//! the `pillar-1-codex-paths` gate checks it). Hive reads Codex's rollouts and never writes any
//! file of Codex's: the CLI does every such write, and a session's settings go to `codex
//! app-server` as `-c` flags, never into its `config.toml`.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// The variable Codex reads its data directory from, when set.
const HOME_VAR: &str = "CODEX_HOME";

/// Codex's data directory: `CODEX_HOME` when set, as the CLI Hive starts reads it too (Hive passes
/// it through), else `%USERPROFILE%\.codex` on Windows and `$HOME/.codex` elsewhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexRoot {
    dir: PathBuf,
}

impl CodexRoot {
    /// The current user's.
    pub fn for_current_user() -> Option<Self> {
        match std::env::var_os(HOME_VAR).filter(|v| !v.is_empty()) {
            Some(dir) => Some(Self::at(dir)),
            None => std::env::home_dir().map(|home| Self::at(home.join(".codex"))),
        }
    }

    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where the CLI keeps each thread's rollout: `sessions/YYYY/MM/DD/rollout-<time>-<id>.jsonl`.
    pub fn sessions(&self) -> PathBuf {
        self.dir.join("sessions")
    }

    /// Whether `path` is inside the data directory: no act of Hive's may write there. Through
    /// [`crate::layout::inside`], so another spelling of a place inside it (case, `..`, a short
    /// name, a link) is inside it too (7b.27 review finding 9).
    pub fn holds(&self, path: &Path) -> bool {
        crate::layout::inside(path, &self.dir)
    }
}

/// The rollout files under `sessions`, as the CLI names them (`rollout-*.jsonl`), in no order.
/// A folder that cannot be read is passed over, and said in `problems`.
pub fn rollout_files(sessions: &Path, problems: &mut Vec<String>) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![sessions.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound && folder == sessions => return found,
            Err(e) => {
                problems.push(format!("{}: {e}", folder.display()));
                continue;
            }
        };
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(t) if t.is_dir() => folders.push(path),
                Ok(t) if t.is_file() => {
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    if name.starts_with("rollout-") && name.ends_with(".jsonl") {
                        found.push(path);
                    }
                }
                _ => {}
            }
        }
    }
    found
}

/// Opens a file of Codex's to read: never to write.
pub fn open(path: &Path) -> io::Result<File> {
    File::open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sessions_folder_is_under_the_data_directory() {
        let root = CodexRoot::at("C:/Users/me/.codex");
        assert_eq!(root.sessions(), Path::new("C:/Users/me/.codex/sessions"));
        assert!(root.holds(Path::new("C:/Users/me/.codex/config.toml")));
        assert!(!root.holds(Path::new("C:/Users/me/project")));
    }

    /// Review finding 9: another spelling of a place inside the data directory is inside it.
    #[test]
    fn another_spelling_of_the_data_directory_is_held_too() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join(".codex");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(tmp.path().join("proj")).unwrap();
        let root = CodexRoot::at(&data);
        let by_dots = tmp
            .path()
            .join("proj")
            .join("..")
            .join(".codex")
            .join("auth.json");
        assert!(root.holds(&by_dots), "{}", by_dots.display());
        let upper = PathBuf::from(data.to_string_lossy().to_uppercase()).join("config.toml");
        if cfg!(windows) {
            assert!(root.holds(&upper), "case does not matter on Windows");
        }
        assert!(!root.holds(&tmp.path().join("proj").join("x")));
    }

    #[test]
    fn rollouts_are_found_in_their_dated_folders_and_nothing_else() {
        let tmp = tempfile::tempdir().unwrap();
        let day = tmp.path().join("2026").join("11").join("11");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(day.join("rollout-2026-11-11T18-22-24-abc.jsonl"), "").unwrap();
        std::fs::write(day.join("notes.txt"), "").unwrap();
        std::fs::write(day.join("rollout-old.json"), "").unwrap();
        let mut problems = Vec::new();
        let found = rollout_files(tmp.path(), &mut problems);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(problems.is_empty());
        assert!(rollout_files(&tmp.path().join("missing"), &mut problems).is_empty());
        assert!(
            problems.is_empty(),
            "no sessions folder yet is not a problem"
        );
    }
}
