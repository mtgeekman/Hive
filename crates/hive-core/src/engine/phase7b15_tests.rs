//! Phase 7b.15, item 148: probe p44. A permission asked in a turn from another device comes to both
//! sides; once it is answered on the other, the CLI withdraws it here with a
//! `control_cancel_request`, and the card goes.

use std::path::Path;
use std::time::Instant;

use super::Choice;
use super::phase7b6_tests::live;

/// The lines p44 recorded of `kind`, from the process, as the CLI wrote them.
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

fn asked() -> String {
    recorded("control_request")
        .into_iter()
        .find(|line| line.contains("can_use_tool"))
        .expect("p44 asks")
}

#[test]
fn a_permission_answered_on_the_other_device_takes_its_card_away() {
    let now = Instant::now();
    let (mut s, _) = live(false, now);
    s.on_event(hive_protocol::parse(&asked()), now);
    assert_eq!(s.state.cards.len(), 1, "the card comes up here too");
    assert!(s.state.needs_you());
    let request_id = s.state.cards[0].request_id.clone();
    let cancel = &recorded("control_cancel_request")[0];
    s.changed = false;
    s.on_event(hive_protocol::parse(cancel), now);
    assert!(s.state.cards.is_empty(), "withdrawn");
    assert!(
        s.changed,
        "and said: the UI and the badge read what is published"
    );
    assert!(!s.state.needs_you());
    let late = s.answer(&request_id, Choice::Allow, now);
    assert!(late.is_err(), "a late click sends the CLI nothing");
}

#[test]
fn a_cancel_of_another_request_leaves_the_card() {
    let now = Instant::now();
    let (mut s, _) = live(false, now);
    s.on_event(hive_protocol::parse(&asked()), now);
    let other = serde_json::json!({"type": "control_cancel_request", "request_id": "other"});
    s.on_event(hive_protocol::parse(&other.to_string()), now);
    assert_eq!(s.state.cards.len(), 1);
    assert!(s.state.needs_you());
}
