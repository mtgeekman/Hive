//! The skills editor (item 176): each skill's files, global, this project's or a plugin's. Pillar
//! 1's amendment of 2026-11-02: on the user's own Save, and no other way, Hive writes a text file
//! that already exists inside a global or project skill. A plugin's are read-only, since an update
//! would overwrite them. A session's tools can read and propose, and an accepted change goes to the
//! editor unsaved, as with a CLAUDE.md. The file handling is [`claude_md`]'s: replaced in place,
//! refused when it changed since it was read, keeping its line endings and byte order mark.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::claude_md::{self, Asked, ClaudeMd, Scope, estimate};
use crate::claude_paths;
use crate::engine::Proposed;
use crate::host_server::Outcome;
use crate::layout;

/// Every skill's main file.
pub const SKILL_MD: &str = "SKILL.md";
/// The most a skill's file can be to open, as a text attachment.
const FILE_MAX: u64 = 1024 * 1024;
/// The most files a skill lists; `Skill::more` says there were others.
const FILES_MAX: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SkillScope {
    Global,
    Project,
    /// Read-only. Its skill's name is `plugin:skill`.
    Plugin,
}

impl SkillScope {
    fn word(self) -> &'static str {
        match self {
            SkillScope::Global => "global",
            SkillScope::Project => "project",
            SkillScope::Plugin => "plugin",
        }
    }
}

/// One skill, as the editor and a session's `list_skills` show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    pub scope: SkillScope,
    pub name: String,
    /// What its `SKILL.md` says of itself, on one line.
    pub description: Option<String>,
    /// Where it is, to show the user.
    pub folder: String,
    /// Its files, relative to its folder with `/`, `SKILL.md` first. A link is left out.
    pub files: Vec<String>,
    /// It has more files than these.
    pub more: bool,
}

/// One file of one skill. A caller names these, never a whole path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SkillFile {
    pub scope: SkillScope,
    pub skill: String,
    pub path: String,
}

/// What the skills editor holds for one project, as the CLAUDE.md editor's state does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SkillsHeld {
    /// Unsaved text, of files that differ from what was read.
    pub drafts: Vec<SkillDraft>,
    pub highlight: Option<SkillHighlight>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SkillDraft {
    pub file: SkillFile,
    pub text: String,
}

/// What the user has highlighted, its start in bytes of the file's UTF-8.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SkillHighlight {
    pub file: SkillFile,
    #[ts(type = "number")]
    pub start: u64,
    pub text: String,
}

fn refused(kind: io::ErrorKind, words: impl Into<String>) -> io::Error {
    io::Error::new(kind, words.into())
}

/// A name that stays in the folder it is joined to, on Windows too: no separator, no drive or
/// stream's `:`, no `.` or `..`, and no trailing dot or space, which Windows drops.
pub(crate) fn one_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.ends_with(['.', ' '])
        && !name.contains(['/', '\\', ':', '\0'])
}

/// The plugins installed, by name, from the CLI's `installed_plugins.json` (version 2 on 2.1.316).
/// A shape it does not expect reads as no plugins, and a plugin's skills are only ever read.
pub(crate) fn plugins(data: &Path) -> Vec<(String, PathBuf)> {
    let Ok(bytes) = fs::read(claude_paths::plugins_file(data)) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        return Vec::new();
    };
    let Some(all) = value.get("plugins").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (key, installs) in all {
        let name = key.split('@').next().unwrap_or(key);
        let path = installs
            .as_array()
            .and_then(|list| list.first())
            .and_then(|first| first.get("installPath"))
            .and_then(Value::as_str);
        if let Some(path) = path {
            found.push((name.to_owned(), PathBuf::from(path)));
        }
    }
    found
}

/// The folder of a skill. A project inside the Claude data directory has no skills of its own.
fn folder_of(
    scope: SkillScope,
    skill: &str,
    project: Option<&Path>,
    data: &Path,
) -> io::Result<PathBuf> {
    let bad = || {
        refused(
            io::ErrorKind::InvalidInput,
            format!("no skill is named {skill:?}"),
        )
    };
    match scope {
        SkillScope::Global => {
            if !one_name(skill) {
                return Err(bad());
            }
            Ok(claude_paths::skills_folder(data).join(skill))
        }
        SkillScope::Project => {
            if !one_name(skill) {
                return Err(bad());
            }
            let project = project.ok_or_else(|| {
                refused(
                    io::ErrorKind::NotFound,
                    "this project's folder is not known",
                )
            })?;
            if layout::inside(project, data) {
                return Err(refused(
                    io::ErrorKind::PermissionDenied,
                    format!("{} is inside the Claude data directory", project.display()),
                ));
            }
            // Nor one whose folder leads there by a link (7b.42): a link to the user's own
            // dotfiles is the skill (7b.18), a link into the data directory is not the project's.
            let folder = claude_paths::project_skills(project).join(skill);
            if layout::inside(&folder, data) {
                return Err(refused(
                    io::ErrorKind::PermissionDenied,
                    format!("{} leads into the Claude data directory", folder.display()),
                ));
            }
            Ok(folder)
        }
        SkillScope::Plugin => {
            let (plugin, name) = skill.split_once(':').ok_or_else(bad)?;
            if !one_name(name) {
                return Err(bad());
            }
            plugins(data)
                .into_iter()
                .find(|(found, _)| found == plugin)
                .map(|(_, install)| claude_paths::plugin_skills(&install).join(name))
                .ok_or_else(bad)
        }
    }
}

/// The whole path of a skill's existing file: inside its folder, through no link inside it, and a
/// file. The skill's folder itself may be a link, which is the user's own doing, as to their
/// dotfiles, and the skill the CLI reads (decided in the 7b.18 review).
fn path_of(file: &SkillFile, project: Option<&Path>, data: &Path) -> io::Result<PathBuf> {
    let bad = || {
        refused(
            io::ErrorKind::InvalidInput,
            format!("{:?} is not a file of the skill {}", file.path, file.skill),
        )
    };
    let mut path = folder_of(file.scope, &file.skill, project, data)?;
    let relative = file.path.replace('\\', "/");
    if relative.is_empty() {
        return Err(bad());
    }
    for part in relative.split('/') {
        if !one_name(part)
            || gits(part)
            || !matches!(
                Path::new(part).components().next(),
                Some(Component::Normal(_))
            )
        {
            return Err(bad());
        }
        path.push(part);
        let seen = fs::symlink_metadata(&path).map_err(|_| bad())?;
        if seen.file_type().is_symlink() {
            return Err(refused(
                io::ErrorKind::PermissionDenied,
                format!("{} is a link, which Hive does not follow", file.path),
            ));
        }
    }
    if !path.is_file() {
        return Err(bad());
    }
    // The names as the file system has them, not as typed: Windows reaches `.git` under its 8.3
    // short name too (`GIT~1`, 7b.20 review finding 2).
    let skill = folder_of(file.scope, &file.skill, project, data)?;
    let (Ok(real), Ok(real_skill)) = (fs::canonicalize(&path), fs::canonicalize(&skill)) else {
        return Err(bad());
    };
    let inside = real.strip_prefix(&real_skill).map_err(|_| bad())?;
    if inside
        .components()
        .any(|part| gits(&part.as_os_str().to_string_lossy()))
    {
        return Err(bad());
    }
    Ok(path)
}

