//! The CLAUDE.md viewer and editor (item 157): the current project's `CLAUDE.md` and the global one.
//! Pillar 1's one exception (spec, amendment 2026-11-02): on the user's own Save, and no other way,
//! Hive writes exactly these two files. A caller names which of the two, never a path, and a
//! session's tools have no way here.
//!
//! A Save replaces the file in place: no temporary file beside it, since that would be another file
//! written in the Claude data directory, and a rename would break a link to the user's dotfiles.
//! It refuses when the file changed since it was read, since a session or another editor may have
//! written it, and it keeps the file's line endings and byte order mark.

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::Hasher;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::claude_paths::ClaudeRoot;
use crate::layout;

const NAME: &str = "CLAUDE.md";
const BOM: &str = "\u{FEFF}";

/// Which of the two files. No other can be named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ClaudeMdKind {
    Project,
    Global,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeMd {
    /// The file's text, with line breaks as `\n` and no byte order mark; empty when there is no file.
    pub text: String,
    /// Where it is, to show the user.
    pub path: String,
    /// What was read, which a Save hands back; `None` when there is no file yet.
    pub version: Option<String>,
}

fn version_of(bytes: &[u8]) -> String {
    let mut hash = DefaultHasher::new();
    hash.write(bytes);
    format!("{}-{:016x}", bytes.len(), hash.finish())
}

/// The file `kind` names. A project inside the Claude data directory has no file of its own to
/// write: only the global one is there, which [`ClaudeMdKind::Global`] names.
fn target(kind: ClaudeMdKind, project: Option<&Path>, data: &Path) -> io::Result<PathBuf> {
    match kind {
        ClaudeMdKind::Global => Ok(data.join(NAME)),
        ClaudeMdKind::Project => {
            let project = project.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "this project's folder is not known",
                )
            })?;
            if layout::inside(project, data) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("{} is inside the Claude data directory", project.display()),
                ));
            }
            Ok(project.join(NAME))
        }
    }
}

fn data_dir() -> io::Result<PathBuf> {
    ClaudeRoot::for_current_user()
        .map(|root| root.dir().to_path_buf())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "the Claude data directory is not known",
            )
        })
}

/// What is on disk, `None` when there is no file.
fn on_disk(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn shown(path: &Path, bytes: Option<Vec<u8>>) -> io::Result<ClaudeMd> {
    let path_text = path.display().to_string();
    let Some(bytes) = bytes else {
        return Ok(ClaudeMd {
            text: String::new(),
            path: path_text,
            version: None,
        });
    };
    let version = version_of(&bytes);
    // Lossy text saved back would change what could not be read, so such a file does not open.
    let text = String::from_utf8(bytes).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "this file is not UTF-8 text, so Hive will not open it",
        )
    })?;
    let text = text
        .strip_prefix(BOM)
        .unwrap_or(&text)
        .replace("\r\n", "\n");
    Ok(ClaudeMd {
        text,
        path: path_text,
        version: Some(version),
    })
}

fn read_at(path: &Path) -> io::Result<ClaudeMd> {
    shown(path, on_disk(path)?)
}

fn save_at(path: &Path, text: &str, version: Option<&str>) -> io::Result<ClaudeMd> {
    let current = on_disk(path)?;
    if current.as_deref().map(version_of).as_deref() != version {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "this file changed on disk since Hive read it, so nothing was saved",
        ));
    }
    let was = current.as_deref().map(String::from_utf8_lossy);
    let was = was.as_deref().unwrap_or("");
    let breaks = was.matches('\n').count();
    let crlf = breaks > 0 && was.matches("\r\n").count() * 2 > breaks;
    let mut out = String::new();
    if was.starts_with(BOM) {
        out.push_str(BOM);
    }
    let text = text.replace("\r\n", "\n");
    out.push_str(&if crlf {
        text.replace('\n', "\r\n")
    } else {
        text
    });
    fs::write(path, out.as_bytes())?;
    shown(path, Some(out.into_bytes()))
}

