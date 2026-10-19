//! Regression tests for the Phase 5a re-review (core); each names the finding it pins.

use std::fs;
use std::path::Path;

use hive_core::render::{ItemBody, ReplyBlock, ToolCall};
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

/// A reply calling `name` as `t<n>`, and, when `structured` is given, its result `r<n>`.
fn call(n: u32, parent: &str, name: &str, input: Value, structured: Option<Value>) -> String {
    let a = format!("a{n}");
    let mut reply = envelope("assistant", &a, Some(parent));
    reply["message"] = json!({"id": format!("m{n}"), "role": "assistant", "model": "claude-opus-5-5",
        "content": [{"type": "tool_use", "id": format!("t{n}"), "name": name, "input": input}]});
    let Some(structured) = structured else {
        return line(reply);
    };
    let mut result = envelope("user", &format!("r{n}"), Some(&a));
    result["message"] = json!({"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": format!("t{n}"), "content": "launched"}]});
    result["sourceToolAssistantUUID"] = json!(a);
    result["toolUseResult"] = structured;
    line(reply) + &line(result)
}

/// The notice the CLI writes when a background task ends.
fn notification(uuid: &str, parent: &str, tool: &str, status: &str) -> String {
    prompt(
        uuid,
        Some(parent),
        &format!(
            "<task-notification>\n<task-id>x</task-id>\n<tool-use-id>{tool}</tool-use-id>\n<status>{status}</status>\n<summary>Task {status}</summary>\n</task-notification>"
        ),
    )
}

fn open_text(dir: &Path, text: &str) -> OpenTranscript {
    let path = dir.join("s.jsonl");
    fs::write(&path, text).unwrap();
    OpenTranscript::open(&path).unwrap()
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

/// Each job's state, from its row and from the facts, which must agree.
fn states(open: &OpenTranscript) -> Vec<(String, String)> {
    let rows: Vec<(String, String)> = calls(open)
        .into_iter()
        .filter_map(|c| Some((c.id, c.job_state?)))
        .collect();
    let mut facts: Vec<(String, String)> = open
        .model()
        .facts()
        .jobs
        .into_iter()
        .map(|j| (j.id, j.state))
        .collect();
    facts.reverse();
    assert_eq!(rows, facts, "the rows and the facts disagree");
    rows
}

/// RR1: the CLI launches a subagent asynchronously without `run_in_background` (2.1.296: its
/// result says `isAsync: true`, `status: async_launched`); that job is started, not done.
/// RR2: a background task's notification ends it, by its `<tool-use-id>` and `<status>`, the
/// newest notification winning; whatever order the lines are read in.
/// RR3: a job with no result is `started` in its row and in the facts alike.
#[test]
fn rr1_rr2_rr3_a_job_is_started_until_its_notification_says_how_it_ended() {
    let tmp = tempfile::tempdir().unwrap();
    let launched = || Some(json!({"isAsync": true, "status": "async_launched", "agentId": "x"}));
    let shell = || Some(json!({"stdout": "", "backgroundTaskId": "b1"}));
    let text = prompt("p", None, "go")
        + &call(
            1,
            "p",
            "Agent",
            json!({"description": "a", "subagent_type": "Explore"}),
            launched(),
        )
        + &call(
            2,
            "r1",
            "Agent",
            json!({"description": "b", "subagent_type": "Explore"}),
            launched(),
        )
        + &call(
            3,
            "r2",
            "Bash",
            json!({"command": "sleep 99", "run_in_background": true}),
            shell(),
        )
        + &call(
            4,
            "r3",
            "Bash",
            json!({"command": "watch", "run_in_background": true}),
            shell(),
        )
        + &call(
            5,
            "r4",
            "Agent",
            json!({"description": "c", "subagent_type": "Explore"}),
            None,
        )
        + &call(
            6,
            "a5",
            "Agent",
            json!({"description": "d", "subagent_type": "Plan"}),
            Some(json!({"status": "completed"})),
        )
        + &notification("n1", "r6", "t2", "completed")
        + &notification("n2", "n1", "t3", "failed")
        + &notification("n3", "n2", "t4", "completed")
        + &notification("n4", "n3", "t4", "killed")
        // A later copy of n2 (history the CLI wrote again): the first copy wins, and a read
        // that meets the later copy first must let it go.
        + &notification("n2", "n4", "t3", "failed");
    let expected = [
        ("t1", "started"),
        ("t2", "done"),
        ("t3", "failed"),
        ("t4", "stopped"),
        ("t5", "started"),
        ("t6", "done"),
    ]
    .map(|(a, b)| (a.to_owned(), b.to_owned()));
    let whole = open_text(tmp.path(), &text);
    assert_eq!(states(&whole), expected);

    // Newest first in small chunks: notifications are read before the calls they end.
    let path = tmp.path().join("s.jsonl");
    let mut pieces = OpenTranscript::open_with(&path, 256, 1, 1).unwrap();
    while !pieces.history_done() {
        pieces.read_history().unwrap();
    }
    assert_eq!(states(&pieces), expected);
    assert_eq!(pieces.model().items(), whole.model().items());
}

/// RR1 on the CLI's own recording: p16's subagent was launched asynchronously and its
/// notification says it completed. A rule pin, not a regression test: the code before the fix
/// also said done, by calling the launch itself done.
#[test]
fn rr1_the_recorded_async_subagent_ends_done() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/cli-2.1.296/transcripts/p16-subagent");
    let file = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .unwrap();
    let open = OpenTranscript::open(&file).unwrap();
    let jobs = open.model().facts().jobs;
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(
        (jobs[0].kind.as_str(), jobs[0].state.as_str()),
        ("agent", "done")
    );
}

