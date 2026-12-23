//! A project's Focus view over a temporary Claude data directory (Phase 6): which sessions show,
//! their cells kept in the layout file across a restart, a swap, each shown session's side jobs,
//! and a second visit parsing nothing (pillar 2).

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::claude_paths::ClaudeRoot;
use hive_core::focus::{Focus, NEWEST};
use hive_core::layout::Cell;
use hive_core::live::{Agent, Live};
use hive_core::state::{State, Window};
use serde_json::{Value, json};

const KEY: &str = "E:\\rig";
const FOLDER: &str = "E--rig";

fn line(value: Value) -> String {
    let mut text = serde_json::to_string(&value).unwrap();
    text.push('\n');
    text
}

/// A session with one prompt and a reply that starts a background subagent, its result, and a
/// reply with text.
fn session(n: usize) -> String {
    let at = |second: usize| format!("2026-10-21T10:00:{second:02}.000Z");
    [
        json!({"type": "user", "uuid": "p", "parentUuid": null, "isSidechain": false,
               "cwd": KEY, "timestamp": at(0),
               "message": {"role": "user", "content": format!("task {n}")}}),
        json!({"type": "assistant", "uuid": "a1", "parentUuid": "p", "isSidechain": false,
               "timestamp": at(1),
               "message": {"id": "m1", "role": "assistant", "model": "claude-opus-5-5",
                           "content": [{"type": "tool_use", "id": "t1", "name": "Agent",
                                        "input": {"description": "map callers",
                                                  "subagent_type": "Explore",
                                                  "run_in_background": true}}],
                           "usage": {"input_tokens": 1}}}),
        json!({"type": "user", "uuid": "r1", "parentUuid": "a1", "isSidechain": false,
               "timestamp": at(2), "sourceToolAssistantUUID": "a1",
               "message": {"role": "user", "content": [
                   {"type": "tool_result", "tool_use_id": "t1", "content": "launched"}]},
               "toolUseResult": {"isAsync": true, "status": "async_launched"}}),
        json!({"type": "assistant", "uuid": "a2", "parentUuid": "r1", "isSidechain": false,
               "timestamp": at(3),
               "message": {"id": "m2", "role": "assistant", "model": "claude-opus-5-5",
                           "content": [{"type": "text", "text": format!("on it, {n}")}],
                           "usage": {"input_tokens": 1}}}),
    ]
    .into_iter()
    .map(line)
    .collect()
}

struct Root {
    tmp: tempfile::TempDir,
    root: ClaudeRoot,
}

impl Root {
    /// `count` sessions `s00`, `s01`, ... in one project, `s00` the newest.
    fn new(count: usize) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = ClaudeRoot::at(tmp.path().join("claude"));
        let dir = root.projects().join(FOLDER);
        fs::create_dir_all(&dir).unwrap();
        for n in 0..count {
            let path = dir.join(format!("s{n:02}.jsonl"));
            fs::write(&path, session(n)).unwrap();
            set_mtime(&path, 60 * (n as u64 + 1));
        }
        Self { tmp, root }
    }

    fn layout_dir(&self) -> PathBuf {
        self.tmp.path().join("Hive")
    }

    fn open(&self) -> State {
        State::open(self.root.clone(), &self.layout_dir())
    }
}

fn set_mtime(path: &Path, secs_ago: u64) {
    let when = std::time::SystemTime::now() - std::time::Duration::from_secs(secs_ago);
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(when).unwrap();
}

fn ids(focus: &Focus) -> Vec<&str> {
    focus
        .sessions
        .iter()
        .map(|s| s.summary.id.as_str())
        .collect()
}

fn cell_of(focus: &Focus, id: &str) -> Cell {
    let at = focus.placement.cells.iter().find(|c| c.session == id);
    at.unwrap().cell
}

#[test]
fn the_newest_sessions_show_with_their_side_jobs_and_the_rest_are_older() {
    let r = Root::new(NEWEST + 2);
    let mut state = r.open();
    let focus = state.focus(KEY).unwrap();
    let newest: Vec<String> = (0..NEWEST).map(|n| format!("s{n:02}")).collect();
    assert_eq!(ids(&focus), newest);
    let older: Vec<&str> = focus.older.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(older, ["s12", "s13"]);
    assert_eq!(
        focus.placement.rows, 4,
        "twelve sessions and a free cell need 14 cells"
    );
    let first = &focus.sessions[0];
    let facts = first.facts.as_ref().unwrap();
    assert_eq!(first.problem, None);
    assert_eq!(
        (
            facts.jobs.len(),
            facts.jobs[0].kind.as_str(),
            facts.jobs[0].state.as_str()
        ),
        (1, "agent", "started")
    );
    assert_eq!(facts.last_reply.as_deref(), Some("on it, 0"));
    assert_eq!(facts.model.as_deref(), Some("claude-opus-5-5"));
}

