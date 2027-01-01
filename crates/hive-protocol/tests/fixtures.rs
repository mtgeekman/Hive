//! Replays every recorded line through the parser and the encoder.
//!
//! Out lines (the CLI's stdout) must each parse to a fully known event of the recorded type.
//! In lines (what the Phase 0 harness wrote) must each be what Hive's encoder writes for the
//! same message, so Hive's stdin matches what the CLI was recorded answering.

mod common;

use std::collections::{BTreeMap, HashMap};

use hive_protocol::outbound::Outbound;
use hive_protocol::{
    Answer, CliRequest, CliRequestKind, Event, PermissionRequest, TESTED, Version, parse,
};
use serde_json::{Value, json};

use common::{Row, answer_from, fixture_dirs, request_from, rows, user_input_from};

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
    // Every type recorded is modeled and was exercised here: Phase 0's on 2.1.296, and
    // system/task_progress (p27), command_lifecycle (p28), system/bridge_state and
    // system/post_turn_summary (p35), first recorded on 2.1.305; control_cancel_request and
    // system/task_summary (p44), on 2.1.316; system/compact_boundary (p52, a /compact on a local
    // server's session), on 2.1.322; prompt_suggestion (p55), on 2.1.346.
    let kinds: Vec<&str> = seen.keys().map(String::as_str).collect();
    assert_eq!(
        kinds,
        [
            "assistant",
            "command_lifecycle",
            "control_cancel_request",
            "control_request",
            "control_response",
            "prompt_suggestion",
            "rate_limit_event",
            "result",
            "stream_event",
            "system/background_tasks_changed",
            "system/bridge_state",
            "system/compact_boundary",
            "system/init",
            "system/post_turn_summary",
            "system/status",
            "system/task_notification",
            "system/task_progress",
            "system/task_started",
            "system/task_summary",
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
            let permission = match &request.kind {
                CliRequestKind::CanUseTool(permission) => permission,
                // p36's and p37's host tool servers, read in mcp_messages_are_read_whole.
                CliRequestKind::McpMessage { .. } => continue,
                // p54's MCP server's question, read in elicitations_are_read_whole.
                CliRequestKind::Elicitation(_) => continue,
                other => panic!("{}: {other:?}", row.probe),
            };
            assert!(permission.tool_use_id.is_some(), "{}", row.probe);
            // The Bash requests suggested rules; p19b's Monitor request suggested none, so it
            // gets no "Always allow"; p29's AskUserQuestion requests ask the user, and only they
            // say so. p36's and p37's tools are their host servers', and say which. p44 on
            // 2.1.322 ran the user's command through the PowerShell tool, whose request
            // suggested no rule.
            let (rules, asks) = match permission.tool_name.as_str() {
                "Bash" => (true, false),
                "Monitor" | "Write" | "PowerShell" => (false, false),
                "AskUserQuestion" => (false, true),
                "mcp__hive-preview__navigate" | "mcp__hive-preview__screenshot" => (true, false),
                "mcp__hive-project__read_notes" | "mcp__hive-project__propose_notes" => {
                    (true, false)
                }
                // p56 (2.1.353): a read-only local agent's message for its parent.
                "mcp__hive-agent__message_parent" => (true, false),
                other => panic!("{}: {other}", row.probe),
            };
            for server in ["hive-preview", "hive-project", "hive-agent"] {
                let hosted = permission
                    .tool_name
                    .starts_with(&format!("mcp__{server}__"));
                assert_eq!(permission.from_host_server(server), hosted, "{}", row.probe);
            }
            assert_eq!(permission.can_allow_always(), rules, "{}", row.probe);
            assert_eq!(permission.requires_user_interaction, asks, "{}", row.probe);
            requests += 1;
        }
    }
    assert!(
        requests >= 10,
        "p11, p12, p13 and p19b each recorded one, p29, p36 and p37 two"
    );
}

#[test]
fn mcp_messages_are_read_whole() {
    let mut versions = 0;
    for dir in fixture_dirs() {
        let mut asked: Vec<String> = Vec::new();
        // p56's agent server (2.1.353) is checked on its own below.
        let mut agent: Vec<String> = Vec::new();
        for row in rows(&dir).iter().filter(|r| r.dir == "out") {
            let Event::ControlRequest(request) = parse(&row.msg.to_string()) else {
                continue;
            };
            if let CliRequestKind::McpMessage { server, message } = &request.kind {
                assert!(request.automatic_answer().is_none(), "{}", row.probe);
                let said = format!("{server} {}", message["method"].as_str().unwrap());
                if row.probe.contains("p56-") {
                    agent.push(said);
                } else {
                    asked.push(said);
                }
            }
        }
        // p56 (2026-12-20): a read-only agent's hive-agent is shaken hands with, listed and called.
        if !agent.is_empty() {
            assert_eq!(
                agent,
                [
                    "hive-agent initialize",
                    "hive-agent notifications/initialized",
                    "hive-agent tools/list",
                    "hive-agent tools/call",
                ],
                "{}",
                dir.display()
            );
        }
        if asked.is_empty() {
            continue;
        }
        versions += 1;
        // p36: the handshake (whose notification the CLI also waits on), the tools, and a call to
        // each of the two tools. p37: two servers' handshakes and tool lists asked at once, each
        // step in the order initialize named them, then two calls to hive-project's tools.
        assert_eq!(
            asked,
            [
                "hive-preview initialize",
                "hive-preview notifications/initialized",
                "hive-preview tools/list",
                "hive-preview tools/call",
                "hive-preview tools/call",
                "hive-preview initialize",
                "hive-project initialize",
                "hive-preview notifications/initialized",
                "hive-project notifications/initialized",
                "hive-preview tools/list",
                "hive-project tools/list",
                "hive-project tools/call",
                "hive-project tools/call",
            ],
            "{}",
            dir.display()
        );
    }
    assert_eq!(
        versions, 11,
        "p36 and p37 are on 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325, 2.1.332, 2.1.346, 2.1.353, 2.1.356 and 2.1.358"
    );
}

