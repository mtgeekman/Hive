//! Phase 7b.18 in core: the eighteenth dogfooding batch.

use std::collections::HashSet;
use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::live::{Agent, Live};
use hive_core::settings::{PREVIEW_WIDTHS, SETTINGS_VERSION};
use hive_core::state::State;

struct Root {
    tmp: tempfile::TempDir,
}

impl Root {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
        fs::create_dir_all(tmp.path().join("Hive")).unwrap();
        Self { tmp }
    }

    fn open(&self) -> State {
        State::open(
            ClaudeRoot::at(self.tmp.path().join("claude")),
            &self.tmp.path().join("Hive"),
        )
    }

    fn file(&self, name: &str) -> std::path::PathBuf {
        self.tmp.path().join("Hive").join(name)
    }
}

/// Item 174.
#[test]
fn the_claude_md_width_is_kept_apart_from_the_previews_and_refused_outside_its_range() {
    let r = Root::new();
    let mut state = r.open();
    assert_eq!(state.settings().claude_md_width, None);
    let now = state.set_claude_md_width(Some(620)).unwrap();
    assert_eq!(now.claude_md_width, Some(620));
    assert_eq!(now.preview_width, None, "the preview keeps its own");
    let file: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(r.file("settings.json")).unwrap()).unwrap();
    assert_eq!(file["claudeMdWidth"], 620);
    assert_eq!(file["version"], SETTINGS_VERSION);
    for share in [PREVIEW_WIDTHS.start() - 1, PREVIEW_WIDTHS.end() + 1] {
        assert!(state.set_claude_md_width(Some(share)).is_err(), "{share}");
    }
    assert_eq!(state.settings().claude_md_width, Some(620));
    drop(state);
    let mut again = r.open();
    assert_eq!(again.settings().claude_md_width, Some(620));
    assert_eq!(
        again.set_claude_md_width(None).unwrap().claude_md_width,
        None
    );
}

