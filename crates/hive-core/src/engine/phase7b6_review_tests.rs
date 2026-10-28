//! Phase 7b.6 code review: the preview tools' findings in the engine, at the session's own level.

use std::time::Instant;

use hive_protocol::parse;
use serde_json::json;

use super::phase7b6_tests::{call, live, preview};

fn turn_ends() -> hive_protocol::Event {
    parse(r#"{"type":"result","subtype":"success","session_id":"s"}"#)
}

fn agent_starts(id: &str, background: bool) -> hive_protocol::Event {
    parse(
        &json!({"type": "system", "subtype": "task_started", "task_id": id,
                "tool_use_id": format!("toolu_{id}"), "task_type": "local_agent",
                "is_backgrounded": background, "description": id})
        .to_string(),
    )
}

/// Review finding 1: a site card is its turn's, as a permission card is (review R4). Once the turn
/// ends (Stop, say) the CLI waits on it no more, so it goes, and nothing it asked can open after.
#[test]
fn rv1_a_site_card_ends_with_its_turn() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    s.on_event(
        call("c1", 2, "navigate", json!({"url": "https://example.com/"})),
        now,
    );
    assert_eq!(s.state.sites.len(), 1);
    s.on_event(turn_ends(), now);
    assert!(s.state.sites.is_empty(), "the card went with its turn");
    assert!(!s.state.needs_you() && !s.slot().blocked);
    assert!(
        s.answer_site("c1", true).is_err(),
        "an answer after the turn opens nothing"
    );
}

/// Review finding 1, its other side: while a subagent run in the background goes on, a site card
/// may be its, and the CLI still waits on it, so the turn's end leaves it. A pin on the fix's
/// limit: it passed before the fix, and fails if the turn's end clears every card.
#[test]
fn rv1_a_site_card_stays_while_a_background_agent_runs() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    s.on_event(agent_starts("a1", true), now);
    s.on_event(
        call("c1", 2, "navigate", json!({"url": "https://example.com/"})),
        now,
    );
    s.on_event(turn_ends(), now);
    assert_eq!(s.state.sites.len(), 1);
    assert_eq!(preview(&s.answer_site("c1", true).unwrap()).0, "c1");
}
