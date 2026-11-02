//! Phase 7b.17: what the CLAUDE.md pane's Optimize button asks, as a setting (item 165).

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::settings::OPTIMIZE_PROMPT_MAX;
use hive_core::state::{State, Window, read_history};
use serde_json::{Value, json};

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

#[test]
fn rv4_the_limit_counts_characters_as_the_box_does() {
    let tmp = root();
    let mut state = open(&tmp);
    let wide = "\u{5B57}".repeat(OPTIMIZE_PROMPT_MAX);
    assert!(state.set_optimize_prompt(Some(wide.clone())).is_ok());
    assert!(state.set_optimize_prompt(Some(wide + "x")).is_err());
}

fn base(kind: &str, uuid: &str, parent: Option<&str>) -> Value {
    json!({"type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
           "timestamp": "2026-11-02T10:00:00.000Z", "cwd": "E:/p", "sessionId": "s1"})
}

fn with(mut v: Value, more: Value) -> Value {
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

/// A session holding one review's report, whose input is a long way past its preview.
fn reviewed(tmp: &tempfile::TempDir) -> Window {
    let project = tmp.path().join("claude/projects/E--p");
    fs::create_dir_all(&project).unwrap();
    let finding = json!({"file": "src/deep.rs", "line": 3, "short_summary": "Quincunx in the head",
        "summary": "Quincunx in the summary", "failure_scenario": "Zephyr in the scenario",
        "category": "correctness"});
    let input =
        json!({"level": "high", "padding": "inputonly ".repeat(2000), "findings": [finding]});
    let lines = [
        with(
            base("user", "p1", None),
            json!({"message": {"role": "user", "content": "review it"}}),
        ),
        with(
            base("assistant", "a1", Some("p1")),
            json!({"message": {"id": "m1", "role": "assistant", "content": [
                {"type": "tool_use", "id": "t1", "name": "ReportFindings", "input": input}]}}),
        ),
        with(
            base("user", "r1", Some("a1")),
            json!({"message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1",
                       "content": "1 findings reported."}]},
                   "sourceToolAssistantUUID": "a1",
                   "toolUseResult": {"count": 1, "level": "high", "findings": [finding]}}),
        ),
    ];
    let text: Vec<String> = lines.iter().map(Value::to_string).collect();
    fs::write(project.join("s1.jsonl"), text.join("\n") + "\n").unwrap();
    let window = Window::new(open(tmp));
    let (_, shared) = window.open_session("s1").unwrap();
    read_history(&shared).unwrap();
    window
}

#[test]
fn rv7_a_search_finds_what_a_reports_row_shows_and_not_the_json_it_hides() {
    let tmp = root();
    let window = reviewed(&tmp);
    for shown in ["quincunx", "zephyr", "src/deep.rs"] {
        assert!(
            !window.search("s1", shown).unwrap().hits.is_empty(),
            "{shown}"
        );
    }
    assert!(window.search("s1", "inputonly").unwrap().hits.is_empty());
}
