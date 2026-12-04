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

/// Review of 32e00f5: the copy is moved before the session leaves the list, so a move that fails
/// leaves it listed, to remove again. `agy_copies` names it first, and changes nothing; the removal
/// lets go of the session's pin and hidden tab too.
#[test]
fn the_copy_is_named_before_anything_is_removed() {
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
    let overview = state.record_agy("agy-1", &cwd, None, 10).unwrap().unwrap();
    let key = overview
        .tiles
        .iter()
        .find(|t| t.sessions.iter().any(|s| s.id == "agy-1"))
        .unwrap()
        .key
        .clone();
    let log = Log::new();
    log.push(&Entry::Prompt {
        id: "u1".into(),
        text: "hello".into(),
        images: 0,
    });
    logs.insert("agy-1", log);
    state.save_agy_log("agy-1").unwrap();
    state.set_session_pins(&key, vec!["agy-1".into()]).unwrap();
    let copy = state
        .agy_copies(&["agy-1".into()])
        .unwrap()
        .pop()
        .expect("its copy");
    assert!(copy.is_file());
    assert!(state.agy_copies(&["not-listed".into()]).is_err());
    let again = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    );
    assert!(again.open_session("agy-1").is_ok(), "still listed");
    state.remove_agy("agy-1").unwrap();
    assert!(
        state
            .settings()
            .pinned_sessions
            .get(&key)
            .is_none_or(|p| p.is_empty()),
        "its pin went"
    );
}

/// 2026-12-04 (option A): a session's Antigravity agents, never tabs of their own, go with it:
/// `agy_agents_of` names them, `agy_copies` their copies; another session's agent, a Claude
/// agent, and one no longer listed are not named.
#[test]
fn a_sessions_antigravity_agents_are_named_with_their_copies() {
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
    for id in ["parent", "agent-1", "agent-2", "other-agent"] {
        state.record_agy(id, &cwd, None, 10).unwrap();
    }
    let log = Log::new();
    log.push(&Entry::Reply {
        id: "r1".into(),
        text: "ok".into(),
    });
    logs.insert("agent-1", log);
    state.save_agy_log("agent-1").unwrap();
    state.remember_agent("agent-1", "parent").unwrap();
    state.remember_agent("agent-2", "parent").unwrap();
    state.remember_agent("claude-agent", "parent").unwrap();
    state.remember_agent("other-agent", "someone-else").unwrap();
    let mut agents = state.agy_agents_of(&["parent".to_owned()]);
    agents.sort();
    assert_eq!(agents, ["agent-1", "agent-2"]);
    let copies = state.agy_copies(&agents).unwrap();
    assert_eq!(copies.len(), 1, "agent-2 keeps no copy: {copies:?}");
    assert!(copies[0].ends_with("agent-1.jsonl"));
    state.remove_agy("agent-2").unwrap();
    assert_eq!(state.agy_agents_of(&["parent".to_owned()]), ["agent-1"]);
}

/// Review of b91e3de, finding 1: with a newer Hive's list kept, a removal is refused before any
/// copy is named for the Recycle Bin, not after the copies moved.
#[test]
fn a_newer_hives_list_refuses_before_any_copy_moves() {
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
    let log = Log::new();
    log.push(&Entry::Reply {
        id: "r1".into(),
        text: "ok".into(),
    });
    logs.insert("agy-1", log);
    state.save_agy_log("agy-1").unwrap();
    let file = tmp.path().join("Hive/antigravity.json");
    let mut list: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    list["version"] = serde_json::json!(999);
    std::fs::write(&file, list.to_string()).unwrap();
    let state = State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    );
    assert!(state.agy_copies(&["agy-1".into()]).is_err());
}
