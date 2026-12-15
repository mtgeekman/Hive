//! What a chat tool row and the right panel get from a transcript (Phase 5a): each call's
//! subject, the CLI's structured result (`toolUseResult`) read into a detail, the call's and the
//! result's times, the whole patch read back from disk, and the session's facts.

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::render::{
    ChangedFile, Item, ItemBody, PATCH_HEAD_LINES, ReplyBlock, SUBJECT_BYTES, SideJob, ToolCall,
    ToolDetail,
};
use hive_core::transcript::open::OpenTranscript;
use serde_json::{Value, json};

fn envelope(kind: &str, uuid: &str, parent: Option<&str>, second: u32, branch: &str) -> Value {
    json!({"type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
           "timestamp": format!("2026-10-19T10:00:{second:02}.000Z"), "sessionId": "s",
           "gitBranch": branch})
}

/// The lines of a transcript, built one call and its result at a time.
struct Lines {
    lines: Vec<Value>,
    second: u32,
    branch: &'static str,
}

impl Lines {
    fn next(&mut self, kind: &str, uuid: &str, parent: Option<&str>) -> Value {
        self.second += 1;
        envelope(kind, uuid, parent, self.second, self.branch)
    }

    fn prompt(&mut self, uuid: &str, parent: Option<&str>, text: &str) {
        let mut line = self.next("user", uuid, parent);
        line["message"] = json!({"role": "user", "content": text});
        self.lines.push(line);
    }

    fn reply(&mut self, uuid: &str, parent: &str, model: &str, content: Value, usage: Value) {
        let mut line = self.next("assistant", uuid, Some(parent));
        line["message"] = json!({"id": format!("m-{uuid}"), "role": "assistant", "model": model,
                                 "content": content, "usage": usage});
        self.lines.push(line);
    }

    /// A reply calling one tool, then its result; the result line is `r<n>`.
    fn call(
        &mut self,
        n: u32,
        parent: &str,
        name: &str,
        input: Value,
        result: Option<(Value, bool)>,
    ) {
        let a = format!("a{n}");
        let tool =
            json!([{"type": "tool_use", "id": format!("t{n}"), "name": name, "input": input}]);
        self.reply(
            &a,
            parent,
            "claude-opus-5-5",
            tool,
            json!({"input_tokens": 1}),
        );
        if let Some((structured, is_error)) = result {
            let mut line = self.next("user", &format!("r{n}"), Some(&a));
            line["message"] = json!({"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": format!("t{n}"), "content": "ok", "is_error": is_error}
            ]});
            line["sourceToolAssistantUUID"] = json!(a);
            line["toolUseResult"] = structured;
            self.lines.push(line);
        }
    }

    fn text(&self) -> String {
        self.lines
            .iter()
            .map(|l| serde_json::to_string(l).unwrap() + "\n")
            .collect()
    }
}

fn hunk(old_start: u32, lines: &[&str]) -> Value {
    let old = lines.iter().filter(|l| !l.starts_with('+')).count();
    let new = lines.iter().filter(|l| !l.starts_with('-')).count();
    json!({"oldStart": old_start, "oldLines": old, "newStart": old_start, "newLines": new,
           "lines": lines})
}

/// The first edit's patch: two hunks, 13 lines with their headers.
const FIRST: [&str; 7] = [
    " fn a() {",
    "-    one();",
    "+    two();",
    "+    three();",
    " }",
    " ",
    " fn b() {",
];
const SECOND: [&str; 4] = [" fn c() {", "-    four();", "+    five();", " }"];

