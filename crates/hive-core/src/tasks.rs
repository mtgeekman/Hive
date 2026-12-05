//! Each project's task list (Phase 7b.33; the design settled with the user on 2026-11-15 and
//! 2026-11-16, the wiki's `enhancements/task-list`): a queue of what is next, in phases and their
//! items, two levels and no deeper. The user changes it in a pane beside the chat; a session's
//! agent reads and changes it through the project tools, at once and with no card. Every record
//! says who added it and who changed it last.
//!
//! It is one of Hive's own files (`tasks.json` beside the notes), loaded through `versioned` and
//! written through `layout::write_whole`, so it needs no pillar 1 exception. A session's tools
//! never remove anything: delete is the user's alone, from the pane (decided 2026-11-16), and
//! the session's word for giving up an item is dropped. Every change goes
//! through the one store under its lock, item by item, so two sessions changing different items
//! never overwrite each other.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::layout::write_whole;
use crate::versioned::{self, Words};

/// 2 (7b.46): a list's `sessionsActivate`; an older Hive would drop it on its next save, so it
/// reads a version 2 file and never writes it.
pub const TASKS_VERSION: u32 = 2;
const FILE: &str = "tasks.json";

/// The most a task's title may hold, in characters (decided 2026-11-16).
pub const TITLE_MAX_CHARS: usize = 80;
/// The most a task's note may hold, in characters (decided 2026-11-16).
pub const NOTE_MAX_CHARS: usize = 200;
/// The most a phase's name may hold, in characters.
pub const PHASE_NAME_MAX_CHARS: usize = 80;
/// The most phases, and items in all, a project's list holds: far past a working queue, and
/// short of a file too big to rewrite at each change.
pub const PHASES_MAX: usize = 500;
pub const TASKS_MAX: usize = 5_000;

/// Where a phase or an item stands. The order of a phase's items is its own, by position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    #[default]
    Planned,
    Active,
    Done,
    Dropped,
}

impl Status {
    pub fn parse(word: &str) -> Result<Status, String> {
        match word {
            "planned" => Ok(Status::Planned),
            "active" => Ok(Status::Active),
            "done" => Ok(Status::Done),
            "dropped" => Ok(Status::Dropped),
            other => Err(format!(
                "a status is planned, active, done or dropped, not {other:?}"
            )),
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Status::Planned => "planned",
            Status::Active => "active",
            Status::Done => "done",
            Status::Dropped => "dropped",
        }
    }

    /// Still to do: planned or active.
    pub fn open(self) -> bool {
        matches!(self, Status::Planned | Status::Active)
    }
}

/// Who made a change: the user, in the pane, or a session, through its tools.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Author {
    User,
    Session { id: String },
}

/// Who made a change, and when (milliseconds since the Unix epoch).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Stamp {
    pub by: Author,
    pub at_ms: u64,
}

/// An item's one note: short, written by the user or an agent, the last writer kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub text: String,
    pub changed: Stamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub title: String,
    pub status: Status,
    #[serde(default)]
    pub note: Option<Note>,
    pub added: Stamp,
    pub changed: Stamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Phase {
    pub id: String,
    pub name: String,
    pub status: Status,
    /// In order: the first is next in line.
    #[serde(default)]
    pub items: Vec<Task>,
    pub added: Stamp,
    pub changed: Stamp,
}

/// One project's list: its phases, in order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TaskList {
    #[serde(default)]
    pub phases: Vec<Phase>,
    /// The user's switch in the Tasks pane (7b.46, the user, 2026-12-04, per project, off by
    /// default): a session's update_phase to active makes the phase active at once, with no card.
    /// Only the user changes it ([`UserChange::SessionsActivate`]); no session tool does.
    #[serde(default)]
    pub sessions_activate: bool,
}

/// What a project's Tasks button counts (7b.45, the user's choice B of 2026-12-04): the phases
/// that hold an open task, active or not, and those tasks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OpenCount {
    pub phases: u32,
    pub tasks: u32,
}

impl TaskList {
    /// The phases holding an open item, and the open items, in every phase.
    pub fn open_count(&self) -> OpenCount {
        let mut count = OpenCount::default();
        for phase in &self.phases {
            let open = phase.items.iter().filter(|t| t.status.open()).count() as u32;
            if open > 0 {
                count.phases += 1;
                count.tasks += open;
            }
        }
        count
    }

    fn phase_mut(&mut self, id: &str) -> Result<&mut Phase, String> {
        self.phases
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("no phase {id:?} in this project's task list"))
    }

    /// The phase holding item `id`, and where in it.
    fn find_task(&self, id: &str) -> Result<(usize, usize), String> {
        self.phases
            .iter()
            .enumerate()
            .find_map(|(p, phase)| phase.items.iter().position(|t| t.id == id).map(|i| (p, i)))
            .ok_or_else(|| format!("no item {id:?} in this project's task list"))
    }
}

/// A change to a phase; what is `None` stays.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhaseChange {
    pub name: Option<String>,
    pub status: Option<Status>,
    /// Its place among the phases, from 0; past the end is last.
    pub position: Option<usize>,
}

/// A change to an item; what is `None` stays. `note: Some(None)` clears the note.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskChange {
    pub title: Option<String>,
    pub status: Option<Status>,
    pub note: Option<Option<String>>,
    /// The phase to move it to.
    pub phase: Option<String>,
    /// Its place in its phase (the one moved to, if any), from 0; past the end is last.
    pub position: Option<usize>,
}

/// What a session's `read_tasks` asks for beyond the working slice.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Include {
    pub done: bool,
    pub dropped: bool,
}

