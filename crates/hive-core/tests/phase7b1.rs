//! Phase 7b.1, from the user's first days on Hive: the context figure after `/compact` (issue
//! 2026-10-22: the right panel still read 403k after compacting), and a changed file's edits,
//! which the right panel opens (enhancement 2026-10-22), and a subagent's own transcript, which
//! its side job opens (enhancement 2026-10-22).

use std::fs;
use std::path::PathBuf;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::render::{ItemBody, ReplyBlock, SessionFacts, ToolCall, ToolDetail, Transcript};
use hive_core::state::{State, Window};
use hive_core::transcript::open::OpenTranscript;
use serde_json::{Value, json};

fn line(kind: &str, uuid: &str, parent: Option<&str>, fields: Value) -> Value {
    let mut line = json!({
        "type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
        "timestamp": "2026-10-22T21:00:00.000Z", "cwd": "E:\\p", "version": "2.1.305",
        "sessionId": "s"
    });
    for (k, v) in fields.as_object().unwrap() {
        line[k] = v.clone();
    }
    line
}

fn prompt(uuid: &str, parent: Option<&str>, text: &str) -> Value {
    line(
        "user",
        uuid,
        parent,
        json!({"message": {"role": "user", "content": text}}),
    )
}

/// A reply given `context` tokens, split as the API reports them.
fn reply(uuid: &str, parent: &str, context: u64) -> Value {
    line(
        "assistant",
        uuid,
        Some(parent),
        json!({"message": {"id": format!("m-{uuid}"), "model": "claude-opus-5-5", "role": "assistant",
            "content": [{"type": "text", "text": "ok"}],
            "usage": {"input_tokens": 6, "cache_creation_input_tokens": 1000,
                      "cache_read_input_tokens": context - 1006, "output_tokens": 5}}}),
    )
}

/// A `/compact`'s boundary as 2.1.305 wrote it (the user's transcript, 2026-10-21).
fn boundary(uuid: &str, logical_parent: &str, metadata: Value) -> Value {
    line(
        "system",
        uuid,
        None,
        json!({"subtype": "compact_boundary", "content": "Conversation compacted", "level": "info",
               "logicalParentUuid": logical_parent, "compactMetadata": metadata}),
    )
}

fn summary(uuid: &str, parent: &str) -> Value {
    let mut summary = prompt(uuid, Some(parent), "This session is being continued...");
    summary["isCompactSummary"] = json!(true);
    summary
}

fn read<T>(lines: &[Value], what: impl Fn(&Transcript) -> T) -> T {
    let dir = tempfile::tempdir().unwrap();
    let path: PathBuf = dir.path().join("s.jsonl");
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    fs::write(&path, text).unwrap();
    what(OpenTranscript::open(&path).unwrap().model())
}

fn facts(lines: &[Value]) -> SessionFacts {
    read(lines, Transcript::facts)
}

fn before() -> Vec<Value> {
    vec![prompt("p1", None, "hello"), reply("a1", "p1", 404_076)]
}

#[test]
fn after_a_compaction_the_context_is_its_size_after() {
    let mut lines = before();
    assert_eq!(facts(&lines).context, Some(404_076));
    lines.push(boundary(
        "b1",
        "a1",
        json!({"trigger": "manual", "preTokens": 404_076, "postTokens": 35_766}),
    ));
    lines.push(summary("s1", "b1"));
    let after = facts(&lines);
    assert_eq!(after.context, Some(35_766));
    // The model is still the newest reply's.
    assert_eq!(after.model.as_deref(), Some("claude-opus-5-5"));
}

#[test]
fn a_reply_after_the_compaction_sets_the_context_again() {
    let mut lines = before();
    lines.push(boundary(
        "b1",
        "a1",
        json!({"trigger": "manual", "postTokens": 35_766}),
    ));
    lines.push(summary("s1", "b1"));
    lines.push(prompt("p2", Some("s1"), "next"));
    lines.push(reply("a2", "p2", 41_200));
    assert_eq!(facts(&lines).context, Some(41_200));
}

#[test]
fn a_compaction_that_does_not_say_its_size_leaves_the_context_unknown() {
    // Not the size it replaced: that is the figure the user saw as wrong.
    let mut lines = before();
    lines.push(boundary("b1", "a1", json!({"trigger": "auto"})));
    assert_eq!(facts(&lines).context, None);
}

