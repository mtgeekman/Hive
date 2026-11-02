//! Phase 7b.17: what the CLAUDE.md pane's Optimize button asks, as a setting (item 165).

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::settings::OPTIMIZE_PROMPT_MAX;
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
fn the_prompt_starts_as_the_default_and_is_kept_across_a_restart() {
    let tmp = root();
    let mut state = open(&tmp);
    assert_eq!(state.settings().optimize_prompt, None);
    state
        .set_optimize_prompt(Some("Make it shorter".into()))
        .unwrap();
    drop(state);
    assert_eq!(
        open(&tmp).settings().optimize_prompt.as_deref(),
        Some("Make it shorter")
    );
}

#[test]
fn a_blank_prompt_goes_back_to_the_default() {
    let tmp = root();
    let mut state = open(&tmp);
    state.set_optimize_prompt(Some("Mine".into())).unwrap();
    assert_eq!(
        state
            .set_optimize_prompt(Some("  \n ".into()))
            .unwrap()
            .optimize_prompt,
        None
    );
    state.set_optimize_prompt(Some("Mine".into())).unwrap();
    assert_eq!(
        state.set_optimize_prompt(None).unwrap().optimize_prompt,
        None
    );
}

#[test]
fn a_prompt_past_the_limit_is_refused_and_the_last_one_stays() {
    let tmp = root();
    let mut state = open(&tmp);
    state.set_optimize_prompt(Some("Mine".into())).unwrap();
    let longest = "x".repeat(OPTIMIZE_PROMPT_MAX);
    assert!(state.set_optimize_prompt(Some(longest.clone())).is_ok());
    state.set_optimize_prompt(Some("Mine".into())).unwrap();
    let too_long = state.set_optimize_prompt(Some(longest + "x"));
    assert!(too_long.unwrap_err().contains("longer"));
    assert_eq!(state.settings().optimize_prompt.as_deref(), Some("Mine"));
}
