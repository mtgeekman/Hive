//! The agents editor (item 206): the user's agents, each a `.md` file in the global
//! `~/.claude/agents/`, this project's `.claude/agents/` or a plugin's `agents/`. Pillar 1's
//! amendment of 2026-11-05: on the user's own Save, and no other way, Hive writes an agent's file
//! there, an existing one replaced in place or a new one made, with the `agents` folder when there
//! is none. A plugin's are read-only. A session's tools can list, read and propose a change or a
//! new agent, and an accepted change goes to the editor unsaved, as with a skill. The file handling
//! is [`claude_md`]'s: replaced in place, refused when it changed since it was read, keeping its line
//! endings and byte order mark.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::claude_md::{self, Asked, ClaudeMd, Scope};
use crate::claude_paths;
use crate::engine::Proposed;
use crate::host_server::Outcome;
use crate::layout;
use crate::skills::{SkillScope, description_in, one_name, plugins};

/// An agent's file's extension.
const EXTENSION: &str = ".md";
/// The most an agent's file can be to open.
const FILE_MAX: u64 = 1024 * 1024;
/// The longest name a new agent may take.
pub const NAME_MAX: usize = 64;

/// One agent, as the editor and a session's `list_agents` show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentEntry {
    pub scope: SkillScope,
    /// Its file's name without `.md`; a plugin's is `plugin:name`.
    pub name: String,
    /// What its front matter says of it, on one line.
    pub description: Option<String>,
    /// Where it is, to show the user.
    pub path: String,
}

/// One agent's file. A caller names these, never a whole path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentFile {
    pub scope: SkillScope,
    pub name: String,
}

/// What the agents editor holds for one project: unsaved text of files that differ from what was
/// read, so a session reads what the user sees.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentsHeld {
    pub drafts: Vec<AgentDraft>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentDraft {
    pub file: AgentFile,
    pub text: String,
}

fn refused(kind: io::ErrorKind, words: impl Into<String>) -> io::Error {
    io::Error::new(kind, words.into())
}

/// A name a new agent may take: lowercase letters, digits and hyphens, starting with a letter or
/// a digit, at most [`NAME_MAX`] characters (the amendment's rule).
pub fn new_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= NAME_MAX
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The folder an agent's file sits in. A project inside the Claude data directory has no agents
/// of its own.
fn folder_of(
    file: &AgentFile,
    project: Option<&Path>,
    data: &Path,
) -> io::Result<(PathBuf, String)> {
    let bad = || {
        refused(
            io::ErrorKind::InvalidInput,
            format!("no agent is named {:?}", file.name),
        )
    };
    match file.scope {
        SkillScope::Global => Ok((claude_paths::agents_folder(data), file.name.clone())),
        SkillScope::Project => {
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
            // Nor one whose agents folder leads there by a link (7b.42), as for a skill's.
            let folder = claude_paths::project_agents(project);
            if layout::inside(&folder, data) {
                return Err(refused(
                    io::ErrorKind::PermissionDenied,
                    format!("{} leads into the Claude data directory", folder.display()),
                ));
            }
            Ok((folder, file.name.clone()))
        }
        SkillScope::Plugin => {
            let (plugin, name) = file.name.split_once(':').ok_or_else(bad)?;
            plugins(data)
                .into_iter()
                .find(|(found, _)| found == plugin)
                .map(|(_, install)| (claude_paths::plugin_agents(&install), name.to_owned()))
                .ok_or_else(bad)
        }
    }
}

/// The whole path of an agent's file, existing or not: directly in its folder, by a name that
/// stays there. A link in the file's place is refused; the folder itself may be a link, which is
/// the user's own doing, as with a skill's folder.
fn path_of(file: &AgentFile, project: Option<&Path>, data: &Path) -> io::Result<PathBuf> {
    let (folder, name) = folder_of(file, project, data)?;
    if !one_name(&name) || name.ends_with(EXTENSION) {
        return Err(refused(
            io::ErrorKind::InvalidInput,
            format!("no agent is named {:?}", file.name),
        ));
    }
    let path = folder.join(format!("{name}{EXTENSION}"));
    if let Ok(seen) = fs::symlink_metadata(&path)
        && seen.file_type().is_symlink()
    {
        return Err(refused(
            io::ErrorKind::PermissionDenied,
            format!(
                "{}{EXTENSION} is a link, which Hive does not follow",
                file.name
            ),
        ));
    }
    Ok(path)
}