/// Checks a title, a note or a name: trimmed, not empty (a note may be), one line for a title or a
/// name, and within its cap.
fn checked(what: &str, text: &str, max: usize, may_be_empty: bool) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() && !may_be_empty {
        return Err(format!("a {what} is not empty"));
    }
    if what != "note" && text.contains(['\n', '\r']) {
        return Err(format!("a {what} is one line"));
    }
    if text.chars().count() > max {
        return Err(format!("a {what} is at most {max} characters"));
    }
    Ok(text.to_owned())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct TasksFile {
    #[serde(default)]
    version: u32,
    /// The next id to give: ids are never reused, so a stale id never names another item.
    #[serde(default)]
    next: u64,
    /// By project key ([`crate::index::Project::key`]); a project with no list is not listed.
    #[serde(default)]
    projects: BTreeMap<String, TaskList>,
}

/// The one store the window state and the session engine share.
pub type Shared = Arc<Mutex<TasksStore>>;

pub struct TasksStore {
    dir: PathBuf,
    file: TasksFile,
    /// Why saving is refused: the file is a newer Hive's, or could not be read or moved aside.
    read_only: Option<String>,
}

impl TasksStore {
    /// Loads `dir/tasks.json`, and anything the user should be told about how it was found.
    pub fn load(dir: &Path) -> (Self, Option<String>) {
        let words = Words {
            what: "task lists",
            fresh: "with no task lists",
        };
        let loaded = versioned::load::<TasksFile>(&dir.join(FILE), TASKS_VERSION, &words);
        let store = TasksStore {
            dir: dir.to_owned(),
            file: loaded.value,
            read_only: loaded.read_only,
        };
        (store, loaded.notice)
    }

    /// A project's list: empty when it has none.
    pub fn get(&self, project: &str) -> TaskList {
        self.file.projects.get(project).cloned().unwrap_or_default()
    }

    /// How many items are still to do in each project's list that has any.
    pub fn open_counts(&self) -> BTreeMap<String, OpenCount> {
        self.file
            .projects
            .iter()
            .map(|(k, list)| (k.clone(), list.open_count()))
            .filter(|(_, n)| n.tasks > 0)
            .collect()
    }

    fn id(&mut self, prefix: char) -> String {
        self.file.next += 1;
        format!("{prefix}{}", self.file.next)
    }

    /// Runs `change` on `project`'s list and writes the file; the list after it. A change that
    /// cannot be saved is not made, so a refusal is true and a retry adds no second copy (7b.33
    /// review finding 1); a change refused leaves the list as it was.
    fn change<T>(
        &mut self,
        project: &str,
        change: impl FnOnce(&mut Self, &mut TaskList) -> Result<T, String>,
    ) -> Result<(T, TaskList), String> {
        let mut list = self.get(project);
        let made = change(self, &mut list)?;
        // Ids taken are kept even when the change is not: an id is never given twice.
        let mut file = self.file.clone();
        // A list with no phases is kept while its switch is on, or the switch would be lost.
        if list.phases.is_empty() && !list.sessions_activate {
            file.projects.remove(project);
        } else {
            file.projects.insert(project.to_owned(), list.clone());
        }
        file.version = TASKS_VERSION;
        let saved = match &self.read_only {
            Some(why) => Err(io::Error::new(io::ErrorKind::PermissionDenied, why.clone())),
            None => write_whole(&self.dir, FILE, &file),
        };
        saved.map_err(|e| format!("the task list was not saved, so nothing changed: {e}"))?;
        self.file = file;
        Ok((made, list))
    }

    /// Adds a phase, last or at `position`; a session's starts planned (an active phase is the
    /// user's word that it is the work now).
    pub fn add_phase(
        &mut self,
        project: &str,
        name: &str,
        status: Status,
        position: Option<usize>,
        stamp: Stamp,
    ) -> Result<(Phase, TaskList), String> {
        let name = checked("phase's name", name, PHASE_NAME_MAX_CHARS, false)?;
        self.change(project, |store, list| {
            if list.phases.len() >= PHASES_MAX {
                return Err(format!("a task list holds at most {PHASES_MAX} phases"));
            }
            let phase = Phase {
                id: store.id('p'),
                name,
                status,
                items: Vec::new(),
                added: stamp.clone(),
                changed: stamp,
            };
            let at = position.unwrap_or(list.phases.len()).min(list.phases.len());
            list.phases.insert(at, phase.clone());
            Ok(phase)
        })
    }

    pub fn update_phase(
        &mut self,
        project: &str,
        id: &str,
        change: PhaseChange,
        stamp: Stamp,
    ) -> Result<(Phase, TaskList), String> {
        let name = change
            .name
            .as_deref()
            .map(|n| checked("phase's name", n, PHASE_NAME_MAX_CHARS, false))
            .transpose()?;
        self.change(project, |_, list| {
            let phase = list.phase_mut(id)?;
            if let Some(name) = name {
                phase.name = name;
            }
            if let Some(status) = change.status {
                phase.status = status;
            }
            phase.changed = stamp;
            let phase = phase.clone();
            if let Some(to) = change.position {
                let from = list.phases.iter().position(|p| p.id == id).unwrap_or(0);
                let moved = list.phases.remove(from);
                list.phases.insert(to.min(list.phases.len()), moved);
            }
            Ok(phase)
        })
    }