/// A file's description on one line from its front matter: a plain value, or a block's indented
/// lines joined.
pub(crate) fn description_in(text: &str) -> Option<String> {
    let mut lines = text.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    while let Some(line) = lines.next() {
        if line.trim() == "---" {
            return None;
        }
        let Some(value) = line.strip_prefix("description:") else {
            continue;
        };
        let value = value.trim();
        if !value.is_empty() && !value.starts_with(['>', '|']) {
            return Some(value.trim_matches(['"', '\'']).to_owned());
        }
        let block: Vec<&str> = lines
            .take_while(|l| l.starts_with([' ', '\t']))
            .map(str::trim)
            .collect();
        return (!block.is_empty()).then(|| block.join(" "));
    }
    None
}

/// Git's own folder (item 194), in any case as Windows reads names: a skill kept in git shows its
/// own files, and none of git's is listed, read or written. A `.git` file (a worktree's) is git's
/// too.
fn gits(name: &str) -> bool {
    name.eq_ignore_ascii_case(".git")
}

/// How much of a file a listing reads for its description: its front matter is at its start,
/// and a listing reads every skill's and every agent's file, whatever a folder not the user's
/// own put there (7b.43).
const HEAD_BYTES: u64 = 64 * 1024;

/// The start of the file at `path` as text, at most [`HEAD_BYTES`] of it; a character cut at
/// the end is replaced. `None` when it does not open or read.
pub(crate) fn head_of(path: &Path) -> Option<String> {
    let mut head = Vec::new();
    io::Read::read_to_end(
        &mut io::Read::take(fs::File::open(path).ok()?, HEAD_BYTES),
        &mut head,
    )
    .ok()?;
    Some(String::from_utf8_lossy(&head).into_owned())
}

/// How many folders deep a skill's files are listed: past any skill's own layout, and short of
/// what a folder tree made to be deep would cost the walk (7b.43).
const DEPTH_MAX: usize = 16;

fn walk(folder: &Path, relative: &str, files: &mut Vec<String>, more: &mut bool) {
    // Too deep: nothing here or below is listed, and the list says there is more.
    let depth = relative.split('/').filter(|part| !part.is_empty()).count();
    if depth > DEPTH_MAX {
        *more = true;
        return;
    }
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = if relative.is_empty() {
            name.clone()
        } else {
            format!("{relative}/{name}")
        };
        if kind.is_symlink() || gits(&name) {
            continue;
        }
        if kind.is_dir() {
            walk(&entry.path(), &path, files, more);
        } else if files.len() >= FILES_MAX {
            *more = true;
            return;
        } else {
            files.push(path);
        }
    }
}

fn skills_in(found: &mut Vec<Skill>, scope: SkillScope, folder: &Path, prefix: &str) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut names: Vec<_> = entries
        .flatten()
        .filter(|e| e.path().join(SKILL_MD).is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in names {
        let dir = folder.join(&name);
        let mut files = Vec::new();
        let mut more = false;
        walk(&dir, "", &mut files, &mut more);
        files.sort_by_key(|f| f != SKILL_MD);
        let description = head_of(&dir.join(SKILL_MD)).and_then(|text| description_in(&text));
        found.push(Skill {
            scope,
            name: format!("{prefix}{name}"),
            description,
            folder: dir.display().to_string(),
            files,
            more,
        });
    }
}

fn list_in(project: Option<&Path>, data: &Path) -> Vec<Skill> {
    let mut found = Vec::new();
    if let Some(project) = project
        && !layout::inside(project, data)
    {
        skills_in(
            &mut found,
            SkillScope::Project,
            &claude_paths::project_skills(project),
            "",
        );
        // Not one whose folder is in the data directory or leads there, which `folder_of`
        // refuses: the home folder's are the global ones themselves, listed below, and listing
        // them here too gave entries that would not open (7b.42 review finding 4).
        let skills = claude_paths::project_skills(project);
        found.retain(|skill| !layout::inside(&skills.join(&skill.name), data));
    }
    skills_in(
        &mut found,
        SkillScope::Global,
        &claude_paths::skills_folder(data),
        "",
    );
    let mut installed = plugins(data);
    installed.sort();
    for (plugin, install) in installed {
        skills_in(
            &mut found,
            SkillScope::Plugin,
            &claude_paths::plugin_skills(&install),
            &format!("{plugin}:"),
        );
    }
    found
}

fn read_in(file: &SkillFile, project: Option<&Path>, data: &Path) -> io::Result<ClaudeMd> {
    let path = path_of(file, project, data)?;
    if fs::metadata(&path)?.len() > FILE_MAX {
        return Err(refused(
            io::ErrorKind::InvalidData,
            "this file is over 1 MB, so Hive will not open it",
        ));
    }
    let read = claude_md::read_at(&path)?;
    if read.text.contains('\0') {
        return Err(refused(
            io::ErrorKind::InvalidData,
            "this file is not text, so Hive will not open it",
        ));
    }
    Ok(read)
}

fn save_in(
    file: &SkillFile,
    project: Option<&Path>,
    data: &Path,
    text: &str,
    version: Option<&str>,
) -> io::Result<ClaudeMd> {
    if file.scope == SkillScope::Plugin {
        return Err(refused(
            io::ErrorKind::PermissionDenied,
            "a plugin's skill is read-only, since an update would overwrite it",
        ));
    }
    if version.is_none() {
        return Err(refused(
            io::ErrorKind::InvalidInput,
            "Hive changes a skill's files that exist, and makes none",
        ));
    }
    // Not past what the editor opens ([`FILE_MAX`], in bytes as the file keeps them): a proposal
    // is capped in characters, which can be three bytes each, so an accepted one could write a
    // file Hive then could not open (7b.43).
    claude_md::save_within(
        &path_of(file, project, data)?,
        text,
        version,
        Some(FILE_MAX),
    )
}