/// Reads the file `kind` names; `project` is the project's folder.
pub fn read(kind: ClaudeMdKind, project: Option<&Path>) -> io::Result<ClaudeMd> {
    read_at(&target(kind, project, &data_dir()?)?)
}

/// The user's Save: writes the file `kind` names, unless it changed since `version` was read.
pub fn save(
    kind: ClaudeMdKind,
    project: Option<&Path>,
    text: &str,
    version: Option<&str>,
) -> io::Result<ClaudeMd> {
    save_at(&target(kind, project, &data_dir()?)?, text, version)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder_names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn the_two_files_and_no_other_can_be_named() {
        let data = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        assert_eq!(
            target(ClaudeMdKind::Global, Some(project.path()), data.path()).unwrap(),
            data.path().join("CLAUDE.md")
        );
        assert_eq!(
            target(ClaudeMdKind::Project, Some(project.path()), data.path()).unwrap(),
            project.path().join("CLAUDE.md")
        );
        assert_eq!(
            target(ClaudeMdKind::Project, None, data.path())
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
    }

    /// Pillar 1, amendment 2026-11-02: nothing else in the Claude data directory can be reached.
    #[test]
    fn a_project_inside_the_claude_data_directory_is_refused() {
        let data = tempfile::tempdir().unwrap();
        let inner = data.path().join("projects").join("p");
        fs::create_dir_all(&inner).unwrap();
        for project in [inner.as_path(), data.path()] {
            assert_eq!(
                target(ClaudeMdKind::Project, Some(project), data.path())
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::PermissionDenied
            );
        }
    }

    #[test]
    fn a_save_writes_that_file_and_leaves_nothing_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("other.md"), "keep").unwrap();
        let path = dir.path().join(NAME);
        fs::write(&path, "old").unwrap();
        let read = read_at(&path).unwrap();
        let saved = save_at(&path, "new", read.version.as_deref()).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(
            fs::read_to_string(dir.path().join("other.md")).unwrap(),
            "keep"
        );
        assert_eq!(folder_names(dir.path()), ["CLAUDE.md", "other.md"]);
        assert_eq!(saved.text, "new");
        assert_ne!(saved.version, read.version);
    }

    #[test]
    fn a_file_changed_since_it_was_read_is_not_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(NAME);
        fs::write(&path, "first").unwrap();
        let read = read_at(&path).unwrap();
        fs::write(&path, "a session wrote this").unwrap();
        let refused = save_at(&path, "mine", read.version.as_deref()).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert!(refused.to_string().contains("changed on disk"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "a session wrote this");
    }

    #[test]
    fn a_file_deleted_since_it_was_read_is_not_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(NAME);
        fs::write(&path, "first").unwrap();
        let read = read_at(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(save_at(&path, "mine", read.version.as_deref()).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn a_missing_file_opens_empty_and_is_made_on_the_first_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(NAME);
        let read = read_at(&path).unwrap();
        assert_eq!((read.text.as_str(), read.version.as_deref()), ("", None));
        assert!(!path.exists(), "reading makes nothing");
        save_at(&path, "# New\n", None).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "# New\n");
        // Made by something else meanwhile, it is not overwritten.
        assert!(save_at(&path, "again", None).is_err());
    }

    #[test]
    fn line_endings_and_a_byte_order_mark_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(NAME);
        fs::write(&path, format!("{BOM}a\r\nb\r\n")).unwrap();
        let read = read_at(&path).unwrap();
        assert_eq!(read.text, "a\nb\n", "the editor sees plain line breaks");
        save_at(&path, "a\nb\nc\n", read.version.as_deref()).unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            format!("{BOM}a\r\nb\r\nc\r\n").into_bytes()
        );

        fs::write(&path, "a\nb\n").unwrap();
        let read = read_at(&path).unwrap();
        save_at(&path, "a\nb\nc\n", read.version.as_deref()).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"a\nb\nc\n");
    }

    #[test]
    fn a_file_that_is_not_utf8_does_not_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(NAME);
        fs::write(&path, [b'a', 0xFF, b'b']).unwrap();
        assert_eq!(
            read_at(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read(&path).unwrap(), [b'a', 0xFF, b'b']);
    }
}
