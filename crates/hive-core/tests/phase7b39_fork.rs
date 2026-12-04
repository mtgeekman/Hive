//! 7b.39 review finding 6: a fork of an Antigravity session not opened this run started with
//! none of its source's rows, since the engine copies only a log in memory. Before the fork
//! starts, the state puts the source's log there, from Hive's copy when none is.

use hive_core::agy::{Entry, Log, Logs};
use hive_core::claude_paths::ClaudeRoot;
use hive_core::state::State;

#[test]
fn a_forks_source_is_its_saved_copy_after_a_restart() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
    std::fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let cwd = tmp.path().join("proj").to_string_lossy().into_owned();
    let open = |logs: Logs| {
        State::open(
            ClaudeRoot::at(tmp.path().join("claude")),
            &tmp.path().join("Hive"),
        )
        .with_agy_logs(logs)
    };
    let logs = Logs::default();
    let mut state = open(logs.clone());
    state.record_agy("agy-1", &cwd, None, 10).unwrap();
    let log = Log::new();
    log.push(&Entry::Prompt {
        id: "u1".into(),
        text: "Remember cobalt.".into(),
        images: 0,
    });
    logs.insert("agy-1", log.clone());
    state.save_agy_log("agy-1").unwrap();
    // A restart: nothing in memory until the fork asks.
    let logs = Logs::default();
    let state = open(logs.clone());
    assert!(logs.get("agy-1").is_none());
    state.agy_log("agy-1");
    assert_eq!(logs.get("agy-1").expect("registered").from(0), log.from(0));
    // A session with no copy is an empty log.
    state.agy_log("agy-none");
    assert!(logs.get("agy-none").expect("registered").is_empty());
}

/// 7b.39 (the user's choice of 2026-12-04, option A; deferred row "copies never deleted"): Remove
/// from Hive takes an Antigravity session off Hive's list and hands back Hive's copy of its rows
/// for the shell to move to the Recycle Bin. agy's own conversation is agy's and stays.
#[test]
fn removing_an_antigravity_session_lets_go_of_it_and_hands_back_its_copy() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
    std::fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let cwd = tmp.path().join("proj").to_string_lossy().into_owned();
    let logs = Logs::default();
    let mut state = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    )
    .with_agy_logs(logs.clone());
    state.record_agy("agy-1", &cwd, None, 10).unwrap();
    state.record_agy("agy-2", &cwd, None, 20).unwrap();
    let log = Log::new();
    log.push(&Entry::Prompt {
        id: "u1".into(),
        text: "hello".into(),
        images: 0,
    });
    logs.insert("agy-1", log);
    state.save_agy_log("agy-1").unwrap();
    let (copy, overview) = state.remove_agy("agy-1").unwrap();
    let copy = copy.expect("its copy");
    assert!(copy.is_file(), "the shell moves it: {}", copy.display());
    assert!(copy.starts_with(tmp.path().join("Hive")));
    let listed: Vec<String> = overview
        .tiles
        .iter()
        .flat_map(|t| t.sessions.iter().map(|s| s.id.clone()))
        .collect();
    assert!(!listed.contains(&"agy-1".to_owned()), "{listed:?}");
    assert!(listed.contains(&"agy-2".to_owned()), "{listed:?}");
    assert!(logs.get("agy-1").is_none());
    // After a restart it is still gone; one with no copy hands back none; an unlisted id is refused.
    let mut state = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    );
    assert!(state.open_session("agy-1").is_err());
    let (copy, _) = state.remove_agy("agy-2").unwrap();
    assert!(copy.is_none());
    assert!(state.remove_agy("agy-1").is_err());
}
