//! Phase 7b.52: a message a session left is shown at its place in the chat, found by its time, and
//! the messages are the state's own file, kept across a restart.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::settings::RIGHT_PANEL_WIDTHS;
use hive_core::state::{State, Window};
use serde_json::json;

fn line(kind: &str, uuid: &str, parent: Option<&str>, time: &str, content: &str) -> String {
    let message = if kind == "user" {
        json!({"role": "user", "content": content})
    } else {
        json!({"id": format!("m-{uuid}"), "model": "claude-opus-5-5", "role": "assistant",
               "content": [{"type": "text", "text": content}]})
    };
    format!(
        "{}\n",
        json!({"type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
               "timestamp": time, "cwd": "E:/p", "version": "2.1.356", "sessionId": "s1",
               "message": message})
    )
}

#[test]
fn a_messages_time_finds_the_last_row_written_by_then() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("claude/projects/E--p");
    fs::create_dir_all(&project).unwrap();
    let text = line("user", "p1", None, "2026-12-26T10:00:00.000Z", "Go.")
        + &line(
            "assistant",
            "a1",
            Some("p1"),
            "2026-12-26T10:01:00.000Z",
            "On it.",
        )
        + &line(
            "assistant",
            "a2",
            Some("a1"),
            "2026-12-26T12:00:00.000Z",
            "Done.",
        );
    fs::write(project.join("s1.jsonl"), text).unwrap();
    let root = ClaudeRoot::at(dir.path().join("claude"));
    let window = Window::new(State::open(root, &dir.path().join("hive")));
    window.open_session("s1").unwrap();
    let ten = 1_798_279_200_000; // 2026-12-26T10:00:00Z
    let at = |ms: u64| window.locate_time("s1", ms).unwrap().map(|p| p.item);
    assert_eq!(at(ten - 1), None);
    let first = at(ten).unwrap();
    let working = at(ten + 30 * 60_000).unwrap();
    let last = at(ten + 3 * 3_600_000).unwrap();
    assert!(first.contains("p1"), "{first}");
    assert!(working != first && working != last, "{working} {last}");
}

#[test]
fn the_right_panels_width_is_kept_across_a_restart_and_refused_outside_its_range() {
    let dir = tempfile::tempdir().unwrap();
    let open = || {
        State::open(
            ClaudeRoot::at(dir.path().join("claude")),
            &dir.path().join("hive"),
        )
    };
    let mut state = open();
    assert_eq!(state.settings().right_panel_width, None);
    state.set_right_panel_width(Some(500)).unwrap();
    for px in [RIGHT_PANEL_WIDTHS.start() - 1, RIGHT_PANEL_WIDTHS.end() + 1] {
        assert!(state.set_right_panel_width(Some(px)).is_err(), "{px}");
    }
    drop(state);
    let mut again = open();
    assert_eq!(again.settings().right_panel_width, Some(500));
    again.set_right_panel_width(None).unwrap();
    assert_eq!(again.settings().right_panel_width, None);
}
