//! Phase 7b.22 in the engine: each test names the item it pins.

use std::path::Path;
use std::time::{Duration, Instant};

use super::phase7b6_tests::live;

/// The lines probe p44 recorded of `kind`, from the process, as the CLI wrote them.
fn recorded(kind: &str) -> Vec<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/cli-2.1.316/stream/p44-remote-permission.jsonl");
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|row| row["dir"] == "out" && row["msg"]["type"] == kind)
        .map(|row| row["msg"].to_string())
        .collect()
}

/// Item 229: a card the CLI withdraws (answered on another device, p44) leaves a decision saying
/// so, with how long it waited, as an answered card does.
#[test]
fn a_withdrawn_card_leaves_a_decision_with_its_wait() {
    let now = Instant::now();
    let (mut s, _) = live(false, now);
    let asked = recorded("control_request")
        .into_iter()
        .find(|line| line.contains("can_use_tool"))
        .expect("p44 asks");
    s.on_event(hive_protocol::parse(&asked), now);
    let card = s.state.cards[0].clone();
    s.state.cards[0].since_ms = card.since_ms.saturating_sub(4_000);
    let cancel = &recorded("control_cancel_request")[0];
    s.on_event(hive_protocol::parse(cancel), now + Duration::from_millis(1));
    assert!(s.state.cards.is_empty());
    let decision = s.state.decisions.last().expect("a decision");
    assert_eq!(decision.choice, "elsewhere");
    assert_eq!(decision.tool, card.tool);
    assert_eq!(decision.tool_use_id, card.tool_use_id);
    assert!(decision.waited_ms >= 4_000, "{}", decision.waited_ms);
}

/// Item 229: a cancel naming no card here leaves no decision.
#[test]
fn a_cancel_of_no_card_leaves_no_decision() {
    let now = Instant::now();
    let (mut s, _) = live(false, now);
    let other = serde_json::json!({"type": "control_cancel_request", "request_id": "other"});
    s.on_event(hive_protocol::parse(&other.to_string()), now);
    assert!(s.state.decisions.is_empty());
}