    /// Adds an item to phase `phase`, last or at `position`.
    #[allow(clippy::too_many_arguments)]
    pub fn add_task(
        &mut self,
        project: &str,
        phase: &str,
        title: &str,
        status: Status,
        note: Option<&str>,
        position: Option<usize>,
        stamp: Stamp,
    ) -> Result<(Task, TaskList), String> {
        let title = checked("title", title, TITLE_MAX_CHARS, false)?;
        let note = note
            .map(|n| checked("note", n, NOTE_MAX_CHARS, true))
            .transpose()?
            .filter(|n| !n.is_empty());
        self.change(project, |store, list| {
            let items: usize = list.phases.iter().map(|p| p.items.len()).sum();
            if items >= TASKS_MAX {
                return Err(format!("a task list holds at most {TASKS_MAX} items"));
            }
            let id = store.id('t');
            let phase = list.phase_mut(phase)?;
            let task = Task {
                id,
                title,
                status,
                note: note.map(|text| Note {
                    text,
                    changed: stamp.clone(),
                }),
                added: stamp.clone(),
                changed: stamp,
            };
            let at = position.unwrap_or(phase.items.len()).min(phase.items.len());
            phase.items.insert(at, task.clone());
            Ok(task)
        })
    }

    /// Removes item `id` for good: the user's act alone (decided 2026-11-16).
    pub fn delete_task(&mut self, project: &str, id: &str) -> Result<TaskList, String> {
        self.change(project, |_, list| {
            let (p, i) = list.find_task(id)?;
            list.phases[p].items.remove(i);
            Ok(())
        })
        .map(|((), list)| list)
    }

    /// Removes phase `id` and every item in it for good: the user's act alone, which the pane asks
    /// first when the phase holds items (decided 2026-11-16).
    pub fn delete_phase(&mut self, project: &str, id: &str) -> Result<TaskList, String> {
        self.change(project, |_, list| {
            let at = list
                .phases
                .iter()
                .position(|p| p.id == id)
                .ok_or_else(|| format!("no phase {id:?} in this project's task list"))?;
            list.phases.remove(at);
            Ok(())
        })
        .map(|((), list)| list)
    }

    /// The user's switch letting this project's sessions make a phase active with no card (7b.46).
    pub fn set_sessions_activate(&mut self, project: &str, on: bool) -> Result<TaskList, String> {
        self.change(project, |_, list| {
            list.sessions_activate = on;
            Ok(())
        })
        .map(|((), list)| list)
    }

    pub fn update_task(
        &mut self,
        project: &str,
        id: &str,
        change: TaskChange,
        stamp: Stamp,
    ) -> Result<(Task, TaskList), String> {
        let title = change
            .title
            .as_deref()
            .map(|t| checked("title", t, TITLE_MAX_CHARS, false))
            .transpose()?;
        let note = match &change.note {
            Some(Some(n)) => Some(Some(checked("note", n, NOTE_MAX_CHARS, true)?)),
            Some(None) => Some(None),
            None => None,
        };
        self.change(project, |_, list| {
            let (p, i) = list.find_task(id)?;
            let to = match &change.phase {
                Some(phase) => list
                    .phases
                    .iter()
                    .position(|x| &x.id == phase)
                    .ok_or_else(|| format!("no phase {phase:?} in this project's task list"))?,
                None => p,
            };
            let mut task = list.phases[p].items.remove(i);
            if let Some(title) = title {
                task.title = title;
            }
            if let Some(status) = change.status {
                task.status = status;
            }
            match note {
                Some(Some(text)) if !text.is_empty() => {
                    task.note = Some(Note {
                        text,
                        changed: stamp.clone(),
                    });
                }
                Some(_) => task.note = None,
                None => {}
            }
            task.changed = stamp;
            let items = &mut list.phases[to].items;
            let at = match change.position {
                Some(at) => at.min(items.len()),
                // Moved to another phase: last there; else where it was.
                None if to != p => items.len(),
                None => i.min(items.len()),
            };
            items.insert(at, task.clone());
            Ok(task)
        })
    }
}

