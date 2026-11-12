//! Phase 7b.27 in core, item 264 (the spec's decision of 2026-11-11, option b): an agent card's
//! Always allow is kept per session across a restart, as a site card's is, and taken back. The
//! card, the calls and the owner's runs are tested in the engine's own tests
//! (`engine::phase7b27_tests`, `engine::owner::agent_tests`).

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::settings::SETTINGS_VERSION;
use hive_core::state::State;

fn open(tmp: &tempfile::TempDir) -> State {
    State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    )
}

fn root() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
    fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    tmp
}

#[test]
fn a_sessions_always_allow_for_agents_is_kept_across_a_restart_and_taken_back() {
    let tmp = root();
    let mut state = open(&tmp);
    assert!(state.settings().agent_sessions.is_empty());
    state.set_agent_session("s1", true).unwrap();
    state.set_agent_session("s2", true).unwrap();
    drop(state);
    let mut state = open(&tmp);
    let kept: Vec<String> = state.settings().agent_sessions.into_iter().collect();
    assert_eq!(kept, ["s1", "s2"]);
    state.set_agent_session("s1", false).unwrap();
    drop(state);
    let kept: Vec<String> = open(&tmp).settings().agent_sessions.into_iter().collect();
    assert_eq!(kept, ["s2"]);
    let file = fs::read_to_string(tmp.path().join("Hive").join("settings.json")).unwrap();
    assert!(file.contains("\"agentSessions\""), "{file}");
    assert_eq!(SETTINGS_VERSION, 21);
}
