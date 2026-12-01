//! The CLAUDE.md viewer and editor (item 157): the current project's `CLAUDE.md` and the global one.
//! A pillar 1 exception (spec, amendment 2026-11-02; the skills editor's and the Recycle Bin move
//! are the others): on the user's own Save, and no other way, Hive writes exactly these two files. A caller names which of the two, never a path, and a
//! session's tools have no way here.
//!
//! A Save replaces the file in place: no temporary file beside it, since that would be another file
//! written in the Claude data directory, and a rename would break a link to the user's dotfiles.
//! It refuses when the file changed since it was read, since a session or another editor may have
//! written it, and it keeps the file's line endings and byte order mark.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::Hasher;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::claude_paths::ClaudeRoot;
use crate::engine::Proposed;
use crate::host_server::Outcome;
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

pub(crate) fn version_of(bytes: &[u8]) -> String {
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
            // Nor a file that is a link into it (7b.42): a Save replaces in place, through a
            // link, which is right for the user's dotfiles and not for Claude's own files.
            let file = project.join(NAME);
            if layout::inside(&file, data) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("{} leads into the Claude data directory", file.display()),
                ));
            }
            Ok(file)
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

pub(crate) fn read_at(path: &Path) -> io::Result<ClaudeMd> {
    shown(path, on_disk(path)?)
}

pub(crate) fn save_at(path: &Path, text: &str, version: Option<&str>) -> io::Result<ClaudeMd> {
    save_within(path, text, version, None)
}

/// [`save_at`], refused when what it would write is more than `most` bytes: a skill's or an
/// agent's file is opened only up to a size, and one saved past it could not be opened again.
/// Counted as written, with the file's own line ends and mark put back, not as typed (7b.43
/// review finding 3).
pub(crate) fn save_within(
    path: &Path,
    text: &str,
    version: Option<&str>,
    most: Option<u64>,
) -> io::Result<ClaudeMd> {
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
    if let Some(most) = most.filter(|most| out.len() as u64 > *most) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "this text is {} bytes as the file keeps it, past the {most} Hive opens such a \
                 file at, so it is not saved",
                out.len()
            ),
        ));
    }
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

/// What the editor holds for one project, which it tells core as it changes, so a session's tools
/// read what the user sees (item 161). A file with no draft here reads as it is on disk.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct EditorState {
    /// The project's file's unsaved text.
    pub project_draft: Option<String>,
    /// The global file's unsaved text.
    pub global_draft: Option<String>,
    pub highlight: Option<Highlight>,
    /// What the skills editor holds for this project (item 176), which tells core apart: the
    /// CLAUDE.md editor's word leaves it as it is.
    #[serde(skip)]
    #[ts(skip)]
    pub skills: crate::skills::SkillsHeld,
    /// What the agents editor holds for this project (item 206), told apart as the skills' is.
    #[serde(skip)]
    #[ts(skip)]
    pub agents: crate::agents::AgentsHeld,
}

/// What the user has highlighted.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Highlight {
    pub file: ClaudeMdKind,
    /// Where it starts in that file's text, in bytes of its UTF-8.
    #[ts(type = "number")]
    pub start: u64,
    pub text: String,
}

/// The editors open now, by project key; one store serves the window state and the engine.
pub type Editors = Arc<Mutex<HashMap<String, EditorState>>>;

/// One tool call on a CLAUDE.md, its arguments read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaudeMdCall {
    Read {
        file: ClaudeMdKind,
    },
    Outline {
        file: ClaudeMdKind,
    },
    ReadSection {
        file: ClaudeMdKind,
        heading: String,
    },
    ReadHighlighted,
    Propose {
        file: ClaudeMdKind,
        text: String,
    },
    ReplaceSection {
        file: ClaudeMdKind,
        heading: String,
        text: String,
    },
    ReplaceHighlighted {
        text: String,
    },
}

/// What a call comes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Answer(String),
    Refused(String),
    /// A change, for a card.
    Propose(Proposed),
}

/// Where a session's calls read: the project it runs in, the project's folder and the Claude data
/// directory, and the editors.
pub struct Scope<'a> {
    pub editors: &'a Editors,
    pub project: &'a str,
    pub root: &'a Path,
    pub data: &'a Path,
}

/// About how many tokens a text costs: Hive has no tokenizer and stays offline, and about four
/// characters to a token is near enough to see what trimming saves (item 160).
pub fn estimate(text: &str) -> usize {
    text.chars().count().div_ceil(4)
}