/// What a session's `read_tasks` answers: the open items of every active phase, in order, with
/// their notes; then one line for each other phase (its name, status and counts). Done and dropped
/// items only when asked for, and then in every phase.
pub fn slice_text(list: &TaskList, include: Include) -> String {
    if list.phases.is_empty() {
        return "This project's task list is empty.".into();
    }
    let shown = |t: &Task| {
        t.status.open()
            || (include.done && t.status == Status::Done)
            || (include.dropped && t.status == Status::Dropped)
    };
    let mut out = String::new();
    let line = |out: &mut String, t: &Task| {
        out.push_str(&format!("- {} [{}] {}", t.id, t.status.word(), t.title));
        if let Some(note) = &t.note {
            out.push_str(&format!(" (note: {})", note.text));
        }
        out.push('\n');
    };
    let active: Vec<&Phase> = list
        .phases
        .iter()
        .filter(|p| p.status == Status::Active)
        .collect();
    if active.is_empty() {
        out.push_str("No phase is active.\n");
    }
    for phase in &active {
        out.push_str(&format!("## {} {} [active]\n", phase.id, phase.name));
        let items: Vec<&Task> = phase.items.iter().filter(|t| shown(t)).collect();
        if items.is_empty() {
            out.push_str("(no items to show)\n");
        }
        for t in items {
            line(&mut out, t);
        }
    }
    let others: Vec<&Phase> = list
        .phases
        .iter()
        .filter(|p| p.status != Status::Active)
        .collect();
    if !others.is_empty() {
        out.push_str("Other phases:\n");
    }
    for phase in others {
        let open = phase.items.iter().filter(|t| t.status.open()).count();
        let done = phase
            .items
            .iter()
            .filter(|t| t.status == Status::Done)
            .count();
        out.push_str(&format!(
            "- {} {} [{}]: {open} open, {done} done\n",
            phase.id,
            phase.name,
            phase.status.word()
        ));
        if include.done || include.dropped {
            for t in phase.items.iter().filter(|t| !t.status.open() && shown(t)) {
                out.push_str("  ");
                line(&mut out, t);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user() -> Stamp {
        Stamp {
            by: Author::User,
            at_ms: 1,
        }
    }

    fn session(id: &str) -> Stamp {
        Stamp {
            by: Author::Session { id: id.into() },
            at_ms: 2,
        }
    }

    fn store() -> (tempfile::TempDir, TasksStore) {
        let tmp = tempfile::tempdir().unwrap();
        let (store, notice) = TasksStore::load(tmp.path());
        assert!(notice.is_none());
        (tmp, store)
    }

    const P: &str = "E:/p";

    /// 7b.46 (the user, 2026-12-04): with the project's switch on, a session's ask to make a phase
    /// active is made at once, stamped as the session's; off, it is a card as before.
    #[test]
    fn the_switch_lets_a_session_make_a_phase_active_with_no_card() {
        let (_tmp, mut s) = store();
        let (phase, _) = s
            .add_phase(P, "Next", Status::Planned, None, user())
            .unwrap();
        let ask = PhaseChange {
            status: Some(Status::Active),
            ..PhaseChange::default()
        };
        assert!(matches!(
            ask_active(&s, P, &phase.id, &ask),
            AskActive::Card { .. }
        ));
        assert!(
            activate_unasked(&mut s, P, &phase.id, session("s1")).is_err(),
            "not without the switch"
        );
        let list = apply_user(&mut s, P, UserChange::SessionsActivate { on: true }).unwrap();
        assert!(list.sessions_activate);
        assert_eq!(ask_active(&s, P, &phase.id, &ask), AskActive::Unasked);
        let (text, list) = activate_unasked(&mut s, P, &phase.id, session("s1")).unwrap();
        assert!(text.contains("[active]"), "{text}");
        let made = &list.phases[0];
        assert_eq!(made.status, Status::Active);
        assert_eq!(made.changed.by, Author::Session { id: "s1".into() });
        // Already active: answered as before, the switch or not.
        assert!(matches!(
            ask_active(&s, P, &phase.id, &ask),
            AskActive::Answer(_)
        ));
        // Another change in the same call is still refused.
        let renamed = PhaseChange {
            name: Some("x".into()),
            ..ask
        };
        assert!(matches!(
            ask_active(&s, P, "p999", &renamed),
            AskActive::Refused(_)
        ));
    }

    /// The switch is kept on a list with no phases, and read back from the file; a file from before
    /// it reads off.
    #[test]
    fn the_switch_is_saved_and_kept_on_an_empty_list() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut s, _) = TasksStore::load(tmp.path());
        s.set_sessions_activate(P, true).unwrap();
        let (again, notice) = TasksStore::load(tmp.path());
        assert!(notice.is_none());
        assert!(again.get(P).sessions_activate);
        let old = tempfile::tempdir().unwrap();
        std::fs::write(
            old.path().join(FILE),
            r#"{"version":1,"next":1,"projects":{"E:/p":{"phases":[{"id":"p1","name":"A","status":"planned","items":[],"added":{"by":{"kind":"user"},"atMs":1},"changed":{"by":{"kind":"user"},"atMs":1}}]}}}"#,
        )
        .unwrap();
        let (read, notice) = TasksStore::load(old.path());
        assert!(notice.is_none(), "{notice:?}");
        assert_eq!(read.get(P).phases.len(), 1);
        assert!(!read.get(P).sessions_activate);
    }

    #[test]
    fn phases_and_items_keep_their_order_authors_and_ids() {
        let (tmp, mut s) = store();
        let (fixes, _) = s
            .add_phase(P, "Fixes", Status::Active, None, user())
            .unwrap();
        let (ideas, _) = s
            .add_phase(P, "Ideas", Status::Planned, None, session("s1"))
            .unwrap();
        let (a, _) = s
            .add_task(P, &fixes.id, "First", Status::Planned, None, None, user())
            .unwrap();
        let (b, _) = s
            .add_task(
                P,
                &fixes.id,
                "Before it",
                Status::Planned,
                Some("why"),
                Some(0),
                session("s1"),
            )
            .unwrap();
        let list = s.get(P);
        let titles: Vec<&str> = list.phases[0]
            .items
            .iter()
            .map(|t| t.title.as_str())
            .collect();
        assert_eq!(titles, ["Before it", "First"]);
        assert_eq!(list.phases[1].id, ideas.id);
        assert_eq!(b.added.by, Author::Session { id: "s1".into() });
        assert_eq!(b.note.as_ref().unwrap().text, "why");
        assert_ne!(a.id, b.id);
        // Kept on disk, and read back the same.
        let (again, _) = TasksStore::load(tmp.path());
        assert_eq!(again.get(P), list);
        assert_eq!(
            again.open_counts().get(P),
            Some(&OpenCount {
                phases: 1,
                tasks: 2
            })
        );
    }

    /// 7b.45 (the user's choice B, 2026-12-04): the Tasks button counts the phases that hold an
    /// open task, active or not, and those tasks; a phase with none open is not counted, and a
    /// project with none open has no count.
    #[test]
    fn the_count_is_the_phases_holding_open_tasks_and_those_tasks() {
        let (_tmp, mut s) = store();
        let (a, _) = s.add_phase(P, "A", Status::Active, None, user()).unwrap();
        let (b, _) = s.add_phase(P, "B", Status::Planned, None, user()).unwrap();
        let (c, _) = s.add_phase(P, "C", Status::Done, None, user()).unwrap();
        for title in ["one", "two"] {
            s.add_task(P, &a.id, title, Status::Planned, None, None, user())
                .unwrap();
        }
        s.add_task(P, &b.id, "three", Status::Active, None, None, user())
            .unwrap();
        s.add_task(P, &c.id, "finished", Status::Done, None, None, user())
            .unwrap();
        assert_eq!(
            s.open_counts().get(P),
            Some(&OpenCount {
                phases: 2,
                tasks: 3
            })
        );
        s.add_phase("E:/q", "Empty", Status::Active, None, user())
            .unwrap();
        assert!(!s.open_counts().contains_key("E:/q"));
    }

    #[test]
    fn an_item_moves_between_phases_and_its_change_names_who_made_it() {
        let (_tmp, mut s) = store();
        let (one, _) = s.add_phase(P, "One", Status::Active, None, user()).unwrap();
        let (two, _) = s
            .add_phase(P, "Two", Status::Planned, None, user())
            .unwrap();
        let (t, _) = s
            .add_task(P, &one.id, "Item", Status::Planned, None, None, user())
            .unwrap();
        s.add_task(P, &two.id, "There", Status::Planned, None, None, user())
            .unwrap();
        let change = TaskChange {
            phase: Some(two.id.clone()),
            status: Some(Status::Active),
            note: Some(Some("on it".into())),
            ..Default::default()
        };
        let (moved, list) = s.update_task(P, &t.id, change, session("s2")).unwrap();
        assert!(list.phases[0].items.is_empty());
        let titles: Vec<&str> = list.phases[1]
            .items
            .iter()
            .map(|t| t.title.as_str())
            .collect();
        assert_eq!(
            titles,
            ["There", "Item"],
            "moved to the end of the other phase"
        );
        assert_eq!(moved.changed.by, Author::Session { id: "s2".into() });
        assert_eq!(moved.added.by, Author::User, "who added it stays");
        assert_eq!(
            moved.note.unwrap().changed.by,
            Author::Session { id: "s2".into() }
        );
        // Reordered in place, and its note cleared.
        let up = TaskChange {
            position: Some(0),
            note: Some(None),
            ..Default::default()
        };
        let (cleared, list) = s.update_task(P, &t.id, up, user()).unwrap();
        assert_eq!(list.phases[1].items[0].id, t.id);
        assert!(cleared.note.is_none());
    }

    #[test]
    fn a_title_or_note_past_its_cap_or_empty_is_refused_and_nothing_changes() {
        let (_tmp, mut s) = store();
        let (p, _) = s.add_phase(P, "P", Status::Active, None, user()).unwrap();
        let long = "x".repeat(TITLE_MAX_CHARS + 1);
        assert!(
            s.add_task(P, &p.id, &long, Status::Planned, None, None, user())
                .is_err()
        );
        assert!(
            s.add_task(P, &p.id, "  ", Status::Planned, None, None, user())
                .is_err()
        );
        assert!(
            s.add_task(P, &p.id, "two\nlines", Status::Planned, None, None, user())
                .is_err()
        );
        let note = "n".repeat(NOTE_MAX_CHARS + 1);
        assert!(
            s.add_task(P, &p.id, "ok", Status::Planned, Some(&note), None, user())
                .is_err()
        );
        assert!(
            s.add_task(P, "p999", "ok", Status::Planned, None, None, user())
                .is_err()
        );
        assert!(s.get(P).phases[0].items.is_empty());
        let exact = "y".repeat(TITLE_MAX_CHARS);
        assert!(
            s.add_task(P, &p.id, &exact, Status::Planned, None, None, user())
                .is_ok()
        );
        assert!(
            s.update_task(P, "t999", TaskChange::default(), user())
                .is_err()
        );
    }

    #[test]
    fn the_working_slice_is_the_active_phases_open_items_and_a_line_per_other_phase() {
        let (_tmp, mut s) = store();
        let (now, _) = s.add_phase(P, "Now", Status::Active, None, user()).unwrap();
        let (later, _) = s
            .add_phase(P, "Later", Status::Planned, None, user())
            .unwrap();
        s.add_task(
            P,
            &now.id,
            "Open one",
            Status::Planned,
            Some("a note"),
            None,
            user(),
        )
        .unwrap();
        s.add_task(P, &now.id, "Finished", Status::Done, None, None, user())
            .unwrap();
        s.add_task(P, &now.id, "Given up", Status::Dropped, None, None, user())
            .unwrap();
        s.add_task(P, &later.id, "Someday", Status::Planned, None, None, user())
            .unwrap();
        let text = slice_text(&s.get(P), Include::default());
        assert!(text.contains("Open one (note: a note)"), "{text}");
        assert!(
            !text.contains("Finished") && !text.contains("Given up"),
            "{text}"
        );
        assert!(!text.contains("Someday"), "{text}");
        assert!(text.contains("Later [planned]: 1 open, 0 done"), "{text}");
        let all = slice_text(
            &s.get(P),
            Include {
                done: true,
                dropped: true,
            },
        );
        assert!(
            all.contains("Finished") && all.contains("Given up"),
            "{all}"
        );
        assert_eq!(
            slice_text(&TaskList::default(), Include::default()),
            "This project's task list is empty."
        );
    }

    #[test]
    fn a_phase_moves_and_changes_status() {
        let (_tmp, mut s) = store();
        let (a, _) = s.add_phase(P, "A", Status::Planned, None, user()).unwrap();
        s.add_phase(P, "B", Status::Planned, None, user()).unwrap();
        let change = PhaseChange {
            status: Some(Status::Active),
            position: Some(5),
            name: Some("A, renamed".into()),
        };
        let (phase, list) = s.update_phase(P, &a.id, change, session("s3")).unwrap();
        assert_eq!(list.phases.last().unwrap().id, a.id);
        assert_eq!(
            (phase.name.as_str(), phase.status),
            ("A, renamed", Status::Active)
        );
        assert!(
            s.update_phase(P, "p999", PhaseChange::default(), user())
                .is_err()
        );
    }

    #[test]
    fn the_user_deletes_an_item_or_a_phase_with_its_items_for_good() {
        let (tmp, mut s) = store();
        let (one, _) = s.add_phase(P, "One", Status::Active, None, user()).unwrap();
        let (two, _) = s
            .add_phase(P, "Two", Status::Planned, None, user())
            .unwrap();
        let (a, _) = s
            .add_task(P, &one.id, "A", Status::Planned, None, None, user())
            .unwrap();
        s.add_task(P, &one.id, "B", Status::Planned, None, None, user())
            .unwrap();
        s.add_task(P, &two.id, "C", Status::Planned, None, None, user())
            .unwrap();
        let list = s.delete_task(P, &a.id).unwrap();
        let titles: Vec<&str> = list.phases[0]
            .items
            .iter()
            .map(|t| t.title.as_str())
            .collect();
        assert_eq!(titles, ["B"]);
        let list = s.delete_phase(P, &two.id).unwrap();
        assert_eq!(list.phases.len(), 1);
        assert!(s.delete_task(P, &a.id).is_err(), "gone");
        assert!(s.delete_phase(P, &two.id).is_err(), "gone");
        let (again, _) = TasksStore::load(tmp.path());
        assert_eq!(again.get(P), list, "and so on disk");
        // The last phase deleted leaves no list.
        s.delete_phase(P, &one.id).unwrap();
        assert!(s.get(P).phases.is_empty());
    }

    #[test]
    fn a_sessions_calls_have_no_delete() {
        for name in ["delete_task", "delete_phase", "remove_task"] {
            assert!(read_call(name, &serde_json::json!({})).is_none(), "{name}");
        }
        assert!(
            !tools()
                .iter()
                .any(|t| t["name"].as_str().is_some_and(|n| n.contains("delete")))
        );
    }

    #[test]
    fn a_newer_hives_file_is_read_and_never_written() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join(FILE),
            r#"{"version": 99, "next": 3, "projects": {"E:/p": {"phases": []}}}"#,
        )
        .unwrap();
        let (mut s, notice) = TasksStore::load(tmp.path());
        assert!(notice.is_some());
        let made = s.add_phase(P, "New", Status::Planned, None, user());
        assert!(made.unwrap_err().contains("not saved"));
        let on_disk = std::fs::read_to_string(tmp.path().join(FILE)).unwrap();
        assert!(on_disk.contains("\"version\": 99"), "{on_disk}");
        assert!(
            s.get(P).phases.is_empty(),
            "nothing changed (review finding 1)"
        );
    }
}