#[test]
fn an_older_compaction_does_not_hide_a_newer_reply() {
    let mut lines = vec![prompt("p0", None, "first")];
    lines.push(reply("a0", "p0", 300_000));
    lines.push(boundary("b0", "a0", json!({"postTokens": 20_000})));
    lines.push(summary("s0", "b0"));
    lines.push(prompt("p1", Some("s0"), "again"));
    lines.push(reply("a1", "p1", 120_000));
    lines.push(boundary("b1", "a1", json!({"postTokens": 15_000})));
    lines.push(summary("s1", "b1"));
    lines.push(prompt("p2", Some("s1"), "third"));
    lines.push(reply("a2", "p2", 18_500));
    assert_eq!(facts(&lines).context, Some(18_500));
}

const A: &str = "E:\\p\\src\\a.rs";
const B: &str = "E:\\p\\src\\b.rs";

/// A reply calling `tool` on `file`.
fn calls(uuid: &str, parent: &str, id: &str, tool: &str, file: &str) -> Value {
    line(
        "assistant",
        uuid,
        Some(parent),
        json!({"message": {"id": format!("m-{uuid}"), "model": "claude-opus-5-5", "role": "assistant",
            "content": [{"type": "tool_use", "id": id, "name": tool,
                         "input": {"file_path": file, "old_string": "one", "new_string": "uno"}}]}}),
    )
}

/// The result of tool call `id`: `outcome` is its `toolUseResult`, or `None` for an error.
fn result(uuid: &str, parent: &str, id: &str, outcome: Option<Value>) -> Value {
    let error = outcome.is_none();
    let mut fields = json!({
        "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id,
            "content": if error { "String to replace not found" } else { "ok" }, "is_error": error}]},
        "sourceToolAssistantUUID": parent
    });
    if let Some(outcome) = outcome {
        fields["toolUseResult"] = outcome;
    }
    line("user", uuid, Some(parent), fields)
}

fn patch(lines: &[&str]) -> Value {
    json!({"structuredPatch": [{"oldStart": 1, "oldLines": 1, "newStart": 1, "newLines": 1,
                                "lines": lines}]})
}

/// a.rs created, a.rs edited, b.rs edited, a failed edit of a.rs, then an edit of a.rs on a
/// branch the user rewound away from.
fn edited() -> Vec<Value> {
    vec![
        prompt("p1", None, "make a.rs"),
        calls("a1", "p1", "t1", "Write", A),
        result(
            "r1",
            "a1",
            "t1",
            Some(
                json!({"type": "create", "filePath": A, "content": "one\ntwo", "structuredPatch": []}),
            ),
        ),
        calls("a2", "r1", "t2", "Edit", A),
        result("r2", "a2", "t2", Some(patch(&["-one", "+uno"]))),
        calls("a3", "r2", "t3", "Edit", B),
        result("r3", "a3", "t3", Some(patch(&["-x", "+y"]))),
        calls("a4", "r3", "t4", "Edit", A),
        result("r4", "a4", "t4", None),
        prompt("p2", Some("r4"), "and again"),
        calls("a5", "p2", "t5", "Edit", A),
        result("r5", "a5", "t5", Some(patch(&["-uno", "+eins"]))),
        prompt("p3", Some("r4"), "no, something else"),
        reply("a6", "p3", 20_000),
    ]
}

fn ids(edits: &[ToolCall]) -> Vec<&str> {
    edits.iter().map(|c| c.id.as_str()).collect()
}

#[test]
fn a_files_edits_are_its_patches_in_session_order() {
    let edits = read(&edited(), |t| t.edits(A));
    // Not b.rs's, not the edit that failed, not the one on the branch rewound away from.
    assert_eq!(ids(&edits), ["t1", "t2"]);
    let detail = |c: &ToolCall| c.result.as_ref().and_then(|r| r.detail.clone());
    assert!(matches!(
        detail(&edits[0]),
        Some(ToolDetail::Patch {
            created: true,
            added: 2,
            ..
        })
    ));
    let Some(ToolDetail::Patch { head, .. }) = detail(&edits[1]) else {
        panic!("{:?}", edits[1])
    };
    assert_eq!(head, ["@@ -1,1 +1,1 @@", "-one", "+uno"]);
    // As the chat's rows have it: the call's time, and the result's.
    assert!(edits[1].time.is_some() && edits[1].result.as_ref().unwrap().time.is_some());
    assert_eq!(ids(&read(&edited(), |t| t.edits(B))), ["t3"]);
    assert!(read(&edited(), |t| t.edits("E:\\p\\src\\c.rs")).is_empty());
}