fn agents_in(found: &mut Vec<AgentEntry>, scope: SkillScope, folder: &Path, prefix: &str) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut agents: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let stem = name.strip_suffix(EXTENSION)?.to_owned();
            (!stem.is_empty()).then(|| (stem, e.path()))
        })
        .collect();
    agents.sort();
    for (stem, path) in agents {
        let description = fs::read_to_string(&path)
            .ok()
            .and_then(|text| description_in(&text));
        found.push(AgentEntry {
            scope,
            name: format!("{prefix}{stem}"),
            description,
            path: path.display().to_string(),
        });
    }
}

fn list_in(project: Option<&Path>, data: &Path) -> Vec<AgentEntry> {
    let mut found = Vec::new();
    // A project's own, unless its agents folder is in the data directory or leads there, which
    // `folder_of` refuses: the home folder's is the global one itself, listed below, and listing
    // it here too gave entries that would not open (7b.42 review finding 4).
    if let Some(project) = project
        && !layout::inside(project, data)
        && !layout::inside(&claude_paths::project_agents(project), data)
    {
        agents_in(
            &mut found,
            SkillScope::Project,
            &claude_paths::project_agents(project),
            "",
        );
    }
    agents_in(
        &mut found,
        SkillScope::Global,
        &claude_paths::agents_folder(data),
        "",
    );
    let mut installed = plugins(data);
    installed.sort();
    for (plugin, install) in installed {
        agents_in(
            &mut found,
            SkillScope::Plugin,
            &claude_paths::plugin_agents(&install),
            &format!("{plugin}:"),
        );
    }
    found
}

fn read_in(file: &AgentFile, project: Option<&Path>, data: &Path) -> io::Result<ClaudeMd> {
    let path = path_of(file, project, data)?;
    if !path.is_file() {
        return Err(refused(
            io::ErrorKind::NotFound,
            format!("there is no agent {}", file.name),
        ));
    }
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

/// The user's Save: an existing agent's file (`version` as read), or a new agent (`version` none,
/// a name [`new_name`] takes, no file there yet), with its folder made when there is none.
fn save_in(
    file: &AgentFile,
    project: Option<&Path>,
    data: &Path,
    text: &str,
    version: Option<&str>,
) -> io::Result<ClaudeMd> {
    if file.scope == SkillScope::Plugin {
        return Err(refused(
            io::ErrorKind::PermissionDenied,
            "a plugin's agent is read-only, since an update would overwrite it",
        ));
    }
    // By its bytes, as the editor opens it: a proposal is capped in characters (7b.43).
    if text.len() as u64 > FILE_MAX {
        return Err(refused(
            io::ErrorKind::InvalidInput,
            format!(
                "this text is {} bytes, past the {FILE_MAX} Hive opens an agent's file at, so it \
                 is not saved",
                text.len()
            ),
        ));
    }
    let path = path_of(file, project, data)?;
    if version.is_none() {
        if !new_name(&file.name) {
            return Err(refused(
                io::ErrorKind::InvalidInput,
                format!(
                    "{:?} cannot name a new agent: use lowercase letters, digits and hyphens, at \
                     most {NAME_MAX}",
                    file.name
                ),
            ));
        }
        if fs::symlink_metadata(&path).is_ok() {
            return Err(refused(
                io::ErrorKind::AlreadyExists,
                format!("there is already an agent {}", file.name),
            ));
        }
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
    } else if !path.is_file() {
        return Err(refused(
            io::ErrorKind::NotFound,
            format!("there is no agent {}", file.name),
        ));
    }
    claude_md::save_at(&path, text, version)
}

fn data_dir() -> io::Result<PathBuf> {
    claude_md::data_folder().map_err(|why| refused(io::ErrorKind::NotFound, why))
}

/// The agents of this project, then the global ones, then the plugins'.
pub fn list(project: Option<&Path>) -> io::Result<Vec<AgentEntry>> {
    Ok(list_in(project, &data_dir()?))
}

pub fn read(file: &AgentFile, project: Option<&Path>) -> io::Result<ClaudeMd> {
    read_in(file, project, &data_dir()?)
}

/// The user's Save: pillar 1's amendment of 2026-11-05, item 206.
pub fn save(
    file: &AgentFile,
    project: Option<&Path>,
    text: &str,
    version: Option<&str>,
) -> io::Result<ClaudeMd> {
    save_in(file, project, &data_dir()?, text, version)
}

/// One tool call on the agents, its arguments read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentCall {
    List,
    Read {
        file: AgentFile,
    },
    /// The whole new text of an agent's file; a new agent when there is none of that name.
    Propose {
        file: AgentFile,
        text: String,
    },
}

