//! Phase 7b.20 in core: the twentieth dogfooding batch.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::render::ToolDetail;
use hive_core::settings::{CHAT_WIDTHS, COMPACT_AT_DEFAULT, COMPACT_ATS, SETTINGS_VERSION};
use hive_core::state::{State, Window};
use serde_json::json;

struct Root {
    tmp: tempfile::TempDir,
}

impl Root {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
        fs::create_dir_all(tmp.path().join("Hive")).unwrap();
        Self { tmp }
    }

    fn open(&self) -> State {
        State::open(
            ClaudeRoot::at(self.tmp.path().join("claude")),
            &self.tmp.path().join("Hive"),
        )
    }

    fn file(&self, name: &str) -> std::path::PathBuf {
        self.tmp.path().join("Hive").join(name)
    }
}

/// Item 189.
#[test]
fn the_conversation_width_is_kept_across_starts_and_refused_outside_its_range() {
    let r = Root::new();
    let mut state = r.open();
    assert_eq!(state.settings().chat_width, None);
    // Both ends are widths it keeps: the column, and the pane's full width.
    for share in [*CHAT_WIDTHS.start(), *CHAT_WIDTHS.end(), 350] {
        assert_eq!(
            state.set_chat_width(Some(share)).unwrap().chat_width,
            Some(share)
        );
    }
    let file: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(r.file("settings.json")).unwrap()).unwrap();
    assert_eq!(file["version"], SETTINGS_VERSION);
    assert_eq!(file["chatWidth"], 350);
    let past = CHAT_WIDTHS.end() + 1;
    assert!(state.set_chat_width(Some(past)).is_err());
    assert_eq!(state.settings().chat_width, Some(350));
    drop(state);
    let mut again = r.open();
    assert_eq!(again.settings().chat_width, Some(350));
    assert_eq!(again.set_chat_width(None).unwrap().chat_width, None);
}

/// Item 189.
#[test]
fn a_settings_file_from_before_the_conversation_width_reads_with_the_column() {
    let r = Root::new();
    fs::write(r.file("settings.json"), r#"{"version": 13}"#).unwrap();
    let state = r.open();
    assert_eq!(state.settings().chat_width, None);
    assert_eq!(state.overview().layout_notice, None);
}

/// Item 192.
#[test]
fn the_compact_suggestion_is_off_until_set_and_kept_across_starts() {
    let r = Root::new();
    let mut state = r.open();
    assert_eq!(state.settings().compact_at, None, "off by default");
    assert!(COMPACT_ATS.contains(&COMPACT_AT_DEFAULT));
    for tokens in [*COMPACT_ATS.start(), *COMPACT_ATS.end(), COMPACT_AT_DEFAULT] {
        assert_eq!(
            state.set_compact_at(Some(tokens)).unwrap().compact_at,
            Some(tokens)
        );
    }
    for tokens in [COMPACT_ATS.start() - 1, COMPACT_ATS.end() + 1, 0] {
        assert!(state.set_compact_at(Some(tokens)).is_err(), "{tokens}");
    }
    assert_eq!(state.settings().compact_at, Some(COMPACT_AT_DEFAULT));
    let file: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(r.file("settings.json")).unwrap()).unwrap();
    assert_eq!(file["compactAt"], COMPACT_AT_DEFAULT);
    drop(state);
    let mut again = r.open();
    assert_eq!(again.settings().compact_at, Some(COMPACT_AT_DEFAULT));
    assert_eq!(again.set_compact_at(None).unwrap().compact_at, None);
}

/// Item 192.
#[test]
fn a_settings_file_from_before_the_compact_suggestion_reads_with_it_off() {
    let r = Root::new();
    fs::write(
        r.file("settings.json"),
        r#"{"version": 14, "chatWidth": 500}"#,
    )
    .unwrap();
    let state = r.open();
    assert_eq!(state.settings().compact_at, None);
    assert_eq!(state.settings().chat_width, Some(500));
    assert_eq!(state.overview().layout_notice, None);
}