/// One heading of a file, with where its section runs in the text, in bytes: to the next heading
/// of the same or a higher level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub level: usize,
    pub title: String,
    pub start: usize,
    pub end: usize,
}

/// A file's headings, in order. A `#` inside a fenced code block is no heading.
pub fn outline(text: &str) -> Vec<Section> {
    let mut sections: Vec<Section> = Vec::new();
    let mut fence: Option<char> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let bare = line.trim_start();
        let mark = bare.chars().next().filter(|c| matches!(c, '`' | '~'));
        if let Some(mark) = mark
            && bare.starts_with(&mark.to_string().repeat(3))
        {
            match fence {
                None => fence = Some(mark),
                Some(open) if open == mark => fence = None,
                Some(_) => {}
            }
            continue;
        }
        if fence.is_some() {
            continue;
        }
        let level = line.chars().take_while(|c| *c == '#').count();
        let rest = &line[level..];
        if (1..=6).contains(&level) && (rest.starts_with(' ') || rest.trim().is_empty()) {
            sections.push(Section {
                level,
                title: rest.trim().to_owned(),
                start,
                end: text.len(),
            });
        }
    }
    for i in 0..sections.len() {
        let level = sections[i].level;
        if let Some(next) = sections[i + 1..].iter().find(|s| s.level <= level) {
            sections[i].end = next.start;
        }
    }
    sections
}

fn file_name(file: ClaudeMdKind) -> &'static str {
    match file {
        ClaudeMdKind::Project => "this project's CLAUDE.md",
        ClaudeMdKind::Global => "the global CLAUDE.md",
    }
}

/// A file's text as the user sees it: the editor's draft, else what is on disk.
fn current(scope: &Scope, file: ClaudeMdKind) -> Result<(String, bool), String> {
    let editors = scope.editors.lock();
    let editor = editors.get(scope.project);
    let draft = editor.and_then(|e| match file {
        ClaudeMdKind::Project => e.project_draft.clone(),
        ClaudeMdKind::Global => e.global_draft.clone(),
    });
    drop(editors);
    if let Some(draft) = draft {
        return Ok((draft, true));
    }
    let path = target(file, Some(scope.root), scope.data).map_err(|e| e.to_string())?;
    let read =
        read_at(&path).map_err(|e| format!("Hive could not read {}: {e}", file_name(file)))?;
    Ok((read.text, false))
}

/// The section a heading names, or why not: `Layout` and `## Layout` both name one, and a name more
/// than one section holds is refused, with the outline's way of telling them apart.
pub(crate) fn section_of<'a>(text: &'a str, heading: &str) -> Result<(&'a str, usize), String> {
    let wanted = heading.trim().trim_start_matches('#').trim();
    let sections = outline(text);
    let found: Vec<_> = sections.iter().filter(|s| s.title == wanted).collect();
    match found.as_slice() {
        [one] => Ok((&text[one.start..one.end], one.start)),
        [] => Err(format!(
            "There is no heading {wanted:?}. outline_instructions lists them."
        )),
        many => Err(format!(
            "{} headings read {wanted:?}. Highlighted text can name one of them: ask the user to highlight it.",
            many.len()
        )),
    }
}

fn highlight(scope: &Scope) -> Option<Highlight> {
    scope.editors.lock().get(scope.project)?.highlight.clone()
}

const NOTHING_HIGHLIGHTED: &str =
    "The user has nothing highlighted in the CLAUDE.md editor. Ask them to highlight the text.";

/// A file's headings as a session's outline call answers them.
pub(crate) fn outline_text(name: &str, text: &str) -> String {
    let lines: Vec<String> = outline(text)
        .iter()
        .map(|s| {
            let cost = estimate(&text[s.start..s.end]);
            format!("{} {} (about {cost} tokens)", "#".repeat(s.level), s.title)
        })
        .collect();
    let head = format!("{name}, about {} tokens.", estimate(text));
    if lines.is_empty() {
        format!("{head} It has no headings.")
    } else {
        format!(
            "{head} A section's count holds the sections under it.\n\n{}",
            lines.join("\n")
        )
    }
}

/// The file and the highlighted text a session last read in the CLAUDE.md editor.
pub type HighlightRead = Option<(ClaudeMdKind, String)>;

