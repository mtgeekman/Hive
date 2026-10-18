//! The only module that names the Claude data directory. Pillar 1 (CLI is the engine): Hive
//! never writes Claude Code's files, and `cargo xtask gates` fails on any other code that
//! spells the directory. Everything here hands out paths to read and read-only handles.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// The Claude data directory: `%USERPROFILE%\.claude` on Windows, `$HOME/.claude` elsewhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeRoot {
    dir: PathBuf,
}

impl ClaudeRoot {
    /// The current user's directory. `CLAUDE_CONFIG_DIR` is not honored: Hive strips every
    /// `CLAUDE*` variable from the `claude` processes it starts, so they use this directory too.
    pub fn for_current_user() -> Option<Self> {
        std::env::home_dir().map(|home| Self::at(home.join(".claude")))
    }

    /// A directory laid out like the Claude data directory (tests, benches, copies).
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `projects/`: one folder per project, holding its session transcripts.
    pub fn projects(&self) -> PathBuf {
        self.dir.join("projects")
    }
}

/// Opens a file for reading only. Rust's default share mode on Windows lets the CLI keep
/// writing, renaming and deleting the file while Hive holds the handle.
pub fn open(path: &Path) -> io::Result<File> {
    File::open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_live_under_the_root() {
        let root = ClaudeRoot::at("base");
        assert_eq!(root.projects(), Path::new("base").join("projects"));
        assert_eq!(root.dir(), Path::new("base"));
    }

    #[test]
    fn the_current_users_root_is_in_their_home() {
        let root = ClaudeRoot::for_current_user().expect("a home directory");
        assert_eq!(root.dir().file_name().unwrap(), ".claude");
    }

    #[test]
    fn open_is_read_only() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("t.jsonl");
        std::fs::write(&path, "x\n").unwrap();
        let mut file = open(&path).unwrap();
        let wrote = io::Write::write(&mut file, b"y");
        assert!(wrote.is_err(), "a handle from open() accepted a write");
    }
}
