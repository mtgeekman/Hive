//! Files a session sent the user through Claude Code's SendUserFile (7b.52, the user's request of
//! 2026-12-27): what its card in the chat may show of them. The paths are the CLI's own record of
//! the call, so a session chose them; each is read where it is, only here, and Hive keeps no copy.
//!
//! A card opens a file on one of this machine's drives. A path on a network share is refused
//! before anything touches it, since reading it would connect to a server the session named; a
//! link that resolves to one is refused too. So is one in the folders closed to the sessions'
//! preview tools ([`is_closed`]: Claude's, Codex's and Antigravity's own). Nothing here runs a file.

use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;
use ts_rs::TS;

use crate::antigravity_paths::{IMAGE_MAX, IMAGE_TYPES};
use crate::preview_tools::{is_closed, is_drive_path, resolved_key};
use crate::project_files::{FILE_SHOWN_MAX, FileShown, SNIFF, shown};

/// The endings of a file the preview pane shows as a page.
const PAGES: [&str; 5] = ["html", "htm", "xhtml", "svg", "pdf"];

/// How a card shows a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SentKind {
    /// In the chat, at most [`IMAGE_MAX`] bytes of a type in [`IMAGE_TYPES`].
    Picture,
    /// In the preview pane.
    Page,
    /// In Hive's own viewer.
    Text,
    /// Only its folder.
    Other,
}

/// What is at a sent file's path now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SentNow {
    pub kind: SentKind,
    pub size: Option<u64>,
    /// When it last changed, in ms since 1970: a picture written over is read again.
    pub modified: Option<u64>,
    /// Why it does not open, in the user's words; `None` when it does.
    pub problem: Option<String>,
}

const GONE: &str = "This file is gone.";

/// The file at `path`, whole and checked; refused with what the card says.
pub fn place(path: &str) -> Result<PathBuf, String> {
    let file = Path::new(path);
    // A rooted path is whole only where there are no drives; `//server` is a share everywhere.
    let rooted = file.is_absolute() && path.starts_with('/') && !path.starts_with("//");
    if !is_drive_path(path) && !rooted {
        return Err("Hive opens files on this machine's drives only.".into());
    }
    let address =
        url::Url::from_file_path(file).map_err(|()| "Hive cannot open that path.".to_owned())?;
    if is_closed(address.as_str()) {
        return Err("Hive does not open files in this folder.".into());
    }
    let meta = std::fs::metadata(file).map_err(|e| match e.kind() {
        ErrorKind::NotFound => GONE.to_owned(),
        _ => format!("Hive could not read this file: {e}"),
    })?;
    if !meta.is_file() {
        return Err("This is not a file.".into());
    }
    // A link, or a drive letter, that leads to a share.
    if resolved_key(file).is_none_or(|key| key.starts_with("//")) {
        return Err("Hive opens files on this machine's drives only.".into());
    }
    Ok(file.to_path_buf())
}

fn ending(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn media_type(path: &Path) -> Option<&'static str> {
    let ending = ending(path);
    IMAGE_TYPES
        .iter()
        .find(|(known, _)| *known == ending)
        .map(|(_, media)| *media)
}

/// Whether a file's start reads as text: no NUL, and UTF-8 but for a character the cut split.
fn reads_as_text(start: &[u8]) -> bool {
    !start.contains(&0)
        && match std::str::from_utf8(start) {
            Ok(_) => true,
            Err(e) => e.error_len().is_none() && start.len() == SNIFF,
        }
}

fn read(path: &Path, most: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(most).read_to_end(&mut bytes))
        .map_err(|e| format!("Hive could not read this file: {e}"))?;
    Ok(bytes)
}