/// Item 196: a session with three Skill calls. `s1` forked and its fork called ReportFindings;
/// `s2` forked and its fork gave the findings as a JSON block in its last reply, as 28 of the
/// user's 34 forked reviews did; `s3` ran in the session.
fn reviews(dir: &std::path::Path) -> Window {
    let line = |v: serde_json::Value| serde_json::to_string(&v).unwrap();
    let base = |kind: &str, uuid: &str, parent: Option<&str>| {
        json!({"type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
               "timestamp": "2026-11-04T10:00:00.000Z", "cwd": "E:/p", "sessionId": "s1"})
    };
    let with = |mut v: serde_json::Value, more: serde_json::Value| {
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let reply = |uuid: &str, parent: &str, content: serde_json::Value| {
        with(
            base("assistant", uuid, Some(parent)),
            json!({"message": {"id": format!("m-{uuid}"), "role": "assistant", "content": content}}),
        )
    };
    let result = |uuid: &str, parent: &str, id: &str, text: &str, more: serde_json::Value| {
        with(
            with(
                base("user", uuid, Some(parent)),
                json!({"message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": text}]},
                       "sourceToolAssistantUUID": parent}),
            ),
            more,
        )
    };
    let skill = |id: &str| json!([{"type": "tool_use", "id": id, "name": "Skill", "input": {"skill": "code-review"}}]);
    let forked = |agent: &str| {
        json!({"toolUseResult": {"success": true, "commandName": "code-review",
        "status": "forked", "agentId": agent, "result": "Reviewed."}})
    };
    let session = [
        with(
            base("user", "p1", None),
            json!({"message": {"role": "user", "content": "review"}}),
        ),
        reply("a1", "p1", skill("s1")),
        result(
            "r1",
            "a1",
            "s1",
            "Skill \"code-review\" completed (forked execution).",
            forked("ag1"),
        ),
        reply("a2", "r1", skill("s2")),
        result(
            "r2",
            "a2",
            "s2",
            "Skill \"code-review\" completed (forked execution).",
            forked("ag2"),
        ),
        reply("a3", "r2", skill("s3")),
        result("r3", "a3", "s3", "Launching skill: code-review", json!({})),
        // A fork whose transcript is not there (the review's finding 1).
        reply("a4", "r3", skill("s4")),
        result(
            "r4",
            "a4",
            "s4",
            "Skill \"code-review\" completed (forked execution).",
            forked("gone"),
        ),
        // A fork that gave its findings, then a closing word (the review's finding 5).
        reply("a5", "r4", skill("s5")),
        result("r5", "a5", "s5", "Forked.", forked("ag3")),
        // A fork that listed candidates, then reported none (the re-review's finding 1).
        reply("a6", "r5", skill("s6")),
        result("r6", "a6", "s6", "Forked.", forked("ag4")),
    ];
    let project = dir.join("claude/projects/E--p");
    let agents = project.join("s1/subagents");
    fs::create_dir_all(&agents).unwrap();
    let text: Vec<String> = session.into_iter().map(line).collect();
    fs::write(project.join("s1.jsonl"), text.join("\n") + "\n").unwrap();
    let called = [
        with(
            base("user", "f1", None),
            json!({"message": {"role": "user", "content": "Review."}}),
        ),
        reply(
            "f2",
            "f1",
            json!([{"type": "tool_use", "id": "rf", "name": "ReportFindings", "input": {}}]),
        ),
        result(
            "f3",
            "f2",
            "rf",
            "Reported.",
            json!({"toolUseResult": {"level": "high",
            "findings": [{"file": "src/a.rs", "line": 3, "summary": "From the call."}]}}),
        ),
        reply(
            "f4",
            "f3",
            json!([{"type": "text", "text": "Done; see the report."}]),
        ),
    ];
    let text: Vec<String> = called.into_iter().map(line).collect();
    fs::write(agents.join("agent-ag1.jsonl"), text.join("\n") + "\n").unwrap();
    let block = "Two findings.\n\n```json\n[{\"file\": \"tests/t.py\", \"line\": 54, \"summary\": \"From the text.\", \"failure_scenario\": \"F\"}, {\"file\": \"src/app.py\", \"summary\": \"Second.\"}]\n```\n";
    let wrote = [
        with(
            base("user", "g1", None),
            json!({"message": {"role": "user", "content": "Review."}}),
        ),
        reply("g2", "g1", json!([{"type": "text", "text": block}])),
    ];
    let text: Vec<String> = wrote.into_iter().map(line).collect();
    fs::write(agents.join("agent-ag2.jsonl"), text.join("\n") + "\n").unwrap();
    let closed = [
        with(
            base("user", "h1", None),
            json!({"message": {"role": "user", "content": "Review."}}),
        ),
        reply("h2", "h1", json!([{"type": "text", "text": block}])),
        reply(
            "h3",
            "h2",
            json!([{"type": "text", "text": "Done. Findings above."}]),
        ),
    ];
    let text: Vec<String> = closed.into_iter().map(line).collect();
    fs::write(agents.join("agent-ag3.jsonl"), text.join("\n") + "\n").unwrap();
    let none = [
        with(
            base("user", "n1", None),
            json!({"message": {"role": "user", "content": "Review."}}),
        ),
        reply("n2", "n1", json!([{"type": "text", "text": block}])),
        reply(
            "n3",
            "n2",
            json!([{"type": "text", "text": "All refuted.\n\n```json\n[]\n```\n"}]),
        ),
    ];
    let text: Vec<String> = none.into_iter().map(line).collect();
    fs::write(agents.join("agent-ag4.jsonl"), text.join("\n") + "\n").unwrap();
    let window = Window::new(State::open(
        ClaudeRoot::at(dir.join("claude")),
        &dir.join("Hive"),
    ));
    window.open_session("s1").unwrap();
    window
}

fn summaries(detail: Option<ToolDetail>) -> (Option<String>, Vec<String>) {
    match detail {
        Some(ToolDetail::Findings {
            level, findings, ..
        }) => (
            level,
            findings.into_iter().filter_map(|f| f.summary).collect(),
        ),
        other => panic!("{other:?}"),
    }
}

/// Item 196.
#[test]
fn a_forked_reviews_findings_come_from_its_report_or_else_from_its_json() {
    let dir = tempfile::tempdir().unwrap();
    let window = reviews(dir.path());
    assert_eq!(
        summaries(window.skill_findings("s1", "s1").unwrap()),
        (Some("high".into()), vec!["From the call.".into()])
    );
    assert_eq!(
        summaries(window.skill_findings("s1", "s2").unwrap()),
        (None, vec!["From the text.".into(), "Second.".into()])
    );
    // In the session, a report is a row of the conversation already.
    assert_eq!(window.skill_findings("s1", "s3").unwrap(), None);
    assert!(window.skill_findings("s1", "nope").is_err());
    // 7b.20 review finding 1: a fork with no transcript has nothing to show, not an error under
    // its row; its sheet says why when the user opens it.
    assert_eq!(window.skill_findings("s1", "s4").unwrap(), None);
    assert!(window.open_skill("s1", "s4", None).is_err());
    // 7b.20 review finding 5: the block is found in an earlier reply than the fork's last.
    assert_eq!(
        summaries(window.skill_findings("s1", "s5").unwrap()),
        (None, vec!["From the text.".into(), "Second.".into()])
    );
    // 7b.20 re-review finding 1: a newest report of none is none, whatever came before it.
    assert_eq!(window.skill_findings("s1", "s6").unwrap(), None);
}
