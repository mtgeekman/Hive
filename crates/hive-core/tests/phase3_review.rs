//! Regression tests for the Phase 3 close review; each names the finding it pins.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use hive_core::cache::{MemoryCache, TranscriptCache};
use hive_core::render::{ItemBody, Transcript};
use hive_core::transcript::line::{Line, parse};
use hive_core::transcript::open::{OpenTranscript, Payload};
use hive_core::transcript::read::Chunk;
use serde_json::{Value, json};

fn envelope(kind: &str, uuid: &str, parent: Option<&str>) -> Value {
    json!({"type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
           "timestamp": "2026-10-18T10:00:00.000Z", "sessionId": "s"})
}

fn prompt(uuid: &str, parent: Option<&str>, text: &str) -> Value {
    let mut v = envelope("user", uuid, parent);
    v["message"] = json!({"role": "user", "content": text});
    v
}

fn reply(uuid: &str, parent: &str, msg: &str, blocks: Value) -> Value {
    let mut v = envelope("assistant", uuid, Some(parent));
    v["message"] = json!({"id": msg, "role": "assistant", "content": blocks});
    v
}

/// The lines as one chunk starting at offset 0.
fn chunk(lines: &[Value]) -> Chunk {
    let mut data = Vec::new();
    let mut ranges = Vec::new();
    for line in lines {
        let text = serde_json::to_vec(line).unwrap();
        ranges.push(data.len()..data.len() + text.len());
        data.extend_from_slice(&text);
        data.push(b'\n');
    }
    Chunk {
        start: 0,
        data,
        lines: ranges,
        too_long: Vec::new(),
    }
}

fn abandoned(t: &Transcript) -> Vec<String> {
    t.items()
        .into_iter()
        .filter(|i| i.abandoned)
        .map(|i| i.id)
        .collect()
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    path
}

/// F2: a line a model fallback withdrew must not end the active branch: the history above it
/// keeps its rewinds collapsed.
#[test]
fn f2_history_before_a_withdrawn_reply_keeps_its_branches() {
    let mut fallback = envelope("system", "f1", Some("a3"));
    fallback["subtype"] = json!("model_refusal_fallback");
    fallback["content"] = json!("retrying on another model");
    fallback["retractedMessageUuids"] = json!(["a3"]);
    let lines = [
        prompt("p1", None, "one"),
        reply("a1", "p1", "m1", json!([{"type": "text", "text": "1"}])),
        prompt("p2", Some("a1"), "first try"),
        reply("a2", "p2", "m2", json!([{"type": "text", "text": "2"}])),
        prompt("p3", Some("a1"), "second try"),
        reply(
            "a3",
            "p3",
            "m3",
            json!([{"type": "text", "text": "refused"}]),
        ),
        fallback,
        reply(
            "a4",
            "f1",
            "m4",
            json!([{"type": "text", "text": "answer"}]),
        ),
    ];
    let mut t = Transcript::new();
    t.add(&chunk(&lines));
    t.set_complete();
    assert_eq!(abandoned(&t), ["line:p2", "reply:m2", "reply:m3"]);
}

/// F6: text beside tool results in one user line is not shown; it must at least be counted.
#[test]
fn f6_text_beside_tool_results_is_counted() {
    let mut result = envelope("user", "r1", Some("a1"));
    result["message"] = json!({"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "t1", "content": "stopped", "is_error": true},
        {"type": "text", "text": "[Request interrupted by user for tool use]"}
    ]});
    result["sourceToolAssistantUUID"] = json!("a1");
    let lines = [
        prompt("p1", None, "go"),
        reply(
            "a1",
            "p1",
            "m1",
            json!([{"type": "tool_use", "id": "t1", "name": "Bash", "input": {}}]),
        ),
        result,
    ];
    let mut t = Transcript::new();
    t.add(&chunk(&lines));
    assert_eq!(
        t.diagnostics().hidden.get("user: text beside tool results"),
        Some(&1),
        "{:?}",
        t.diagnostics().hidden
    );
}

