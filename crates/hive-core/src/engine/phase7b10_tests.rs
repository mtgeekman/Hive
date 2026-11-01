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
    let effects = s.on_call(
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
    let effects = s.on_call(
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
    let effects = s.on_call(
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
    let effects = s.on_call(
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
    s.on_call(
        call("c1", 2, "navigate", json!({"url": "https://example.com/"})),
        now,
    );
    assert_eq!(s.state.sites.len(), 1);
    assert_eq!(
        preview(&s.answer_site("c1", SiteAnswer::Always).unwrap()).0,
        "c1"
    );
    let effects = s.on_call(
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
    let effects = s.on_call(
        call("c1", 2, "navigate", json!({"url": "https://notclaude.ai/"})),
        now,
    );
    assert!(effects.is_empty(), "{effects:?}");
    assert_eq!(s.state.sites[0].host, "notclaude.ai");
}

/// A permission request as the CLI sends one, for `tool` with `input`.
fn asks(tool: &str, input: serde_json::Value) -> hive_protocol::Event {
    hive_protocol::parse(
        &json!({"type": "control_request", "request_id": "r1", "request": {
            "subtype": "can_use_tool", "tool_name": tool, "display_name": tool,
            "input": input, "tool_use_id": "toolu_1", "permission_suggestions": []}})
        .to_string(),
    )
}

/// Re-review finding 1: a publish of many files passes the preview's limit, and a cut input reads
/// as no publish at all, with `force` past the cut. An Artifact card holds its whole input.
#[test]
fn a_publish_cards_input_is_not_cut() {
    let now = Instant::now();
    let (mut s, _) = live(false, now);
    let files: serde_json::Map<String, serde_json::Value> = (0..200)
        .map(|i| {
            (
                format!("file{i}.csv"),
                json!(format!("C:/data/file{i}.csv")),
            )
        })
        .collect();
    let input = json!({"title": "T", "file_path": "p.html", "files": files, "force": true});
    assert!(input.to_string().len() > crate::render::PREVIEW_BYTES);
    s.on_event(asks("Artifact", input.clone()), now);
    let kept: serde_json::Value = serde_json::from_str(&s.state.cards[0].input).unwrap();
    assert_eq!(kept, input);
}

/// 7b.14, item 140: past what a card can hold no card asks; the session and the user are told why.
#[test]
fn a_publish_too_large_for_its_card_is_refused_with_no_card() {
    let now = Instant::now();
    let (mut s, _) = live(false, now);
    let path = "x".repeat(super::session::ARTIFACT_CARD_MAX);
    let effects = s.on_event(asks("Artifact", json!({ "file_path": path })), now);
    assert!(s.state.cards.is_empty());
    assert!(!s.state.needs_you());
    let notice = s.state.notice.clone().unwrap();
    assert!(notice.contains("more than its card can show"), "{notice}");
    let (_, body) = super::phase7b6_tests::answered(&effects);
    let text = format!("{body:?}");
    assert!(text.contains("Deny"), "{text}");
}

/// One just under it still asks, whole.
#[test]
fn a_publish_under_the_limit_still_asks() {
    let now = Instant::now();
    let (mut s, _) = live(false, now);
    let path = "x".repeat(super::session::ARTIFACT_CARD_MAX - 100);
    assert!(
        s.on_event(asks("Artifact", json!({ "file_path": path })), now)
            .is_empty()
    );
    assert_eq!(s.state.cards.len(), 1);
}

/// A pin on what stays: any other tool's input is cut as it was.
#[test]
fn another_tools_card_input_is_still_cut() {
    let now = Instant::now();
    let (mut s, _) = live(false, now);
    let command = "x".repeat(crate::render::PREVIEW_BYTES * 2);
    s.on_event(asks("Bash", json!({"command": command})), now);
    assert_eq!(s.state.cards[0].input.len(), crate::render::PREVIEW_BYTES);
}
