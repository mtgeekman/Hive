//! The user's notes on each project (Phase 7b.4, decided 2026-10-25): Markdown the user types to
//! keep track of where a project stands, and one link, the project's main wiki page, opened in the
//! user's browser (Hive fetches nothing: pillar 3). One versioned JSON file beside the layout
//! (`notes.json` in the directory the shell passes, `%APPDATA%\Hive`), apart from it because notes
//! can be long and the layout is written on every drag.
//!
//! Loading never fails ([`crate::versioned`]). Writes replace the file through a temporary one
//! (`layout::write_whole`).
//!
//! One store serves the window state (the notes panel) and the session engine (the project's
//! tools, Phase 7b.7 item 43, decided 2026-10-29), shared as [`Shared`]: a change either makes is
//! the other's at once, and both save through [`NotesStore::keep`].

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::layout::write_whole;
use crate::versioned::{self, Words};

/// The schema written today.
pub const NOTES_VERSION: u32 = 1;
const FILE: &str = "notes.json";
/// The longest note kept, in characters: far past a page of notes, short of a pasted log.
pub const NOTE_MAX_CHARS: usize = 100_000;

/// One project's notes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectNotes {
    /// Markdown, as typed.
    #[serde(default)]
    pub text: String,
    /// The project's main wiki page: an http or https address.
    #[serde(default)]
    pub link: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct NotesFile {
    #[serde(default)]
    version: u32,
    /// By project key ([`crate::index::Project::key`]); a project with no notes is not listed.
    #[serde(default)]
    projects: BTreeMap<String, ProjectNotes>,
}

/// The one store the window state and the session engine share.
pub type Shared = Arc<Mutex<NotesStore>>;

pub struct NotesStore {
    dir: PathBuf,
    file: NotesFile,
    /// Why saving is refused: the file is a newer Hive's, or could not be read or moved aside.
    read_only: Option<String>,
}

impl NotesStore {
    /// Loads `dir/notes.json`, and anything the user should be told about how it was found.
    pub fn load(dir: &Path) -> (Self, Option<String>) {
        let words = Words {
            what: "notes",
            fresh: "with no notes",
        };
        let loaded = versioned::load::<NotesFile>(&dir.join(FILE), NOTES_VERSION, &words);
        let store = NotesStore {
            dir: dir.to_owned(),
            file: loaded.value,
            read_only: loaded.read_only,
        };
        (store, loaded.notice)
    }

    /// Every project's notes, by key.
    pub fn all(&self) -> &BTreeMap<String, ProjectNotes> {
        &self.file.projects
    }

    /// A project's notes: empty, with no link, when it has none.
    pub fn get(&self, project: &str) -> ProjectNotes {
        self.file.projects.get(project).cloned().unwrap_or_default()
    }

    /// Replaces a project's notes with `text` and `link` (an http or https address, or empty for
    /// none), checked as the notes panel's are: refused for a link that is not such an address or
    /// notes past [`NOTE_MAX_CHARS`]. A change holds for this run even when the file cannot be
    /// written, which the error says.
    pub fn keep(
        &mut self,
        project: &str,
        text: String,
        link: &str,
    ) -> Result<ProjectNotes, String> {
        if text.chars().count() > NOTE_MAX_CHARS {
            return Err(format!(
                "a project's notes are at most {NOTE_MAX_CHARS} characters"
            ));
        }
        let link = check_link(link)?;
        let kept = ProjectNotes { text, link };
        let saved = self.set(project, kept.clone());
        saved.map_err(|e| format!("the notes hold until Hive closes, but were not saved: {e}"))?;
        Ok(kept)
    }

    /// Replaces a project's notes and writes the file; notes left empty are removed. The change
    /// holds for this run even when the write is refused or fails, which the error says.
    pub fn set(&mut self, project: &str, notes: ProjectNotes) -> io::Result<()> {
        if notes == ProjectNotes::default() {
            self.file.projects.remove(project);
        } else {
            self.file.projects.insert(project.to_owned(), notes);
        }
        self.file.version = NOTES_VERSION;
        if let Some(why) = &self.read_only {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, why.clone()));
        }
        write_whole(&self.dir, FILE, &self.file)
    }
}

