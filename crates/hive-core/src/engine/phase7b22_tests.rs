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

/// A process tree, as `processes_started_by` reads one: each pid's children.
fn tree(edges: &[(u32, u32)]) -> impl Fn(&[u32]) -> Vec<u32> + '_ {
    move |roots: &[u32]| {
        edges
            .iter()
            .filter(|(parent, _)| roots.contains(parent))
            .map(|&(_, child)| child)
            .collect()
    }
}

/// Item 213: a CLI under a shim (Bun, Volta: `claude.exe` starting the CLI) is Hive's own for its
/// session, so its listing reads the session as in Hive, not elsewhere.
#[test]
fn a_cli_under_a_shim_is_hives_own_for_its_session() {
    use std::collections::HashMap;
    let started: HashMap<u32, String> = [(10, "s".to_owned())].into();
    // shim 10 -> CLI 11 -> the CLI's tool shell 12.
    let own = super::own_pids_with(&started, "s", tree(&[(10, 11), (11, 12)]));
    assert!(own.contains(&11), "{own:?}");
    let listed = crate::live::Live::Listed(vec![crate::live::Agent {
        pid: 11,
        session_id: "s".into(),
        status: "idle".into(),
        kind: None,
        cwd: None,
        name: None,
        started_at_ms: None,
    }]);
    assert_eq!(
        listed.whereabouts("s", &own),
        crate::live::Whereabouts::InHive
    );
}

/// Item 213: a `claude` a session's tool started (native CLI 20 -> shell 21 -> claude 22) runs
/// another session, and is not Hive's for that one.
#[test]
fn a_claude_a_sessions_tool_started_is_not_hives_for_its_own_session() {
    use std::collections::HashMap;
    let started: HashMap<u32, String> = [(20, "x".to_owned())].into();
    let edges = [(20, 21), (21, 22)];
    let for_y = super::own_pids_with(&started, "y", tree(&edges));
    assert!(!for_y.contains(&22), "{for_y:?}");
    let listed = crate::live::Live::Listed(vec![crate::live::Agent {
        pid: 22,
        session_id: "y".into(),
        status: "busy".into(),
        kind: None,
        cwd: None,
        name: None,
        started_at_ms: None,
    }]);
    assert_eq!(
        listed.whereabouts("y", &for_y),
        crate::live::Whereabouts::Elsewhere { busy: true }
    );
}

/// Item 213, as review finding 8 left it: one level below each process Hive started, no further.
#[test]
fn the_walk_has_its_bounds() {
    use std::collections::HashMap;
    let started: HashMap<u32, String> = [(30, "s".to_owned()), (40, "t".to_owned())].into();
    let edges = [(30, 31), (31, 32), (40, 41), (41, 42)];
    let own = super::own_pids_with(&started, "s", tree(&edges));
    for pid in [30, 31, 40, 41] {
        assert!(own.contains(&pid), "{pid}: {own:?}");
    }
    assert!(!own.contains(&32), "two levels down");
    assert!(!own.contains(&42), "another session's, two levels down");
}

/// Review finding 8: a `claude` a session's own tool starts on that same session (`claude -c`,
/// native CLI 50 -> shell 51 -> claude 52) is not Hive's, so the collision shows.
#[test]
fn r8_a_claude_a_sessions_tool_started_on_that_session_is_not_hives() {
    use std::collections::HashMap;
    let started: HashMap<u32, String> = [(50, "x".to_owned())].into();
    let own = super::own_pids_with(&started, "x", tree(&[(50, 51), (51, 52)]));
    assert!(!own.contains(&52), "{own:?}");
    assert!(
        own.contains(&51),
        "the CLI's direct child, as a shim's CLI is"
    );
}