/// A.rs written under one casing, then under another with the other separators (7b.9, item 56).
fn edited_under_two_casings() -> Vec<Value> {
    vec![
        prompt("p1", None, "edit it"),
        calls("a1", "p1", "t1", "Edit", "E:\\p\\src\\A.rs"),
        result("r1", "a1", "t1", Some(patch(&["-one", "+uno"]))),
        calls("a2", "r1", "t2", "Edit", "e:/p/SRC/a.rs"),
        result("r2", "a2", "t2", Some(patch(&["-uno", "+eins"]))),
    ]
}

#[test]
fn a_file_under_two_casings_is_one_entry_with_all_its_edits() {
    let lines = edited_under_two_casings();
    let files = facts(&lines).files;
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!(files[0].path, "e:/p/SRC/a.rs", "the newest casing");
    assert_eq!(files[0].added, 2);
    // Whichever casing asks.
    assert_eq!(
        ids(&read(&lines, |t| t.edits(&files[0].path))),
        ["t1", "t2"]
    );
    assert_eq!(
        ids(&read(&lines, |t| t.edits("E:\\p\\src\\A.rs"))),
        ["t1", "t2"]
    );
    // A different file is not folded in.
    assert!(read(&lines, |t| t.edits("E:\\p\\src\\a.rst")).is_empty());
}

#[test]
fn the_edits_agree_with_the_changed_files() {
    let lines = edited();
    let files = facts(&lines).files;
    let a = files.iter().find(|f| f.path == A).unwrap();
    let edits = read(&lines, |t| t.edits(A));
    let added: u32 = edits
        .iter()
        .filter_map(|c| match c.result.as_ref()?.detail.as_ref()? {
            ToolDetail::Patch { added, .. } => Some(*added),
            _ => None,
        })
        .sum();
    assert_eq!(added, a.added);
}

/// A Claude root holding one recorded probe's sessions, their subagents' folders included.
fn root_with(version: &str, probe: &str) -> (tempfile::TempDir, String) {
    fn copy(from: &std::path::Path, to: &std::path::Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let path = entry.unwrap().path();
            let dest = to.join(path.file_name().unwrap());
            if path.is_dir() {
                copy(&path, &dest);
            } else {
                fs::copy(&path, &dest).unwrap();
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let from = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(format!("cli-{version}/transcripts/{probe}"));
    copy(
        &from,
        &dir.path()
            .join("claude/projects/E--Development-Hive-sandbox"),
    );
    let session = fs::read_dir(&from)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .unwrap();
    let id = session.file_stem().unwrap().to_string_lossy().into_owned();
    (dir, id)
}

/// The tool call that started p16's subagent, as its meta file names it.
fn agent_call(dir: &std::path::Path, session: &str) -> String {
    let agents = dir.join(format!(
        "claude/projects/E--Development-Hive-sandbox/{session}/subagents"
    ));
    let meta = fs::read_dir(&agents)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.to_string_lossy().ends_with(".meta.json"))
        .unwrap();
    let meta: Value = serde_json::from_slice(&fs::read(meta).unwrap()).unwrap();
    meta["toolUseId"].as_str().unwrap().to_owned()
}

#[test]
fn a_subagent_opens_as_a_transcript_of_its_own() {
    for version in hive_protocol::TESTED {
        let version = version.to_string();
        let (dir, session) = root_with(&version, "p16-subagent");
        let window = Window::new(State::open(
            ClaudeRoot::at(dir.path().join("claude")),
            &dir.path().join("Hive"),
        ));
        let job = agent_call(dir.path(), &session);
        let page = window.open_agent(&session, &job).unwrap();
        assert!(
            page.session.starts_with("agent:"),
            "{version}: {}",
            page.session
        );
        assert!(page.complete, "{version}: read whole");
        let prompts: Vec<&str> = page
            .items
            .iter()
            .filter_map(|i| match &i.body {
                ItemBody::Prompt(p) => Some(p.text.as_str()),
                _ => None,
            })
            .collect();
        // The probe's task, as each version's run worded it.
        assert!(
            prompts.len() == 1 && prompts[0].starts_with("Reply with the number 4"),
            "{version}: {prompts:?}"
        );
        let replies: String = page
            .items
            .iter()
            .filter_map(|i| match &i.body {
                ItemBody::Reply(r) => Some(&r.blocks),
                _ => None,
            })
            .flatten()
            .filter_map(|b| match b {
                ReplyBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(replies.contains('4'), "{version}: {replies:?}");
        // Opened under its id, it grows as a session does.
        assert!(window.follow(&page.session).unwrap().changes.is_empty());
        // A call that started no subagent has none to open.
        assert!(window.open_agent(&session, "toolu_none").is_err());
    }
}