/// What a card shows of the file at `path`.
pub fn look(path: &str) -> SentNow {
    let looked = place(path).and_then(|file| {
        let meta = std::fs::metadata(&file).map_err(|_| GONE.to_owned())?;
        let kind = if media_type(&file).is_some() {
            if meta.len() <= IMAGE_MAX {
                SentKind::Picture
            } else {
                SentKind::Other
            }
        } else if PAGES.contains(&ending(&file).as_str()) {
            SentKind::Page
        } else if reads_as_text(&read(&file, SNIFF as u64)?) {
            SentKind::Text
        } else {
            SentKind::Other
        };
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .and_then(|d| u64::try_from(d.as_millis()).ok());
        Ok(SentNow {
            kind,
            size: Some(meta.len()),
            modified,
            problem: None,
        })
    });
    looked.unwrap_or_else(|problem| SentNow {
        kind: SentKind::Other,
        size: None,
        modified: None,
        problem: Some(problem),
    })
}

/// A sent picture's bytes and media type.
pub fn picture(path: &str) -> Result<(Vec<u8>, &'static str), String> {
    let file = place(path)?;
    let media = media_type(&file).ok_or("This is not a picture Hive shows.")?;
    let bytes = read(&file, IMAGE_MAX + 1)?;
    if bytes.len() as u64 > IMAGE_MAX {
        return Err("This picture is too large to show here.".into());
    }
    Ok((bytes, media))
}

/// A sent text file, from its start.
pub fn text(path: &str) -> Result<FileShown, String> {
    let file = place(path)?;
    let bytes = read(&file, FILE_SHOWN_MAX)?;
    let len = std::fs::metadata(&file).map_or(0, |m| m.len());
    let len = len.max(bytes.len() as u64);
    Ok(shown(bytes, len))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, bytes: &[u8]) -> String {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn each_file_is_shown_by_what_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let kind = |name: &str, bytes: &[u8]| {
            let now = look(&write(dir.path(), name, bytes));
            assert_eq!(now.problem, None, "{name}");
            assert_eq!(now.size, Some(bytes.len() as u64), "{name}");
            now.kind
        };
        assert_eq!(kind("a.PNG", b"\x89PNG\0"), SentKind::Picture);
        assert_eq!(kind("plan #1.html", b"<p>"), SentKind::Page);
        assert_eq!(kind("plan.md", b"# Plan"), SentKind::Text);
        assert_eq!(kind("run.ps1", b"dir"), SentKind::Text);
        assert_eq!(kind("tool.exe", b"MZ\0\0"), SentKind::Other);
        assert_eq!(kind("latin.txt", b"caf\xe9 au lait"), SentKind::Other);
        // A character the sniff's cut splits is still text.
        let mut long = vec![b'a'; SNIFF - 1];
        long.extend("é".as_bytes());
        assert_eq!(kind("long.txt", &long), SentKind::Text);
    }

    #[test]
    fn a_picture_over_the_cap_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "big.png", b"");
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(IMAGE_MAX + 1)
            .unwrap();
        assert_eq!(look(&path).kind, SentKind::Other);
        assert!(picture(&path).unwrap_err().contains("too large"));
    }

    #[test]
    fn a_picture_and_a_text_file_are_read_and_nothing_else_as_one() {
        let dir = tempfile::tempdir().unwrap();
        let png = write(dir.path(), "a.png", b"data");
        assert_eq!(picture(&png).unwrap(), (b"data".to_vec(), "image/png"));
        let md = write(dir.path(), "a.md", b"# Hi");
        assert_eq!(text(&md).unwrap().text, "# Hi");
        assert!(picture(&md).is_err());
    }

    #[test]
    fn a_file_gone_a_folder_a_share_and_a_part_path_do_not_open() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone.png").to_string_lossy().into_owned();
        assert_eq!(look(&gone).problem.as_deref(), Some(GONE));
        let folder = dir.path().to_string_lossy().into_owned();
        for path in [
            folder.as_str(),
            r"\\server\share\a.png",
            "//server/share/a.png",
            r"\\?\C:\a.png",
            "a.png",
            "",
        ] {
            assert!(look(path).problem.is_some(), "{path}");
            assert!(picture(path).is_err() && text(path).is_err(), "{path}");
        }
    }

    #[test]
    fn a_closed_folders_files_do_not_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "secret.md", b"key");
        assert_eq!(look(&path).kind, SentKind::Text);
        crate::preview_tools::close_path(dir.path());
        assert!(look(&path).problem.unwrap().contains("this folder"));
        assert!(text(&path).is_err());
    }
}