fn data_dir() -> io::Result<PathBuf> {
    claude_md::data_folder().map_err(|why| refused(io::ErrorKind::NotFound, why))
}

/// The skills of this project, then the global ones, then the plugins'.
pub fn list(project: Option<&Path>) -> io::Result<Vec<Skill>> {
    Ok(list_in(project, &data_dir()?))
}

pub fn read(file: &SkillFile, project: Option<&Path>) -> io::Result<ClaudeMd> {
    read_in(file, project, &data_dir()?)
}

/// The user's Save: pillar 1's amendment of 2026-11-02, item 176.
pub fn save(
    file: &SkillFile,
    project: Option<&Path>,
    text: &str,
    version: Option<&str>,
) -> io::Result<ClaudeMd> {
    save_in(file, project, &data_dir()?, text, version)
}

/// One tool call on the skills, its arguments read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillCall {
    /// The skills by name and file count; with `skill`, each skill of that name with its
    /// description and files (7b.35, the user's decision of 2026-11-19).
    List {
        skill: Option<String>,
    },
    Read {
        file: SkillFile,
    },
    Outline {
        file: SkillFile,
    },
    ReadSection {
        file: SkillFile,
        heading: String,
    },
    ReadHighlighted,
    Propose {
        file: SkillFile,
        text: String,
    },
    ReplaceSection {
        file: SkillFile,
        heading: String,
        text: String,
    },
    ReplaceHighlighted {
        text: String,
    },
}

fn name_of(file: &SkillFile) -> String {
    format!(
        "{} of the {} skill {}",
        file.path,
        file.scope.word(),
        file.skill
    )
}

/// A file's text as the user sees it: the editor's draft, else what is on disk.
fn current(scope: &Scope, file: &SkillFile) -> Result<(String, bool), String> {
    let draft = scope.editors.lock().get(scope.project).and_then(|e| {
        let draft = e.skills.drafts.iter().find(|d| d.file == *file);
        draft.map(|d| d.text.clone())
    });
    if let Some(draft) = draft {
        return Ok((draft, true));
    }
    read_in(file, Some(scope.root), scope.data)
        .map(|read| (read.text, false))
        .map_err(|e| e.to_string())
}

fn highlight(scope: &Scope) -> Option<SkillHighlight> {
    let editors = scope.editors.lock();
    editors.get(scope.project)?.skills.highlight.clone()
}

const NOTHING_HIGHLIGHTED: &str =
    "The user has nothing highlighted in the skills editor. Ask them to highlight the text.";

/// Runs one call; `read` is as [`claude_md::run`]'s.
/// `read`: the file and the highlighted text this session last read in the skills editor, which a
/// replace must follow ([`claude_md::run`]'s).
pub fn run(scope: &Scope, call: SkillCall, read: &mut Option<(SkillFile, String)>) -> Asked {
    let writable = |file: &SkillFile| {
        (file.scope == SkillScope::Plugin).then(|| {
            Asked::Refused(format!(
                "{} is read-only: a plugin update would overwrite a change.",
                name_of(file)
            ))
        })
    };
    let propose =
        |file: SkillFile, whole: bool, what: String, before: String, after: String, start: u64| {
            Asked::Propose(Proposed::Skill {
                file,
                whole,
                what,
                before,
                after,
                start,
            })
        };
    match call {
        SkillCall::List { skill: None } => {
            Asked::Answer(list_text(&list_in(Some(scope.root), scope.data)))
        }
        SkillCall::List { skill: Some(name) } => {
            let skills = list_in(Some(scope.root), scope.data);
            let named: Vec<&Skill> = skills.iter().filter(|s| s.name == name).collect();
            if named.is_empty() {
                Asked::Refused(format!("There is no skill {name}: list_skills names them."))
            } else {
                Asked::Answer(described(&named))
            }
        }
        SkillCall::Read { file } => match current(scope, &file) {
            Ok((text, draft)) => {
                let state = if draft {
                    "with the user's unsaved changes"
                } else {
                    "as saved"
                };
                Asked::Answer(format!(
                    "{}, {state}, about {} tokens:\n\n{text}",
                    name_of(&file),
                    estimate(&text)
                ))
            }
            Err(why) => Asked::Refused(why),
        },
        SkillCall::Outline { file } => match current(scope, &file) {
            Ok((text, _)) => Asked::Answer(claude_md::outline_text(&name_of(&file), &text)),
            Err(why) => Asked::Refused(why),
        },
        SkillCall::ReadSection { file, heading } => match current(scope, &file) {
            Ok((text, _)) => match claude_md::section_of(&text, &heading) {
                Ok((found, _)) => Asked::Answer(found.to_owned()),
                Err(why) => Asked::Refused(why),
            },
            Err(why) => Asked::Refused(why),
        },
        SkillCall::ReadHighlighted => match highlight(scope) {
            Some(seen) => {
                *read = Some((seen.file.clone(), seen.text.clone()));
                Asked::Answer(format!(
                    "Highlighted in {}:\n\n{}",
                    name_of(&seen.file),
                    seen.text
                ))
            }
            None => Asked::Refused(NOTHING_HIGHLIGHTED.to_owned()),
        },
        SkillCall::Propose { file, text } => {
            if let Some(no) = writable(&file) {
                return no;
            }
            match current(scope, &file) {
                Ok((before, _)) => propose(
                    file,
                    true,
                    "the whole of".to_owned(),
                    before,
                    text.replace("\r\n", "\n"),
                    0,
                ),
                Err(why) => Asked::Refused(why),
            }
        }
        SkillCall::ReplaceSection {
            file,
            heading,
            text,
        } => {
            if let Some(no) = writable(&file) {
                return no;
            }
            match current(scope, &file) {
                Ok((body, _)) => match claude_md::section_of(&body, &heading) {
                    Ok((found, start)) => {
                        let after = claude_md::keeping_its_end(found, &text.replace("\r\n", "\n"));
                        let what = format!(
                            "the section {:?} of",
                            heading.trim().trim_start_matches('#').trim()
                        );
                        propose(file, false, what, found.to_owned(), after, start as u64)
                    }
                    Err(why) => Asked::Refused(why),
                },
                Err(why) => Asked::Refused(why),
            }
        }
        SkillCall::ReplaceHighlighted { text } => {
            let Some(seen) = highlight(scope) else {
                return Asked::Refused(NOTHING_HIGHLIGHTED.to_owned());
            };
            if let Some(no) = writable(&seen.file) {
                return no;
            }
            if read.as_ref() != Some(&(seen.file.clone(), seen.text.clone())) {
                return Asked::Refused(
                    "The highlighted text is not what you last read: the user may have moved it. \
                     Call read_highlighted first."
                        .to_owned(),
                );
            }
            propose(
                seen.file,
                false,
                "the highlighted text of".to_owned(),
                seen.text,
                text.replace("\r\n", "\n"),
                seen.start,
            )
        }
    }
}