/// p54 (2.1.325, 2.1.332, 2.1.346, 2.1.353, 2.1.356 and 2.1.358, 7b.35): each MCP server's question the CLI handed over is read whole: the server
/// that asks, its message, the form mode, the schema and the order of its fields.
#[test]
fn elicitations_are_read_whole() {
    let mut asked = 0;
    for dir in fixture_dirs() {
        for row in rows(&dir).iter().filter(|r| r.dir == "out") {
            let Event::ControlRequest(request) = parse(&row.msg.to_string()) else {
                continue;
            };
            let CliRequestKind::Elicitation(elicit) = &request.kind else {
                continue;
            };
            assert_eq!(elicit.server, "hive-ask", "{}", row.probe);
            assert_eq!(elicit.mode.as_deref(), Some("form"));
            assert!(!elicit.message.is_empty());
            assert_eq!(elicit.property_order, ["colour", "note", "loud"]);
            assert_eq!(elicit.requested_schema["required"], json!(["colour"]));
            asked += 1;
        }
    }
    assert_eq!(
        asked, 12,
        "p54 asked twice on each of 2.1.325, 2.1.332, 2.1.346, 2.1.353, 2.1.356 and 2.1.358: one accepted, one declined"
    );
}

/// What Hive's encoder writes for the message a recorded in line carried, with the recorded
/// request id. `None` for the one deliberately unsupported request p03 sends.
fn rebuild(row: &Row, permission: Option<&CliRequest>) -> Option<Outbound> {
    let msg = &row.msg;
    Some(match msg["type"].as_str().unwrap() {
        "control_request" => Outbound::Request {
            request_id: msg["request_id"].as_str().unwrap().to_owned(),
            request: request_from(msg)?,
        },
        "control_response" => {
            let cli_request = permission.expect("an answer names a request the CLI asked");
            match &cli_request.kind {
                // A host tool server's reply goes back as it was given (p36).
                CliRequestKind::McpMessage { .. } => Outbound::Answer(Answer::mcp(
                    &cli_request.request_id,
                    msg["response"]["response"]["mcp_response"].clone(),
                )),
                // An MCP server's question gets its recorded answer (p54, 7b.35).
                CliRequestKind::Elicitation(_) => Outbound::Answer(Answer::elicitation(
                    &cli_request.request_id,
                    common::elicit_answer_from(msg),
                )),
                _ => Outbound::Answer(Answer::permission(
                    cli_request,
                    answer_from(msg, cli_request),
                )),
            }
        }
        "user" => Outbound::User(user_input_from(msg)),
        other => panic!("{}: unrecorded in line {other}", row.probe),
    })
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
        // The CLI's requests by id: p37 recorded two asked at once, each answered by its id.
        let mut asked: HashMap<String, CliRequest> = HashMap::new();
        for row in rows(&dir) {
            // p45 asks with keep_session_on_exit to see what it does, which Hive does not send:
            // the session stays listed but disconnected (item 148, 2026-11-01).
            if row.probe.ends_with("p45-remote-keep-session") {
                continue;
            }
            if row.dir == "out" {
                if let Event::ControlRequest(request) = parse(&row.msg.to_string()) {
                    let key = format!("{}/{}/{}", row.probe, row.proc_name, request.request_id);
                    asked.insert(key, request);
                }
                continue;
            }
            let answered = row.msg["response"]["request_id"]
                .as_str()
                .unwrap_or_default();
            let key = format!("{}/{}/{answered}", row.probe, row.proc_name);
            let Some(outbound) = rebuild(&row, asked.get(&key)) else {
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

#[test]
fn the_tested_set_is_the_recorded_fixture_folders() {
    let mut recorded: Vec<Version> = fixture_dirs()
        .iter()
        .map(|dir| {
            let name = dir.file_name().unwrap().to_str().unwrap();
            Version::parse(name.strip_prefix("cli-").unwrap()).expect(name)
        })
        .collect();
    recorded.sort();
    let mut tested = TESTED.to_vec();
    tested.sort();
    assert_eq!(recorded, tested);
}
