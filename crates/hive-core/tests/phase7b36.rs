//! Phase 7b.36 in core: a project holding only sessions that agent tools started is not shown
//! (the user's report and choice of 2026-11-25: an agent run in a subfolder made that folder a
//! project of its own). Its agents are reached from the parent session's Active agents pane.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::state::State;
use serde_json::json;

fn transcript(tmp: &tempfile::TempDir, folder: &str, cwd: &str, session: &str) {
    let line = json!({"type": "user", "uuid": format!("p-{session}"), "parentUuid": null,
        "isSidechain": false, "cwd": cwd, "timestamp": "2026-11-25T10:00:00.000Z",
        "message": {"role": "user", "content": format!("hi from {session}")}});
    let dir = tmp.path().join("claude").join("projects").join(folder);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(format!("{session}.jsonl")), format!("{line}\n")).unwrap();
}

fn open(tmp: &tempfile::TempDir) -> State {
    State::open_with(
        ClaudeRoot::at(tmp.path().join("claude")),
        None,
        &tmp.path().join("Hive"),
    )
}

fn names(state: &State) -> Vec<String> {
    let mut names: Vec<String> = state
        .overview()
        .tiles
        .iter()
        .map(|t| t.name.clone())
        .collect();
    names.sort();
    names
}

#[test]
fn a_project_of_agents_alone_is_not_shown_and_one_of_the_users_is() {
    let tmp = tempfile::tempdir().unwrap();
    transcript(&tmp, "E--work", "E:/work", "parent");
    transcript(&tmp, "E--work-game", "E:/work/game", "agent-1");
    let mut state = open(&tmp);
    assert_eq!(
        names(&state),
        ["game", "work"],
        "before Hive knows it is an agent"
    );
    state.remember_agent("agent-1", "parent").unwrap();
    assert_eq!(names(&state), ["work"]);
    drop(state);
    // Across a restart too: the record is kept.
    let state = open(&tmp);
    assert_eq!(names(&state), ["work"]);
    drop(state);
    // A session of the user's own there: the project shows, the agent's tab left out as before.
    transcript(&tmp, "E--work-game", "E:/work/game", "mine");
    let state = open(&tmp);
    assert_eq!(names(&state), ["game", "work"]);
    let game = state
        .overview()
        .tiles
        .into_iter()
        .find(|t| t.name == "game")
        .unwrap();
    assert_eq!(game.sessions.len(), 2);
}

/// 7b.36 review finding 2: a project of agents alone that holds a project of the user's (placed
/// inside it) still shows, or the user's project, drawn only inside its parent, would vanish too.
#[test]
fn a_project_of_agents_holding_a_project_of_the_users_still_shows() {
    let tmp = tempfile::tempdir().unwrap();
    transcript(&tmp, "E--work", "E:/work", "parent");
    transcript(&tmp, "E--work-game", "E:/work/game", "agent-1");
    transcript(&tmp, "E--work-game-assets", "E:/work/game/assets", "mine");
    let mut state = open(&tmp);
    let key = |state: &State, name: &str| {
        state
            .overview()
            .tiles
            .into_iter()
            .find(|t| t.name == name)
            .unwrap()
            .key
    };
    let (game, assets) = (key(&state, "game"), key(&state, "assets"));
    state.set_parent(&assets, Some(&game)).unwrap();
    state.remember_agent("agent-1", "parent").unwrap();
    assert_eq!(names(&state), ["assets", "game", "work"]);
}
