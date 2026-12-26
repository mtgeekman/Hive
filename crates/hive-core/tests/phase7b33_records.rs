//! Phase 7b.33 (deferred/phase-07b32 and phase-07b26): Hive's records of which sessions are agents
//! (`agent_parents`, 7b.32) and which run on a local server (`local_sessions`, 7b.26) grew with
//! every session and were never pruned. At startup, before any process runs (so no agent is
//! mid-start with no transcript yet), a record whose session is no longer on disk is dropped.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::state::State;
use serde_json::json;

const FOLDER: &str = "E--rig";

fn transcript(tmp: &tempfile::TempDir, session: &str) {
    let lines = [
        json!({"type": "user", "uuid": format!("p-{session}"), "parentUuid": null, "isSidechain": false,
               "cwd": "E:\\rig", "timestamp": "2026-11-16T10:00:00.000Z",
               "message": {"role": "user", "content": format!("hi from {session}")}}),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let dir = tmp.path().join("claude").join("projects").join(FOLDER);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(format!("{session}.jsonl")), text).unwrap();
}

fn open(tmp: &tempfile::TempDir) -> State {
    State::open_with(
        ClaudeRoot::at(tmp.path().join("claude")),
        None,
        &tmp.path().join("Hive"),
    )
}

#[test]
fn records_of_sessions_no_longer_on_disk_go_at_startup() {
    let tmp = tempfile::tempdir().unwrap();
    for session in ["parent", "agent-kept", "local-kept"] {
        transcript(&tmp, session);
    }
    let mut state = open(&tmp);
    state.remember_agent("agent-kept", "parent").unwrap();
    state.remember_agent("agent-gone", "parent").unwrap();
    state.remember_local_session("local-kept", "qwen").unwrap();
    state.remember_local_session("local-gone", "qwen").unwrap();
    // This run keeps them all: an agent just started may have no transcript yet.
    assert_eq!(state.settings().agent_parents.len(), 2);
    drop(state);

    let again = open(&tmp);
    let settings = again.settings();
    let agents: Vec<&str> = settings.agent_parents.keys().map(String::as_str).collect();
    assert_eq!(agents, ["agent-kept"]);
    let local: Vec<&str> = settings.local_sessions.keys().map(String::as_str).collect();
    assert_eq!(local, ["local-kept"]);
    // And so on disk.
    let saved = fs::read_to_string(tmp.path().join("Hive").join("settings.json")).unwrap();
    assert!(
        !saved.contains("agent-gone") && !saved.contains("local-gone"),
        "{saved}"
    );
}

#[test]
fn with_no_sessions_read_at_all_nothing_is_dropped() {
    // A Claude data directory that did not read (moved, or not there yet) is no sign the sessions
    // are gone.
    let tmp = tempfile::tempdir().unwrap();
    let mut state = open(&tmp);
    state.remember_agent("agent-1", "parent-1").unwrap();
    state.remember_local_session("local-1", "qwen").unwrap();
    drop(state);
    let again = open(&tmp);
    assert_eq!(again.settings().agent_parents.len(), 1);
    assert_eq!(again.settings().local_sessions.len(), 1);
}

#[test]
fn a_startup_with_nothing_to_drop_writes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    transcript(&tmp, "parent");
    transcript(&tmp, "agent");
    let mut state = open(&tmp);
    state.remember_agent("agent", "parent").unwrap();
    drop(state);
    let file = tmp.path().join("Hive").join("settings.json");
    let written = fs::metadata(&file).unwrap().modified().unwrap();
    let _again = open(&tmp);
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), written);
}

/// 7b.33: the switch is kept. Since 7b.45 (the user, 2026-12-04) the task lists are on until the
/// user turns them off; off by default before.
#[test]
fn the_task_lists_are_on_until_turned_off_and_the_switch_is_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = open(&tmp);
    assert!(state.settings().task_lists.is_on());
    assert!(!state.set_task_lists(false).unwrap().task_lists.is_on());
    drop(state);
    assert!(!open(&tmp).settings().task_lists.is_on());
}

/// 7b.34: a project's sub-projects hidden in the rail, and the Tasks pane's finished phases, are
/// kept across restarts; hiding is refused for a key that names no project.
#[test]
fn hidden_sub_projects_and_finished_phases_are_kept() {
    let tmp = tempfile::tempdir().unwrap();
    transcript(&tmp, "parent");
    let mut state = open(&tmp);
    let key = state.overview().tiles[0].key.clone();
    assert!(state.settings().hidden_subprojects.is_empty());
    assert!(!state.settings().tasks_finished_shown, "hidden by default");
    assert!(
        state
            .set_subprojects_hidden(&key, true)
            .unwrap()
            .hidden_subprojects
            .contains(&key)
    );
    assert!(state.set_subprojects_hidden("E:/nowhere", true).is_err());
    state.set_tasks_finished_shown(true).unwrap();
    drop(state);
    let mut again = open(&tmp);
    assert!(again.settings().hidden_subprojects.contains(&key));
    assert!(again.settings().tasks_finished_shown);
    assert!(
        !again
            .set_subprojects_hidden(&key, false)
            .unwrap()
            .hidden_subprojects
            .contains(&key)
    );
}

