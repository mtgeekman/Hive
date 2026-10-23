//! Phase 7b.1, from the user's first days on Hive: the context figure after `/compact` (issue
//! 2026-10-22: the right panel still read 403k after compacting).

use std::fs;
use std::path::PathBuf;

use hive_core::render::SessionFacts;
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

fn facts(lines: &[Value]) -> SessionFacts {
    let dir = tempfile::tempdir().unwrap();
    let path: PathBuf = dir.path().join("s.jsonl");
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    fs::write(&path, text).unwrap();
    OpenTranscript::open(&path).unwrap().model().facts()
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