/// A wiki link as kept: trimmed, and none when empty. Only an http or https address with no
/// spaces in it is a link the browser is handed.
pub fn check_link(link: &str) -> Result<Option<String>, String> {
    let link = link.trim();
    if link.is_empty() {
        return Ok(None);
    }
    let lower = link.to_ascii_lowercase();
    let scheme = ["https://", "http://"]
        .iter()
        .find(|s| lower.starts_with(*s));
    match scheme {
        Some(s) if link.len() > s.len() && !link.contains(char::is_whitespace) => {
            Ok(Some(link.to_owned()))
        }
        _ => Err(format!("{link} is not an http or https address")),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn notes(text: &str, link: Option<&str>) -> ProjectNotes {
        ProjectNotes {
            text: text.to_owned(),
            link: link.map(str::to_owned),
        }
    }

    #[test]
    fn notes_are_written_and_read_back_by_the_next_run() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, notice) = NotesStore::load(dir.path());
        assert!(store.all().is_empty());
        assert_eq!(notice, None);
        let wiki = notes(
            "## Where I am\n- rail done",
            Some("https://wiki.example/hive"),
        );
        store.set("E:\\a", wiki.clone()).unwrap();
        let (again, notice) = NotesStore::load(dir.path());
        assert_eq!(again.all()["E:\\a"], wiki);
        assert_eq!(notice, None);
        let text = fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(text.contains("\"version\": 1"), "{text}");
    }

    #[test]
    fn notes_left_empty_leave_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = NotesStore::load(dir.path());
        store.set("E:\\a", notes("x", None)).unwrap();
        store.set("E:\\a", ProjectNotes::default()).unwrap();
        assert!(NotesStore::load(dir.path()).0.all().is_empty());
        let text = fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(!text.contains("E:"), "{text}");
    }

    #[test]
    fn a_file_that_cannot_be_read_is_set_aside_and_none_kept() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FILE), "{ not json").unwrap();
        let (mut store, notice) = NotesStore::load(dir.path());
        assert!(store.all().is_empty());
        assert!(notice.unwrap().contains("Hive started with no notes"));
        store.set("E:\\a", notes("kept", None)).unwrap();
        assert_eq!(NotesStore::load(dir.path()).0.all()["E:\\a"].text, "kept");
    }

    #[test]
    fn a_newer_hives_file_is_read_and_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let newer = r#"{"version": 9, "projects": {"E:\\a": {"text": "hi", "colour": 3}}}"#;
        fs::write(dir.path().join(FILE), newer).unwrap();
        let (mut store, notice) = NotesStore::load(dir.path());
        assert_eq!(store.all()["E:\\a"].text, "hi");
        assert!(notice.unwrap().contains("newer Hive (notes version 9)"));
        assert!(store.set("E:\\a", notes("more", None)).is_err());
        assert_eq!(
            store.all()["E:\\a"].text,
            "more",
            "this run keeps the change"
        );
        assert_eq!(fs::read_to_string(dir.path().join(FILE)).unwrap(), newer);
    }

    #[test]
    fn keep_checks_what_it_saves_and_get_reads_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = NotesStore::load(dir.path());
        assert_eq!(store.get("E:\\a"), ProjectNotes::default());
        let kept = store
            .keep("E:\\a", "## Now".into(), " https://wiki.example/a ")
            .unwrap();
        assert_eq!(kept, notes("## Now", Some("https://wiki.example/a")));
        assert_eq!(store.get("E:\\a"), kept);
        assert_eq!(NotesStore::load(dir.path()).0.get("E:\\a"), kept);
        assert!(store.keep("E:\\a", "x".into(), "wiki.example/a").is_err());
        let long = "n".repeat(NOTE_MAX_CHARS + 1);
        assert!(store.keep("E:\\a", long, "").is_err());
        assert_eq!(store.get("E:\\a"), kept, "a refused change keeps nothing");
    }

    #[test]
    fn a_link_is_an_http_or_https_address_or_none() {
        assert_eq!(check_link("  "), Ok(None));
        assert_eq!(
            check_link(" https://wiki.example/claude/projects/hive "),
            Ok(Some("https://wiki.example/claude/projects/hive".to_owned()))
        );
        assert_eq!(
            check_link("HTTP://host/x"),
            Ok(Some("HTTP://host/x".to_owned()))
        );
        for bad in [
            "wiki.example/hive",
            "file:///C:/x",
            "javascript:alert(1)",
            "https://",
            "https://a b",
            "mailto:a@b",
        ] {
            assert!(check_link(bad).is_err(), "{bad}");
        }
    }
}