/// RR2: a notification read after its call (the CLI appending it) changes the row the UI
/// already holds: the change list carries the reply again with its job ended.
#[test]
fn rr2_a_notification_read_later_updates_the_row() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("s.jsonl");
    let launched = Some(json!({"isAsync": true, "status": "async_launched"}));
    let start = prompt("p", None, "go")
        + &call(
            1,
            "p",
            "Agent",
            json!({"description": "a", "subagent_type": "Explore"}),
            launched,
        );
    fs::write(&path, &start).unwrap();
    let mut open = OpenTranscript::open(&path).unwrap();
    let mut ui: Vec<hive_core::render::Item> = open.model().items();
    fs::write(&path, start + &notification("n1", "r1", "t1", "failed")).unwrap();
    for change in open.read_growth().unwrap() {
        match change {
            hive_core::render::Change::Upsert { item } => {
                ui.retain(|i| i.id != item.id);
                ui.push(item);
            }
            hive_core::render::Change::Remove { id } => ui.retain(|i| i.id != id),
        }
    }
    ui.sort_by_key(|i| i.pos);
    assert_eq!(ui, open.model().items());
    let row = ui
        .iter()
        .find_map(|i| match &i.body {
            ItemBody::Reply(r) => r.blocks.iter().find_map(|b| match b {
                ReplyBlock::Tool(call) => call.job_state.clone(),
                _ => None,
            }),
            _ => None,
        })
        .unwrap();
    assert_eq!(row, "failed");
}

/// T1 (third round): a shell the CLI moves to the background when it runs past its timeout
/// (`backgroundTaskId`, `timedOutAfterMs`; the call has no `run_in_background`; 127 in the user's
/// data) is a side job: started until its notification ends it.
#[test]
fn t1_a_shell_backgrounded_on_its_timeout_is_a_side_job() {
    let tmp = tempfile::tempdir().unwrap();
    let timed_out =
        || Some(json!({"stdout": "", "backgroundTaskId": "b9", "timedOutAfterMs": 120000}));
    let text = prompt("p", None, "go")
        + &call(
            1,
            "p",
            "Bash",
            json!({"command": "cargo build"}),
            timed_out(),
        )
        + &call(
            2,
            "r1",
            "PowerShell",
            json!({"command": "npm test"}),
            timed_out(),
        )
        + &notification("n1", "r2", "t1", "completed");
    let open = open_text(tmp.path(), &text);
    let jobs: Vec<(String, Option<String>)> =
        calls(&open).into_iter().map(|c| (c.id, c.job)).collect();
    assert_eq!(
        jobs,
        [
            ("t1".into(), Some("shell".into())),
            ("t2".into(), Some("shell".into()))
        ]
    );
    assert_eq!(
        states(&open),
        [
            ("t1".into(), "done".into()),
            ("t2".into(), "started".into())
        ]
    );
}

/// T2 (third round): when the notification that ends a job is a later copy of an earlier line,
/// letting it go hands the job to the newest notification still there, not to the earlier copy;
/// a read newest first agrees with a read forward.
#[test]
fn t2_letting_a_copy_go_keeps_the_newest_notification() {
    let tmp = tempfile::tempdir().unwrap();
    let shell = || Some(json!({"stdout": "", "backgroundTaskId": "b1"}));
    let text = prompt("p", None, "go")
        + &call(
            4,
            "p",
            "Bash",
            json!({"command": "watch", "run_in_background": true}),
            shell(),
        )
        + &notification("n3", "r4", "t4", "completed")
        + &notification("n4", "n3", "t4", "killed")
        + &notification("n3", "n4", "t4", "completed");
    let whole = open_text(tmp.path(), &text);
    assert_eq!(states(&whole), [("t4".into(), "stopped".into())]);
    let path = tmp.path().join("s.jsonl");
    let mut pieces = OpenTranscript::open_with(&path, 256, 1, 1).unwrap();
    while !pieces.history_done() {
        pieces.read_history().unwrap();
    }
    assert_eq!(states(&pieces), [("t4".into(), "stopped".into())]);
    assert_eq!(pieces.model().items(), whole.model().items());
}
