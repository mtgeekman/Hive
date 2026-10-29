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
    assert_eq!(SETTINGS_VERSION, 5);
    assert_eq!(r.file()["version"], 5);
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
