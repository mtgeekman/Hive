//! The user's notes on each project (Phase 7b.4, decided 2026-10-25): Markdown the user types to
//! keep track of where a project stands, and one link, the project's main wiki page, opened in the
//! user's browser (Hive fetches nothing: pillar 3). One versioned JSON file beside the layout
//! (`notes.json` in the directory the shell passes, `%APPDATA%\Hive`), apart from it because notes
//! can be long and the layout is written on every drag.
//!
//! Loading never fails (`crate::versioned`). Writes replace the file through a temporary one
//! (`layout::write_whole`).
//!
//! One store serves the window state (the notes panel) and the session engine (the project's
//! tools, Phase 7b.7 item 43, decided 2026-10-29), shared as [`Shared`]: a change either makes is
//! the other's at once, and both save through [`NotesStore::keep`] and
//! [`NotesStore::keep_commands`].
//!
//! Version 2 (Phase 7b.7, item 44) adds each project's commands, the ones that matter for it,
//! and whether Run in terminal presses Enter after typing one; a version 1 file reads with no
//! commands and Enter on. Version 3 (Phase 7b.15, item 145) adds a command's section; a version 2
//! file reads with every command in none. Version 6 (7b.47, t634) adds whether the repository
//! link is on a GitLab server its address does not name as one; a version 5 file reads with no.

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
pub const NOTES_VERSION: u32 = 6;
const FILE: &str = "notes.json";
/// The longest note kept, in characters: far past a page of notes, short of a pasted log.
pub const NOTE_MAX_CHARS: usize = 100_000;
/// The most commands a project keeps, and the longest name, command line and description.
pub const COMMANDS_MAX: usize = 200;
pub const COMMAND_NAME_MAX_CHARS: usize = 80;
pub const COMMAND_MAX_CHARS: usize = 4_000;
pub const COMMAND_DESCRIPTION_MAX_CHARS: usize = 2_000;
/// The longest section name.
pub const COMMAND_SECTION_MAX_CHARS: usize = 40;

/// One project's notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectNotes {
    /// Markdown, as typed.
    #[serde(default)]
    pub text: String,
    /// The project's main wiki page: an http or https address.
    #[serde(default)]
    pub link: Option<String>,
    /// The commands that matter for the project, in the order kept (version 2).
    #[serde(default)]
    pub commands: Vec<ProjectCommand>,
    /// Run in terminal presses Enter after typing a command (the default), or leaves it for the
    /// user to run (version 2).
    #[serde(default = "enter_on")]
    pub press_enter: bool,
    /// The project's repository page: an http or https address (version 4, item 204), kept
    /// apart from the text and the wiki link.
    #[serde(default)]
    pub repo: Option<String>,
    /// The repository link is on a GitLab server whose address does not say so (version 6, 7b.47,
    /// t634, the user's choice of 2026-12-08): the Repo button's menu then offers GitLab's pages,
    /// as it does for a host named gitlab. Set only by the user's checkbox in the notes panel.
    #[serde(default, skip_serializing_if = "is_false")]
    #[ts(as = "Option<bool>", optional)]
    pub repo_gitlab: bool,
}

fn is_false(on: &bool) -> bool {
    !*on
}

fn enter_on() -> bool {
    true
}

impl Default for ProjectNotes {
    fn default() -> Self {
        Self {
            text: String::new(),
            link: None,
            commands: Vec::new(),
            press_enter: true,
            repo: None,
            repo_gitlab: false,
        }
    }
}

/// A command that matters for a project (Phase 7b.7, item 44): a short name, the command line Run
/// in terminal types as it is shown, and what it is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCommand {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub description: String,
    /// The section it shows under in the Commands dialog (version 3, item 145): free text, with
    /// none for a command at the top, under no header. A section is only this name on its
    /// commands, so one with no commands left is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub section: Option<String>,
    /// The shell it needs (version 5, item 243): Run sends it to a tab running that shell, or
    /// opens one; none runs it in the tab shown. One of [`hive_platform::SHELL_IDS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub shell: Option<String>,
}

