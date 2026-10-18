//! The injected-unknowns test: every recorded CLI line, changed the ways a CLI update could
//! change it, still parses without an error or a panic, and lands where it should.

mod common;

use hive_protocol::event::{Unknown, UnknownReason};
use hive_protocol::{CliRequestKind, Event, parse};
use serde_json::{Map, Value, json};

use common::{fixture_dirs, rows};

fn recorded_lines() -> Vec<Value> {
    let mut lines = Vec::new();
    for dir in fixture_dirs() {
        lines.extend(
            rows(&dir)
                .into_iter()
                .filter(|r| r.dir == "out")
                .map(|r| r.msg),
        );
    }
    assert!(lines.len() > 700);
    lines
}

fn parse_value(value: &Value) -> Event {
    parse(&serde_json::to_string(value).unwrap())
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

#[test]
fn new_fields_everywhere_change_nothing() {
    for line in recorded_lines() {
        let before = parse_value(&line);
        let mut injected = line.clone();
        inject_fields(&mut injected);
        let after = parse_value(&injected);
        assert_eq!(after.kind(), before.kind(), "{line}");
        assert!(after.is_fully_known(), "{after:?}");
    }
}

#[test]
fn a_new_top_level_type_is_unknown() {
    for line in recorded_lines() {
        let mut renamed = line.clone();
        renamed["type"] = json!("hive_injected_type");
        assert_eq!(
            parse_value(&renamed),
            Event::Unknown(Unknown {
                reason: UnknownReason::NewType,
                raw: renamed
            })
        );
    }
}

#[test]
fn a_new_subtype_is_unknown_or_an_unsupported_request() {
    let mut renamed_any = 0;
    for line in recorded_lines() {
        let mut renamed = line.clone();
        let event = match line["type"].as_str().unwrap() {
            "system" => {
                renamed["subtype"] = json!("hive_injected_subtype");
                parse_value(&renamed)
            }
            "control_response" => {
                renamed["response"]["subtype"] = json!("hive_injected_subtype");
                parse_value(&renamed)
            }
            "control_request" => {
                renamed["request"]["subtype"] = json!("hive_injected_subtype");
                let Event::ControlRequest(request) = parse_value(&renamed) else {
                    panic!("{renamed}")
                };
                // Still a request: the driver must be able to answer it.
                assert!(matches!(
                    request.kind,
                    CliRequestKind::Unsupported { ref subtype, .. } if subtype == "hive_injected_subtype"
                ));
                renamed_any += 1;
                continue;
            }
            _ => continue,
        };
        assert_eq!(
            event,
            Event::Unknown(Unknown {
                reason: UnknownReason::NewType,
                raw: renamed
            })
        );
        renamed_any += 1;
    }
    assert!(renamed_any > 100);
}

/// Renames the `type` of every content block, stream event, delta and streamed block.
fn rename_nested_types(line: &mut Value) -> bool {
    let mut renamed = false;
    let mut rename = |v: &mut Value| {
        if v.get("type").is_some() {
            v["type"] = json!("hive_injected_nested");
            renamed = true;
        }
    };
    if let Some(Value::Array(blocks)) = line.pointer_mut("/message/content") {
        blocks.iter_mut().for_each(&mut rename);
    }
    for pointer in ["/event/delta", "/event/content_block"] {
        if let Some(v) = line.pointer_mut(pointer) {
            rename(v);
        }
    }
    if line.pointer("/event/delta").is_none()
        && let Some(v) = line.get_mut("event")
    {
        rename(v);
    }
    renamed
}

#[test]
fn new_nested_types_keep_the_line_but_mark_it() {
    let mut checked = 0;
    for line in recorded_lines() {
        let mut changed = line.clone();
        if !rename_nested_types(&mut changed) {
            continue;
        }
        let before = parse_value(&line);
        let after = parse_value(&changed);
        assert_eq!(after.kind(), before.kind(), "{changed}");
        assert!(!after.is_fully_known(), "{changed} gave {after:?}");
        checked += 1;
    }
    assert!(checked > 400);
}

/// Swaps every leaf for a value of another JSON type, or drops it to null.
fn retype(value: &mut Value, to_null: bool) {
    match value {
        Value::Object(map) => map.values_mut().for_each(|v| retype(v, to_null)),
        Value::Array(items) => items.iter_mut().for_each(|v| retype(v, to_null)),
        leaf if to_null => *leaf = Value::Null,
        Value::String(_) => *value = json!(7),
        Value::Number(_) | Value::Bool(_) => *value = json!("seven"),
        Value::Null => *value = Value::Object(Map::new()),
    }
}

#[test]
fn changed_field_types_never_panic() {
    for line in recorded_lines() {
        for to_null in [false, true] {
            let mut changed = line.clone();
            retype(&mut changed, to_null);
            // Restore the discriminators so the typed paths run on the broken fields.
            for pointer in ["/type", "/subtype", "/request/subtype", "/response/subtype"] {
                if let (Some(slot), Some(original)) =
                    (changed.pointer_mut(pointer), line.pointer(pointer))
                {
                    *slot = original.clone();
                }
            }
            let event = parse_value(&changed);
            assert!(!matches!(event, Event::NotJson { .. }));
        }
    }
}

#[test]
fn cut_lines_are_not_json() {
    for line in recorded_lines() {
        let text = serde_json::to_string(&line).unwrap();
        for tenth in 1..10 {
            let mut cut = text.len() * tenth / 10;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            assert!(
                matches!(parse(&text[..cut]), Event::NotJson { .. }),
                "{}",
                &text[..cut]
            );
        }
    }
}