/// The plain list: each skill's scope, name and how many files it has (7b.35). A Claude session
/// holds the descriptions from its start; naming a skill gives them ([`described`]).
fn list_text(skills: &[Skill]) -> String {
    if skills.is_empty() {
        return "There are no skills.".to_owned();
    }
    let mut out = String::new();
    for skill in skills {
        let count = skill.files.len();
        let more = if skill.more { "+" } else { "" };
        let files = if count == 1 && !skill.more {
            "file"
        } else {
            "files"
        };
        out.push_str(&format!(
            "[{}] {} ({count}{more} {files})\n",
            skill.scope.word(),
            skill.name
        ));
    }
    out.push_str("Name a skill to list_skills for what it says of itself and its files.");
    out
}

/// The skills a call named: what each says of itself, and its files.
fn described(skills: &[&Skill]) -> String {
    let mut out = String::new();
    for skill in skills {
        out.push_str(&format!("[{}] {}", skill.scope.word(), skill.name));
        if let Some(about) = &skill.description {
            out.push_str(&format!(": {about}"));
        }
        out.push('\n');
        for file in skill.files.iter().take(40) {
            out.push_str(&format!("  {file}\n"));
        }
        if skill.more || skill.files.len() > 40 {
            out.push_str("  and more\n");
        }
    }
    out
}

/// How a proposal on a skill's file the user answered came out.
#[derive(Debug, Clone, PartialEq)]
pub struct Settled {
    pub outcome: Outcome,
    /// Accepted: the file and its text as the editor is to hold it, unsaved.
    pub edit: Option<(SkillFile, String)>,
    /// Accept & Save wrote this file (7b.36): an editor that has it open, unchanged, reads it again.
    pub saved: Option<SkillFile>,
    pub problem: Option<String>,
}

/// Settles a proposal. Accepted, the text goes to the editor; Accept & Save writes it at once while
/// the editor holds no unsaved text of the file ([`claude_md::Answer`]).
pub fn settle(scope: &Scope, change: &Proposed, answer: claude_md::Answer) -> Settled {
    let told = |text: &str| Settled {
        outcome: Outcome::Text(text.to_owned()),
        edit: None,
        saved: None,
        problem: None,
    };
    let Proposed::Skill {
        file,
        whole,
        before,
        after,
        start,
        ..
    } = change
    else {
        return told("That was no change to a skill.");
    };
    if answer == claude_md::Answer::Decline {
        return told("The user declined the change. The file and the editor are unchanged.");
    }
    let stale = || {
        Settled {
        problem: Some("The text changed after the session proposed this, so nothing was changed; the session was told.".to_owned()),
        ..told("The text changed after this proposal (the user edited it), so nothing was changed. Read it again before proposing a change.")
    }
    };
    let Ok((text, draft)) = current(scope, file) else {
        return stale();
    };
    let edited = if *whole {
        (text == *before).then(|| after.clone())
    } else {
        claude_md::place(&text, before, *start as usize)
            .map(|at| format!("{}{after}{}", &text[..at], &text[at + before.len()..]))
    };
    let Some(edited) = edited else {
        return stale();
    };
    let mut unsaved = None;
    if answer == claude_md::Answer::AcceptAndSave {
        let write = || {
            let read = read_in(file, Some(scope.root), scope.data)?;
            // As the user's Save: against the version the change was built on.
            if read.text != text {
                return Err(refused(
                    io::ErrorKind::AlreadyExists,
                    "this file changed on disk since Hive read it, so nothing was saved",
                ));
            }
            save_in(
                file,
                Some(scope.root),
                scope.data,
                &edited,
                read.version.as_deref(),
            )
        };
        let elsewhere = file.scope == SkillScope::Global
            && claude_md::held_elsewhere(scope, |e| {
                e.skills.drafts.iter().any(|d| d.file == *file)
            });
        match claude_md::save_now(draft || elsewhere, write) {
            Ok(()) => {
                return Settled {
                    saved: Some(file.clone()),
                    ..told(claude_md::SAVED)
                };
            }
            Err(why) => unsaved = Some(claude_md::not_saved(&why)),
        }
    }
    // What the editor is about to hold: the next Accept builds on it, whatever the UI has said yet.
    let mut editors = scope.editors.lock();
    let held = &mut editors.entry(scope.project.to_owned()).or_default().skills;
    held.drafts.retain(|d| d.file != *file);
    held.drafts.push(SkillDraft {
        file: file.clone(),
        text: edited.clone(),
    });
    held.highlight = None;
    drop(editors);
    match unsaved {
        Some((said, notice)) => Settled {
            edit: Some((file.clone(), edited)),
            problem: Some(notice),
            ..told(&said)
        },
        None => Settled {
            edit: Some((file.clone(), edited)),
            ..told(claude_md::ACCEPTED)
        },
    }
}

#[cfg(test)]
mod tests {
    use crate::claude_md::Answer;
    use std::collections::HashMap;
    use std::sync::Arc;

    use parking_lot::Mutex;

    use super::*;
    use crate::claude_md::{EditorState, Editors};

    struct Place {
        _tmp: tempfile::TempDir,
        data: PathBuf,
        project: PathBuf,
    }