/// Whether a character in a command line is one the user cannot see as the shell will get it:
/// a control character (Cc: Run in terminal types each as a key, and Esc, Ctrl+U or Tab edit the
/// line), a format character (Cf, Unicode 17: the soft hyphen, zero-width characters, bidi marks,
/// embeddings, overrides and isolates, and the tag characters that spell hidden text), a line
/// or paragraph separator (Zl, Zp), or any other default-ignorable character (the variation
/// selectors, whose supplement carries a hidden byte each, the grapheme joiner, the Hangul
/// fillers and the unassigned ignorables). Review F2, the whole category at re-review RR3, the
/// default ignorables at the third round's T1. An emoji's presentation selector is left to
/// [`first_unseen`].
fn unseen(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{AD}'
                | '\u{34F}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180B}'..='\u{180D}'
                | '\u{180F}'
                | '\u{2065}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0D}'
                | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFF8}'
                | '\u{E0000}'
                | '\u{E0002}'..='\u{E001F}'
                | '\u{E0080}'..='\u{E0FFF}'
                | '\u{600}'..='\u{605}'
                | '\u{61C}'
                | '\u{6DD}'
                | '\u{70F}'
                | '\u{890}'..='\u{891}'
                | '\u{8E2}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{110BD}'
                | '\u{110CD}'
                | '\u{13430}'..='\u{1343F}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0001}'
                | '\u{E0020}'..='\u{E007F}'
        )
}

/// The first character of a line the card does not show: one [`unseen`], or an emoji's
/// presentation selector (U+FE0E, U+FE0F) that does not follow a character the card shows. One
/// after an emoji is how the emoji is drawn; a run of them, or one at the start, is hidden bits
/// (third round T1).
fn first_unseen(line: &str) -> Option<char> {
    let selector = |c: char| matches!(c, '\u{FE0E}' | '\u{FE0F}');
    let mut before: Option<char> = None;
    for c in line.chars() {
        if unseen(c) || selector(c) && before.is_none_or(selector) {
            return Some(c);
        }
        before = Some(c);
    }
    None
}

/// A command as kept: its name and command line trimmed, each within its length, the command line
/// one line (Run in terminal types it and may press Enter, so a line break would run what comes
/// before it at once) holding no character the card does not show (`first_unseen`).
pub fn check_command(
    name: &str,
    command: &str,
    description: &str,
) -> Result<ProjectCommand, String> {
    let (name, command, description) = (name.trim(), command.trim(), description.trim());
    let longer = |what: &str, text: &str, most: usize| {
        (text.chars().count() > most)
            .then(|| format!("a command's {what} is at most {most} characters"))
    };
    if name.is_empty() {
        return Err("a command needs a name".into());
    }
    if command.is_empty() {
        return Err(format!("the command {name} needs a command line"));
    }
    if command.contains(['\r', '\n']) {
        return Err(format!("the command {name} must be one line"));
    }
    if let Some(c) = first_unseen(command) {
        return Err(format!(
            "the command {name} holds a character a card cannot show, U+{:04X}",
            c as u32
        ));
    }
    if let Some(why) = longer("name", name, COMMAND_NAME_MAX_CHARS)
        .or_else(|| longer("command line", command, COMMAND_MAX_CHARS))
        .or_else(|| longer("description", description, COMMAND_DESCRIPTION_MAX_CHARS))
    {
        return Err(why);
    }
    Ok(ProjectCommand {
        name: name.to_owned(),
        command: command.to_owned(),
        description: description.to_owned(),
        section: None,
        shell: None,
    })
}

/// A command's shell as kept: none when empty, else one Hive knows (item 243).
pub fn check_shell(shell: Option<&str>) -> Result<Option<String>, String> {
    match shell.map(str::trim) {
        None | Some("") => Ok(None),
        Some(id) if hive_platform::SHELL_IDS.contains(&id) => Ok(Some(id.to_owned())),
        Some(id) => Err(format!(
            "{id} is not a shell Hive runs (one of {})",
            hive_platform::SHELL_IDS.join(", ")
        )),
    }
}