/// A session's call on the task list (`read_tasks` and the four that change it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskCall {
    Read(Include),
    AddPhase {
        name: String,
        position: Option<usize>,
    },
    UpdatePhase {
        phase: String,
        change: PhaseChange,
    },
    AddTask {
        phase: String,
        title: String,
        note: Option<String>,
        position: Option<usize>,
    },
    UpdateTask {
        task: String,
        change: TaskChange,
    },
}

/// The task tools' names.
pub const TOOLS: [&str; 5] = [
    "read_tasks",
    "add_phase",
    "update_phase",
    "add_task",
    "update_task",
];

/// A task tool's call read from its arguments; `None` for another tool's name.
pub fn read_call(name: &str, args: &serde_json::Value) -> Option<Result<TaskCall, String>> {
    use serde_json::Value;
    if !TOOLS.contains(&name) {
        return None;
    }
    let text = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("{name} needs {key}, a string."))
    };
    let maybe = |key: &str| -> Result<Option<String>, String> {
        match args.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(format!("{name}'s {key} is a string.")),
        }
    };
    let position = || -> Result<Option<usize>, String> {
        match args.get("position") {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_u64()
                .map(|n| Some(n as usize))
                .ok_or_else(|| format!("{name}'s position is a whole number, from 0.")),
        }
    };
    let status = || -> Result<Option<Status>, String> {
        maybe("status")?.as_deref().map(Status::parse).transpose()
    };
    let flag = |key: &str| args.get(key).and_then(Value::as_bool).unwrap_or(false);
    let read = || -> Result<TaskCall, String> {
        Ok(match name {
            "read_tasks" => TaskCall::Read(Include {
                done: flag("include_done"),
                dropped: flag("include_dropped"),
            }),
            "add_phase" => TaskCall::AddPhase {
                name: text("name")?,
                position: position()?,
            },
            "update_phase" => TaskCall::UpdatePhase {
                phase: text("phase")?,
                change: PhaseChange {
                    name: maybe("name")?,
                    status: status()?,
                    position: position()?,
                },
            },
            "add_task" => TaskCall::AddTask {
                phase: text("phase")?,
                title: text("title")?,
                note: maybe("note")?,
                position: position()?,
            },
            _ => TaskCall::UpdateTask {
                task: text("task")?,
                change: TaskChange {
                    title: maybe("title")?,
                    status: status()?,
                    // An empty note clears it.
                    note: maybe("note")?.map(|n| Some(n).filter(|n| !n.trim().is_empty())),
                    phase: maybe("phase")?,
                    position: position()?,
                },
            },
        })
    };
    Some(read())
}

