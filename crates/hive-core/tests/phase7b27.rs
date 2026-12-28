//! Phase 7b.27 in core, item 264 (the spec's decision of 2026-11-11, option b): an agent card's
//! Always allow is kept per session across a restart, as a site card's is, and taken back. The
//! card, the calls and the owner's runs are tested in the engine's own tests
//! (`engine::phase7b27_tests`, `engine::owner::agent_tests`).

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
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
    // Version 21 brought agent_sessions; 7b.28's item 266 moved the schema to 22, which
    // tests/phase7b28 checks.
}

/// The user's report, 2026-11-11: auto mode's safety check does not run on a local server, so
/// every action it would check was denied. A session placed on one never starts in auto, whether
/// the picker, the Settings default or the transcript's last mode asked for it; a Claude session
/// keeps it.
#[test]
fn a_local_session_never_starts_in_auto_mode() {
    use hive_core::engine::{Start, Target};
    use hive_core::local::LocalServer;
    let tmp = root();
    let mut state = open(&tmp);
    state
        .save_local_server(LocalServer {
            id: "qwen".into(),
            name: "Qwen".into(),
            url: "http://localhost:8080".into(),
            model: "qwen3-coder".into(),
            context: 65_536,
            sessions: None,
        })
        .unwrap();
    let window = hive_core::state::Window::new(state);
    let target = |local: Option<&str>, mode: &str| Target {
        session: "n1".into(),
        cwd: "E:/p".into(),
        start: Start::New,
        model: None,
        effort: None,
        mode: Some(mode.into()),
        resume_unknown: false,
        project: None,
        local: local.map(str::to_owned),
        local_env: Default::default(),
        tools: None,
        agent_of: None,
        chat: false,
        recorded_model: None,
        engine: None,
    };
    let none = |_: &str| -> std::io::Result<Option<String>> { Ok(None) };
    let placed = window
        .place_local(target(Some("qwen"), "auto"), none)
        .unwrap();
    assert_eq!(placed.mode, None, "the CLI's default mode instead");
    let plan = window
        .place_local(target(Some("qwen"), "plan"), none)
        .unwrap();
    assert_eq!(plan.mode.as_deref(), Some("plan"), "any other mode stands");
    let claude = window.place_local(target(None, "auto"), none).unwrap();
    assert_eq!(
        claude.mode.as_deref(),
        Some("auto"),
        "a Claude session keeps auto"
    );
}