/// Deferred from 7b.34 (review finding 9's other half), done in 7b.36: a project's keys in
/// `hidden_subprojects`, and their twin `sub_tabs`, go at startup once the project is no longer
/// on disk, as a gone session's records do; the projects still there keep theirs.
#[test]
fn a_gone_projects_rail_and_tab_keys_go_at_startup() {
    let tmp = tempfile::tempdir().unwrap();
    transcript(&tmp, "parent");
    let other = tmp.path().join("claude").join("projects").join("E--other");
    fs::create_dir_all(&other).unwrap();
    let line = json!({"type": "user", "uuid": "p-o", "parentUuid": null, "isSidechain": false,
                      "cwd": "E:/other", "timestamp": "2026-11-16T10:00:00.000Z",
                      "message": {"role": "user", "content": "hi"}});
    fs::write(other.join("o.jsonl"), format!("{line}\n")).unwrap();
    let mut state = open(&tmp);
    let keys: Vec<String> = state
        .overview()
        .tiles
        .iter()
        .map(|t| t.key.clone())
        .collect();
    assert_eq!(keys.len(), 2);
    for key in &keys {
        state.set_subprojects_hidden(key, true).unwrap();
        state.set_sub_tabs(key, true).unwrap();
        // The other settings kept by project go the same way.
        state.set_folded(key, "jobs", true).unwrap();
        state
            .set_agents_unasked(key, Some(hive_core::settings::Unasked::Sandboxed))
            .unwrap();
        let session = if key.contains("other") { "o" } else { "parent" };
        state.set_session_hidden(key, session, true).unwrap();
        // And the choice to fold tool calls (7b.51), kept by session too.
        state.set_tool_folds(key, session, false).unwrap();
    }
    drop(state);
    // Its pinned session tabs and preview tabs too, put in the file as Hive keeps them.
    let file = tmp.path().join("Hive").join("settings.json");
    let mut saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    for key in &keys {
        saved["pinnedSessions"][key] = json!(["o"]);
        saved["previewTabs"][key] = json!({"pages": ["http://localhost:5173/"], "shown": 0});
    }
    fs::write(&file, saved.to_string()).unwrap();
    // The other project's folder goes; this project stays.
    fs::remove_dir_all(&other).unwrap();
    let again = open(&tmp);
    let kept = again.overview().tiles[0].key.clone();
    let settings = again.settings();
    assert_eq!(
        settings.hidden_subprojects.iter().collect::<Vec<_>>(),
        [&kept]
    );
    assert_eq!(settings.sub_tabs.iter().collect::<Vec<_>>(), [&kept]);
    assert_eq!(settings.folded.keys().collect::<Vec<_>>(), [&kept]);
    assert_eq!(settings.hidden_sessions.keys().collect::<Vec<_>>(), [&kept]);
    assert_eq!(settings.pinned_sessions.keys().collect::<Vec<_>>(), [&kept]);
    assert_eq!(settings.preview_tabs.keys().collect::<Vec<_>>(), [&kept]);
    assert_eq!(settings.agents_unasked.keys().collect::<Vec<_>>(), [&kept]);
    assert_eq!(
        settings.tool_folds.projects.keys().collect::<Vec<_>>(),
        [&kept]
    );
    assert_eq!(
        settings.tool_folds.sessions.iter().collect::<Vec<_>>(),
        [(&"parent".to_owned(), &false)]
    );
    let saved = fs::read_to_string(tmp.path().join("Hive").join("settings.json")).unwrap();
    assert!(!saved.contains("other"), "{saved}");
}

/// The user's request (2026-12-15): a project's agents run without asking only as the user set
/// it, for a project that exists, kept across starts until the user makes them ask again.
#[test]
fn a_projects_agents_run_without_asking_only_as_the_user_set_it() {
    use hive_core::settings::Unasked;
    let tmp = tempfile::tempdir().unwrap();
    transcript(&tmp, "parent");
    let mut state = open(&tmp);
    let key = state.overview().tiles[0].key.clone();
    assert!(
        state.settings().agents_unasked.is_empty(),
        "asks by default"
    );
    assert!(
        state
            .set_agents_unasked("E:\\nowhere", Some(Unasked::Full))
            .is_err()
    );
    let set = state.set_agents_unasked(&key, Some(Unasked::Full)).unwrap();
    assert_eq!(set.agents_unasked.get(&key), Some(&Unasked::Full));
    drop(state);
    let mut state = open(&tmp);
    assert_eq!(
        state.settings().agents_unasked.get(&key),
        Some(&Unasked::Full)
    );
    let set = state.set_agents_unasked(&key, None).unwrap();
    assert!(set.agents_unasked.is_empty());
}