/// Runs one call. `read` holds the highlighted text this session last read, with its file: a
/// replace must follow a read of what is highlighted now, in that file, so it cannot land on text
/// the model has not seen (the same words in the other CLAUDE.md included: 7b.35 review finding 8).
pub fn run(scope: &Scope, call: ClaudeMdCall, read: &mut HighlightRead) -> Asked {
    let refused = Asked::Refused;
    let whole = |file| current(scope, file);
    match call {
        ClaudeMdCall::Read { file } => match whole(file) {
            Ok((text, draft)) => {
                let state = if draft {
                    "with the user's unsaved changes"
                } else {
                    "as saved"
                };
                Asked::Answer(format!(
                    "{}, {state}, about {} tokens:\n\n{text}",
                    file_name(file),
                    estimate(&text)
                ))
            }
            Err(why) => refused(why),
        },
        ClaudeMdCall::Outline { file } => match whole(file) {
            Ok((text, _)) => Asked::Answer(outline_text(file_name(file), &text)),
            Err(why) => refused(why),
        },
        ClaudeMdCall::ReadSection { file, heading } => match whole(file) {
            Ok((text, _)) => match section_of(&text, &heading) {
                Ok((found, _)) => Asked::Answer(found.to_owned()),
                Err(why) => refused(why),
            },
            Err(why) => refused(why),
        },
        ClaudeMdCall::ReadHighlighted => match highlight(scope) {
            Some(seen) => {
                *read = Some((seen.file, seen.text.clone()));
                Asked::Answer(format!(
                    "Highlighted in {}:\n\n{}",
                    file_name(seen.file),
                    seen.text
                ))
            }
            None => refused(NOTHING_HIGHLIGHTED.to_owned()),
        },
        ClaudeMdCall::Propose { file, text } => match whole(file) {
            Ok((before, _)) => Asked::Propose(Proposed::ClaudeMd {
                file,
                whole: true,
                what: "the whole of".to_owned(),
                before,
                after: text.replace("\r\n", "\n"),
                start: 0,
            }),
            Err(why) => refused(why),
        },
        ClaudeMdCall::ReplaceSection {
            file,
            heading,
            text,
        } => match whole(file) {
            Ok((body, _)) => match section_of(&body, &heading) {
                Ok((found, start)) => Asked::Propose(Proposed::ClaudeMd {
                    file,
                    whole: false,
                    what: format!(
                        "the section {:?} of",
                        heading.trim().trim_start_matches('#').trim()
                    ),
                    before: found.to_owned(),
                    after: keeping_its_end(found, &text.replace("\r\n", "\n")),
                    start: start as u64,
                }),
                Err(why) => refused(why),
            },
            Err(why) => refused(why),
        },
        ClaudeMdCall::ReplaceHighlighted { text } => {
            let Some(seen) = highlight(scope) else {
                return refused(NOTHING_HIGHLIGHTED.to_owned());
            };
            if read.as_ref() != Some(&(seen.file, seen.text.clone())) {
                return refused(
                    "The highlighted text is not what you last read: the user may have moved it. \
                     Call read_highlighted first."
                        .to_owned(),
                );
            }
            Asked::Propose(Proposed::ClaudeMd {
                file: seen.file,
                whole: false,
                what: "the highlighted text of".to_owned(),
                before: seen.text,
                after: text.replace("\r\n", "\n"),
                start: seen.start,
            })
        }
    }
}

/// A section's new text, ending as the section did: what follows is the next heading, which must
/// keep a line of its own however the model ended its text.
pub(crate) fn keeping_its_end(section: &str, new: &str) -> String {
    let end = &section[section.trim_end().len()..];
    format!("{}{end}", new.trim_end())
}

/// Where `before` stands in `text`: at `start` if it still does, the user having typed nothing
/// above it, else wherever it stands if that is one place.
pub(crate) fn place(text: &str, before: &str, start: usize) -> Option<usize> {
    if before.is_empty() {
        return None;
    }
    if text.get(start..start + before.len()) == Some(before) {
        return Some(start);
    }
    let mut found = text.match_indices(before).map(|(at, _)| at);
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// The user's word on a card proposing a change to a CLAUDE.md, a skill's file or an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Decline,
    /// The change goes to the editor, unsaved.
    Accept,
    /// Accept & Save (7b.36, the user's request of 2026-11-25): the change is written to the file
    /// at once, while the editor holds no unsaved text of that file; else it goes to the editor as
    /// Accept's does, and why it was not saved is told (pillar 1, amendment 2026-11-25).
    AcceptAndSave,
}

impl Answer {
    pub fn of(accept: bool, save: bool) -> Self {
        match (accept, save) {
            (false, _) => Self::Decline,
            (true, false) => Self::Accept,
            (true, true) => Self::AcceptAndSave,
        }
    }
}

