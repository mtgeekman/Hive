//! Replays every recorded line through the parser and the encoder.
//!
//! Out lines (the CLI's stdout) must each parse to a fully known event of the recorded type.
//! In lines (what the Phase 0 harness wrote) must each be what Hive's encoder writes for the
//! same message, so Hive's stdin matches what the CLI was recorded answering.

mod common;

use std::collections::{BTreeMap, HashMap};

use hive_protocol::outbound::{Attachment, Outbound, UserInput};
use hive_protocol::{
    Answer, CliRequest, CliRequestKind, Event, PermissionAnswer, PermissionRequest, Request, parse,
};
use serde_json::{Value, json};

use common::{Row, fixture_dirs, rows};

/// The recorded `type`, or `system/<subtype>` for system lines.
fn recorded_kind(msg: &Value) -> String {
    let kind = msg["type"].as_str().unwrap();
    match kind {
        "system" => format!("system/{}", msg["subtype"].as_str().unwrap()),
        _ => kind.to_owned(),
    }
}

#[test]
fn every_recorded_cli_line_parses_to_a_known_event() {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for dir in fixture_dirs() {
        for row in rows(&dir).iter().filter(|r| r.dir == "out") {
            let line = serde_json::to_string(&row.msg).unwrap();
            let event = parse(&line);
            assert!(
                event.is_fully_known(),
                "{}: not fully known: {event:?}",
                row.probe
            );
            assert_eq!(event.kind(), recorded_kind(&row.msg), "{}", row.probe);
            *seen.entry(event.kind().to_owned()).or_default() += 1;
        }
    }
    // Every type Phase 0 recorded on 2.1.296 is modeled and was exercised here.
    let kinds: Vec<&str> = seen.keys().map(String::as_str).collect();
    assert_eq!(
        kinds,
        [
            "assistant",
            "control_request",
            "control_response",
            "rate_limit_event",
            "result",
            "stream_event",
            "system/background_tasks_changed",
            "system/init",
            "system/status",
            "system/task_notification",
            "system/task_started",
            "system/task_updated",
            "system/thinking_tokens",
            "user",
        ]
    );
}

#[test]
fn recorded_permission_requests_are_read_whole() {
    let mut requests = 0;
    for dir in fixture_dirs() {
        for row in rows(&dir).iter().filter(|r| r.dir == "out") {
            let Event::ControlRequest(request) = parse(&row.msg.to_string()) else {
                continue;
            };
            let CliRequestKind::CanUseTool(permission) = &request.kind else {
                panic!("{}: {:?}", row.probe, request.kind)
            };
            assert!(permission.tool_use_id.is_some(), "{}", row.probe);
            // The Bash requests suggested rules; p19b's Monitor request suggested none, so it
            // gets no "Always allow".
            let rules = match permission.tool_name.as_str() {
                "Bash" => true,
                "Monitor" => false,
                other => panic!("{}: {other}", row.probe),
            };
            assert_eq!(permission.can_allow_always(), rules, "{}", row.probe);
            requests += 1;
        }
    }
    assert!(requests >= 4, "p11, p12, p13 and p19b each recorded one");
}