/// A session live in a window beyond the newest twelve shows too.
#[test]
fn a_live_session_beyond_the_newest_shows() {
    let r = Root::new(NEWEST + 2);
    let mut state = r.open();
    state.set_live(Live::Listed(vec![Agent {
        pid: 9,
        session_id: "s13".into(),
        status: "busy".into(),
        kind: Some("interactive".into()),
        cwd: Some(KEY.into()),
        name: None,
        started_at_ms: None,
    }]));
    let focus = state.focus(KEY).unwrap();
    assert_eq!(ids(&focus).last(), Some(&"s13"));
    assert_eq!(focus.older.len(), 1);
}

/// 7b.50: what a worktree's removal warns of, whoever started the session.
#[test]
fn sessions_running_in_a_folder_are_counted_once_and_unknown_is_not_none_running() {
    let r = Root::new(2);
    let mut state = r.open();
    let awake = |ids: &[&str]| ids.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    assert_eq!(state.running_in(KEY, &awake(&[])), None);
    assert_eq!(state.running_in(KEY, &awake(&["s00"])), Some(1));
    let agent = |id: &str, cwd: String| Agent {
        pid: 9,
        session_id: id.into(),
        status: "idle".into(),
        kind: None,
        cwd: Some(cwd),
        name: None,
        started_at_ms: None,
    };
    state.set_live(Live::Listed(vec![
        agent("s00", KEY.into()),
        agent("deep", format!("{KEY}/sub").to_uppercase()),
        agent("beside", format!("{KEY}-2")),
    ]));
    assert_eq!(state.running_in(KEY, &awake(&["s00"])), Some(2));
    assert_eq!(state.running_in("Q:/nowhere", &awake(&["s00"])), Some(0));
    // Review of 7b.50, finding 5: one Hive runs that the index has yet to list may be there.
    let draft = awake(&["s00", "a-new-draft"]);
    assert_eq!(state.running_in("Q:/nowhere", &draft), None);
    assert_eq!(state.running_in(KEY, &draft), Some(2));
}

#[test]
fn cells_are_saved_and_a_swap_survives_a_restart() {
    let r = Root::new(3);
    let mut state = r.open();
    let focus = state.focus(KEY).unwrap();
    let (a, b) = (cell_of(&focus, "s00"), cell_of(&focus, "s01"));
    assert_eq!((a, b), (Cell { q: 0, r: 0 }, Cell { q: 1, r: 0 }));
    let placement = state.place_session(KEY, "s00", b).unwrap();
    let moved: Vec<(&str, Cell)> = placement
        .cells
        .iter()
        .map(|c| (c.session.as_str(), c.cell))
        .collect();
    assert_eq!(
        moved,
        [("s00", b), ("s01", a), ("s02", Cell { q: 2, r: 0 })]
    );
    assert!(
        state
            .place_session(KEY, "s00", Cell { q: 9, r: 0 })
            .is_err()
    );
    assert!(state.place_session("E:\\nowhere", "s00", a).is_err());
    let text = fs::read_to_string(r.layout_dir().join("layout.json")).unwrap();
    assert!(text.contains("\"sessions\""), "{text}");
    let again = r.open().focus(KEY).unwrap();
    assert_eq!((cell_of(&again, "s00"), cell_of(&again, "s01")), (b, a));
}

/// Pillar 2: a second visit to the Focus view parses nothing; the shell's read goes through the
/// window without holding the state for the parse.
#[test]
fn a_second_visit_parses_nothing() {
    let r = Root::new(5);
    let window = Window::new(r.open());
    let first = window.focus(KEY).unwrap();
    assert!(first.sessions.iter().all(|s| s.facts.is_some()));
    let opened = window.with(|s| s.counters().opened);
    assert_eq!(opened, 5);
    window.focus(KEY).unwrap();
    assert_eq!(window.with(|s| s.counters().opened), opened);
}

/// A shown session whose transcript is gone says why, and the others are read.
#[test]
fn a_session_that_cannot_be_read_says_why() {
    let r = Root::new(2);
    let mut state = r.open();
    fs::remove_file(r.root.projects().join(FOLDER).join("s01.jsonl")).unwrap();
    let focus = state.focus(KEY).unwrap();
    assert!(focus.sessions[0].facts.is_some());
    let gone = &focus.sessions[1];
    assert!(gone.facts.is_none());
    assert!(
        gone.problem.as_deref().is_some_and(|p| p.contains("s01")),
        "{gone:?}"
    );
}