fn session() -> String {
    let mut s = Lines {
        lines: Vec::new(),
        second: 0,
        branch: "main",
    };
    s.prompt("p1", None, "port the stash commands");
    s.call(
        1,
        "p1",
        "Read",
        json!({"file_path": "E:\\p\\a.rs", "offset": 1}),
        Some((
            json!({"type": "text", "file": {"filePath": "E:\\p\\a.rs", "content": "x", "numLines": 186, "startLine": 1, "totalLines": 400}}),
            false,
        )),
    );
    s.call(
        2,
        "r1",
        "Edit",
        json!({"file_path": "E:\\p\\a.rs", "old_string": "one", "new_string": "two"}),
        Some((
            json!({"filePath": "E:\\p\\a.rs", "originalFile": "the whole file", "structuredPatch": [hunk(10, &FIRST), hunk(40, &SECOND)]}),
            false,
        )),
    );
    let created: Vec<String> = (1..=12).map(|n| format!("line {n}")).collect();
    s.call(
        3,
        "r2",
        "Write",
        json!({"file_path": "E:\\p\\new.md", "content": created.join("\n")}),
        Some((
            json!({"type": "create", "filePath": "E:\\p\\new.md", "content": created.join("\n"), "structuredPatch": [], "originalFile": null}),
            false,
        )),
    );
    s.call(
        4,
        "r3",
        "Edit",
        json!({"file_path": "E:\\p\\a.rs", "old_string": "six", "new_string": "seven"}),
        Some((
            json!({"structuredPatch": [hunk(70, &["-six", "+seven"])]}),
            false,
        )),
    );
    s.call(
        5,
        "r4",
        "Grep",
        json!({"pattern": "fn main", "output_mode": "content"}),
        Some((
            json!({"mode": "content", "numFiles": 6, "filenames": [], "content": "m", "numLines": 23}),
            false,
        )),
    );
    s.call(
        6,
        "r5",
        "Glob",
        json!({"pattern": "**/*.rs"}),
        Some((
            json!({"filenames": ["a.rs"], "numFiles": 9, "truncated": false}),
            false,
        )),
    );
    s.call(
        7,
        "r6",
        "Agent",
        json!({"description": "map callers", "prompt": "find every caller", "subagent_type": "Explore"}),
        Some((json!({"status": "completed", "agentId": "x"}), false)),
    );
    s.call(
        8,
        "r7",
        "Bash",
        json!({"command": "cargo test --watch\nsecond line", "run_in_background": true}),
        None,
    );
    s.call(
        9,
        "a8",
        "Bash",
        json!({"command": "x".repeat(SUBJECT_BYTES + 100)}),
        Some((json!("Error: exit status 1"), true)),
    );
    s.call(
        10,
        "r9",
        "mcp__wiki__read_page",
        json!({"path": "a/b"}),
        None,
    );
    // An abandoned branch: its edit is not one of the session's changes.
    s.prompt("q1", Some("a10"), "try another way");
    s.call(
        11,
        "q1",
        "Edit",
        json!({"file_path": "E:\\p\\gone.rs"}),
        Some((json!({"structuredPatch": [hunk(1, &["-a", "+b"])]}), false)),
    );
    s.branch = "feature";
    s.prompt("q2", Some("a10"), "the edited prompt");
    s.reply(
        "a12",
        "q2",
        "claude-sonnet-5-5",
        json!([{"type": "text", "text": "done"}]),
        json!({"input_tokens": 7, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 60000, "output_tokens": 9}),
    );
    s.reply(
        "a13",
        "a12",
        "<synthetic>",
        json!([{"type": "text", "text": "No response requested."}]),
        json!({"input_tokens": 0}),
    );
    s.text()
}

fn write(dir: &Path, text: &str) -> PathBuf {
    let path = dir.join("s.jsonl");
    fs::write(&path, text).unwrap();
    path
}

fn calls(items: &[Item]) -> Vec<ToolCall> {
    items
        .iter()
        .filter(|i| !i.abandoned)
        .flat_map(|i| match &i.body {
            ItemBody::Reply(r) => r.blocks.clone(),
            _ => Vec::new(),
        })
        .filter_map(|b| match b {
            ReplyBlock::Tool(call) => Some(*call),
            _ => None,
        })
        .collect()
}

fn time(second: u32) -> Option<String> {
    Some(format!("2026-10-19T10:00:{second:02}.000Z"))
}