/// A section's name as kept: trimmed, and none when empty, one line within its length, holding
/// no character the dialog does not show.
pub fn check_section(section: &str) -> Result<Option<String>, String> {
    let section = section.trim();
    if section.is_empty() {
        return Ok(None);
    }
    if section.contains(['\r', '\n']) {
        return Err("a section's name must be one line".into());
    }
    if let Some(c) = first_unseen(section) {
        return Err(format!(
            "the section {section} holds a character a card cannot show, U+{:04X}",
            c as u32
        ));
    }
    if section.chars().count() > COMMAND_SECTION_MAX_CHARS {
        return Err(format!(
            "a section's name is at most {COMMAND_SECTION_MAX_CHARS} characters"
        ));
    }
    Ok(Some(section.to_owned()))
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
    /// notes past [`NOTE_MAX_CHARS`]. Its commands stay as they are. A change holds for this run
    /// even when the file cannot be written, which the error says.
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
        let kept = ProjectNotes {
            text,
            link,
            ..self.get(project)
        };
        self.save(project, kept)
    }

    /// Replaces a project's commands and whether Run in terminal presses Enter (Phase 7b.7):
    /// each new or changed command checked by [`check_command`], each name kept once, at most
    /// [`COMMANDS_MAX`]. One stored as it is passes unchecked: a line the check refuses that is
    /// already in the file (a hand edit, or from before a stricter check) blocks no other save,
    /// and moving it to another section checks only the section.
    /// Its notes and link stay as they are. A change holds for this run even when the file cannot
    /// be written, which the error says.
    pub fn keep_commands(
        &mut self,
        project: &str,
        commands: Vec<ProjectCommand>,
        press_enter: bool,
    ) -> Result<ProjectNotes, String> {
        if commands.len() > COMMANDS_MAX {
            return Err(format!("a project keeps at most {COMMANDS_MAX} commands"));
        }
        let stored = self.get(project).commands;
        let mut checked: Vec<ProjectCommand> = Vec::with_capacity(commands.len());
        for c in &commands {
            let c = if stored.contains(c) {
                c.clone()
            } else {
                let same_line = stored.iter().any(|s| {
                    s.name == c.name && s.command == c.command && s.description == c.description
                });
                let mut checked = if same_line {
                    c.clone()
                } else {
                    check_command(&c.name, &c.command, &c.description)?
                };
                checked.section = check_section(c.section.as_deref().unwrap_or(""))?;
                checked.shell = check_shell(c.shell.as_deref())?;
                checked
            };
            if checked.iter().any(|kept| kept.name == c.name) {
                return Err(format!("there are two commands named {}", c.name));
            }
            checked.push(c);
        }
        let kept = ProjectNotes {
            commands: checked,
            press_enter,
            ..self.get(project)
        };
        self.save(project, kept)
    }

    /// Replaces a project's repository link (item 204): an http or https address, or empty for
    /// none, checked as the wiki link is. The notes, the wiki link and the commands stay as they
    /// are. A change holds for this run even when the file cannot be written, which the error says.
    pub fn keep_repo(&mut self, project: &str, repo: &str) -> Result<ProjectNotes, String> {
        let repo = check_link(repo)?;
        let kept = ProjectNotes {
            repo,
            ..self.get(project)
        };
        self.save(project, kept)
    }

    /// Says whether a project's repository link is on a GitLab server its address does not name
    /// (7b.47, t634). The link, the notes and the commands stay as they are; a change holds for
    /// this run even when the file cannot be written, which the error says.
    pub fn keep_repo_gitlab(&mut self, project: &str, on: bool) -> Result<ProjectNotes, String> {
        let kept = ProjectNotes {
            repo_gitlab: on,
            ..self.get(project)
        };
        self.save(project, kept)
    }

    fn save(&mut self, project: &str, kept: ProjectNotes) -> Result<ProjectNotes, String> {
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

/// The web page of the folder's `origin` remote (item 204), read from `<folder>/.git/config` when
/// the user asks for a suggestion: no network call (pillar 3), and none when the folder holds no
/// repository, it has no origin, or the address is not on a web host (a path, `file://`). An SSH
/// address (`git@host:group/name.git`, `ssh://git@host:port/group/name.git`) becomes
/// `https://host/group/name`; an http or https one loses its credentials and its `.git`.
pub fn origin_page(folder: &Path) -> Option<String> {
    let config = std::fs::read_to_string(folder.join(".git").join("config")).ok()?;
    let mut in_origin = false;
    let mut url = None;
    for line in config.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_origin = line == "[remote \"origin\"]";
        } else if in_origin
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "url"
        {
            url = Some(value.trim().to_owned());
        }
    }
    web_page(&url?)
}

