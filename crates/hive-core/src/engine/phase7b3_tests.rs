//! Phase 7b.3 in the engine: a notice set while the process lives (an API error's) stayed until the
//! process was started again, so a session that went on kept saying its reply had failed
//! (issue 2026-10-23); it now clears when the user sends the next message.

use std::time::Instant;

use hive_protocol::{UserInput, parse};
use serde_json::json;

use super::session::LiveSession;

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
