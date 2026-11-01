//! Phase 7b.7 in core: settings version 5, the right panel folded per project (items 39 and 40,
//! decided 2026-10-28: the whole pane and each section, kept per project across restarts).

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::settings::SETTINGS_VERSION;
use hive_core::state::State;
use serde_json::json;

struct Root {
    tmp: tempfile::TempDir,
}

impl Root {
    /// Two projects, at `E:\a` and `E:\b`.
    fn two() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        for (folder, cwd) in [("E--a", "E:\\a"), ("E--b", "E:\\b")] {
            let dir = tmp.path().join("claude").join("projects").join(folder);
            fs::create_dir_all(&dir).unwrap();
            let line = json!({"type": "user", "uuid": "u0", "parentUuid": null, "isSidechain": false,
                              "cwd": cwd, "timestamp": "2026-10-29T10:00:00.000Z",
                              "message": {"role": "user", "content": "hello"}});
            fs::write(dir.join("s1.jsonl"), format!("{line}\n")).unwrap();
        }
        Self { tmp }
    }

    fn open(&self) -> State {
        State::open(
            ClaudeRoot::at(self.tmp.path().join("claude")),
            &self.tmp.path().join("Hive"),
        )
    }

    fn file(&self) -> serde_json::Value {
        let path = self.tmp.path().join("Hive").join("settings.json");
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }
}

#[test]
fn what_each_project_folds_is_kept_across_a_restart() {
    let r = Root::two();
    let mut state = r.open();
    state.set_folded("E:\\a", "panel", true).unwrap();
    state.set_folded("E:\\a", "jobs", true).unwrap();
    let s = state.set_folded("E:\\b", "files", true).unwrap();
    assert_eq!(
        s.folded["E:\\a"].iter().collect::<Vec<_>>(),
        ["jobs", "panel"]
    );
    assert_eq!(r.file()["version"], SETTINGS_VERSION);
    assert_eq!(r.file()["folded"]["E:\\b"], json!(["files"]));
    drop(state);
    let mut again = r.open();
    assert_eq!(again.settings().folded, s.folded);
    // Unfolding the last part leaves the project out of the file.
    let s = again.set_folded("E:\\b", "files", false).unwrap();
    assert!(!s.folded.contains_key("E:\\b"));
    assert_eq!(r.file()["folded"].get("E:\\b"), None);
}

#[test]
fn only_a_project_and_a_part_the_panel_has_fold() {
    let r = Root::two();
    let mut state = r.open();
    assert!(state.set_folded("E:\\nowhere", "panel", true).is_err());
    // A section of the Commands dialog folds the same way (item 145); no name, or one a section
    // could not have, does not.
    let s = state.set_folded("E:\\a", "commands:Build", true).unwrap();
    assert!(s.folded["E:\\a"].contains("commands:Build"));
    let s = state.set_folded("E:\\a", "commands:Build", false).unwrap();
    assert!(!s.folded.contains_key("E:\\a"));
    assert!(state.set_folded("E:\\a", "commands:", true).is_err());
    let long = format!("commands:{}", "s".repeat(501));
    assert!(state.set_folded("E:\\a", &long, true).is_err());
    // A name by hand in notes.json, which the dialog's form would refuse, still folds (review 9).
    let hand = "commands:a name by hand, past forty characters and with\ta tab";
    state.set_folded("E:\\a", hand, true).unwrap();
    state.set_folded("E:\\a", hand, false).unwrap();
    let refused = state.set_folded("E:\\a", "sidebar", true).unwrap_err();
    assert!(refused.contains("sidebar"), "{refused}");
    assert!(state.settings().folded.is_empty());
}

// The tool calls section's newest calls (item 41): the facts carry the ten newest, newest first.