/// F7: `null` in an optional list or flag reads as absent instead of losing the whole line.
#[test]
fn f7_null_optional_fields_read_as_absent() {
    let mut user = prompt("u1", None, "hi");
    for field in ["isMeta", "isSidechain", "isCompactSummary"] {
        user[field] = Value::Null;
    }
    let mut system = envelope("system", "s1", Some("u1"));
    system["subtype"] = json!("stop_hook_summary");
    system["hookErrors"] = Value::Null;
    system["retractedMessageUuids"] = Value::Null;
    let mut assistant = reply("a1", "u1", "m1", json!([{"type": "text", "text": "x"}]));
    assistant["isApiErrorMessage"] = Value::Null;
    let mut result = envelope("user", "r1", Some("a1"));
    result["message"] = json!({"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "t1", "content": "ok", "is_error": null}
    ]});
    for line in [user, system, assistant, result] {
        let parsed = parse(serde_json::to_string(&line).unwrap().as_bytes()).line;
        assert!(matches!(parsed, Line::Message(_)), "{parsed:?} from {line}");
        assert!(parsed.is_fully_known(), "{parsed:?} from {line}");
    }
}

/// F4: a CRLF transcript's payloads come back whole.
#[test]
fn f4_payloads_of_a_crlf_transcript_come_back() {
    let tmp = tempfile::tempdir().unwrap();
    let mut result = envelope("user", "r1", Some("a1"));
    result["message"] = json!({"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "t1", "content": "the output"}
    ]});
    result["sourceToolAssistantUUID"] = json!("a1");
    let lines = [
        prompt("p1", None, "go"),
        reply(
            "a1",
            "p1",
            "m1",
            json!([{"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "ls"}}]),
        ),
        result,
    ];
    let text: String = lines.iter().map(|l| format!("{l}\r\n")).collect();
    let open = OpenTranscript::open(&write(tmp.path(), "crlf.jsonl", &text)).unwrap();
    let items = open.model().items();
    let ItemBody::Reply(reply) = &items[1].body else {
        panic!("{:?}", items[1])
    };
    let hive_core::render::ReplyBlock::Tool(call) = &reply.blocks[0] else {
        panic!()
    };
    let source = call.result.as_ref().unwrap().text.source;
    assert_eq!(
        open.payload(source).unwrap(),
        Payload::Text {
            text: "the output".into()
        }
    );
}

/// F5: command output written as text blocks comes back as its preview shows it, untagged.
#[test]
fn f5_block_form_command_output_matches_its_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let mut output = envelope("user", "o1", Some("c1"));
    output["message"] = json!({"role": "user", "content": [
        {"type": "text", "text": "<local-command-stdout>Set model</local-command-stdout>"}
    ]});
    let lines = [
        prompt("c1", None, "<command-name>/model</command-name>"),
        output,
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let open = OpenTranscript::open(&write(tmp.path(), "s.jsonl", &text)).unwrap();
    let items = open.model().items();
    let ItemBody::Command(command) = &items[0].body else {
        panic!("{:?}", items[0])
    };
    let preview = command.output.as_ref().unwrap();
    assert_eq!(preview.text, "Set model");
    assert_eq!(
        open.payload(preview.source).unwrap(),
        Payload::Text {
            text: preview.text.clone()
        }
    );
}

/// F5 (same mechanism, found while fixing it): a tool result made of blocks previews its tool
/// references as text, so its payload must too.
#[test]
fn f5_a_block_tool_result_payload_matches_its_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let mut result = envelope("user", "r1", Some("a1"));
    result["message"] = json!({"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "t1", "content": [
            {"type": "text", "text": "loaded"},
            {"type": "tool_reference", "tool_name": "Monitor"}
        ]}
    ]});
    let lines = [
        prompt("p1", None, "go"),
        reply(
            "a1",
            "p1",
            "m1",
            json!([{"type": "tool_use", "id": "t1", "name": "ToolSearch", "input": {}}]),
        ),
        result,
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let open = OpenTranscript::open(&write(tmp.path(), "s.jsonl", &text)).unwrap();
    let items = open.model().items();
    let ItemBody::Reply(reply) = &items[1].body else {
        panic!("{:?}", items[1])
    };
    let hive_core::render::ReplyBlock::Tool(call) = &reply.blocks[0] else {
        panic!()
    };
    let preview = &call.result.as_ref().unwrap().text;
    assert_eq!(preview.text, "loaded\nLoaded tool: Monitor");
    assert_eq!(
        open.payload(preview.source).unwrap(),
        Payload::Text {
            text: preview.text.clone()
        }
    );
}