/// What a session's update_phase to active comes to (7b.35): a card to raise, or an answer now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskActive {
    /// The phase, its open items and the phases active now, for the card.
    Card {
        phase: String,
        name: String,
        open: u64,
        active: Vec<String>,
    },
    /// Answered at once: it is active already.
    Answer(String),
    /// No card: the user's switch lets this project's sessions make a phase active (7b.46);
    /// [`activate_unasked`] makes it.
    Unasked,
    Refused(String),
}

/// A session's ask to make `phase` active (7b.35): refused with another change in the same call,
/// so a card asks one thing; answered at once when it is active already; else a card.
pub fn ask_active(
    store: &TasksStore,
    project: &str,
    phase: &str,
    change: &PhaseChange,
) -> AskActive {
    if change.name.is_some() || change.position.is_some() {
        return AskActive::Refused(
            "Ask for active alone: rename or move the phase in another call.".into(),
        );
    }
    let list = store.get(project);
    let Some(found) = list.phases.iter().find(|p| p.id == phase) else {
        return AskActive::Refused(format!("There is no phase {phase}: read_tasks names them."));
    };
    if found.status == Status::Active {
        return AskActive::Answer(format!(
            "Phase {} {} is already [active].",
            found.id, found.name
        ));
    }
    if list.sessions_activate {
        return AskActive::Unasked;
    }
    AskActive::Card {
        phase: found.id.clone(),
        name: found.name.clone(),
        open: found.items.iter().filter(|t| t.status.open()).count() as u64,
        active: list
            .phases
            .iter()
            .filter(|p| p.status == Status::Active)
            .map(|p| p.name.clone())
            .collect(),
    }
}

