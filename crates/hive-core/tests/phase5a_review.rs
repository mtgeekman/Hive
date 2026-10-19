//! Regression tests for the Phase 5a code review (core); each names the finding it pins.

use std::fs;

use hive_core::render::{ItemBody, ReplyBlock, SideJob, ToolCall};
use hive_core::transcript::open::OpenTranscript;
use serde_json::{Value, json};

fn line(value: Value) -> String {
    serde_json::to_string(&value).unwrap() + "\n"
}

fn envelope(kind: &str, uuid: &str, parent: Option<&str>) -> Value {
    json!({"type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
           "timestamp": "2026-10-19T10:00:00.000Z", "sessionId": "s"})
}

fn prompt(uuid: &str, parent: Option<&str>, text: &str) -> String {
    let mut p = envelope("user", uuid, parent);
    p["message"] = json!({"role": "user", "content": text});
    line(p)
}

/// A reply calling `name` with `input` as `t<n>`, and its result `r<n>`, the result's structured
/// copy being `structured`.
fn call(n: u32, parent: &str, name: &str, input: Value, structured: Value) -> String {
    let a = format!("a{n}");
    let mut reply = envelope("assistant", &a, Some(parent));
    reply["message"] = json!({"id": format!("m{n}"), "role": "assistant", "model": "claude-opus-5-5",
        "content": [{"type": "tool_use", "id": format!("t{n}"), "name": name, "input": input}]});
    let mut result = envelope("user", &format!("r{n}"), Some(&a));
    result["message"] = json!({"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": format!("t{n}"), "content": "ok"}]});
    result["sourceToolAssistantUUID"] = json!(a);
    result["toolUseResult"] = structured;
    line(reply) + &line(result)
}

fn open(text: &str) -> (tempfile::TempDir, OpenTranscript) {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("s.jsonl");
    fs::write(&path, text).unwrap();
    let open = OpenTranscript::open(&path).unwrap();
    (tmp, open)
}

fn calls(open: &OpenTranscript) -> Vec<ToolCall> {
    open.model()
        .items()
        .into_iter()
        .flat_map(|i| match i.body {
            ItemBody::Reply(r) => r.blocks,
            _ => Vec::new(),
        })
        .filter_map(|b| match b {
            ReplyBlock::Tool(call) => Some(*call),
            _ => None,
        })
        .collect()
}

/// R1 and R8: a side job started in the background is started, not done, when its launch is
/// acknowledged; one that ran in the foreground is done when its result comes. Core says which
/// calls are side jobs, once, for the chat and the right panel alike.
#[test]
fn r1_r8_a_background_side_job_is_started_until_it_reports() {
    let text = prompt("p", None, "go")
        + &call(
            1,
            "p",
            "Bash",
            json!({"command": "cargo test --watch", "run_in_background": true}),
            json!({"stdout": "", "backgroundTaskId": "b1"}),
        )
        + &call(
            2,
            "r1",
            "Agent",
            json!({"description": "map callers", "subagent_type": "Explore", "run_in_background": true}),
            json!({"status": "async_launched", "isAsync": true}),
        )
        + &call(
            3,
            "r2",
            "Agent",
            json!({"description": "review it", "subagent_type": "code-review"}),
            json!({"status": "completed"}),
        )
        + &call(
            4,
            "r3",
            "Bash",
            json!({"command": "ls"}),
            json!({"stdout": "a"}),
        );
    let (_tmp, open) = open(&text);
    let jobs: Vec<(String, String)> = calls(&open)
        .into_iter()
        .map(|c| (c.id, c.job.unwrap_or_else(|| "none".into())))
        .collect();
    assert_eq!(
        jobs,
        [
            ("t1".into(), "shell".into()),
            ("t2".into(), "agent".into()),
            ("t3".into(), "agent".into()),
            ("t4".into(), "none".into()),
        ]
    );
    let states: Vec<(String, String)> = open
        .model()
        .facts()
        .jobs
        .into_iter()
        .map(|SideJob { id, state, .. }| (id, state))
        .collect();
    assert_eq!(
        states,
        [
            ("t3".into(), "done".into()),
            ("t2".into(), "started".into()),
            ("t1".into(), "started".into()),
        ]
    );
}

/// R6: only the CLI's own interrupt lines are notices. A prompt the user typed in that form
/// stays a prompt; the CLI's line with trailing whitespace is still a notice.
#[test]
fn r6_only_the_clis_interrupt_lines_are_notices() {
    let text = prompt("i1", None, "[Request interrupted by user]\n")
        + &prompt(
            "p1",
            Some("i1"),
            "[Request interrupted by user] why did this happen? [see log]",
        )
        + &prompt(
            "i2",
            Some("p1"),
            "[Request interrupted by user for tool use]",
        );
    let (_tmp, open) = open(&text);
    let kinds: Vec<String> = open
        .model()
        .items()
        .into_iter()
        .map(|item| match item.body {
            ItemBody::Notice(n) => format!("notice {}", n.subtype),
            ItemBody::Prompt(_) => "prompt".into(),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(kinds, ["notice interrupt", "prompt", "notice interrupt"]);
}
