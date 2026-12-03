//! The only module that names Google's Antigravity data directory (the spec's amendment of
//! 2026-11-27; the `pillar-1-antigravity-paths` gate checks it). Hive never writes any file of
//! Antigravity's (its conversations, settings, credentials, MCP config, state) and never reads its
//! credentials: `agy` signs in itself and does every write, and a session's settings go to `agy acp`
//! as ACP calls, never into its settings file. The folder holds the CLI's data
//! (`antigravity-cli`) and the desktop app's (`antigravity`) side by side.
//!
//! One read is allowed (the spec's amendment of 2026-12-03): an image agy made for a session,
//! directly in `antigravity-cli/brain/<session id>/`, which the session's chat shows
//! ([`AntigravityRoot::session_image`]). Nothing else in the folder is read.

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

    /// The image `name` agy made for session `session`, and its media type: a file directly in
    /// `antigravity-cli/brain/<session>/` (agy names that folder by the ACP session id, probe of
    /// 2026-12-02), of a kind in [`IMAGE_TYPES`], at most [`IMAGE_MAX`] bytes. Both are plain
    /// names, and the file is checked after links are resolved, so no name, junction or link
    /// reaches anywhere else in the folder or outside it. The caller reads it; nothing is written.
    pub fn session_image(
        &self,
        session: &str,
        name: &str,
    ) -> Result<(PathBuf, &'static str), String> {
        let refused = || format!("{name} is not an image Antigravity made for this session");
        if !plain(session) || !plain(name) || name.starts_with('.') {
            return Err(refused());
        }
        let extension = Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let Some(&(_, media_type)) = IMAGE_TYPES.iter().find(|(e, _)| *e == extension) else {
            return Err(refused());
        };
        let folder = self.dir.join("antigravity-cli").join("brain").join(session);
        let (Ok(root), Ok(folder), Ok(file)) = (
            self.dir.canonicalize(),
            folder.canonicalize(),
            folder.join(name).canonicalize(),
        ) else {
            return Err(refused());
        };
        // The folder and the file as Windows resolves them: the file directly in this session's
        // folder, and that folder still inside the data directory.
        if file.parent() != Some(folder.as_path()) || !folder.starts_with(&root) {
            return Err(refused());
        }
        let size = std::fs::metadata(&file)
            .ok()
            .filter(std::fs::Metadata::is_file)
            .map(|m| m.len())
            .ok_or_else(refused)?;
        if size > IMAGE_MAX {
            return Err(format!("{name} is larger than Hive shows ({size} bytes)"));
        }
        Ok((file, media_type))
    }
}

/// The kinds of image [`AntigravityRoot::session_image`] reads, by extension.
pub const IMAGE_TYPES: [(&str, &str); 5] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
];

/// The largest such image Hive reads: 20 MiB.
pub const IMAGE_MAX: u64 = 20 * 1024 * 1024;

/// One plain file or folder name: letters, digits, `-`, `_` and `.`, no `..`, nothing that
/// reaches another folder or a drive.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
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

    /// The spec's amendment of 2026-12-03: an image agy made for a session is read, and nothing
    /// else in the folder.
    #[test]
    fn only_an_image_in_the_sessions_own_folder_is_read() {
        let tmp = tempfile::tempdir().unwrap();
        let root = AntigravityRoot::at(tmp.path().join(".gemini"));
        let brain = root.dir().join("antigravity-cli").join("brain");
        let mine = brain.join("sess-1");
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::create_dir_all(brain.join("sess-2")).unwrap();
        std::fs::write(mine.join("dog_1.jpg"), b"jpeg").unwrap();
        std::fs::write(mine.join("Dog.PNG"), b"png").unwrap();
        std::fs::write(mine.join("notes.md"), b"text").unwrap();
        std::fs::write(brain.join("sess-2").join("cat.png"), b"png").unwrap();
        std::fs::write(root.dir().join("oauth_creds.png"), b"x").unwrap();
        std::fs::create_dir_all(mine.join("sub.png")).unwrap();

        let (path, media) = root.session_image("sess-1", "dog_1.jpg").unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"jpeg");
        assert_eq!(media, "image/jpeg");
        assert_eq!(
            root.session_image("sess-1", "Dog.PNG").unwrap().1,
            "image/png"
        );
        for (session, name) in [
            ("sess-1", "notes.md"),    // not an image
            ("sess-1", "cat.png"),     // another session's
            ("sess-1", "missing.png"), // not there
            ("sess-1", "sub.png"),     // a folder
            ("sess-1", "../sess-2/cat.png"),
            ("sess-1", "..\\sess-2\\cat.png"),
            ("sess-1", "C:cat.png"),
            ("..", "oauth_creds.png"),
            ("../..", "oauth_creds.png"),
            ("sess-1/../..", "oauth_creds.png"),
            ("", "dog_1.jpg"),
            ("sess-1", ".png"),
        ] {
            assert!(
                root.session_image(session, name).is_err(),
                "{session} {name}"
            );
        }
        // Past the size Hive shows.
        let big = std::fs::File::create(mine.join("big.png")).unwrap();
        big.set_len(IMAGE_MAX + 1).unwrap();
        assert!(
            root.session_image("sess-1", "big.png")
                .unwrap_err()
                .contains("larger")
        );
    }
}