/// F15 (coverage pin, passes on the code as written): `tail` gives the last items in file
/// order, or all of them when asked for more.
#[test]
fn f15_tail_is_the_end_in_file_order() {
    let lines = [
        prompt("p1", None, "one"),
        reply("a1", "p1", "m1", json!([{"type": "text", "text": "1"}])),
        prompt("p2", Some("a1"), "two"),
        reply("a2", "p2", "m2", json!([{"type": "text", "text": "2"}])),
    ];
    let mut t = Transcript::new();
    t.add(&chunk(&lines));
    let ids =
        |items: Vec<hive_core::render::Item>| items.into_iter().map(|i| i.id).collect::<Vec<_>>();
    assert_eq!(ids(t.tail(2)), ["line:p2", "reply:m2"]);
    assert_eq!(ids(t.tail(10)), ids(t.items()));
    assert!(t.tail(0).is_empty());
}

/// F3: while one session's cold open runs, a session already kept is still served at once.
#[test]
fn f3_a_kept_session_is_served_during_another_sessions_open() {
    let tmp = tempfile::tempdir().unwrap();
    let text = format!("{}\n", prompt("p1", None, "hi"));
    let kept = write(tmp.path(), "kept.jsonl", &text);
    let slow = write(tmp.path(), "slow.jsonl", &text);
    let cache = std::sync::Arc::new(MemoryCache::new());
    cache
        .get_or_open("kept", &mut || OpenTranscript::open(&kept))
        .unwrap();

    let (started_tx, started) = mpsc::channel();
    let (release, release_rx) = mpsc::channel::<()>();
    let opener = {
        let cache = cache.clone();
        std::thread::spawn(move || {
            cache
                .get_or_open("slow", &mut || {
                    started_tx.send(()).unwrap();
                    release_rx.recv().unwrap();
                    OpenTranscript::open(&slow)
                })
                .unwrap();
        })
    };
    started.recv().unwrap();
    let (served_tx, served) = mpsc::channel();
    let reader = {
        let cache = cache.clone();
        std::thread::spawn(move || {
            let hit = cache.get("kept").is_some();
            let again = cache
                .get_or_open("kept", &mut || panic!("opened a kept session"))
                .map(|(_, opened)| opened);
            served_tx.send((hit, again.ok())).unwrap();
        })
    };
    let during = served.recv_timeout(Duration::from_secs(2));
    release.send(()).unwrap();
    opener.join().unwrap();
    reader.join().unwrap();
    assert_eq!(
        during,
        Ok((true, Some(false))),
        "blocked behind the other open"
    );
    assert_eq!(cache.opened(), 2);
}

/// F3 (old valid input): two callers opening the same session still parse it once.
#[test]
fn f3_one_session_opened_by_two_callers_is_parsed_once() {
    let tmp = tempfile::tempdir().unwrap();
    let path = write(
        tmp.path(),
        "s.jsonl",
        &format!("{}\n", prompt("p1", None, "hi")),
    );
    let cache = std::sync::Arc::new(MemoryCache::new());
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let cache = cache.clone();
            let path = path.clone();
            std::thread::spawn(move || {
                cache
                    .get_or_open("s", &mut || {
                        std::thread::sleep(Duration::from_millis(50));
                        OpenTranscript::open(&path)
                    })
                    .unwrap()
                    .1
            })
        })
        .collect();
    let opened: usize = handles
        .into_iter()
        .map(|h| usize::from(h.join().unwrap()))
        .sum();
    assert_eq!(opened, 1);
    assert_eq!(cache.opened(), 1);
}