fn transcript_line(
    kind: &str,
    uuid: &str,
    parent: Option<&str>,
    fields: serde_json::Value,
) -> String {
    let mut line = json!({
        "type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
        "timestamp": "2026-10-29T10:00:00.000Z", "cwd": "E:/p", "version": "2.1.311",
        "sessionId": "s"
    });
    for (k, v) in fields.as_object().unwrap() {
        line[k] = v.clone();
    }
    format!("{line}\n")
}

#[test]
fn the_facts_carry_the_ten_newest_calls_newest_first() {
    use hive_core::render::RECENT_CALLS;
    use hive_core::transcript::open::OpenTranscript;

    let mut text = transcript_line(
        "user",
        "p0",
        None,
        json!({"message": {"role": "user", "content": "go"}}),
    );
    let mut parent = "p0".to_owned();
    // Twelve replies of one call each, every result read; the last one failed.
    for n in 1..=12 {
        let (a, r) = (format!("a{n}"), format!("r{n}"));
        text += &transcript_line(
            "assistant",
            &a,
            Some(&parent),
            json!({"message": {"id": format!("m{n}"), "model": "claude-opus-5-5", "role": "assistant",
                   "content": [{"type": "tool_use", "id": format!("t{n}"), "name": "Bash",
                                "input": {"command": format!("echo {n}")}}]}}),
        );
        text += &transcript_line(
            "user",
            &r,
            Some(&a),
            json!({"message": {"role": "user", "content": [{"type": "tool_result",
                   "tool_use_id": format!("t{n}"), "content": format!("{n}"), "is_error": n == 12}]}}),
        );
        parent = r;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    fs::write(&path, text).unwrap();
    let open = OpenTranscript::open(&path).unwrap();
    let facts = open.model().facts();
    let ids: Vec<&str> = facts.calls.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(RECENT_CALLS, 10);
    assert_eq!(
        ids,
        [
            "t12", "t11", "t10", "t9", "t8", "t7", "t6", "t5", "t4", "t3"
        ]
    );
    assert!(facts.calls[0].failed && !facts.calls[1].failed);
    // The same records the table lists for those calls.
    let all = open.model().calls();
    assert_eq!(all.len(), 12);
    assert_eq!(facts.calls[0], all[11]);
}

// The messages the composer's Up, List and Down step through (item 45): the user's prompts, not
// a slash command (the user's choice) nor a question's answer.

#[test]
fn the_users_messages_are_the_prompts_without_slash_commands_or_answers() {
    use hive_core::transcript::open::OpenTranscript;

    let mut text = transcript_line(
        "user",
        "p1",
        None,
        json!({"message": {"role": "user", "content": "First message\nwith more"}}),
    );
    text += &transcript_line(
        "assistant",
        "a1",
        Some("p1"),
        json!({"message": {"id": "m1", "model": "claude-opus-5-5", "role": "assistant",
               "content": [{"type": "tool_use", "id": "q1", "name": "AskUserQuestion",
                            "input": {"questions": [{"question": "Which?", "header": "Pick",
                                       "options": [{"label": "A", "description": ""}], "multiSelect": false}]}}]}}),
    );
    text += &transcript_line(
        "user",
        "r1",
        Some("a1"),
        json!({"message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "q1",
               "content": "User has answered your questions: \"Which?\"=\"A\""}]}}),
    );
    text += &transcript_line(
        "user",
        "c1",
        Some("r1"),
        json!({"message": {"role": "user", "content": "<command-name>/effort</command-name>\n<command-message>effort</command-message>\n<command-args>low</command-args>"}}),
    );
    text += &transcript_line(
        "user",
        "p2",
        Some("c1"),
        json!({"message": {"role": "user", "content": "Second"}}),
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    fs::write(&path, text).unwrap();
    let open = OpenTranscript::open(&path).unwrap();
    let messages = open.model().user_messages();
    let shown: Vec<(&str, &str)> = messages
        .iter()
        .map(|m| (m.item.as_str(), m.line.as_str()))
        .collect();
    assert_eq!(shown, [("line:p1", "First message"), ("line:p2", "Second")]);
    assert!(messages[0].pos < messages[1].pos);
}