/// The user's answer to a session's ask: accepted, the phase is made active as the user's own
/// act; the answer for the model, and the list after a change.
pub fn settle_active(
    store: &mut TasksStore,
    project: &str,
    phase: &str,
    accept: bool,
    at_ms: u64,
) -> (Result<String, String>, Option<TaskList>) {
    if !accept {
        return (
            Ok(format!(
                "The user declined: phase {phase} is not made active."
            )),
            None,
        );
    }
    let change = PhaseChange {
        status: Some(Status::Active),
        ..PhaseChange::default()
    };
    let stamp = Stamp {
        by: Author::User,
        at_ms,
    };
    match store.update_phase(project, phase, change, stamp) {
        Ok((phase, list)) => (
            Ok(format!(
                "The user accepted: phase {} {} is [active].",
                phase.id, phase.name
            )),
            Some(list),
        ),
        Err(why) => (
            Err(format!("The phase could not be made active: {why}")),
            None,
        ),
    }
}

/// Makes `phase` active for a session, with no card, under the user's switch (7b.46): stamped as
/// the session's change. The answer for the model, and the list after it.
pub fn activate_unasked(
    store: &mut TasksStore,
    project: &str,
    phase: &str,
    stamp: Stamp,
) -> Result<(String, TaskList), String> {
    if !store.get(project).sessions_activate {
        return Err(
            "The user has not let sessions make a phase active here: ask on a card.".into(),
        );
    }
    let change = PhaseChange {
        status: Some(Status::Active),
        ..PhaseChange::default()
    };
    let (phase, list) = store.update_phase(project, phase, change, stamp)?;
    Ok((
        format!(
            "Phase {} {} is [active]: the user lets sessions make a phase active in this list.",
            phase.id, phase.name
        ),
        list,
    ))
}

/// Runs a session's call on `project`'s list as `stamp`'s author: the answer for the model, and
/// the list after a change (none for a read). An item or phase a session adds starts planned.
pub fn run(
    store: &mut TasksStore,
    project: &str,
    call: TaskCall,
    stamp: Stamp,
) -> Result<(String, Option<TaskList>), String> {
    match call {
        TaskCall::Read(include) => Ok((slice_text(&store.get(project), include), None)),
        TaskCall::AddPhase { name, position } => {
            let (phase, list) =
                store.add_phase(project, &name, Status::Planned, position, stamp)?;
            Ok((
                format!("Added phase {} {} [planned].", phase.id, phase.name),
                Some(list),
            ))
        }
        TaskCall::UpdatePhase { phase, change } => {
            // An active phase is the user's word that it is the work now (7b.33 review finding 7):
            // a session's ask goes to a card first (7b.35, `ask_active`), never through here.
            if change.status == Some(Status::Active) {
                return Err(
                    "A session may not make a phase active: that is the user's word, asked on a \
                    card."
                        .into(),
                );
            }
            let (phase, list) = store.update_phase(project, &phase, change, stamp)?;
            Ok((
                format!(
                    "Phase {} {} is [{}].",
                    phase.id,
                    phase.name,
                    phase.status.word()
                ),
                Some(list),
            ))
        }
        TaskCall::AddTask {
            phase,
            title,
            note,
            position,
        } => {
            let (task, list) = store.add_task(
                project,
                &phase,
                &title,
                Status::Planned,
                note.as_deref(),
                position,
                stamp,
            )?;
            Ok((
                format!("Added {} [planned] {}.", task.id, task.title),
                Some(list),
            ))
        }
        TaskCall::UpdateTask { task, change } => {
            let (task, list) = store.update_task(project, &task, change, stamp)?;
            Ok((
                format!("{} is [{}] {}.", task.id, task.status.word(), task.title),
                Some(list),
            ))
        }
    }
}