/// Item 174.
#[test]
fn a_settings_file_from_before_the_claude_md_width_reads_with_its_default() {
    let r = Root::new();
    fs::write(r.file("settings.json"), r#"{"version": 10}"#).unwrap();
    let state = r.open();
    assert_eq!(state.settings().claude_md_width, None);
    assert_eq!(state.overview().layout_notice, None);
}

const KEY: &str = "E:\\p";
const ONE: &str = "11111111-1111-4111-8111-111111111111";
const TWO: &str = "22222222-2222-4222-8222-222222222222";

impl Root {
    /// A project with two sessions; the first has a folder of its own beside its transcript.
    fn with_sessions(&self) -> std::path::PathBuf {
        let project = self.tmp.path().join("claude/projects/E--p");
        fs::create_dir_all(project.join(ONE).join("subagents")).unwrap();
        fs::write(project.join(ONE).join("subagents/agent-a.jsonl"), "{}").unwrap();
        for id in [ONE, TWO] {
            fs::write(
                project.join(format!("{id}.jsonl")),
                concat!(
                    r#"{"type":"user","uuid":"u","parentUuid":null,"isSidechain":false,"cwd":"E:\\p","#,
                    r#""message":{"role":"user","content":"hello"}}"#,
                    "\n"
                ),
            )
            .unwrap();
        }
        project
    }
}

fn agent(session: &str) -> Agent {
    Agent {
        pid: 7,
        session_id: session.to_owned(),
        status: "idle".to_owned(),
        kind: None,
        cwd: None,
        name: None,
        started_at_ms: None,
    }
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

/// Item 169.
#[test]
fn deleting_takes_a_sessions_transcript_and_its_folder_and_nothing_else() {
    let r = Root::new();
    let project = r.with_sessions();
    fs::write(project.join("memory.md"), "kept").unwrap();
    let mut state = r.open();
    state.set_live(Live::Listed(Vec::new()));
    let files = state
        .sessions_to_move(KEY, &ids(&[ONE]), &|_| HashSet::new())
        .unwrap();
    assert_eq!(
        files,
        vec![project.join(format!("{ONE}.jsonl")), project.join(ONE)]
    );
    let no_folder = state
        .sessions_to_move(KEY, &ids(&[TWO]), &|_| HashSet::new())
        .unwrap();
    assert_eq!(no_folder, vec![project.join(format!("{TWO}.jsonl"))]);
    // Asking moved nothing.
    assert!(project.join(format!("{ONE}.jsonl")).is_file());
}

/// Item 169.
#[test]
fn deleting_is_refused_for_a_live_session_for_all_those_asked_and_while_status_is_unknown() {
    let r = Root::new();
    r.with_sessions();
    let mut state = r.open();
    let both = ids(&[ONE, TWO]);
    let unknown = state.sessions_to_move(KEY, &both, &|_| HashSet::new());
    assert!(unknown.unwrap_err().contains("cannot tell"));
    state.set_live(Live::Unavailable("no listing".into()));
    assert!(
        state
            .sessions_to_move(KEY, &both, &|_| HashSet::new())
            .is_err()
    );
    state.set_live(Live::Listed(vec![agent(TWO)]));
    let elsewhere = state.sessions_to_move(KEY, &both, &|_| HashSet::new());
    assert!(elsewhere.unwrap_err().contains(TWO));
    let in_hive = state.sessions_to_move(KEY, &both, &|_| HashSet::from([7]));
    assert!(in_hive.unwrap_err().contains("live"));
    assert!(
        state
            .sessions_to_move(KEY, &ids(&[ONE]), &|_| HashSet::new())
            .is_ok()
    );
}

/// Item 169.
#[test]
fn deleting_is_refused_for_a_session_of_another_project_or_none() {
    let r = Root::new();
    r.with_sessions();
    let mut state = r.open();
    state.set_live(Live::Listed(Vec::new()));
    for id in ["..\\..\\settings", "nothing", ""] {
        let asked = state.sessions_to_move(KEY, &ids(&[id]), &|_| HashSet::new());
        assert!(asked.is_err(), "{id}");
    }
    assert!(
        state
            .sessions_to_move("E--other", &ids(&[ONE]), &|_| HashSet::new())
            .is_err()
    );
}

/// Item 169.
#[test]
fn after_deleting_the_session_is_gone_from_the_project_its_pin_and_its_hiding() {
    let r = Root::new();
    let project = r.with_sessions();
    let mut state = r.open();
    state.set_live(Live::Listed(Vec::new()));
    state.set_session_pins(KEY, ids(&[ONE])).unwrap();
    state.set_session_hidden(KEY, TWO, true).unwrap();
    // As the shell's move leaves them.
    fs::remove_file(project.join(format!("{ONE}.jsonl"))).unwrap();
    fs::remove_dir_all(project.join(ONE)).unwrap();
    let overview = state.sessions_moved(KEY, &ids(&[ONE]));
    let tile = overview.tiles.iter().find(|t| t.key == KEY).unwrap();
    assert!(tile.sessions.iter().all(|s| s.id != ONE));
    assert!(tile.sessions.iter().any(|s| s.id == TWO));
    assert!(!state.settings().pinned_sessions.contains_key(KEY));
    assert!(state.settings().hidden_sessions[KEY].contains(TWO));
    fs::remove_file(project.join(format!("{TWO}.jsonl"))).unwrap();
    let overview = state.sessions_moved(KEY, &ids(&[TWO]));
    assert!(!state.settings().hidden_sessions.contains_key(KEY));
    assert!(
        overview
            .tiles
            .iter()
            .all(|t| t.sessions.iter().all(|s| s.id != TWO))
    );
}

/// Review finding 2.
#[test]
fn a_move_that_did_not_happen_keeps_the_sessions_pin_and_hiding() {
    let r = Root::new();
    r.with_sessions();
    let mut state = r.open();
    state.set_live(Live::Listed(Vec::new()));
    state.set_session_pins(KEY, ids(&[ONE])).unwrap();
    state.set_session_hidden(KEY, TWO, true).unwrap();
    // Windows's question answered No, or a file locked: both transcripts are still there.
    let overview = state.sessions_moved(KEY, &ids(&[ONE, TWO]));
    assert_eq!(state.settings().pinned_sessions[KEY], ids(&[ONE]));
    assert!(state.settings().hidden_sessions[KEY].contains(TWO));
    let tile = overview.tiles.iter().find(|t| t.key == KEY).unwrap();
    assert_eq!(tile.sessions.len(), 2);
}

/// Review finding 2: a move that went part of the way lets go of the one that went, alone.
#[test]
fn a_move_that_went_part_of_the_way_lets_go_of_what_went() {
    let r = Root::new();
    let project = r.with_sessions();
    let mut state = r.open();
    state.set_live(Live::Listed(Vec::new()));
    state.set_session_pins(KEY, ids(&[ONE, TWO])).unwrap();
    fs::remove_file(project.join(format!("{ONE}.jsonl"))).unwrap();
    state.sessions_moved(KEY, &ids(&[ONE, TWO]));
    assert_eq!(state.settings().pinned_sessions[KEY], ids(&[TWO]));
}

/// Re-review 4: the same id in another project's folder says nothing of this project's copy.
#[test]
fn a_move_looks_for_the_transcript_in_its_own_project() {
    let r = Root::new();
    let project = r.with_sessions();
    let earlier = r.tmp.path().join("claude/projects/E--a");
    fs::create_dir_all(&earlier).unwrap();
    fs::write(
        earlier.join(format!("{ONE}.jsonl")),
        concat!(
            r#"{"type":"user","uuid":"u","parentUuid":null,"isSidechain":false,"cwd":"E:\\a","#,
            r#""message":{"role":"user","content":"hello"}}"#,
            "\n"
        ),
    )
    .unwrap();
    let mut state = r.open();
    state.set_live(Live::Listed(Vec::new()));
    state.set_session_pins(KEY, ids(&[ONE])).unwrap();
    fs::remove_file(project.join(format!("{ONE}.jsonl"))).unwrap();
    state.sessions_moved(KEY, &ids(&[ONE]));
    assert!(!state.settings().pinned_sessions.contains_key(KEY));
}
