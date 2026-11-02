//! Transcript lines: every recorded fixture line parses to a modeled type, and the same lines
//! changed the ways a CLI update could change them still parse without an error or a panic.

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::transcript::line::{Body, Line, Unknown, UnknownReason, parse};
use serde_json::{Value, json};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every `.jsonl` file under `fixtures/cli-*/transcripts`, subagent transcripts included.
fn transcript_files() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "jsonl") {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    for version in fs::read_dir(repo().join("fixtures")).unwrap() {
        let version = version.unwrap().path();
        if version
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("cli-")
        {
            walk(&version.join("transcripts"), &mut files);
        }
    }
    files.sort();
    files
}

fn recorded_lines() -> Vec<Value> {
    let mut lines = Vec::new();
    for file in transcript_files() {
        for line in fs::read_to_string(&file).unwrap().lines() {
            lines.push(serde_json::from_str(line).unwrap());
        }
    }
    assert!(lines.len() > 500, "{} lines", lines.len());
    lines
}

fn parse_value(value: &Value) -> Line {
    parse(serde_json::to_string(value).unwrap().as_bytes()).line
}

fn kind(line: &Line) -> String {
    match line {
        Line::Message(m) => match &m.body {
            Body::User(_) => "user".into(),
            Body::Assistant(_) => "assistant".into(),
            Body::Attachment(a) => format!("attachment/{}", a.kind),
            Body::System(s) => format!("system/{}", s.subtype),
        },
        Line::Meta(m) => format!("{m:?}")
            .split(|c: char| !c.is_alphanumeric())
            .next()
            .unwrap()
            .to_owned(),
        Line::Ignored(kind) => format!("ignored/{kind}"),
        Line::Unknown(_) => "unknown".into(),
        Line::Unreadable(_) => "unreadable".into(),
    }
}

#[test]
fn every_recorded_line_is_fully_known() {
    let mut kinds = std::collections::BTreeSet::new();
    for line in recorded_lines() {
        let parsed = parse_value(&line);
        assert!(parsed.is_fully_known(), "{parsed:?} from {line}");
        kinds.insert(kind(&parsed).split('/').next().unwrap().to_owned());
    }
    let kinds: Vec<_> = kinds.into_iter().collect();
    assert_eq!(
        kinds,
        [
            // A session named anything but `sdk-cli` gets a title from the CLI (p46).
            "AiTitle",
            "LastPrompt",
            "assistant",
            "attachment",
            "ignored",
            "system",
            "user"
        ]
    );
}

#[test]
fn recorded_conversation_lines_keep_their_identity() {
    for line in recorded_lines() {
        if let Line::Message(m) = parse_value(&line) {
            assert_eq!(Some(m.uuid.as_str()), line["uuid"].as_str());
            assert_eq!(m.parent.as_deref(), line["parentUuid"].as_str());
            assert_eq!(m.sidechain, line["isSidechain"].as_bool().unwrap());
            if let Body::Assistant(a) = &m.body {
                assert_eq!(a.id.as_deref(), line["message"]["id"].as_str());
            }
        }
    }
}

/// Adds a field Hive has never seen to every object in `value`.
fn inject_fields(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.values_mut().for_each(inject_fields);
            map.insert(
                "hive_injected_field".into(),
                json!({"nested": [1, {"deeper": null}], "flag": true}),
            );
        }
        Value::Array(items) => items.iter_mut().for_each(inject_fields),
        _ => {}
    }
}

/// The parse with every tool call's input blanked: Hive keeps tool inputs whole, so an
/// injected field rightly shows up there and nowhere else.
fn without_tool_inputs(line: Line) -> Line {
    let Line::Message(mut m) = line else {
        return line;
    };
    if let Body::Assistant(a) = &mut m.body {
        for block in &mut a.content {
            if let hive_protocol::message::ContentBlock::ToolUse(tool) = block {
                tool.input = Value::Null;
            }
        }
    }
    Line::Message(m)
}