fn name_of(file: &AgentFile) -> String {
    format!("the {} agent {}", file.scope_word(), file.name)
}

impl AgentFile {
    fn scope_word(&self) -> &'static str {
        match self.scope {
            SkillScope::Global => "global",
            SkillScope::Project => "project",
            SkillScope::Plugin => "plugin",
        }
    }
}

/// An agent's text as the user sees it: the editor's unsaved text, else the file's; and whether
/// the file exists. None when it cannot be read.
fn current(scope: &Scope, file: &AgentFile) -> Result<(String, bool, bool), String> {
    let editors = scope.editors.lock();
    let draft = editors
        .get(scope.project)
        .and_then(|held| held.agents.drafts.iter().find(|d| d.file == *file))
        .map(|d| d.text.clone());
    drop(editors);
    let path = path_of(file, Some(scope.root), scope.data).map_err(|e| e.to_string())?;
    let exists = path.is_file();
    if let Some(text) = draft {
        return Ok((text, true, exists));
    }
    if !exists {
        return Ok((String::new(), false, false));
    }
    let read = read_in(file, Some(scope.root), scope.data).map_err(|e| e.to_string())?;
    Ok((read.text, false, true))
}

fn list_text(agents: &[AgentEntry]) -> String {
    if agents.is_empty() {
        return "No agents yet, in this project, globally or in a plugin.".to_owned();
    }
    let mut out = String::new();
    for agent in agents {
        out.push_str(&format!(
            "{} ({}): {}\n",
            agent.name,
            match agent.scope {
                SkillScope::Global => "global",
                SkillScope::Project => "this project's",
                SkillScope::Plugin => "a plugin's, read-only",
            },
            agent.description.as_deref().unwrap_or("no description")
        ));
    }
    out
}

/// Runs a session's call on the agents.
pub fn run(scope: &Scope, call: AgentCall) -> Asked {
    match call {
        AgentCall::List => Asked::Answer(list_text(&list_in(Some(scope.root), scope.data))),
        AgentCall::Read { file } => match current(scope, &file) {
            // A new agent the user holds unsaved reads as the editor has it.
            Ok((_, false, false)) => Asked::Refused(format!("There is no {}.", name_of(&file))),
            Ok((text, draft, _)) => {
                let state = if draft {
                    "with the user's unsaved changes"
                } else {
                    "as saved"
                };
                Asked::Answer(format!("{} ({state}):\n{text}", name_of(&file)))
            }
            Err(why) => Asked::Refused(why),
        },
        AgentCall::Propose { file, text } => {
            if file.scope == SkillScope::Plugin {
                return Asked::Refused(format!(
                    "{} is read-only: a plugin update would overwrite a change.",
                    name_of(&file)
                ));
            }
            match current(scope, &file) {
                Ok((before, _, exists)) => {
                    if !exists && before.is_empty() && !new_name(&file.name) {
                        return Asked::Refused(format!(
                            "There is no {}, and {:?} cannot name a new one: use lowercase \
                             letters, digits and hyphens, at most {NAME_MAX}.",
                            name_of(&file),
                            file.name
                        ));
                    }
                    Asked::Propose(Proposed::Agent {
                        file,
                        new: !exists,
                        before,
                        after: text,
                    })
                }
                Err(why) => Asked::Refused(why),
            }
        }
    }
}

/// How a proposal on an agent the user answered came out.
#[derive(Debug, Clone, PartialEq)]
pub struct Settled {
    pub outcome: Outcome,
    /// Accepted: the file and its text as the editor is to hold it, unsaved.
    pub edit: Option<(AgentFile, String)>,
    /// Accept & Save wrote this file (7b.36): an editor that has it open, unchanged, reads it again.
    pub saved: Option<AgentFile>,
    pub problem: Option<String>,
}