    fn place() -> Place {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("claude");
        let project = tmp.path().join("project");
        let global = data.join("skills/style");
        fs::create_dir_all(global.join("references")).unwrap();
        fs::write(
            global.join("SKILL.md"),
            "---\nname: style\ndescription: How to write\n---\n# One\nfirst\n# Two\nsecond\n",
        )
        .unwrap();
        fs::write(global.join("references/a.md"), "a").unwrap();
        fs::write(global.join("run.sh"), "echo hi\n").unwrap();
        fs::create_dir_all(data.join("skills/not-a-skill")).unwrap();
        let own = claude_paths::project_skills(&project).join("local");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("SKILL.md"), "local\r\n").unwrap();
        let install = tmp.path().join("cache/kit/1.0");
        fs::create_dir_all(install.join("skills/tool")).unwrap();
        fs::write(install.join("skills/tool/SKILL.md"), "from a plugin").unwrap();
        fs::create_dir_all(data.join("plugins")).unwrap();
        let installed = serde_json::json!({"version": 2, "plugins": {"kit@market": [{"installPath": install}]}});
        fs::write(
            data.join("plugins/installed_plugins.json"),
            installed.to_string(),
        )
        .unwrap();
        Place {
            _tmp: tmp,
            data,
            project,
        }
    }

    fn file(scope: SkillScope, skill: &str, path: &str) -> SkillFile {
        SkillFile {
            scope,
            skill: skill.to_owned(),
            path: path.to_owned(),
        }
    }

    fn global(path: &str) -> SkillFile {
        file(SkillScope::Global, "style", path)
    }

    #[test]
    fn skills_list_by_where_they_are_each_with_its_files_and_description() {
        let p = place();
        let listed = list_in(Some(&p.project), &p.data);
        let names: Vec<_> = listed.iter().map(|s| (s.scope, s.name.as_str())).collect();
        assert_eq!(
            names,
            vec![
                (SkillScope::Project, "local"),
                (SkillScope::Global, "style"),
                (SkillScope::Plugin, "kit:tool"),
            ],
            "a folder with no SKILL.md is no skill"
        );
        let style = &listed[1];
        assert_eq!(style.description.as_deref(), Some("How to write"));
        assert_eq!(style.files, vec!["SKILL.md", "references/a.md", "run.sh"]);
    }

    /// Item 194: a skill kept in git shows its own files, not git's, and none of git's is read
    /// or written through the skills editor or a session's tools.
    /// 7b.20 review finding 2: on Windows a folder has an 8.3 short name (`GIT~1` for `.git`,
    /// on C: by default), which reaches the same folder under another name. Found by trying the
    /// names Windows gives, so core holds no Windows-only code; where there are none (8.3 names
    /// off, or another system) the short-name half checks nothing.
    #[test]
    fn git_reached_by_its_short_name_is_refused_too() {
        let p = place();
        let style = p.data.join("skills").join("style");
        fs::create_dir_all(style.join(".git")).unwrap();
        fs::write(style.join(".git/config"), "[core]\n").unwrap();
        fs::create_dir_all(style.join("references/.git")).unwrap();
        fs::write(style.join("references/.git/HEAD"), "ref").unwrap();
        let short = |dir: &Path| {
            (1..=4)
                .map(|n| format!("GIT~{n}"))
                .find(|name| dir.join(name).is_dir())
        };
        for (dir, prefix, file) in [
            (style.clone(), "", "config"),
            (style.join("references"), "references/", "HEAD"),
        ] {
            let Some(name) = short(&dir) else {
                continue;
            };
            let asked = global(&format!("{prefix}{name}/{file}"));
            assert!(
                read_in(&asked, None, &p.data).is_err(),
                "{prefix}{name}/{file}"
            );
            assert!(
                save_in(&asked, None, &p.data, "x", None).is_err(),
                "{prefix}{name}/{file}"
            );
        }
        assert_eq!(
            fs::read_to_string(style.join(".git/config")).unwrap(),
            "[core]\n"
        );
        // The skill's own files still read through the same check.
        assert!(read_in(&global("references/a.md"), None, &p.data).is_ok());
    }

    #[test]
    fn a_git_folder_in_a_skill_is_not_listed_read_or_written() {
        let p = place();
        let style = p.data.join("skills").join("style");
        fs::create_dir_all(style.join(".git/hooks")).unwrap();
        fs::write(
            style.join(".git/config"),
            "[core]
",
        )
        .unwrap();
        fs::write(style.join(".git/hooks/pre-commit.sample"), "x").unwrap();
        fs::create_dir_all(style.join("references/.git")).unwrap();
        fs::write(style.join("references/.git/HEAD"), "ref").unwrap();
        // A `.gitignore` is the skill's own file, not git's folder.
        fs::write(
            style.join(".gitignore"),
            "*.tmp
",
        )
        .unwrap();
        let listed = list_in(None, &p.data);
        let files = &listed.iter().find(|s| s.name == "style").unwrap().files;
        assert_eq!(
            files,
            &vec!["SKILL.md", ".gitignore", "references/a.md", "run.sh"]
        );
        for path in [".git/config", "references/.git/HEAD", ".GIT/config"] {
            let asked = global(path);
            assert!(read_in(&asked, None, &p.data).is_err(), "{path}");
            assert!(
                save_in(&asked, None, &p.data, "x", Some("v")).is_err(),
                "{path}"
            );
        }
        assert_eq!(
            fs::read_to_string(style.join(".git/config")).unwrap(),
            "[core]
"
        );
        assert!(read_in(&global(".gitignore"), None, &p.data).is_ok());
    }

    /// A link to a folder: a junction on Windows, which needs no privilege. Chosen as it runs, so
    /// this compiles everywhere and core holds no Windows-only code.
    fn link_folder(link: &Path, target: &Path) {
        let mut command = if std::env::consts::OS == "windows" {
            let mut cmd = std::process::Command::new("cmd");
            cmd.args(["/C", "mklink", "/J"]).arg(link).arg(target);
            cmd
        } else {
            let mut ln = std::process::Command::new("ln");
            ln.arg("-s").arg(target).arg(link);
            ln
        };
        let made = command.output().unwrap();
        assert!(made.status.success(), "{made:?}");
    }

    /// Review finding 1, decided: a skill's own folder may be a link, as to the user's dotfiles.
    #[test]
    fn a_skill_folder_that_is_a_link_is_the_skill_and_a_save_reaches_it() {
        let p = place();
        let elsewhere = p.data.parent().unwrap().join("dotfiles").join("linked");
        fs::create_dir_all(&elsewhere).unwrap();
        fs::write(elsewhere.join("SKILL.md"), "mine").unwrap();
        link_folder(&p.data.join("skills").join("linked"), &elsewhere);
        let listed = list_in(None, &p.data);
        assert!(listed.iter().any(|s| s.name == "linked"));
        let asked = file(SkillScope::Global, "linked", "SKILL.md");
        let read = read_in(&asked, None, &p.data).unwrap();
        save_in(&asked, None, &p.data, "changed", read.version.as_deref()).unwrap();
        assert_eq!(
            fs::read_to_string(elsewhere.join("SKILL.md")).unwrap(),
            "changed"
        );
    }

    /// 7b.42, item 17: a project's skill folder may be a link (7b.18), but not one that leads
    /// into the Claude data directory: a folder not the user's own could bring such a link, and
    /// a Save through it wrote a file there in the project's name.
    #[test]
    fn a_projects_skill_folder_that_leads_into_the_data_directory_is_refused() {
        let p = place();
        let global = p.data.join("skills").join("style");
        link_folder(
            &claude_paths::project_skills(&p.project).join("borrowed"),
            &global,
        );
        let asked = file(SkillScope::Project, "borrowed", "SKILL.md");
        let refused = read_in(&asked, Some(&p.project), &p.data).unwrap_err();
        assert!(
            refused.to_string().contains("Claude data directory"),
            "{refused}"
        );
        assert!(save_in(&asked, Some(&p.project), &p.data, "x", Some("v")).is_err());
        assert!(
            fs::read_to_string(global.join("SKILL.md"))
                .unwrap()
                .starts_with("---\nname: style")
        );
        // One that leads elsewhere is the skill, as before, and so is the project's own.
        let elsewhere = p.data.parent().unwrap().join("dotfiles").join("mine");
        fs::create_dir_all(&elsewhere).unwrap();
        fs::write(elsewhere.join("SKILL.md"), "mine").unwrap();
        link_folder(
            &claude_paths::project_skills(&p.project).join("mine"),
            &elsewhere,
        );
        let mine = file(SkillScope::Project, "mine", "SKILL.md");
        assert_eq!(
            read_in(&mine, Some(&p.project), &p.data).unwrap().text,
            "mine"
        );
        let local = file(SkillScope::Project, "local", "SKILL.md");
        assert!(read_in(&local, Some(&p.project), &p.data).is_ok());
    }

    /// The amendment's "no link inside a skill".
    #[test]
    fn a_link_inside_a_skill_is_not_listed_read_or_written() {
        let p = place();
        let outside = p.data.parent().unwrap().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.txt"), "kept").unwrap();
        link_folder(&p.data.join("skills").join("style").join("inner"), &outside);
        let listed = list_in(None, &p.data);
        let style = listed.iter().find(|s| s.name == "style").unwrap();
        assert!(
            style.files.iter().all(|f| !f.starts_with("inner")),
            "{:?}",
            style.files
        );
        let asked = global("inner/secret.txt");
        assert!(read_in(&asked, None, &p.data).is_err());
        assert!(save_in(&asked, None, &p.data, "x", Some("v")).is_err());
        assert_eq!(
            fs::read_to_string(outside.join("secret.txt")).unwrap(),
            "kept"
        );
    }

    #[test]
    fn a_description_is_a_plain_value_or_a_blocks_lines_on_one() {
        assert_eq!(
            description_in("---\nname: a\ndescription: \"Plain\"\n---\n").as_deref(),
            Some("Plain")
        );
        for block in [">", ">-", "|", ""] {
            let text = format!("---\ndescription: {block}\n  One\n  two\nname: a\n---\n");
            assert_eq!(description_in(&text).as_deref(), Some("One two"), "{block}");
        }
        assert_eq!(
            description_in("---\nname: a\n---\ndescription: body\n"),
            None
        );
        assert_eq!(description_in("description: no front matter\n"), None);
        assert_eq!(description_in(""), None);
    }

    #[test]
    fn a_plugin_file_of_another_shape_reads_as_no_plugins() {
        let p = place();
        fs::write(
            p.data.join("plugins/installed_plugins.json"),
            "{\"plugins\": 3}",
        )
        .unwrap();
        let listed = list_in(None, &p.data);
        assert!(listed.iter().all(|s| s.scope != SkillScope::Plugin));
    }

    #[test]
    fn a_save_writes_the_file_it_read_keeping_its_line_ends() {
        let p = place();
        let local = file(SkillScope::Project, "local", "SKILL.md");
        let read = read_in(&local, Some(&p.project), &p.data).unwrap();
        assert_eq!(read.text, "local\n");
        save_in(
            &local,
            Some(&p.project),
            &p.data,
            "changed\n",
            read.version.as_deref(),
        )
        .unwrap();
        let on_disk =
            fs::read(claude_paths::project_skills(&p.project).join("local/SKILL.md")).unwrap();
        assert_eq!(on_disk, b"changed\r\n");
        let script = global("run.sh");
        let read = read_in(&script, None, &p.data).unwrap();
        save_in(
            &script,
            None,
            &p.data,
            "echo bye\n",
            read.version.as_deref(),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(p.data.join("skills/style/run.sh")).unwrap(),
            "echo bye\n"
        );
    }

    #[test]
    fn a_save_is_refused_when_the_file_changed_since_it_was_read() {
        let p = place();
        let read = read_in(&global("run.sh"), None, &p.data).unwrap();
        fs::write(p.data.join("skills/style/run.sh"), "someone else\n").unwrap();
        let err = save_in(
            &global("run.sh"),
            None,
            &p.data,
            "x",
            read.version.as_deref(),
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(
            fs::read_to_string(p.data.join("skills/style/run.sh")).unwrap(),
            "someone else\n"
        );
    }

    #[test]
    fn a_save_makes_no_new_file_and_a_plugins_skill_takes_none() {
        let p = place();
        let new = global("new.md");
        assert!(save_in(&new, None, &p.data, "x", Some("0-0")).is_err());
        assert!(save_in(&new, None, &p.data, "x", None).is_err());
        assert!(!p.data.join("skills/style/new.md").exists());
        let tool = file(SkillScope::Plugin, "kit:tool", "SKILL.md");
        assert_eq!(read_in(&tool, None, &p.data).unwrap().text, "from a plugin");
        let read = read_in(&tool, None, &p.data).unwrap();
        let err = save_in(&tool, None, &p.data, "x", read.version.as_deref()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn a_name_or_path_that_leaves_the_skill_is_refused() {
        let p = place();
        fs::write(p.data.join("settings.json"), "{}").unwrap();
        for path in [
            "../../settings.json",
            "..\\..\\settings.json",
            "references/../../../settings.json",
            "C:\\Windows\\win.ini",
            "/etc/passwd",
            "SKILL.md:stream",
            "SKILL.md.",
            "",
            "references",
        ] {
            let read = read_in(&global(path), None, &p.data);
            assert!(read.is_err(), "{path}");
            assert!(
                save_in(&global(path), None, &p.data, "x", Some("v")).is_err(),
                "{path}"
            );
        }
        for skill in ["..", "../..", "a/b", "a\\b", "C:"] {
            let asked = file(SkillScope::Global, skill, "settings.json");
            assert!(read_in(&asked, None, &p.data).is_err(), "{skill}");
        }
        assert_eq!(
            fs::read_to_string(p.data.join("settings.json")).unwrap(),
            "{}"
        );
    }

    #[test]
    fn a_project_inside_the_claude_data_directory_has_no_skills_to_write() {
        let p = place();
        let inside = p.data.join("projects/x");
        let asked = file(SkillScope::Project, "local", "SKILL.md");
        let err = read_in(&asked, Some(&inside), &p.data).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn a_file_that_is_not_text_or_is_too_large_does_not_open() {
        let p = place();
        fs::write(p.data.join("skills/style/pic.png"), [0xFFu8, 0xD8, 0x00]).unwrap();
        assert!(read_in(&global("pic.png"), None, &p.data).is_err());
        fs::write(p.data.join("skills/style/nul.txt"), b"a\0b").unwrap();
        assert!(read_in(&global("nul.txt"), None, &p.data).is_err());
        fs::write(
            p.data.join("skills/style/big.md"),
            vec![b'x'; FILE_MAX as usize + 1],
        )
        .unwrap();
        assert!(read_in(&global("big.md"), None, &p.data).is_err());
    }

    /// 7b.43: a skill's files are listed to a depth, and a tree deeper than that says it has
    /// more; a listing reads a file's start for its description, not the whole file.
    #[test]
    fn a_listing_stops_at_a_depth_and_reads_only_a_files_start() {
        let p = place();
        let style = p.data.join("skills").join("style");
        let mut deep = style.clone();
        for level in 0..=DEPTH_MAX + 1 {
            deep.push(format!("d{level}"));
        }
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("far.md"), "far").unwrap();
        let at_limit = deep.ancestors().nth(2).unwrap().join("near.md");
        fs::write(&at_limit, "near").unwrap();
        let listed = list_in(None, &p.data);
        let style = listed.iter().find(|s| s.name == "style").unwrap();
        assert!(style.more, "the tree goes deeper than the list");
        assert!(
            style.files.iter().any(|f| f.ends_with("/near.md")),
            "{:?}",
            style.files
        );
        assert!(style.files.iter().all(|f| !f.ends_with("far.md")));
        // A description past the start that is read is not found; the usual one is.
        let padded = p.data.join("skills").join("padded");
        fs::create_dir_all(&padded).unwrap();
        let text = format!(
            "---\nname: padded\nnote: {}\ndescription: Far down\n---\nbody\n",
            "x".repeat(HEAD_BYTES as usize)
        );
        fs::write(padded.join("SKILL.md"), text).unwrap();
        let listed = list_in(None, &p.data);
        let description = |name: &str| {
            listed
                .iter()
                .find(|s| s.name == name)
                .unwrap()
                .description
                .clone()
        };
        assert_eq!(description("padded"), None);
        assert_eq!(description("style").as_deref(), Some("How to write"));
    }

    /// 7b.43: a save past what the editor opens is refused, by its bytes, and the file stays.
    #[test]
    fn a_save_too_large_to_open_again_is_refused() {
        let p = place();
        let asked = global("SKILL.md");
        let read = read_in(&asked, None, &p.data).unwrap();
        // One character of three bytes each: under a cap counted in characters, over in bytes.
        let wide = "\u{20ac}".repeat(FILE_MAX as usize / 3 + 1);
        let refused = save_in(&asked, None, &p.data, &wide, read.version.as_deref()).unwrap_err();
        assert!(refused.to_string().contains("is not saved"), "{refused}");
        assert_eq!(read_in(&asked, None, &p.data).unwrap().text, read.text);
        // At the limit it is saved, and opens again.
        let most = "x".repeat(FILE_MAX as usize);
        save_in(&asked, None, &p.data, &most, read.version.as_deref()).unwrap();
        assert_eq!(
            read_in(&asked, None, &p.data).unwrap().text.len(),
            most.len()
        );
        // Review finding 3: counted as the file keeps it. The project's own skill has Windows
        // line ends, which a save puts back: text under the limit as typed is over it written.
        let local = file(SkillScope::Project, "local", "SKILL.md");
        let read = read_in(&local, Some(&p.project), &p.data).unwrap();
        let lines = "x\n".repeat(FILE_MAX as usize / 2 - 8);
        assert!((lines.len() as u64) < FILE_MAX);
        let refused = save_in(
            &local,
            Some(&p.project),
            &p.data,
            &lines,
            read.version.as_deref(),
        )
        .unwrap_err();
        assert!(refused.to_string().contains("is not saved"), "{refused}");
        assert!(read_in(&local, Some(&p.project), &p.data).is_ok());
    }

    fn with<T>(p: &Place, held: SkillsHeld, then: impl FnOnce(&Scope) -> T) -> T {
        let editors: Editors = Arc::new(Mutex::new(HashMap::from([(
            "key".to_owned(),
            EditorState {
                skills: held,
                ..EditorState::default()
            },
        )])));
        then(&Scope {
            editors: &editors,
            project: "key",
            root: &p.project,
            data: &p.data,
        })
    }

    fn answer(asked: Asked) -> String {
        match asked {
            Asked::Answer(text) => text,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_sessions_read_sees_the_users_unsaved_text() {
        let p = place();
        let held = SkillsHeld {
            drafts: vec![SkillDraft {
                file: global("run.sh"),
                text: "unsaved".to_owned(),
            }],
            highlight: None,
        };
        with(&p, held, |scope| {
            let read = run(
                scope,
                SkillCall::Read {
                    file: global("run.sh"),
                },
                &mut None,
            );
            let read = answer(read);
            assert!(
                read.contains("unsaved changes") && read.ends_with("unsaved"),
                "{read}"
            );
            let plain = SkillCall::List { skill: None };
            let listed = answer(run(scope, plain, &mut None));
            assert!(listed.contains("[plugin] kit:tool ("), "{listed}");
            // 7b.35: the plain list holds no description and no file names.
            assert!(listed.contains("[global] style (3 files)"), "{listed}");
            assert!(
                !listed.contains("How to write") && !listed.contains("run.sh"),
                "{listed}"
            );
            let named = SkillCall::List {
                skill: Some("style".into()),
            };
            let named = answer(run(scope, named, &mut None));
            assert!(named.contains("[global] style: How to write"), "{named}");
            assert!(named.contains("  run.sh"), "{named}");
            let gone = SkillCall::List {
                skill: Some("gone".into()),
            };
            let Asked::Refused(why) = run(scope, gone, &mut None) else {
                panic!("no skill gone");
            };
            assert!(why.contains("There is no skill gone"), "{why}");
        });
    }

    #[test]
    fn a_proposal_changes_no_file_and_accepted_it_goes_to_the_editor_alone() {
        let p = place();
        with(&p, SkillsHeld::default(), |scope| {
            let call = SkillCall::ReplaceSection {
                file: global("SKILL.md"),
                heading: "Two".to_owned(),
                text: "# Two\nnew".to_owned(),
            };
            let Asked::Propose(change) = run(scope, call, &mut None) else {
                panic!("a card");
            };
            let before = fs::read(p.data.join("skills/style/SKILL.md")).unwrap();
            assert!(settle(scope, &change, Answer::Decline).edit.is_none());
            let settled = settle(scope, &change, Answer::Accept);
            let (file, text) = settled.edit.unwrap();
            assert_eq!(file, global("SKILL.md"));
            assert!(text.ends_with("# One\nfirst\n# Two\nnew\n"), "{text}");
            assert_eq!(
                fs::read(p.data.join("skills/style/SKILL.md")).unwrap(),
                before
            );
            // The next read sees what the editor now holds, and the same change is stale.
            let read = answer(run(
                scope,
                SkillCall::Read {
                    file: global("SKILL.md"),
                },
                &mut None,
            ));
            assert!(read.contains("unsaved changes"), "{read}");
            assert!(settle(scope, &change, Answer::Accept).problem.is_some());
        });
    }

    /// 7b.36: Accept & Save writes the skill's file at once; afterwards the editor holds nothing of
    /// it, so a second change builds on the file and is written too.
    #[test]
    fn accept_and_save_writes_the_skills_file() {
        let p = place();
        with(&p, SkillsHeld::default(), |scope| {
            let propose = |text: &str| {
                let call = SkillCall::ReplaceSection {
                    file: global("SKILL.md"),
                    heading: "Two".to_owned(),
                    text: text.to_owned(),
                };
                let Asked::Propose(change) = run(scope, call, &mut None) else {
                    panic!("a card");
                };
                change
            };
            let settled = settle(scope, &propose("# Two\nnew"), Answer::AcceptAndSave);
            assert_eq!(settled.saved, Some(global("SKILL.md")));
            assert_eq!(settled.edit, None);
            let path = p.data.join("skills/style/SKILL.md");
            assert!(fs::read_to_string(&path).unwrap().ends_with("# Two\nnew\n"));
            let settled = settle(scope, &propose("# Two\nnewer"), Answer::AcceptAndSave);
            assert_eq!(settled.saved, Some(global("SKILL.md")));
            assert!(
                fs::read_to_string(&path)
                    .unwrap()
                    .ends_with("# Two\nnewer\n")
            );
        });
    }

    /// 7b.36 review finding 1: a global skill is every project's, so another project's editor
    /// holding unsaved text of the file keeps Accept & Save from writing it.
    #[test]
    fn accept_and_save_leaves_a_global_skill_another_project_holds_unsaved() {
        let p = place();
        with(&p, SkillsHeld::default(), |scope| {
            scope
                .editors
                .lock()
                .entry("elsewhere".into())
                .or_default()
                .skills
                .drafts
                .push(SkillDraft {
                    file: global("SKILL.md"),
                    text: "typed elsewhere".into(),
                });
            let call = SkillCall::ReplaceSection {
                file: global("SKILL.md"),
                heading: "Two".to_owned(),
                text: "# Two\nnew".to_owned(),
            };
            let Asked::Propose(change) = run(scope, call, &mut None) else {
                panic!("a card");
            };
            let path = p.data.join("skills/style/SKILL.md");
            let before = fs::read_to_string(&path).unwrap();
            let settled = settle(scope, &change, Answer::AcceptAndSave);
            assert_eq!(settled.saved, None);
            assert!(settled.problem.unwrap().contains(claude_md::HELD));
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
        });
    }

    #[test]
    fn a_session_cannot_propose_to_a_plugins_skill() {
        let p = place();
        let tool = file(SkillScope::Plugin, "kit:tool", "SKILL.md");
        with(&p, SkillsHeld::default(), |scope| {
            let call = SkillCall::Propose {
                file: tool.clone(),
                text: "x".to_owned(),
            };
            assert!(matches!(run(scope, call, &mut None), Asked::Refused(_)));
            assert!(
                answer(run(scope, SkillCall::Read { file: tool }, &mut None))
                    .contains("from a plugin")
            );
        });
    }

    #[test]
    fn replacing_what_is_highlighted_must_follow_a_read_of_it() {
        let p = place();
        let held = SkillsHeld {
            drafts: Vec::new(),
            highlight: Some(SkillHighlight {
                file: global("run.sh"),
                start: 5,
                text: "hi".to_owned(),
            }),
        };
        with(&p, held, |scope| {
            let mut read = None;
            let replace = || SkillCall::ReplaceHighlighted {
                text: "bye".to_owned(),
            };
            assert!(matches!(
                run(scope, replace(), &mut read),
                Asked::Refused(_)
            ));
            answer(run(scope, SkillCall::ReadHighlighted, &mut read));
            let Asked::Propose(change) = run(scope, replace(), &mut read) else {
                panic!("a card");
            };
            assert_eq!(
                settle(scope, &change, Answer::Accept).edit.unwrap().1,
                "echo bye\n"
            );
        });
    }

    /// 7b.42 review finding 4: the home folder as a project has the global skills as its own, and
    /// a project's skill folder may lead into the data directory. Neither is the project's to
    /// open, so neither is listed as the project's.
    #[test]
    fn a_skill_the_project_cannot_open_is_not_listed_as_its_own() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let data = claude_paths::project_skills(home)
            .parent()
            .unwrap()
            .to_path_buf();
        let global = claude_paths::skills_folder(&data);
        assert_eq!(global, claude_paths::project_skills(home));
        fs::create_dir_all(global.join("style")).unwrap();
        fs::write(global.join("style/SKILL.md"), "style").unwrap();
        let scopes = |listed: &[Skill], name: &str| -> Vec<SkillScope> {
            listed
                .iter()
                .filter(|s| s.name == name)
                .map(|s| s.scope)
                .collect()
        };
        assert_eq!(
            scopes(&list_in(Some(home), &data), "style"),
            [SkillScope::Global]
        );
        // A project elsewhere: its own skill is listed, one linked into the data directory is not.
        let work = tmp.path().join("work");
        let own = claude_paths::project_skills(&work);
        fs::create_dir_all(own.join("local")).unwrap();
        fs::write(own.join("local/SKILL.md"), "local").unwrap();
        link_folder(&own.join("borrowed"), &global.join("style"));
        let listed = list_in(Some(&work), &data);
        assert_eq!(scopes(&listed, "local"), [SkillScope::Project]);
        assert!(scopes(&listed, "borrowed").is_empty());
    }
}
