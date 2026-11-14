//! Phase 7b.3 in the engine: a notice set while the process lives (an API error's) stayed until the
//! process was started again, so a session that went on kept saying its reply had failed
//! (issue 2026-10-23); it now clears when the user sends the next message. And the plan's usage
//! limits, which the CLI's rate limit line carries, are handed on for the top bar.

use std::time::Instant;

use hive_protocol::{UserInput, parse};
use serde_json::json;

use super::session::{Effect, LiveSession};

/// The assistant line the CLI writes when the model's reply failed.
fn failed_reply() -> hive_protocol::Event {
    parse(
        &json!({"type": "assistant", "error": "server_error", "session_id": "s",
                "message": {"id": "m1", "model": "<synthetic>", "role": "assistant",
                            "content": [{"type": "text", "text": "API Error: 500"}]}})
        .to_string(),
    )
}

fn message(text: &str) -> UserInput {
    UserInput {
        text: text.into(),
        attachments: Vec::new(),
        uuid: Some(format!("u-{text}")),
    }
}

#[test]
fn an_api_errors_notice_clears_when_the_next_message_is_sent() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(failed_reply(), now);
    assert_eq!(
        s.state.notice.as_deref(),
        Some("The model's reply failed: server_error")
    );
    s.prompt(message("try again"), now);
    assert_eq!(s.state.notice, None);
}

#[test]
fn until_then_the_notice_stays_through_the_turns_end() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(failed_reply(), now);
    s.on_event(
        parse(
            &json!({"type": "result", "subtype": "success", "is_error": true, "session_id": "s",
                    "result": "API Error: 500", "total_cost_usd": 0.0})
            .to_string(),
        ),
        now,
    );
    assert!(
        s.state.notice.is_some(),
        "the turn ended on the error; it still says so"
    );
}

/// A process writes the CLI's rate limit line about once, after a reply has streamed; it carries
/// the plan's usage windows (p10, 2.1.305): the session hands them on for the shell, whatever
/// its state.
#[test]
fn a_rate_limit_line_hands_on_the_plans_usage() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let line = |info: serde_json::Value| {
        parse(
            &json!({"type": "rate_limit_event", "uuid": "u", "session_id": "s",
                    "rate_limit_info": info})
            .to_string(),
        )
    };
    let effects = s.on_event(
        line(json!({"status": "allowed", "unifiedWindows": {
            "five_hour": {"utilization": 0.03, "resetsAt": 1792635000},
            "seven_day": {"utilization": 0.52, "resetsAt": 1792764000}}})),
        now,
    );
    let usage: Vec<_> = effects
        .into_iter()
        .filter_map(|e| match e {
            Effect::Usage(windows) => Some(windows),
            _ => None,
        })
        .collect();
    assert_eq!(usage.len(), 1);
    assert_eq!(usage[0].five_hour.unwrap().utilization, 0.03);
    assert_eq!(usage[0].seven_day.unwrap().resets_at, Some(1792764000));
    // A line without the windows hands on nothing.
    let none = s.on_event(line(json!({"status": "allowed"})), now);
    assert!(!none.iter().any(|e| matches!(e, Effect::Usage(_))));
}

#[test]
fn the_plans_usage_is_kept_as_a_share_and_epoch_seconds() {
    let windows = hive_protocol::event::UsageWindows {
        five_hour: Some(hive_protocol::event::UsageWindow {
            utilization: 0.034,
            resets_at: Some(1792635000),
        }),
        seven_day: Some(hive_protocol::event::UsageWindow {
            utilization: 1.7,
            resets_at: Some(-5),
        }),
        seven_day_overage_included: None,
    };
    let usage = super::PlanUsage::read(&windows, 1_792_600_000_000);
    let five = usage.five_hour.unwrap();
    assert_eq!((five.used, five.resets_at), (0.034, Some(1792635000)));
    // What cannot be a share or a time is not shown as one.
    let seven = usage.seven_day.unwrap();
    assert_eq!((seven.used, seven.resets_at), (1.0, None));
    assert_eq!(usage.seen_ms, 1_792_600_000_000);
}

/// The breakdown is asked for once at a time: a second ask while one is on its way sends nothing,
/// and its answer is handed on as the breakdown.
#[test]
fn the_context_is_read_once_at_a_time_and_its_answer_handed_on() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let sent = s.read_context(now);
    let id = match sent.as_slice() {
        [
            Effect::Send(hive_protocol::Outbound::Request {
                request_id,
                request,
            }),
        ] => {
            assert_eq!(*request, hive_protocol::Request::GetContextUsage);
            request_id.clone()
        }
        other => panic!("{other:?}"),
    };
    assert!(s.read_context(now).is_empty(), "one is on its way");
    let answer = parse(
        &json!({"type": "control_response", "response": {"subtype": "success", "request_id": id,
                "response": {"totalTokens": 24436, "maxTokens": 1000000,
                             "categories": [{"name": "Messages", "tokens": 3949, "kind": "used"}]}}})
        .to_string(),
    );
    let effects = s.on_event(answer, now);
    let usage: Vec<_> = effects
        .iter()
        .filter_map(|e| match e {
            Effect::Context(usage) => Some(usage),
            _ => None,
        })
        .collect();
    assert_eq!(usage.len(), 1);
    assert_eq!(usage[0].total_tokens, 24436);
    // Answered, it can be asked again.
    assert_eq!(s.read_context(now).len(), 1);
}

#[test]
fn the_breakdown_lists_the_parts_the_messages_by_kind_and_the_largest_skills_first() {
    let usage: hive_protocol::control::ContextUsage = serde_json::from_value(json!({
        "totalTokens": 24436, "maxTokens": 1000000, "autoCompactThreshold": 967000,
        "categories": [
            {"name": "System prompt", "tokens": 3276, "kind": "used"},
            {"name": "System tools (deferred)", "tokens": 15502, "kind": "deferred"},
            {"name": "Free space", "tokens": 942564, "kind": "free"},
            {"name": "Odd", "tokens": 1}],
        "messageBreakdown": {"toolCallTokens": 0, "toolResultTokens": 12, "attachmentTokens": 26501,
                             "assistantMessageTokens": 7, "userMessageTokens": 6},
        "skills": {"skillFrontmatter": [{"name": "loop", "tokens": 115}, {"name": "dataviz", "tokens": 482}]}
    }))
    .unwrap();
    let b = super::ContextBreakdown::read("s", &usage, 9);
    assert_eq!(
        (
            b.session.as_str(),
            b.total,
            b.max,
            b.auto_compact_at,
            b.read_ms
        ),
        ("s", 24436, 1000000, Some(967000), 9)
    );
    let parts: Vec<(&str, u64, &str)> = b
        .parts
        .iter()
        .map(|p| (p.name.as_str(), p.tokens, p.kind.as_str()))
        .collect();
    assert_eq!(
        parts,
        [
            ("System prompt", 3276, "used"),
            ("System tools (deferred)", 15502, "deferred"),
            ("Free space", 942564, "free"),
            ("Odd", 1, "used")
        ]
    );
    // The largest kinds first; kinds with none are left out.
    let messages: Vec<(&str, u64)> = b
        .messages
        .iter()
        .map(|p| (p.name.as_str(), p.tokens))
        .collect();
    assert_eq!(
        messages,
        [
            ("Attachments", 26501),
            ("Tool results", 12),
            ("Claude's replies", 7),
            ("Your messages", 6)
        ]
    );
    let skills: Vec<&str> = b.skills.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(skills, ["dataviz", "loop"]);
}