#[test]
fn tool_rows_carry_their_subject_detail_and_times() {
    let tmp = tempfile::tempdir().unwrap();
    let path = write(tmp.path(), &session());
    let open = OpenTranscript::open(&path).unwrap();
    let calls = calls(&open.model().items());
    let by = |id: &str| calls.iter().find(|c| c.id == id).unwrap().clone();
    let detail = |id: &str| by(id).result.and_then(|r| r.detail);

    let read = by("t1");
    assert_eq!(read.subject.as_deref(), Some("E:\\p\\a.rs"));
    assert_eq!(
        (read.time, read.result.as_ref().unwrap().time.clone()),
        (time(2), time(3))
    );
    assert_eq!(
        detail("t1"),
        Some(ToolDetail::Lines {
            lines: 186,
            total: Some(400)
        })
    );

    let full: Vec<String> = std::iter::once("@@ -10,5 +10,6 @@".to_owned())
        .chain(FIRST.iter().map(|l| l.to_string()))
        .chain(std::iter::once("@@ -40,3 +40,3 @@".to_owned()))
        .chain(SECOND.iter().map(|l| l.to_string()))
        .collect();
    assert_eq!(
        detail("t2"),
        Some(ToolDetail::Patch {
            added: 3,
            removed: 2,
            created: false,
            head: full[..PATCH_HEAD_LINES].to_vec(),
            more: (full.len() - PATCH_HEAD_LINES) as u32,
        })
    );
    assert_eq!(
        detail("t3"),
        Some(ToolDetail::Patch {
            added: 12,
            removed: 0,
            created: true,
            head: (1..=10).map(|n| format!("+line {n}")).collect(),
            more: 2,
        })
    );
    assert_eq!(
        detail("t5"),
        Some(ToolDetail::Matches {
            files: 6,
            lines: Some(23)
        })
    );
    assert_eq!(
        detail("t6"),
        Some(ToolDetail::Matches {
            files: 9,
            lines: None
        })
    );

    let agent = by("t7");
    assert_eq!(
        (agent.subject.as_deref(), agent.agent.as_deref()),
        (Some("map callers"), Some("Explore"))
    );
    assert_eq!(detail("t7"), None);

    let shell = by("t8");
    assert!(shell.background);
    assert_eq!(shell.subject.as_deref(), Some("cargo test --watch\u{2026}"));
    assert!(shell.result.is_none());

    let long = by("t9");
    let subject = long.subject.unwrap();
    assert_eq!(subject, format!("{}\u{2026}", "x".repeat(SUBJECT_BYTES)));
    let result = long.result.unwrap();
    assert!(result.is_error);
    assert_eq!(
        result.detail, None,
        "a result whose structured copy is a string"
    );

    assert_eq!(by("t10").subject, None, "a tool Hive does not summarize");
}

#[test]
fn a_patch_reads_back_whole() {
    let tmp = tempfile::tempdir().unwrap();
    let path = write(tmp.path(), &session());
    let open = OpenTranscript::open(&path).unwrap();
    let calls = calls(&open.model().items());
    let source = |id: &str| {
        calls
            .iter()
            .find(|c| c.id == id)
            .and_then(|c| c.result.as_ref())
            .unwrap()
            .text
            .source
    };
    let patch = open.patch(source("t2")).unwrap();
    assert_eq!(patch.len(), 2 + FIRST.len() + SECOND.len());
    assert_eq!(patch[0], "@@ -10,5 +10,6 @@");
    assert_eq!(patch.last().map(String::as_str), Some(" }"));
    let created = open.patch(source("t3")).unwrap();
    assert_eq!(created.len(), 12);
    assert_eq!(created[11], "+line 12");
    assert!(open.patch(source("t1")).is_err(), "a read carries no patch");
}

#[test]
fn facts_come_from_the_active_branch() {
    let tmp = tempfile::tempdir().unwrap();
    let path = write(tmp.path(), &session());
    let open = OpenTranscript::open(&path).unwrap();
    let facts = open.model().facts();
    assert_eq!(
        facts.model.as_deref(),
        Some("claude-sonnet-5-5"),
        "not the synthetic reply"
    );
    assert_eq!(facts.context, Some(60_007));
    assert_eq!(facts.branch.as_deref(), Some("feature"));
    assert_eq!(
        facts.files,
        [
            ChangedFile {
                path: "E:\\p\\a.rs".into(),
                added: 4,
                removed: 3,
                created: false
            },
            ChangedFile {
                path: "E:\\p\\new.md".into(),
                added: 12,
                removed: 0,
                created: true
            },
        ],
        "summed per file, the most recently changed first, the abandoned edit left out"
    );
    assert_eq!(
        facts.jobs,
        [
            SideJob {
                id: "t8".into(),
                kind: "shell".into(),
                name: "cargo test --watch\u{2026}".into(),
                detail: None,
                state: "started".into(),
                started: time(16),
                ended: None,
                task: None,
                forked: None,
                resumes: None,
                agent: None,
                model: None
            },
            SideJob {
                id: "t7".into(),
                kind: "agent".into(),
                name: "Explore".into(),
                detail: Some("map callers".into()),
                state: "done".into(),
                started: time(14),
                ended: time(15),
                task: None,
                forked: None,
                resumes: None,
                agent: Some("x".into()),
                model: None
            },
        ]
    );
    assert_eq!(
        facts.last_reply.as_deref(),
        Some("done"),
        "the model's newest text, not the CLI's synthetic reply after it"
    );
}