/// What the session is told when Accept put a change in the editor.
pub(crate) const ACCEPTED: &str = "The user accepted: the change is in the editor, not saved. The file changes only when the user saves it.";
/// What the session is told when Accept & Save wrote the file.
pub(crate) const SAVED: &str = "The user accepted and saved: the file is changed on disk.";
/// Why Accept & Save wrote nothing while the editor held the file's unsaved text.
pub(crate) const HELD: &str = "the editor holds unsaved changes to this file";

/// Accept & Save's write: refused while the editor holds a draft of the file (`draft`), else
/// `write`'s, which checks the file is still what the change was built on.
pub(crate) fn save_now(
    draft: bool,
    write: impl FnOnce() -> io::Result<ClaudeMd>,
) -> Result<(), String> {
    if draft {
        return Err(HELD.to_owned());
    }
    write().map(|_| ()).map_err(|e| e.to_string())
}

/// Whether another project's editor holds unsaved text of a global file, as `held` reads an
/// editor (7b.36 review finding 1): the global CLAUDE.md, a global skill and a global agent are
/// every project's, while each project's editor keeps its own drafts of them.
pub(crate) fn held_elsewhere(scope: &Scope, held: impl Fn(&EditorState) -> bool) -> bool {
    scope
        .editors
        .lock()
        .iter()
        .any(|(project, editor)| project != scope.project && held(editor))
}

/// What the session is told, and the user's notice, when Accept & Save went to the editor instead.
pub(crate) fn not_saved(why: &str) -> (String, String) {
    (
        format!(
            "The user accepted and asked to save, but it was not saved ({why}): the change is in \
             the editor, not saved. The file changes only when the user saves it."
        ),
        format!("The change is in the editor, not saved: {why}."),
    )
}

/// How a CLAUDE.md proposal the user answered came out.
#[derive(Debug, Clone, PartialEq)]
pub struct Settled {
    pub outcome: Outcome,
    /// Accepted: the file and its text as the editor is to hold it, unsaved.
    pub edit: Option<(ClaudeMdKind, String)>,
    /// Accept & Save wrote this file (7b.36): an editor that has it open, unchanged, reads it again.
    pub saved: Option<ClaudeMdKind>,
    pub problem: Option<String>,
}

/// Settles a proposal. Accepted, the text goes to the editor, and only the user's Save writes it
/// (pillar 1, amendment 2026-11-02), or the user's Accept & Save while the editor holds no unsaved
/// text of the file (amendment 2026-11-25). What it replaces must still be there.
pub fn settle(scope: &Scope, change: &Proposed, answer: Answer) -> Settled {
    let told = |text: &str| Settled {
        outcome: Outcome::Text(text.to_owned()),
        edit: None,
        saved: None,
        problem: None,
    };
    let Proposed::ClaudeMd {
        file,
        whole,
        before,
        after,
        start,
        ..
    } = change
    else {
        return told("That was no change to a CLAUDE.md.");
    };
    if answer == Answer::Decline {
        return told("The user declined the change. The file and the editor are unchanged.");
    }
    let stale = || {
        Settled {
        problem: Some("The text changed after the session proposed this, so nothing was changed; the session was told.".to_owned()),
        ..told("The text changed after this proposal (the user edited it), so nothing was changed. Read it again before proposing a change.")
    }
    };
    let Ok((text, draft)) = current(scope, *file) else {
        return stale();
    };
    let edited = if *whole {
        (text == *before).then(|| after.clone())
    } else {
        place(&text, before, *start as usize)
            .map(|at| format!("{}{after}{}", &text[..at], &text[at + before.len()..]))
    };
    let Some(edited) = edited else {
        return stale();
    };
    let mut unsaved = None;
    if answer == Answer::AcceptAndSave {
        let write = || {
            let path = target(*file, Some(scope.root), scope.data)?;
            let read = read_at(&path)?;
            // As the user's Save: against the version the change was built on.
            if read.text != text {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "this file changed on disk since Hive read it, so nothing was saved",
                ));
            }
            save_at(&path, &edited, read.version.as_deref())
        };
        let elsewhere =
            *file == ClaudeMdKind::Global && held_elsewhere(scope, |e| e.global_draft.is_some());
        match save_now(draft || elsewhere, write) {
            Ok(()) => {
                return Settled {
                    saved: Some(*file),
                    ..told(SAVED)
                };
            }
            Err(why) => unsaved = Some(not_saved(&why)),
        }
    }
    // What the editor is about to hold: the next Accept builds on it, whatever the UI has said yet.
    let mut editors = scope.editors.lock();
    let editor = editors.entry(scope.project.to_owned()).or_default();
    let held = match file {
        ClaudeMdKind::Project => &mut editor.project_draft,
        ClaudeMdKind::Global => &mut editor.global_draft,
    };
    *held = Some(edited.clone());
    editor.highlight = None;
    drop(editors);
    match unsaved {
        Some((said, notice)) => Settled {
            edit: Some((*file, edited)),
            problem: Some(notice),
            ..told(&said)
        },
        None => Settled {
            edit: Some((*file, edited)),
            ..told(ACCEPTED)
        },
    }
}