#[test]
fn new_fields_everywhere_change_nothing() {
    for line in recorded_lines() {
        let before = parse_value(&line);
        let mut injected = line.clone();
        inject_fields(&mut injected);
        let after = parse_value(&injected);
        assert!(after.is_fully_known(), "{after:?}");
        assert_eq!(
            without_tool_inputs(after),
            without_tool_inputs(before),
            "{line}"
        );
    }
}

#[test]
fn a_new_top_level_type_is_unknown() {
    for line in recorded_lines() {
        let mut renamed = line.clone();
        renamed["type"] = json!("hive_injected_type");
        assert_eq!(
            parse_value(&renamed),
            Line::Unknown(Unknown {
                kind: Some("hive_injected_type".into()),
                reason: UnknownReason::NewType
            })
        );
    }
}

#[test]
fn a_new_system_subtype_or_attachment_kind_still_reads() {
    let mut seen = 0;
    for line in recorded_lines() {
        let mut renamed = line.clone();
        match line["type"].as_str().unwrap() {
            "system" => renamed["subtype"] = json!("hive_injected_subtype"),
            "attachment" => renamed["attachment"]["type"] = json!("hive_injected_kind"),
            _ => continue,
        }
        seen += 1;
        let parsed = parse_value(&renamed);
        assert!(parsed.is_fully_known(), "{parsed:?}");
        assert!(
            kind(&parsed).ends_with("hive_injected_subtype")
                || kind(&parsed).ends_with("hive_injected_kind")
        );
    }
    assert!(seen > 100);
}

#[test]
fn a_new_content_block_type_is_kept_in_place() {
    let mut seen = 0;
    for line in recorded_lines() {
        // Conversation lines only: 2.1.305's `api-request-blob` metadata lines carry a copy of
        // a message too, and Hive does not read them.
        if !matches!(line["type"].as_str(), Some("user" | "assistant")) {
            continue;
        }
        let Some(blocks) = line["message"]["content"].as_array() else {
            continue;
        };
        for i in 0..blocks.len() {
            let mut changed = line.clone();
            changed["message"]["content"][i]["type"] = json!("hive_injected_block");
            let parsed = parse_value(&changed);
            let Line::Message(m) = &parsed else {
                panic!("{parsed:?}")
            };
            assert!(!parsed.is_fully_known(), "{changed}");
            match &m.body {
                Body::User(u) => assert!(!u.content.is_known()),
                Body::Assistant(a) => assert_eq!(a.content.len(), blocks.len()),
                other => panic!("{other:?}"),
            }
            seen += 1;
        }
    }
    assert!(seen > 60, "{seen} blocks");
}

#[test]
fn retyped_identity_fields_are_bad_shapes() {
    let mut seen = 0;
    for line in recorded_lines() {
        if line.get("uuid").is_none() {
            continue;
        }
        for (field, value) in [
            ("uuid", json!(7)),
            ("parentUuid", json!([])),
            ("isSidechain", json!("no")),
        ] {
            let mut changed = line.clone();
            changed[field] = value;
            let Line::Unknown(Unknown {
                reason: UnknownReason::BadShape(_),
                kind: Some(kind),
            }) = parse_value(&changed)
            else {
                panic!("{changed}")
            };
            assert_eq!(Some(kind.as_str()), line["type"].as_str());
            seen += 1;
        }
    }
    assert!(seen > 300);
}

#[test]
fn cut_lines_are_unreadable_never_a_panic() {
    for line in recorded_lines().iter().step_by(7) {
        let text = serde_json::to_string(line).unwrap();
        // A cut inside a multi-byte character is not UTF-8; elsewhere it is not JSON.
        for cut in [1, text.len() / 3, text.len() / 2, text.len() - 1] {
            assert!(matches!(
                parse(&text.as_bytes()[..cut]).line,
                Line::Unreadable(_)
            ));
        }
    }
}