/// Settles a proposal. Accepted, the text goes to the editor, and only the user's Save writes it, a
/// new agent's included; or the user's Accept & Save, while the editor holds no unsaved text of the
/// agent ([`claude_md::Answer`]).
pub fn settle(scope: &Scope, change: &Proposed, answer: claude_md::Answer) -> Settled {
    let told = |text: &str| Settled {
        outcome: Outcome::Text(text.to_owned()),
        edit: None,
        saved: None,
        problem: None,
    };
    let Proposed::Agent {
        file,
        before,
        after,
        ..
    } = change
    else {
        return told("That was no change to an agent.");
    };
    if answer == claude_md::Answer::Decline {
        return told("The user declined the change. The file and the editor are unchanged.");
    }
    let stale = || Settled {
        problem: Some(
            "The text changed after the session proposed this, so nothing was changed; the \
             session was told."
                .to_owned(),
        ),
        ..told(
            "The text changed after this proposal (the user edited it), so nothing was changed. \
             Read it again before proposing a change.",
        )
    };
    let draft = match current(scope, file) {
        Ok((text, draft, _)) if text == *before => draft,
        _ => return stale(),
    };
    let mut unsaved = None;
    if answer == claude_md::Answer::AcceptAndSave {
        let write = || {
            // As the user's Save: against the version the change was built on, or none for a new
            // agent, whose file must still not be there.
            let version = match read_in(file, Some(scope.root), scope.data) {
                Ok(read) if read.text == *before => read.version,
                Ok(_) => {
                    return Err(refused(
                        io::ErrorKind::AlreadyExists,
                        "this file changed on disk since Hive read it, so nothing was saved",
                    ));
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound && before.is_empty() => None,
                Err(e) => return Err(e),
            };
            save_in(
                file,
                Some(scope.root),
                scope.data,
                after,
                version.as_deref(),
            )
        };
        let elsewhere = file.scope == SkillScope::Global
            && claude_md::held_elsewhere(scope, |e| {
                e.agents.drafts.iter().any(|d| d.file == *file)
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
    let mut editors = scope.editors.lock();
    let held = &mut editors.entry(scope.project.to_owned()).or_default().agents;
    held.drafts.retain(|d| d.file != *file);
    held.drafts.push(AgentDraft {
        file: file.clone(),
        text: after.clone(),
    });
    drop(editors);
    match unsaved {
        Some((said, notice)) => Settled {
            edit: Some((file.clone(), after.clone())),
            problem: Some(notice),
            ..told(&said)
        },
        None => Settled {
            edit: Some((file.clone(), after.clone())),
            ..told(claude_md::ACCEPTED)
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude_md::Answer;

    struct Fixture {
        _tmp: tempfile::TempDir,
        data: PathBuf,
        project: PathBuf,
    }

    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("claude");
        let project = tmp.path().join("work");
        fs::create_dir_all(claude_paths::agents_folder(&data)).unwrap();
        fs::create_dir_all(&project).unwrap();
        fs::write(
            claude_paths::agents_folder(&data).join("reviewer.md"),
            "---\nname: reviewer\ndescription: Reviews a diff\n---\nReview it.\n",
        )
        .unwrap();
        fs::write(
            claude_paths::agents_folder(&data).join("notes.txt"),
            "not an agent",
        )
        .unwrap();
        Fixture {
            _tmp: tmp,
            data,
            project,
        }
    }

    fn file(scope: SkillScope, name: &str) -> AgentFile {
        AgentFile {
            scope,
            name: name.to_owned(),
        }
    }

    #[test]
    fn agents_are_the_md_files_of_each_folder() {
        let f = fixture();
        let found = list_in(Some(&f.project), &f.data);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "reviewer");
        assert_eq!(found[0].scope, SkillScope::Global);
        assert_eq!(found[0].description.as_deref(), Some("Reviews a diff"));
    }

    #[test]
    fn an_existing_agent_is_read_and_saved_and_a_changed_one_refused() {
        let f = fixture();
        let global = file(SkillScope::Global, "reviewer");
        let read = read_in(&global, Some(&f.project), &f.data).unwrap();
        assert!(read.text.contains("Review it."));
        let saved = save_in(
            &global,
            Some(&f.project),
            &f.data,
            "Review it well.\n",
            read.version.as_deref(),
        )
        .unwrap();
        assert_eq!(saved.text, "Review it well.\n");
        // Saved again from the old version: the file changed since.
        assert!(
            save_in(
                &global,
                Some(&f.project),
                &f.data,
                "x",
                read.version.as_deref()
            )
            .is_err()
        );
        // An existing file is never made new.
        assert!(save_in(&global, Some(&f.project), &f.data, "x", None).is_err());
    }

    #[test]
    fn a_new_agent_is_made_with_its_folder_and_a_bad_or_taken_name_refused() {
        let f = fixture();
        let new = file(SkillScope::Project, "test-writer");
        assert!(!claude_paths::project_agents(&f.project).exists());
        let made = save_in(&new, Some(&f.project), &f.data, "Write tests.\n", None).unwrap();
        assert_eq!(made.text, "Write tests.\n");
        assert!(
            claude_paths::project_agents(&f.project)
                .join("test-writer.md")
                .is_file()
        );
        for bad in ["Test", "a b", "../x", "-x", "x.md", "a_b", ""] {
            assert!(
                save_in(
                    &file(SkillScope::Project, bad),
                    Some(&f.project),
                    &f.data,
                    "x",
                    None
                )
                .is_err(),
                "{bad}"
            );
        }
        let long = "a".repeat(NAME_MAX + 1);
        assert!(
            save_in(
                &file(SkillScope::Global, &long),
                Some(&f.project),
                &f.data,
                "x",
                None
            )
            .is_err()
        );
        // Taken.
        assert!(save_in(&new, Some(&f.project), &f.data, "again", None).is_err());
        // A version for a file that is not there.
        assert!(
            save_in(
                &file(SkillScope::Global, "ghost"),
                Some(&f.project),
                &f.data,
                "x",
                Some("1")
            )
            .is_err()
        );
    }

    #[test]
    fn a_plugins_agent_is_never_written() {
        let f = fixture();
        assert!(
            save_in(
                &file(SkillScope::Plugin, "kit:helper"),
                Some(&f.project),
                &f.data,
                "x",
                None
            )
            .is_err()
        );
    }

    #[test]
    fn a_name_that_leaves_its_folder_is_refused() {
        let f = fixture();
        for bad in ["..", "a/b", "a\\b", "c:x"] {
            assert!(
                path_of(&file(SkillScope::Global, bad), Some(&f.project), &f.data).is_err(),
                "{bad}"
            );
        }
    }

    /// A session proposes a new agent and a change; accepted, each goes to the editor unsaved, and
    /// nothing is written; the session then reads what the user sees.
    #[test]
    fn a_sessions_proposal_goes_to_the_editor_and_writes_nothing() {
        let f = fixture();
        let editors = claude_md::Editors::default();
        let scope = Scope {
            editors: &editors,
            project: "P",
            root: &f.project,
            data: &f.data,
        };
        let Asked::Propose(new) = run(
            &scope,
            AgentCall::Propose {
                file: file(SkillScope::Project, "test-writer"),
                text: "Write tests.\n".into(),
            },
        ) else {
            panic!("a card")
        };
        assert!(matches!(&new, Proposed::Agent { new: true, before, .. } if before.is_empty()));
        let settled = settle(&scope, &new, Answer::Accept);
        assert_eq!(
            settled.edit,
            Some((
                file(SkillScope::Project, "test-writer"),
                "Write tests.\n".into()
            ))
        );
        assert!(
            !claude_paths::project_agents(&f.project).exists(),
            "only the user's Save writes"
        );
        let Asked::Answer(read) = run(
            &scope,
            AgentCall::Read {
                file: file(SkillScope::Project, "test-writer"),
            },
        ) else {
            panic!("a new agent held unsaved reads as the editor has it")
        };
        assert!(
            read.contains("unsaved") && read.contains("Write tests."),
            "{read}"
        );
    }

    /// 7b.36: Accept & Save writes a new agent's file, its folder made, and changes an existing
    /// one; with the agent's unsaved text in the editor it goes to the editor instead.
    #[test]
    fn accept_and_save_writes_an_agent_unless_the_editor_holds_its_text() {
        let f = fixture();
        let editors = claude_md::Editors::default();
        let scope = Scope {
            editors: &editors,
            project: "P",
            root: &f.project,
            data: &f.data,
        };
        let propose = |file: AgentFile, text: &str| {
            let Asked::Propose(change) = run(
                &scope,
                AgentCall::Propose {
                    file,
                    text: text.into(),
                },
            ) else {
                panic!("a card")
            };
            change
        };
        let writer = file(SkillScope::Project, "test-writer");
        let settled = settle(
            &scope,
            &propose(writer.clone(), "Write tests.\n"),
            Answer::AcceptAndSave,
        );
        assert_eq!(settled.saved, Some(writer.clone()));
        assert_eq!(settled.edit, None);
        let path = claude_paths::project_agents(&f.project).join("test-writer.md");
        assert_eq!(fs::read_to_string(&path).unwrap(), "Write tests.\n");

        let reviewer = file(SkillScope::Global, "reviewer");
        let settled = settle(
            &scope,
            &propose(reviewer.clone(), "Review it well.\n"),
            Answer::AcceptAndSave,
        );
        assert_eq!(settled.saved, Some(reviewer.clone()));
        let global = claude_paths::agents_folder(&f.data).join("reviewer.md");
        assert_eq!(fs::read_to_string(&global).unwrap(), "Review it well.\n");

        // The user types in the editor: the next Accept & Save leaves the file be.
        editors
            .lock()
            .entry("P".into())
            .or_default()
            .agents
            .drafts
            .push(AgentDraft {
                file: reviewer.clone(),
                text: "Review it well, typed.\n".into(),
            });
        let change = propose(reviewer.clone(), "Review it best.\n");
        let settled = settle(&scope, &change, Answer::AcceptAndSave);
        assert_eq!(settled.saved, None);
        assert_eq!(settled.edit, Some((reviewer, "Review it best.\n".into())));
        assert!(settled.problem.unwrap().contains(claude_md::HELD));
        assert_eq!(fs::read_to_string(&global).unwrap(), "Review it well.\n");
    }

    /// 7b.36 review finding 1: a global agent is every project's, so another project's editor
    /// holding unsaved text of it keeps Accept & Save from writing it; a project's agent is that
    /// project's alone.
    #[test]
    fn accept_and_save_leaves_a_global_agent_another_project_holds_unsaved() {
        let f = fixture();
        let editors = claude_md::Editors::default();
        let scope = Scope {
            editors: &editors,
            project: "P",
            root: &f.project,
            data: &f.data,
        };
        let reviewer = file(SkillScope::Global, "reviewer");
        editors
            .lock()
            .entry("elsewhere".into())
            .or_default()
            .agents
            .drafts
            .push(AgentDraft {
                file: reviewer.clone(),
                text: "Typed elsewhere.\n".into(),
            });
        let Asked::Propose(change) = run(
            &scope,
            AgentCall::Propose {
                file: reviewer,
                text: "Review it well.\n".into(),
            },
        ) else {
            panic!("a card")
        };
        let settled = settle(&scope, &change, Answer::AcceptAndSave);
        assert_eq!(settled.saved, None);
        assert!(settled.problem.unwrap().contains(claude_md::HELD));
        let path = claude_paths::agents_folder(&f.data).join("reviewer.md");
        assert!(fs::read_to_string(path).unwrap().contains("Review it."));
    }

    #[test]
    fn a_change_to_an_existing_agent_is_stale_once_the_text_moved() {
        let f = fixture();
        let editors = claude_md::Editors::default();
        let scope = Scope {
            editors: &editors,
            project: "P",
            root: &f.project,
            data: &f.data,
        };
        let reviewer = file(SkillScope::Global, "reviewer");
        let Asked::Propose(change) = run(
            &scope,
            AgentCall::Propose {
                file: reviewer.clone(),
                text: "Review it well.\n".into(),
            },
        ) else {
            panic!("a card")
        };
        assert!(matches!(&change, Proposed::Agent { new: false, .. }));
        let Asked::Answer(read) = run(
            &scope,
            AgentCall::Read {
                file: reviewer.clone(),
            },
        ) else {
            panic!("a read")
        };
        assert!(
            read.contains("as saved") && read.contains("Review it."),
            "{read}"
        );
        fs::write(
            claude_paths::agents_folder(&f.data).join("reviewer.md"),
            "Edited.\n",
        )
        .unwrap();
        let stale = settle(&scope, &change, Answer::Accept);
        assert_eq!(stale.edit, None);
        assert!(stale.problem.is_some());
        assert!(matches!(
            run(
                &scope,
                AgentCall::Propose {
                    file: file(SkillScope::Plugin, "kit:x"),
                    text: "x".into()
                }
            ),
            Asked::Refused(_)
        ));
        assert!(matches!(
            run(
                &scope,
                AgentCall::Propose {
                    file: file(SkillScope::Global, "Bad Name"),
                    text: "x".into()
                }
            ),
            Asked::Refused(_)
        ));
        assert!(settle(&scope, &change, Answer::Decline).edit.is_none());
    }

    #[test]
    fn a_project_inside_the_data_directory_has_no_agents_of_its_own() {
        let f = fixture();
        let inside = f.data.join("projects").join("x");
        fs::create_dir_all(&inside).unwrap();
        assert!(
            save_in(
                &file(SkillScope::Project, "a"),
                Some(&inside),
                &f.data,
                "x",
                None
            )
            .is_err()
        );
    }

    /// 7b.42, item 17: a project's agents folder that is a link into the Claude data directory
    /// is not the project's: a Save through it made an agent among the user's global ones.
    #[test]
    fn a_projects_agents_folder_that_leads_into_the_data_directory_is_refused() {
        let f = fixture();
        let project = f.data.parent().unwrap().join("borrower");
        let link = claude_paths::project_agents(&project);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        let global = claude_paths::agents_folder(&f.data);
        fs::create_dir_all(&global).unwrap();
        // A junction on Windows, which needs no privilege; chosen as it runs.
        let mut command = if std::env::consts::OS == "windows" {
            let mut cmd = std::process::Command::new("cmd");
            cmd.args(["/C", "mklink", "/J"]).arg(&link).arg(&global);
            cmd
        } else {
            let mut ln = std::process::Command::new("ln");
            ln.arg("-s").arg(&global).arg(&link);
            ln
        };
        assert!(command.output().unwrap().status.success());
        let asked = file(SkillScope::Project, "planted");
        let refused = save_in(&asked, Some(&project), &f.data, "x", None).unwrap_err();
        assert!(
            refused.to_string().contains("Claude data directory"),
            "{refused}"
        );
        assert!(!global.join("planted.md").exists());
        // A project's own agents folder takes a new agent, as before.
        let own = f.data.parent().unwrap().join("owner");
        fs::create_dir_all(&own).unwrap();
        save_in(&asked, Some(&own), &f.data, "x", None).unwrap();
        assert!(
            claude_paths::project_agents(&own)
                .join("planted.md")
                .is_file()
        );
    }

    /// 7b.43: a save past what the editor opens is refused, by its bytes, and nothing is made.
    #[test]
    fn a_save_too_large_to_open_again_is_refused() {
        let f = fixture();
        let asked = file(SkillScope::Global, "wide");
        let wide = "\u{20ac}".repeat(FILE_MAX as usize / 3 + 1);
        let refused = save_in(&asked, None, &f.data, &wide, None).unwrap_err();
        assert!(refused.to_string().contains("is not saved"), "{refused}");
        assert!(
            !claude_paths::agents_folder(&f.data)
                .join("wide.md")
                .exists()
        );
        let most = "x".repeat(FILE_MAX as usize);
        save_in(&asked, None, &f.data, &most, None).unwrap();
        assert!(
            claude_paths::agents_folder(&f.data)
                .join("wide.md")
                .is_file()
        );
    }

    /// 7b.42 review finding 4: the home folder as a project has the global agents folder as its
    /// own. Its agents are the global ones, listed once, not project agents that will not open.
    #[test]
    fn the_home_folders_agents_are_listed_once_as_global() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let data = claude_paths::project_agents(home)
            .parent()
            .unwrap()
            .to_path_buf();
        let global = claude_paths::agents_folder(&data);
        assert_eq!(global, claude_paths::project_agents(home));
        fs::create_dir_all(&global).unwrap();
        fs::write(
            global.join("reviewer.md"),
            "Review it.
",
        )
        .unwrap();
        let listed = list_in(Some(home), &data);
        let scopes: Vec<SkillScope> = listed
            .iter()
            .filter(|a| a.name == "reviewer")
            .map(|a| a.scope)
            .collect();
        assert_eq!(scopes, [SkillScope::Global]);
        // A project elsewhere lists its own, as before.
        let work = tmp.path().join("work");
        fs::create_dir_all(claude_paths::project_agents(&work)).unwrap();
        fs::write(
            claude_paths::project_agents(&work).join("mine.md"),
            "Mine.
",
        )
        .unwrap();
        let listed = list_in(Some(&work), &data);
        assert!(
            listed
                .iter()
                .any(|a| a.name == "mine" && a.scope == SkillScope::Project)
        );
    }
}