/// The Claude data directory, for a session's calls.
pub fn data_folder() -> Result<PathBuf, String> {
    data_dir().map_err(|e| e.to_string())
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

    /// 7b.42, item 17: a project's CLAUDE.md that is a link into the Claude data directory names
    /// a file there, which the project's editor must not write. A link to a file is made by the
    /// system's own command; where that needs a privilege the user lacks (Windows without
    /// Developer Mode), the test says so and checks nothing.
    #[test]
    fn a_projects_claude_md_that_leads_into_the_data_directory_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("claude");
        let project = tmp.path().join("project");
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(&project).unwrap();
        fs::write(data.join("settings.json"), "{}").unwrap();
        // A file beside it is the project's own, with or without the link.
        let plain = tmp.path().join("plain");
        fs::create_dir_all(&plain).unwrap();
        assert!(target(ClaudeMdKind::Project, Some(&plain), &data).is_ok());
        let link = project.join(NAME);
        let made = if std::env::consts::OS == "windows" {
            std::process::Command::new("cmd")
                .args(["/C", "mklink"])
                .arg(&link)
                .arg(data.join("settings.json"))
                .output()
        } else {
            std::process::Command::new("ln")
                .arg("-s")
                .arg(data.join("settings.json"))
                .arg(&link)
                .output()
        };
        if !made.is_ok_and(|done| done.status.success()) {
            eprintln!("no link to a file could be made here, so the refusal is not checked");
            return;
        }
        assert_eq!(
            target(ClaudeMdKind::Project, Some(&project), &data)
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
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

    struct Bench {
        _dirs: (tempfile::TempDir, tempfile::TempDir),
        root: PathBuf,
        data: PathBuf,
        editors: Editors,
    }

    impl Bench {
        fn new(project_file: &str) -> Self {
            let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let (root, data) = (a.path().to_path_buf(), b.path().to_path_buf());
            fs::write(root.join(NAME), project_file).unwrap();
            fs::write(data.join(NAME), "# Global\n").unwrap();
            Self {
                _dirs: (a, b),
                root,
                data,
                editors: Editors::default(),
            }
        }
        fn scope(&self) -> Scope<'_> {
            Scope {
                editors: &self.editors,
                project: "p",
                root: &self.root,
                data: &self.data,
            }
        }
        fn hold(&self, state: EditorState) {
            self.editors.lock().insert("p".into(), state);
        }
        fn run(&self, call: ClaudeMdCall, read: &mut HighlightRead) -> Asked {
            run(&self.scope(), call, read)
        }
    }

    const FILE: &str = "# Title\nIntro\n\n## Layout\nOne\n### Deep\nTwo\n\n## Rules\n```\n# not a heading\n```\nEnd\n";
    const P: ClaudeMdKind = ClaudeMdKind::Project;

    fn answer(asked: Asked) -> String {
        let Asked::Answer(text) = asked else {
            panic!("{asked:?}")
        };
        text
    }

    #[test]
    fn about_four_characters_to_a_token() {
        assert_eq!(estimate(""), 0);
        assert_eq!(estimate("abcd"), 1);
        assert_eq!(estimate("abcde"), 2);
        assert_eq!(
            estimate("\u{4e16}\u{754c}\u{4e16}\u{754c}"),
            1,
            "characters, not bytes"
        );
    }

    #[test]
    fn the_outline_runs_a_section_to_the_next_of_its_level_and_skips_a_fence() {
        let sections = outline(FILE);
        let titles: Vec<_> = sections
            .iter()
            .map(|s| (s.level, s.title.as_str()))
            .collect();
        assert_eq!(
            titles,
            [(1, "Title"), (2, "Layout"), (3, "Deep"), (2, "Rules")]
        );
        let layout = &sections[1];
        assert_eq!(
            &FILE[layout.start..layout.end],
            "## Layout\nOne\n### Deep\nTwo\n\n"
        );
        assert_eq!(sections[0].end, FILE.len(), "the title holds all of it");
        assert_eq!(outline("#tag\n####### seven\n"), []);
    }

    #[test]
    fn a_read_says_whether_it_is_the_users_unsaved_text() {
        let bench = Bench::new(FILE);
        let mut read = None;
        let saved = answer(bench.run(ClaudeMdCall::Read { file: P }, &mut read));
        assert!(
            saved.contains("as saved") && saved.contains("## Rules"),
            "{saved}"
        );
        let global = answer(bench.run(
            ClaudeMdCall::Read {
                file: ClaudeMdKind::Global,
            },
            &mut read,
        ));
        assert!(global.contains("# Global"));
        bench.hold(EditorState {
            project_draft: Some("# Draft\n".into()),
            ..EditorState::default()
        });
        let draft = answer(bench.run(ClaudeMdCall::Read { file: P }, &mut read));
        assert!(
            draft.contains("unsaved") && draft.contains("# Draft"),
            "{draft}"
        );
        assert_eq!(
            fs::read_to_string(bench.root.join(NAME)).unwrap(),
            FILE,
            "no write"
        );
    }

    #[test]
    fn a_section_is_found_by_its_name_with_or_without_its_hashes() {
        let bench = Bench::new(FILE);
        let mut read = None;
        for heading in ["Layout", "## Layout", " Layout "] {
            let text = answer(bench.run(
                ClaudeMdCall::ReadSection {
                    file: P,
                    heading: heading.into(),
                },
                &mut read,
            ));
            assert!(
                text.starts_with("## Layout") && text.contains("Two") && !text.contains("Rules")
            );
        }
        let none = bench.run(
            ClaudeMdCall::ReadSection {
                file: P,
                heading: "Nope".into(),
            },
            &mut read,
        );
        assert!(matches!(none, Asked::Refused(why) if why.contains("no heading")));
        let twice = Bench::new("## A\nx\n## A\ny\n");
        let many = twice.run(
            ClaudeMdCall::ReadSection {
                file: P,
                heading: "A".into(),
            },
            &mut read,
        );
        assert!(matches!(many, Asked::Refused(why) if why.contains("2 headings")));
    }

    fn highlighted(text: &str, start: u64) -> EditorState {
        EditorState {
            highlight: Some(Highlight {
                file: P,
                start,
                text: text.into(),
            }),
            ..EditorState::default()
        }
    }

    #[test]
    fn a_highlight_must_be_read_before_it_is_replaced() {
        let bench = Bench::new(FILE);
        let mut read = None;
        let call = || ClaudeMdCall::ReplaceHighlighted { text: "New".into() };
        assert!(matches!(
            bench.run(ClaudeMdCall::ReadHighlighted, &mut read),
            Asked::Refused(_)
        ));
        assert!(
            matches!(bench.run(call(), &mut read), Asked::Refused(_)),
            "nothing highlighted"
        );
        bench.hold(highlighted("Intro", 8));
        assert!(
            matches!(bench.run(call(), &mut read), Asked::Refused(why) if why.contains("read_highlighted"))
        );
        assert!(answer(bench.run(ClaudeMdCall::ReadHighlighted, &mut read)).ends_with("Intro"));
        // The user moves it: what was read is not what would be replaced.
        bench.hold(highlighted("One", 28));
        assert!(matches!(bench.run(call(), &mut read), Asked::Refused(_)));
        bench.run(ClaudeMdCall::ReadHighlighted, &mut read);
        let Asked::Propose(Proposed::ClaudeMd {
            before,
            after,
            start,
            ..
        }) = bench.run(call(), &mut read)
        else {
            panic!("a proposal");
        };
        assert_eq!((before.as_str(), after.as_str(), start), ("One", "New", 28));
    }

    fn change(before: &str, after: &str, start: u64) -> Proposed {
        Proposed::ClaudeMd {
            file: P,
            whole: false,
            what: "x".into(),
            before: before.into(),
            after: after.into(),
            start,
        }
    }

    #[test]
    fn accept_gives_the_editor_the_text_and_writes_nothing() {
        let bench = Bench::new(FILE);
        let settled = settle(&bench.scope(), &change("Intro", "Hello", 8), Answer::Accept);
        let (file, text) = settled.edit.unwrap();
        assert_eq!(file, P);
        assert!(text.starts_with("# Title\nHello\n"));
        assert_eq!(
            fs::read_to_string(bench.root.join(NAME)).unwrap(),
            FILE,
            "Save writes, not Accept"
        );
        let Outcome::Text(told) = settled.outcome else {
            panic!()
        };
        assert!(told.contains("not saved"));
    }

    /// 7b.36: Accept & Save writes the file at once while the editor holds none of its text.
    #[test]
    fn accept_and_save_writes_the_file_when_the_editor_holds_none_of_it() {
        let bench = Bench::new(FILE);
        let settled = settle(
            &bench.scope(),
            &change("Intro", "Hello", 8),
            Answer::AcceptAndSave,
        );
        assert_eq!(settled.saved, Some(P));
        assert_eq!(settled.edit, None, "nothing goes to the editor");
        assert_eq!(settled.problem, None);
        assert_eq!(settled.outcome, Outcome::Text(SAVED.to_owned()));
        let written = fs::read_to_string(bench.root.join(NAME)).unwrap();
        assert!(written.starts_with("# Title\nHello\n"), "{written}");
        // The editor holds no draft of it afterwards: the next proposal builds on the file.
        assert_eq!(bench.editors.lock().get("p"), None);
    }

    /// 7b.36: with the user's unsaved text in the editor, nothing is written; the change joins that
    /// text in the editor, as Accept's does, and both the session and the user are told why.
    #[test]
    fn accept_and_save_goes_to_the_editor_while_it_holds_unsaved_text() {
        let bench = Bench::new(FILE);
        let typed = FILE.replace("End", "End, typed");
        bench.hold(EditorState {
            project_draft: Some(typed.clone()),
            ..EditorState::default()
        });
        let settled = settle(
            &bench.scope(),
            &change("Intro", "Hello", 8),
            Answer::AcceptAndSave,
        );
        assert_eq!(settled.saved, None);
        let (file, text) = settled.edit.unwrap();
        assert_eq!(file, P);
        assert!(
            text.contains("Hello") && text.contains("End, typed"),
            "{text}"
        );
        assert_eq!(fs::read_to_string(bench.root.join(NAME)).unwrap(), FILE);
        assert!(settled.problem.unwrap().contains(HELD));
        let Outcome::Text(told) = settled.outcome else {
            panic!()
        };
        assert!(told.contains("not saved") && told.contains(HELD), "{told}");
    }

    /// 7b.36: a draft of the other file is no bar: only the file the change is to is checked.
    #[test]
    fn accept_and_save_minds_only_the_file_it_changes() {
        let bench = Bench::new(FILE);
        bench.hold(EditorState {
            global_draft: Some("# Global, typed\n".into()),
            ..EditorState::default()
        });
        let settled = settle(
            &bench.scope(),
            &change("Intro", "Hello", 8),
            Answer::AcceptAndSave,
        );
        assert_eq!(settled.saved, Some(P));
        assert_eq!(
            fs::read_to_string(bench.data.join(NAME)).unwrap(),
            "# Global\n"
        );
    }

    /// 7b.36 review finding 1: the global file is every project's, so another project's editor
    /// holding unsaved text of it keeps Accept & Save from writing it, as this project's does.
    #[test]
    fn accept_and_save_leaves_the_global_file_another_project_holds_unsaved() {
        let bench = Bench::new(FILE);
        bench.editors.lock().insert(
            "elsewhere".into(),
            EditorState {
                global_draft: Some("# Global, typed elsewhere\n".into()),
                ..EditorState::default()
            },
        );
        let global = Proposed::ClaudeMd {
            file: ClaudeMdKind::Global,
            whole: true,
            what: "x".into(),
            before: "# Global\n".into(),
            after: "# Global, new\n".into(),
            start: 0,
        };
        let settled = settle(&bench.scope(), &global, Answer::AcceptAndSave);
        assert_eq!(settled.saved, None);
        assert!(settled.problem.unwrap().contains(HELD));
        assert_eq!(
            fs::read_to_string(bench.data.join(NAME)).unwrap(),
            "# Global\n"
        );
        // The project's own file is that project's alone: another's drafts are no bar to it.
        bench.editors.lock().insert(
            "elsewhere".into(),
            EditorState {
                project_draft: Some("theirs".into()),
                ..EditorState::default()
            },
        );
        let settled = settle(
            &bench.scope(),
            &change("Intro", "Hello", 8),
            Answer::AcceptAndSave,
        );
        assert_eq!(settled.saved, Some(P));
    }

    #[test]
    fn decline_changes_nothing() {
        let bench = Bench::new(FILE);
        assert_eq!(
            settle(
                &bench.scope(),
                &change("Intro", "Hello", 8),
                Answer::Decline
            )
            .edit,
            None
        );
    }

    #[test]
    fn typing_above_keeps_a_change_that_still_stands_in_one_place() {
        let bench = Bench::new(FILE);
        bench.hold(EditorState {
            project_draft: Some(format!("# New top\n{FILE}")),
            ..EditorState::default()
        });
        let (_, text) = settle(&bench.scope(), &change("Intro", "Hello", 8), Answer::Accept)
            .edit
            .unwrap();
        assert!(text.contains("# New top\n# Title\nHello\n"));
    }

    #[test]
    fn text_gone_or_now_in_two_places_is_refused_and_says_so() {
        let bench = Bench::new(FILE);
        bench.hold(EditorState {
            project_draft: Some("no such words".into()),
            ..EditorState::default()
        });
        let gone = settle(&bench.scope(), &change("Intro", "Hello", 8), Answer::Accept);
        assert_eq!(gone.edit, None);
        assert!(gone.problem.unwrap().contains("nothing was changed"));
        bench.hold(EditorState {
            project_draft: Some("xx Intro Intro".into()),
            ..EditorState::default()
        });
        assert_eq!(
            settle(&bench.scope(), &change("Intro", "Hello", 0), Answer::Accept).edit,
            None
        );
    }

    #[test]
    fn the_whole_file_replaces_the_whole_file_and_an_empty_file_can_be_filled() {
        for start in [FILE, ""] {
            let bench = Bench::new(start);
            let call = ClaudeMdCall::Propose {
                file: P,
                text: "# New\n".into(),
            };
            let Asked::Propose(proposed) = bench.run(call, &mut None) else {
                panic!("a proposal")
            };
            let (_, text) = settle(&bench.scope(), &proposed, Answer::Accept)
                .edit
                .unwrap();
            assert_eq!(text, "# New\n");
        }
    }

    /// Review finding 4: the next heading must stay on a line of its own.
    #[test]
    fn a_section_replaced_with_no_line_end_keeps_the_next_heading_whole() {
        let bench = Bench::new("## A\nold\n\n## B\nx\n");
        let mut read = None;
        let call = ClaudeMdCall::ReplaceSection {
            file: P,
            heading: "A".into(),
            text: "## A\nnew".into(),
        };
        let Asked::Propose(proposed) = bench.run(call, &mut read) else {
            panic!("a proposal")
        };
        let (_, text) = settle(&bench.scope(), &proposed, Answer::Accept)
            .edit
            .unwrap();
        assert_eq!(text, "## A\nnew\n\n## B\nx\n");
    }

    /// Review finding 7: a second Accept builds on the first, whatever the UI has said yet.
    #[test]
    fn a_second_accept_keeps_the_first() {
        let bench = Bench::new("## A\nold a\n\n## B\nold b\n");
        let mut read = None;
        let propose = |heading: &str, text: &str, read: &mut HighlightRead| {
            let call = ClaudeMdCall::ReplaceSection {
                file: P,
                heading: heading.into(),
                text: text.into(),
            };
            let Asked::Propose(proposed) = bench.run(call, read) else {
                panic!("a proposal")
            };
            proposed
        };
        let first = propose("A", "## A\nnew a\n\n", &mut read);
        let second = propose("B", "## B\nnew b\n", &mut read);
        settle(&bench.scope(), &first, Answer::Accept).edit.unwrap();
        let (_, text) = settle(&bench.scope(), &second, Answer::Accept)
            .edit
            .unwrap();
        assert_eq!(text, "## A\nnew a\n\n## B\nnew b\n");
    }

    /// Review finding 9: a proposal of the whole file is stale once the file is any different.
    #[test]
    fn a_whole_file_proposal_is_refused_once_the_text_has_changed() {
        let empty = Bench::new("");
        let mut read = None;
        let call = ClaudeMdCall::Propose {
            file: P,
            text: "# New\n".into(),
        };
        let Asked::Propose(proposed) = empty.run(call.clone(), &mut read) else {
            panic!("a proposal")
        };
        empty.hold(EditorState {
            project_draft: Some("# Mine\n".into()),
            ..EditorState::default()
        });
        assert_eq!(
            settle(&empty.scope(), &proposed, Answer::Accept).edit,
            None,
            "an empty file, typed in since"
        );

        let full = Bench::new("# Old\n");
        let Asked::Propose(proposed) = full.run(call, &mut read) else {
            panic!("a proposal")
        };
        full.hold(EditorState {
            project_draft: Some("# Old\nand more\n".into()),
            ..EditorState::default()
        });
        assert_eq!(
            settle(&full.scope(), &proposed, Answer::Accept).edit,
            None,
            "appended to since"
        );
    }
}
