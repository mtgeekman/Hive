//! Phase 7b.6 code review: the preview tools' findings in the engine, at the session's own level.

use std::time::Instant;

use hive_protocol::parse;
use serde_json::json;

use super::phase7b6_tests::{call, live, preview};
use super::session::Effect;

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

/// Review finding 7: allowing a host opens every page waiting on it, not only the card answered.
#[test]
fn rv7_allowing_a_host_opens_every_page_waiting_on_it() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    for (request, id, url) in [
        ("c1", 2, "https://docs.example/a"),
        ("c2", 3, "https://other.example/"),
        ("c3", 4, "https://docs.example/b"),
    ] {
        s.on_event(call(request, id, "navigate", json!({ "url": url })), now);
    }
    assert_eq!(s.state.sites.len(), 3);
    let opened = s.answer_site("c1", true).unwrap();
    let requests: Vec<&str> = opened
        .iter()
        .map(|e| match e {
            Effect::Preview { request_id, .. } => request_id.as_str(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(requests, ["c1", "c3"]);
    let hosts: Vec<&str> = s.state.sites.iter().map(|c| c.host.as_str()).collect();
    assert_eq!(hosts, ["other.example"], "another host still asks");
    assert!(s.answer_site("c3", true).is_err(), "answered with c1");
    // A refusal is the one card's: the next page on that host asks again.
    let refused = s.answer_site("c2", false).unwrap();
    assert_eq!(refused.len(), 1);
}
