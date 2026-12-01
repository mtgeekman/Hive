//! The only module that names Google's Antigravity data directory (the spec's amendment of
//! 2026-11-27; the `pillar-1-antigravity-paths` gate checks it). Hive never writes any file of
//! Antigravity's (its conversations, settings, credentials, MCP config, state) and never reads its
//! credentials: `agy` signs in itself and does every write, and a session's settings go to `agy acp`
//! as ACP calls, never into its settings file. The folder holds the CLI's data
//! (`antigravity-cli`) and the desktop app's (`antigravity`) side by side.

use std::path::{Path, PathBuf};

/// Antigravity's data directory: `%USERPROFILE%\.gemini` on Windows and `$HOME/.gemini` elsewhere,
/// as `agy` uses it by default (its `--gemini-dir`, which Hive never passes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AntigravityRoot {
    dir: PathBuf,
}

impl AntigravityRoot {
    /// The current user's.
    pub fn for_current_user() -> Option<Self> {
        std::env::home_dir().map(|home| Self::at(home.join(".gemini")))
    }

    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Whether `path` is inside the data directory: no act of Hive's may write there. Through
    /// [`crate::layout::inside`], so another spelling of a place inside it is inside it too.
    pub fn holds(&self, path: &Path) -> bool {
        crate::layout::inside(path, &self.dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_inside_the_data_directory_is_held_and_one_beside_it_is_not() {
        let tmp = tempfile::tempdir().unwrap();
        let root = AntigravityRoot::at(tmp.path().join(".gemini"));
        std::fs::create_dir_all(root.dir().join("antigravity-cli")).unwrap();
        assert!(root.holds(&root.dir().join("antigravity-cli").join("settings.json")));
        assert!(root.holds(&root.dir().join("antigravity").join("x.db")));
        assert!(!root.holds(&tmp.path().join(".gemini-other").join("a")));
        assert!(!root.holds(&tmp.path().join("project")));
    }
}
