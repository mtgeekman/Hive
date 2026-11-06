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

/// Item 230: a `control_cancel_request` naming the `mcp_message` request a site card waits on
/// takes the card away, as the permission cancel (item 148) does. No recording holds one; the
/// message is built here (the user's decision, 2026-11-05).
#[test]
fn a_cancel_of_a_site_cards_request_takes_the_card_away() {
    use super::phase7b6_tests::call;
    let now = Instant::now();
    let (mut s, _) = live(true, now);
    let url = "https://example.com/";
    let asked = s.on_call(
        call("c2", 3, "open_tab", serde_json::json!({ "url": url })),
        now,
    );
    assert!(asked.is_empty());
    assert_eq!(s.state.sites.len(), 1);
    let cancel = serde_json::json!({"type": "control_cancel_request", "request_id": "c2"});
    s.changed = false;
    let sent = s.on_event(hive_protocol::parse(&cancel.to_string()), now);
    assert!(s.state.sites.is_empty(), "withdrawn");
    assert!(s.changed);
    assert!(!s.state.needs_you());
    assert!(sent.is_empty(), "the CLI asked for no answer");
}

/// Item 230: the same for a proposal card on the project's server.
#[test]
fn a_cancel_of_a_proposal_cards_request_takes_the_card_away() {
    use std::sync::Arc;
    let dir = tempfile::tempdir().unwrap();
    let (mut store, _) = crate::notes::NotesStore::load(dir.path());
    store.keep("E:/m", "# M".into(), "").unwrap();
    let now = Instant::now();
    let mut s = super::session::LiveSession::new("s", now);
    s.notes_at = Some(("E:/m".into(), Arc::new(parking_lot::Mutex::new(store))));
    s.spawned(7, true, now);
    let propose = serde_json::json!({"type": "control_request", "request_id": "c1",
        "request": {"subtype": "mcp_message", "server_name": crate::project_tools::SERVER,
            "message": {"method": "tools/call", "jsonrpc": "2.0", "id": 2,
                "params": {"name": "propose_notes", "arguments": {"text": "# New"}}}}});
    s.on_event(hive_protocol::parse(&propose.to_string()), now);
    assert_eq!(s.state.proposals.len(), 1);
    let cancel = serde_json::json!({"type": "control_cancel_request", "request_id": "c1"});
    s.on_event(hive_protocol::parse(&cancel.to_string()), now);
    assert!(s.state.proposals.is_empty(), "withdrawn");
    assert!(
        s.take_proposal("c1").is_err(),
        "a late Accept sends nothing"
    );
}

/// Item 222: the session numbers its streamed deltas from 1, and its state says the last one it
/// holds, so a UI taking that state can tell which deltas it has.
#[test]
fn streamed_deltas_are_numbered_and_the_state_holds_the_last() {
    let now = Instant::now();
    let (mut s, _) = live(false, now);
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/cli-2.1.318/stream/p10.jsonl");
    let lines: Vec<String> = std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|row| row["dir"] == "out" && row["msg"]["type"] == "stream_event")
        .map(|row| row["msg"].to_string())
        .collect();
    let mut seqs = Vec::new();
    for line in &lines {
        for effect in s.on_event(hive_protocol::parse(line), now) {
            if let super::session::Effect::Text(delta) = effect {
                seqs.push(delta.seq);
            }
        }
    }
    assert!(seqs.len() >= 2, "{seqs:?}");
    let counted: Vec<u64> = (1..=seqs.len() as u64).collect();
    assert_eq!(seqs, counted);
    assert_eq!(s.state.text_seq, *seqs.last().unwrap());
}

/// Item 222: the shared state a reloading UI reads takes each delta's number with its text, and a
/// late one never takes the number back.
#[test]
fn the_shared_state_takes_each_deltas_number() {
    let mut state = super::LiveState::new("s");
    let delta = |seq: u64, text: &str| super::TextDelta {
        session: "s".into(),
        message_id: Some("m".into()),
        index: 0,
        kind: "text".into(),
        tool: None,
        text: text.into(),
        seq,
    };
    delta(5, "Hel").apply_to(&mut state);
    assert_eq!(state.text_seq, 5);
    assert_eq!(state.overlay.as_ref().unwrap().blocks[0].text, "Hel");
    delta(3, "x").apply_to(&mut state);
    assert_eq!(state.text_seq, 5);
}