/// A remote's address as the page a browser opens, or none (see [`origin_page`]).
fn web_page(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    let (scheme, rest) = if lower.starts_with("https://") {
        ("https", &url[8..])
    } else if lower.starts_with("http://") {
        ("http", &url[7..])
    } else if lower.starts_with("ssh://") {
        ("https", &url[6..])
    } else if !url.contains("://") && url.contains('@') && url.contains(':') {
        // scp-like: user@host:path.
        let (host, path) = url.split_once(':')?;
        return page_of("https", host.rsplit('@').next()?, path);
    } else {
        return None;
    };
    let (authority, path) = rest.split_once('/')?;
    let host = authority.rsplit('@').next()?;
    // An ssh port is not the web server's.
    let host = if scheme == "https" && lower.starts_with("ssh://") {
        host.split(':').next()?
    } else {
        host
    };
    page_of(scheme, host, path)
}

fn page_of(scheme: &str, host: &str, path: &str) -> Option<String> {
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    if host.is_empty() || path.is_empty() || host.contains(char::is_whitespace) {
        return None;
    }
    check_link(&format!("{scheme}://{host}/{path}"))
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn notes(text: &str, link: Option<&str>) -> ProjectNotes {
        ProjectNotes {
            text: text.to_owned(),
            link: link.map(str::to_owned),
            ..ProjectNotes::default()
        }
    }

    fn command(name: &str, line: &str) -> ProjectCommand {
        ProjectCommand {
            name: name.into(),
            command: line.into(),
            description: String::new(),
            section: None,
            shell: None,
        }
    }

    #[test]
    fn a_version_1_file_reads_with_no_commands_and_enter_on() {
        let dir = tempfile::tempdir().unwrap();
        let v1 = r#"{"version": 1, "projects": {"E:\\a": {"text": "hi", "link": null}}}"#;
        fs::write(dir.path().join(FILE), v1).unwrap();
        let (mut store, notice) = NotesStore::load(dir.path());
        assert_eq!(notice, None);
        assert_eq!(store.get("E:\\a"), notes("hi", None));
        assert!(store.get("E:\\a").press_enter && store.get("E:\\a").commands.is_empty());
        store
            .keep_commands("E:\\a", vec![command("test", "cargo test")], false)
            .unwrap();
        let text = fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(text.contains("\"version\": 6"), "{text}");
    }

    #[test]
    fn commands_and_notes_are_kept_apart_and_each_keeps_the_other() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = NotesStore::load(dir.path());
        store
            .keep_commands(
                "E:\\a",
                vec![command(" build ", " cargo build --release ")],
                false,
            )
            .unwrap();
        let kept = store
            .keep("E:\\a", "# Now".into(), "https://wiki.example/a")
            .unwrap();
        assert_eq!(kept.commands, [command("build", "cargo build --release")]);
        assert!(!kept.press_enter);
        let again = store.keep_commands("E:\\a", Vec::new(), true).unwrap();
        assert_eq!(again.text, "# Now");
        assert_eq!(again.link.as_deref(), Some("https://wiki.example/a"));
        assert_eq!(NotesStore::load(dir.path()).0.get("E:\\a"), again);
        // No notes, no link, no commands and Enter on: nothing to keep.
        store.keep("E:\\a", String::new(), "").unwrap();
        assert!(NotesStore::load(dir.path()).0.all().is_empty());
    }

    /// Item 145: a version 2 file reads with no sections, and a command in none writes no field.
    #[test]
    fn a_version_2_file_reads_with_no_sections_and_none_is_not_written() {
        let dir = tempfile::tempdir().unwrap();
        let v2 = r#"{"version": 2, "projects": {"E:\\a": {"commands":
            [{"name": "t", "command": "cargo test", "description": ""}], "pressEnter": true}}}"#;
        fs::write(dir.path().join(FILE), v2).unwrap();
        let (mut store, notice) = NotesStore::load(dir.path());
        assert_eq!(notice, None);
        assert_eq!(store.get("E:\\a").commands, [command("t", "cargo test")]);
        store
            .keep_commands("E:\\a", vec![command("t", "cargo test")], true)
            .unwrap();
        let text = fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(!text.contains("section"), "{text}");
    }

    /// Item 145: a section is kept trimmed, empty is none, and it is read back by the next run.
    #[test]
    fn a_commands_section_is_checked_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = NotesStore::load(dir.path());
        let with = |section: &str| ProjectCommand {
            section: Some(section.into()),
            ..command("t", "cargo test")
        };
        let kept = store
            .keep_commands("E:\\a", vec![with(" Test ")], true)
            .unwrap();
        assert_eq!(kept.commands[0].section.as_deref(), Some("Test"));
        assert_eq!(NotesStore::load(dir.path()).0.get("E:\\a"), kept);
        let none = store
            .keep_commands("E:\\a", vec![with("  ")], true)
            .unwrap();
        assert_eq!(none.commands[0].section, None);
        for bad in [
            "two\nlines".to_owned(),
            "te\u{200B}st".to_owned(),
            "s".repeat(COMMAND_SECTION_MAX_CHARS + 1),
        ] {
            assert!(
                store
                    .keep_commands("E:\\a", vec![with(&bad)], true)
                    .is_err(),
                "{bad:?}"
            );
        }
        assert!(
            check_section(&"s".repeat(COMMAND_SECTION_MAX_CHARS)).is_ok(),
            "at its length"
        );
    }

    /// Item 145: a stored line the check now refuses still moves to a section, and the section is
    /// still checked.
    #[test]
    fn a_refused_stored_line_can_change_section() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = NotesStore::load(dir.path());
        let bad = command("bad", "cargo\ttest");
        let stored = ProjectNotes {
            commands: vec![bad.clone()],
            ..ProjectNotes::default()
        };
        store.set("E:\\p", stored).unwrap();
        let moved = ProjectCommand {
            section: Some("Build".into()),
            ..bad.clone()
        };
        let kept = store.keep_commands("E:\\p", vec![moved], true).unwrap();
        assert_eq!(kept.commands[0].command, "cargo\ttest");
        assert_eq!(kept.commands[0].section.as_deref(), Some("Build"));
        let bad_section = ProjectCommand {
            section: Some("a\nb".into()),
            ..bad
        };
        assert!(
            store
                .keep_commands("E:\\p", vec![bad_section], true)
                .is_err()
        );
    }

    /// Item 243: a command may name the shell it needs; one Hive does not run is refused, and an
    /// empty one is none. A command from version 4 reads with none, and none is not written.
    #[test]
    fn a_commands_shell_is_checked_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = NotesStore::load(dir.path());
        let with = |shell: &str| ProjectCommand {
            shell: Some(shell.into()),
            ..command("t", "ls -la")
        };
        let kept = store
            .keep_commands("E:\\p", vec![with(" bash ")], true)
            .unwrap();
        assert_eq!(kept.commands[0].shell.as_deref(), Some("bash"));
        let kept = store.keep_commands("E:\\p", vec![with("")], true).unwrap();
        assert_eq!(kept.commands[0].shell, None);
        assert!(
            store
                .keep_commands("E:\\p", vec![with("zsh")], true)
                .is_err()
        );
        let json = serde_json::to_string(&command("t", "x")).unwrap();
        assert!(!json.contains("shell"), "{json}");
        let old: ProjectCommand = serde_json::from_str(r#"{"name": "t", "command": "x"}"#).unwrap();
        assert_eq!(old.shell, None);
    }

    /// Item 74: a command already stored that the check now refuses blocks nothing else.
    #[test]
    fn a_stored_command_the_check_refuses_does_not_block_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = NotesStore::load(dir.path());
        let bad = command("bad", "cargo\ttest");
        store
            .set(
                "E:\\p",
                ProjectNotes {
                    commands: vec![bad.clone()],
                    ..ProjectNotes::default()
                },
            )
            .unwrap();
        let kept = store
            .keep_commands(
                "E:\\p",
                vec![bad.clone(), command("ok", "cargo build")],
                true,
            )
            .unwrap();
        assert_eq!(kept.commands.len(), 2);
        assert_eq!(kept.commands[0], bad, "kept as stored");
        // A new one, or a changed one, is still checked.
        let new = command("new", "cargo\ttest");
        assert!(store.keep_commands("E:\\p", vec![new], true).is_err());
        let changed = command("bad", "cargo\tbuild");
        assert!(store.keep_commands("E:\\p", vec![changed], true).is_err());
    }

    #[test]
    fn a_command_line_with_a_character_the_card_does_not_show_is_refused() {
        // Review F2: Run in terminal types each character as a key, and the card shows none of
        // these as it is typed.
        for c in ['\t', '\x1b', '\x15', '\x03', '\x7f', '\u{85}'] {
            assert!(
                check_command("t", &format!("cargo{c}test"), "").is_err(),
                "{c:?}"
            );
        }
        // Every format character (Cf), the line and paragraph separators (re-review RR3).
        for code in [
            0x200B, 0x200E, 0x202E, 0x2066, 0x2069, 0xFEFF, 0xAD, 0x061C, 0x180E, 0x206A, 0xFFF9,
            0x0600, 0x110BD, 0x1D173, 0xE0001, 0xE0041, 0xE007F, 0x2028, 0x2029,
        ] {
            let c = char::from_u32(code).unwrap();
            assert!(
                check_command("t", &format!("cargo te{c}st"), "").is_err(),
                "{code:x}"
            );
        }
        // Every other default-ignorable character: the variation selectors, whose supplement
        // carries a hidden byte each, the grapheme joiner and the Hangul fillers (third round T1).
        for code in [
            0xE0100, 0xE01EF, 0xFE00, 0xFE0D, 0x034F, 0x115F, 0x1160, 0x3164, 0xFFA0, 0x17B4,
            0x180B, 0x2065, 0xFFF0, 0xE0000, 0xE0FFF,
        ] {
            let c = char::from_u32(code).unwrap();
            assert!(
                check_command("t", &format!("cargo te{c}st"), "").is_err(),
                "{code:x}"
            );
        }
        // An emoji's presentation selector follows a character the card shows; a run of them,
        // or one alone at the start, is hidden bits.
        let (heart, emoji, text) = ('\u{2764}', '\u{FE0F}', '\u{FE0E}');
        assert!(check_command("t", &format!("echo {heart}{emoji}"), "").is_ok());
        assert!(check_command("t", &format!("echo {heart}{text} ok"), "").is_ok());
        assert!(check_command("t", &format!("echo {heart}{emoji}{text}"), "").is_err());
        assert!(check_command("t", &format!("{emoji}echo"), "").is_err());
        // A line as before still is, letters beyond ASCII among it.
        assert!(check_command("t", "cargo test -- --nocapture 'é ü' | Out-Host", "").is_ok());
    }

    #[test]
    fn a_command_is_one_named_line_within_its_lengths() {
        assert_eq!(
            check_command(" t ", " cargo test ", " Runs the tests. "),
            Ok(ProjectCommand {
                name: "t".into(),
                command: "cargo test".into(),
                description: "Runs the tests.".into(),
                section: None,
                shell: None,
            })
        );
        assert!(check_command("", "x", "").is_err());
        assert!(check_command("t", "  ", "").is_err());
        assert!(check_command("t", "cargo test\nrm -rf x", "").is_err());
        assert!(
            check_command("t", "cargo test\r", "").is_ok(),
            "trimmed away"
        );
        assert!(check_command(&"n".repeat(COMMAND_NAME_MAX_CHARS + 1), "x", "").is_err());
        assert!(check_command("t", &"c".repeat(COMMAND_MAX_CHARS + 1), "").is_err());
        assert!(check_command("t", "x", &"d".repeat(COMMAND_DESCRIPTION_MAX_CHARS + 1)).is_err());
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = NotesStore::load(dir.path());
        let twice = vec![command("t", "a"), command("t", "b")];
        assert!(store.keep_commands("E:\\a", twice, true).is_err());
        let many = (0..=COMMANDS_MAX)
            .map(|i| command(&format!("c{i}"), "x"))
            .collect();
        assert!(store.keep_commands("E:\\a", many, true).is_err());
        assert!(store.all().is_empty(), "a refused change keeps nothing");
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
        assert!(text.contains("\"version\": 6"), "{text}");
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

    /// Item 204: the repository link is kept apart from the text and the wiki link, checked as
    /// the wiki link is, and survives a reload.
    #[test]
    fn a_repository_link_is_kept_on_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = NotesStore::load(dir.path());
        store
            .keep("E:/a", "where it stands".into(), "https://wiki.example/a")
            .unwrap();
        let kept = store
            .keep_repo("E:/a", " https://git.example/g/a ")
            .unwrap();
        assert_eq!(kept.repo.as_deref(), Some("https://git.example/g/a"));
        assert_eq!(kept.text, "where it stands");
        assert_eq!(kept.link.as_deref(), Some("https://wiki.example/a"));
        assert!(store.keep_repo("E:/a", "git@git.example:g/a.git").is_err());
        assert_eq!(NotesStore::load(dir.path()).0.get("E:/a"), kept);
        // The notes text saved later keeps the repository link.
        let again = store.keep("E:/a", "moved on".into(), "").unwrap();
        assert_eq!(again.repo.as_deref(), Some("https://git.example/g/a"));
        assert_eq!(store.keep_repo("E:/a", "").unwrap().repo, None);
    }

    /// 7b.47, t634: the GitLab checkbox is kept on its own and survives a reload; the link, the
    /// text and a later link change keep it; a version 5 file reads with it off, and off is not
    /// written.
    #[test]
    fn the_gitlab_mark_is_kept_on_its_own_and_reads_off_from_version_5() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(FILE),
            r#"{"version":5,"projects":{"E:/a":{"text":"t","repo":"https://git.example/g/a"}}}"#,
        )
        .unwrap();
        let (mut store, _) = NotesStore::load(dir.path());
        assert!(!store.get("E:/a").repo_gitlab);
        let kept = store.keep_repo_gitlab("E:/a", true).unwrap();
        assert!(kept.repo_gitlab);
        assert_eq!(kept.repo.as_deref(), Some("https://git.example/g/a"));
        assert_eq!(kept.text, "t");
        assert_eq!(NotesStore::load(dir.path()).0.get("E:/a"), kept);
        assert!(
            store
                .keep_repo("E:/a", "https://git.example/g/b")
                .unwrap()
                .repo_gitlab
        );
        assert!(store.keep("E:/a", "moved".into(), "").unwrap().repo_gitlab);
        store.keep_repo_gitlab("E:/a", false).unwrap();
        let written = fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(!written.contains("repoGitlab"), "{written}");
        assert!(written.contains("\"version\": 6"), "{written}");
    }

    /// Item 204: the folder's `origin` remote, read from `.git/config`, as the page a browser
    /// opens; none when there is no repository, no origin or an address that is no web page.
    #[test]
    fn the_origin_remote_becomes_its_web_page() {
        let page = |url: &str| {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir(dir.path().join(".git")).unwrap();
            let config = [
                "[core]",
                "\tbare = false",
                "[remote \"upstream\"]",
                "\turl = https://other.example/x.git",
                "[remote \"origin\"]",
                &format!("\turl = {url}"),
                "\tfetch = +refs/heads/*:refs/remotes/origin/*",
                "",
            ]
            .join("\n");
            fs::write(dir.path().join(".git/config"), config).unwrap();
            origin_page(dir.path())
        };
        let gitlab = Some("https://gitlab.mtgeekman.com/claude/hive".to_owned());
        assert_eq!(page("git@gitlab.mtgeekman.com:claude/hive.git"), gitlab);
        assert_eq!(
            page("ssh://git@gitlab.mtgeekman.com:2222/claude/hive.git"),
            gitlab
        );
        assert_eq!(page("https://gitlab.mtgeekman.com/claude/hive.git"), gitlab);
        assert_eq!(
            page("https://user:token@gitlab.mtgeekman.com/claude/hive"),
            gitlab
        );
        assert_eq!(
            page("http://host.local/a/b/"),
            Some("http://host.local/a/b".to_owned())
        );
        assert_eq!(page("E:/repos/hive.git"), None);
        assert_eq!(page("file:///E:/repos/hive.git"), None);
        let none = tempfile::tempdir().unwrap();
        assert_eq!(origin_page(none.path()), None, "no repository");
        let bare = tempfile::tempdir().unwrap();
        fs::create_dir(bare.path().join(".git")).unwrap();
        fs::write(bare.path().join(".git/config"), "[core]\n\tbare = false\n").unwrap();
        assert_eq!(origin_page(bare.path()), None, "no origin");
    }
}
