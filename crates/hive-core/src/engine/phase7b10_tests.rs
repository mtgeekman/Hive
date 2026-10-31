//! Phase 7b.10: the sites the preview tools never act on, at the session's own level (spec,
//! pillar 3's amendment of 2026-10-30).

use std::time::Instant;

use serde_json::json;

use super::SiteAnswer;
use super::phase7b6_tests::{call, live, preview, replied};
use super::session::Effect;

/// The error a tool's reply carries.
fn error_of(effects: &[Effect], request_id: &str) -> String {
    let reply = replied(effects, request_id);
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    reply["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn closed_a_navigate_there_is_refused_and_no_card_asks() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let effects = s.on_event(
        call(
            "c1",
            2,
            "navigate",
            json!({"url": "https://claude.ai/artifact/x"}),
        ),
        now,
    );
    let why = error_of(&effects, "c1");
    assert!(why.contains("claude.ai"), "{why}");
    assert!(s.state.sites.is_empty(), "no card asks");
    assert!(!s.state.needs_you());
}

#[test]
fn closed_an_open_tab_there_is_refused_too() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let effects = s.on_event(
        call(
            "c1",
            2,
            "open_tab",
            json!({"url": "https://console.anthropic.com/"}),
        ),
        now,
    );
    assert!(error_of(&effects, "c1").contains("console.anthropic.com"));
    assert!(s.state.sites.is_empty());
}

#[test]
fn closed_always_allow_does_not_reach_them() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    s.set_any_host(true);
    let effects = s.on_event(
        call(
            "c1",
            2,
            "navigate",
            json!({"url": "https://claude.ai/settings"}),
        ),
        now,
    );
    error_of(&effects, "c1");
    // Any other host still goes straight through, as it did.
    let effects = s.on_event(
        call("c2", 3, "navigate", json!({"url": "https://example.com/"})),
        now,
    );
    assert_eq!(preview(&effects).0, "c2");
}

/// A card's Always allow, then a later try at a closed site, within the one run.
#[test]
fn closed_a_card_allowed_always_leaves_them_shut() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    s.on_event(
        call("c1", 2, "navigate", json!({"url": "https://example.com/"})),
        now,
    );
    assert_eq!(s.state.sites.len(), 1);
    assert_eq!(
        preview(&s.answer_site("c1", SiteAnswer::Always).unwrap()).0,
        "c1"
    );
    let effects = s.on_event(
        call("c2", 3, "navigate", json!({"url": "https://claude.com/"})),
        now,
    );
    error_of(&effects, "c2");
}

/// A pin on what the rule leaves alone: another host still asks on a card.
#[test]
fn closed_another_host_still_asks() {
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let effects = s.on_event(
        call("c1", 2, "navigate", json!({"url": "https://notclaude.ai/"})),
        now,
    );
    assert!(effects.is_empty(), "{effects:?}");
    assert_eq!(s.state.sites[0].host, "notclaude.ai");
}