#[test]
fn reading_newest_first_gives_the_same_rows_and_facts() {
    let tmp = tempfile::tempdir().unwrap();
    let path = write(tmp.path(), &session());
    let whole = OpenTranscript::open(&path).unwrap();
    // Small chunks read from the end: every result is read before its call.
    let mut pieces = OpenTranscript::open_with(&path, 300, 1, 1).unwrap();
    while !pieces.history_done() {
        pieces.read_history().unwrap();
    }
    assert_eq!(pieces.model().items(), whole.model().items());
    assert_eq!(pieces.model().facts(), whole.model().facts());
}

/// `toolUseResult` sits on the line, not the block: with two results on one line it belongs to
/// neither, so neither gets a detail.
#[test]
fn a_line_with_two_results_gives_neither_a_detail() {
    let mut s = Lines {
        lines: Vec::new(),
        second: 0,
        branch: "main",
    };
    s.prompt("p1", None, "two at once");
    let tools = json!([
        {"type": "tool_use", "id": "t1", "name": "Edit", "input": {"file_path": "a.rs"}},
        {"type": "tool_use", "id": "t2", "name": "Edit", "input": {"file_path": "b.rs"}}
    ]);
    s.reply("a1", "p1", "claude-opus-5-5", tools, json!({}));
    let mut both = s.next("user", "r1", Some("a1"));
    both["message"] = json!({"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "t1", "content": "ok"},
        {"type": "tool_result", "tool_use_id": "t2", "content": "ok"}
    ]});
    both["toolUseResult"] = json!({"structuredPatch": [hunk(1, &["-a", "+b"])]});
    s.lines.push(both);
    let tmp = tempfile::tempdir().unwrap();
    let path = write(tmp.path(), &s.text());
    let open = OpenTranscript::open(&path).unwrap();
    let calls = calls(&open.model().items());
    assert_eq!(calls.len(), 2);
    for call in calls {
        let result = call.result.expect("each call has its result");
        assert_eq!(result.detail, None, "{}", call.id);
    }
}

/// A model fallback block (deferred from Phase 3, where it showed as an unknown block) reads as
/// a fallback row naming both models, and is no longer counted as unknown.
#[test]
fn a_fallback_block_names_the_models() {
    let mut s = Lines {
        lines: Vec::new(),
        second: 0,
        branch: "main",
    };
    s.prompt("p1", None, "go on");
    s.reply(
        "a1",
        "p1",
        "claude-opus-4-8",
        json!([{"type": "fallback", "from": {"model": "claude-fable-5"}, "to": {"model": "claude-opus-4-8"}},
               {"type": "text", "text": "continuing"}]),
        json!({}),
    );
    let tmp = tempfile::tempdir().unwrap();
    let path = write(tmp.path(), &s.text());
    let open = OpenTranscript::open(&path).unwrap();
    let items = open.model().items();
    let ItemBody::Reply(reply) = &items[1].body else {
        panic!("{:?}", items[1])
    };
    assert_eq!(
        reply.blocks[0],
        ReplyBlock::Fallback {
            from: Some("claude-fable-5".into()),
            to: Some("claude-opus-4-8".into())
        }
    );
    assert_eq!(open.model().diagnostics().unknown_blocks, 0);
}

/// The line the CLI writes when the user stops a turn reads as a notice, not as a prompt the
/// user typed; a prompt that merely mentions it stays a prompt.
#[test]
fn an_interrupt_is_a_notice() {
    let mut s = Lines {
        lines: Vec::new(),
        second: 0,
        branch: "main",
    };
    s.prompt("p1", None, "run the tests");
    s.call(1, "p1", "Bash", json!({"command": "cargo test"}), None);
    s.prompt(
        "i1",
        Some("a1"),
        "[Request interrupted by user for tool use]",
    );
    s.prompt("i2", Some("i1"), "[Request interrupted by user]");
    s.prompt(
        "p2",
        Some("i2"),
        "why did [Request interrupted by user] show up?",
    );
    let tmp = tempfile::tempdir().unwrap();
    let path = write(tmp.path(), &s.text());
    let open = OpenTranscript::open(&path).unwrap();
    let bodies: Vec<String> = open
        .model()
        .items()
        .into_iter()
        .map(|item| match item.body {
            ItemBody::Notice(n) => format!("notice {} {}", n.subtype, n.text),
            ItemBody::Prompt(p) => format!("prompt {}", p.text),
            ItemBody::Reply(_) => "reply".into(),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        bodies,
        [
            "prompt run the tests",
            "reply",
            "notice interrupt Request interrupted by user for tool use",
            "notice interrupt Request interrupted by user",
            "prompt why did [Request interrupted by user] show up?",
        ]
    );
}