/// The task tools, as the project server lists them.
pub fn tools() -> Vec<serde_json::Value> {
    use serde_json::json;
    let status = json!({"type": "string", "enum": ["planned", "active", "done", "dropped"]});
    let position = json!({"type": "integer", "minimum": 0, "description": "Its place, from 0 (first, next in line); past the end is last. Without it: last, or where it is."});
    vec![
        json!({
            "name": "read_tasks",
            "description": "This project's task list: the open items of every active phase, in \
                order (the first is next), each with its id and note, then one line per other \
                phase. Read it when asked what is next. Done and dropped items only when asked for. The \
                ids are for these tools only, since the user's pane does not show them: to the \
                user, name an item by its title and its phase.",
            "inputSchema": {"type": "object", "properties": {
                "include_done": {"type": "boolean", "description": "Also list done items."},
                "include_dropped": {"type": "boolean", "description": "Also list dropped items."},
            }},
        }),
        json!({
            "name": "add_phase",
            "description": format!("Add a phase to this project's task list, as planned (the user makes a phase active). Its name at most {PHASE_NAME_MAX_CHARS} characters."),
            "inputSchema": {"type": "object", "properties": {
                "name": {"type": "string"},
                "position": position,
            }, "required": ["name"]},
        }),
        json!({
            "name": "update_phase",
            "description": "Rename a phase, change its status or move it, by its id from read_tasks. Making it active asks the user on a card unless they let sessions skip it; the call says which.",
            "inputSchema": {"type": "object", "properties": {
                "phase": {"type": "string", "description": "The phase's id."},
                "name": {"type": "string"},
                "status": status,
                "position": position,
            }, "required": ["phase"]},
        }),
        json!({
            "name": "add_task",
            "description": format!("Add an item to a phase of this project's task list, as planned: when the user asks, or to park work found along the way. A title of at most {TITLE_MAX_CHARS} characters, and a note of at most {NOTE_MAX_CHARS}. It takes effect at once; the user sees it in Hive with your session as its author."),
            "inputSchema": {"type": "object", "properties": {
                "phase": {"type": "string", "description": "The phase's id."},
                "title": {"type": "string"},
                "note": {"type": "string"},
                "position": position,
            }, "required": ["phase", "title"]},
        }),
        json!({
            "name": "update_task",
            "description": format!("Change an item by its id: its title, its status (mark it active when you start it, done when finished, dropped to give it up; nothing is deleted), its note (at most {NOTE_MAX_CHARS} characters; empty clears it), its phase or its place. It takes effect at once."),
            "inputSchema": {"type": "object", "properties": {
                "task": {"type": "string", "description": "The item's id."},
                "title": {"type": "string"},
                "status": status,
                "note": {"type": "string"},
                "phase": {"type": "string", "description": "The id of the phase to move it to."},
                "position": position,
            }, "required": ["task"]},
        }),
    ]
}

/// The user's change from the pane: anything to any item or phase, an agent's or their own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum UserChange {
    AddPhase {
        name: String,
        status: Status,
        #[serde(default)]
        #[ts(optional)]
        position: Option<usize>,
    },
    UpdatePhase {
        phase: String,
        #[serde(default)]
        #[ts(optional)]
        name: Option<String>,
        #[serde(default)]
        #[ts(optional)]
        status: Option<Status>,
        #[serde(default)]
        #[ts(optional)]
        position: Option<usize>,
    },
    AddTask {
        phase: String,
        title: String,
        status: Status,
        #[serde(default)]
        #[ts(optional)]
        note: Option<String>,
        #[serde(default)]
        #[ts(optional)]
        position: Option<usize>,
    },
    UpdateTask {
        task: String,
        #[serde(default)]
        #[ts(optional)]
        title: Option<String>,
        #[serde(default)]
        #[ts(optional)]
        status: Option<Status>,
        /// The new note; empty clears it, and none keeps it.
        #[serde(default)]
        #[ts(optional)]
        note: Option<String>,
        #[serde(default)]
        #[ts(optional)]
        phase: Option<String>,
        #[serde(default)]
        #[ts(optional)]
        position: Option<usize>,
    },
    /// Removes an item for good.
    DeleteTask { task: String },
    /// Removes a phase and its items for good.
    DeletePhase { phase: String },
    /// The switch letting this project's sessions make a phase active with no card (7b.46).
    SessionsActivate { on: bool },
}

/// Runs the user's change on `project`'s list: the list after it.
pub fn apply_user(
    store: &mut TasksStore,
    project: &str,
    change: UserChange,
) -> Result<TaskList, String> {
    let stamp = Stamp {
        by: Author::User,
        at_ms: now_ms(),
    };
    Ok(match change {
        UserChange::AddPhase {
            name,
            status,
            position,
        } => store.add_phase(project, &name, status, position, stamp)?.1,
        UserChange::UpdatePhase {
            phase,
            name,
            status,
            position,
        } => {
            let change = PhaseChange {
                name,
                status,
                position,
            };
            store.update_phase(project, &phase, change, stamp)?.1
        }
        UserChange::AddTask {
            phase,
            title,
            status,
            note,
            position,
        } => {
            store
                .add_task(
                    project,
                    &phase,
                    &title,
                    status,
                    note.as_deref(),
                    position,
                    stamp,
                )?
                .1
        }
        UserChange::UpdateTask {
            task,
            title,
            status,
            note,
            phase,
            position,
        } => {
            let change = TaskChange {
                title,
                status,
                note: note.map(|n| Some(n).filter(|n| !n.trim().is_empty())),
                phase,
                position,
            };
            store.update_task(project, &task, change, stamp)?.1
        }
        UserChange::DeleteTask { task } => store.delete_task(project, &task)?,
        UserChange::DeletePhase { phase } => store.delete_phase(project, &phase)?,
        UserChange::SessionsActivate { on } => store.set_sessions_activate(project, on)?,
    })
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}
