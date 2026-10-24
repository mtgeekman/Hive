//! Phase 7b.3 review findings in the engine: a context read that failed left the right panel
//! saying it was reading, since only the composer's notice said why (RV3).

use std::time::{Duration, Instant};

use hive_protocol::parse;
use serde_json::json;

use super::session::{Effect, LiveSession};

/// Sends a context read and returns its request id.
fn asked(s: &mut LiveSession, now: Instant) -> String {
    match s.read_context(now).as_slice() {
        [Effect::Send(hive_protocol::Outbound::Request { request_id, .. })] => request_id.clone(),
        other => panic!("{other:?}"),
    }
}

fn reply(id: &str, response: serde_json::Value) -> hive_protocol::Event {
    let mut response = response;
    response["request_id"] = json!(id);
    parse(&json!({"type": "control_response", "response": response}).to_string())
}

#[test]
fn rv3_a_context_read_the_cli_refuses_says_why_and_the_next_ask_clears_it() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let id = asked(&mut s, now);
    s.on_event(
        reply(&id, json!({"subtype": "error", "error": "not now"})),
        now,
    );
    let failed = s.state.context_failed.clone().unwrap();
    assert!(failed.contains("not now"), "{failed}");
    asked(&mut s, now);
    assert_eq!(s.state.context_failed, None);
}

#[test]
fn rv3_an_answer_hive_cannot_read_says_so() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let id = asked(&mut s, now);
    s.on_event(
        reply(
            &id,
            json!({"subtype": "success", "response": {"totals": 5}}),
        ),
        now,
    );
    assert!(s.state.context_failed.is_some());
}

#[test]
fn rv3_a_context_read_with_no_answer_in_time_says_so() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    asked(&mut s, now);
    s.tick(now + Duration::from_secs(31), Duration::from_secs(30));
    let failed = s.state.context_failed.clone().unwrap();
    assert!(failed.contains("did not answer"), "{failed}");
    // Another request timing out leaves it alone.
    let mut other = LiveSession::new("t", now);
    other.read_effort(now);
    other.tick(now + Duration::from_secs(31), Duration::from_secs(30));
    assert_eq!(other.state.context_failed, None);
}