/// What Hive's encoder writes for the message a recorded in line carried. `None` for the one
/// deliberately unsupported request p03 sends.
fn rebuild(row: &Row, permission: Option<&CliRequest>) -> Option<Outbound> {
    let msg = &row.msg;
    match msg["type"].as_str().unwrap() {
        "control_request" => {
            let field = |name: &str| msg["request"][name].as_str().unwrap().to_owned();
            let request = match msg["request"]["subtype"].as_str().unwrap() {
                "initialize" => Request::Initialize,
                "interrupt" => Request::Interrupt,
                "set_permission_mode" => Request::SetPermissionMode {
                    mode: field("mode"),
                },
                "set_model" => Request::SetModel {
                    model: field("model"),
                },
                "get_settings" => Request::GetSettings,
                "get_context_usage" => Request::GetContextUsage,
                "mcp_status" => Request::McpStatus,
                "no_such_subtype" => return None,
                other => panic!("{}: unrecorded request {other}", row.probe),
            };
            Some(Outbound::Request {
                request_id: msg["request_id"].as_str().unwrap().to_owned(),
                request,
            })
        }
        "control_response" => {
            let cli_request = permission.expect("an answer follows a permission request");
            let CliRequestKind::CanUseTool(request) = &cli_request.kind else {
                panic!()
            };
            let response = &msg["response"]["response"];
            let answer = match (
                response["behavior"].as_str().unwrap(),
                response.get("updatedPermissions").is_some(),
            ) {
                ("allow", false) => PermissionAnswer::allow(request),
                ("allow", true) => PermissionAnswer::allow_always(request),
                ("deny", _) => PermissionAnswer::deny(response["message"].as_str().unwrap()),
                other => panic!("{}: {other:?}", row.probe),
            };
            Some(Outbound::Answer(Answer::permission(cli_request, answer)))
        }
        "user" => {
            let content = &msg["message"]["content"];
            let input = match content {
                Value::String(text) => UserInput::text(text.clone()),
                Value::Array(blocks) => user_input(blocks),
                other => panic!("{}: {other}", row.probe),
            };
            Some(Outbound::User(input))
        }
        other => panic!("{}: unrecorded in line {other}", row.probe),
    }
}

fn user_input(blocks: &[Value]) -> UserInput {
    let mut input = UserInput::text("");
    for block in blocks {
        let source = &block["source"];
        let text = |v: &Value| v.as_str().unwrap().to_owned();
        match block["type"].as_str().unwrap() {
            "text" => input.text = text(&block["text"]),
            "image" => input.attachments.push(Attachment::Image {
                media_type: text(&source["media_type"]),
                data_base64: text(&source["data"]),
            }),
            "document" => input.attachments.push(Attachment::TextDocument {
                title: block["title"].as_str().map(str::to_owned),
                text: text(&source["data"]),
            }),
            other => panic!("unrecorded block {other}"),
        }
    }
    input
}

/// The recorded answer as Hive sends it: p13 recorded "Always allow" sending all three
/// suggestions, which also switched the session to `acceptEdits`; Hive sends only `addRules`.
fn as_hive_sends(msg: &Value) -> Value {
    let mut msg = msg.clone();
    if let Some(Value::Array(rules)) = msg.pointer_mut("/response/response/updatedPermissions") {
        rules.retain(|s| s["type"] == "addRules");
    }
    msg
}

#[test]
fn hive_writes_what_the_recordings_sent() {
    let mut checked: BTreeMap<&str, usize> = BTreeMap::new();
    for dir in fixture_dirs() {
        let mut permission: HashMap<String, CliRequest> = HashMap::new();
        for row in rows(&dir) {
            let key = format!("{}/{}", row.probe, row.proc_name);
            if row.dir == "out" {
                if let Event::ControlRequest(request) = parse(&row.msg.to_string()) {
                    permission.insert(key, request);
                }
                continue;
            }
            let Some(outbound) = rebuild(&row, permission.get(&key)) else {
                continue;
            };
            assert_eq!(
                outbound.to_value(),
                as_hive_sends(&row.msg),
                "{}",
                row.probe
            );
            let name = match &outbound {
                Outbound::User(_) => "user",
                Outbound::Request { .. } => "request",
                Outbound::Answer(_) => "answer",
            };
            *checked.entry(name).or_default() += 1;
        }
    }
    assert!(checked["user"] > 0 && checked["request"] > 0 && checked["answer"] >= 4);
}

#[test]
fn always_allow_drops_only_the_non_rule_suggestions() {
    let request: PermissionRequest = serde_json::from_value(json!({
        "tool_name": "Bash", "input": {},
        "permission_suggestions": [{"type": "addRules", "rules": []}, {"type": "setMode"}]
    }))
    .unwrap();
    assert_eq!(
        request.always_rules(),
        vec![json!({"type": "addRules", "rules": []})]
    );
}
