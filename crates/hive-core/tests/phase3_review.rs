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
