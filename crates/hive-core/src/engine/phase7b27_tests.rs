//! Phase 7b.27, item 264, in a session (the spec's decision of 2026-11-11, option b): the agent
//! tools on `hive-project`. A start waits on the session's card unless the user allowed the
//! session always; Allow lets that one go, Always allow every start waiting or to come, Deny
//! refuses it; the other calls go to the owner with no card; an agent may make none; the turn's
//! end and the process's end withdraw a card.

use std::time::Instant;

use hive_protocol::{AnswerBody, Event, parse};
use serde_json::{Value, json};

use super::SiteAnswer;
use super::phase7b6_tests::replied;
use super::session::{Effect, LiveSession};
use crate::agent_runs::AgentRunCall;
use crate::project_tools::SERVER;

fn call(request_id: &str, id: u64, name: &str, arguments: Value) -> Event {
    parse(
        &json!({"type": "control_request", "request_id": request_id,
                "request": {"subtype": "mcp_message", "server_name": SERVER, "message":
                    {"method": "tools/call", "jsonrpc": "2.0", "id": id,
                     "params": {"name": name, "arguments": arguments}}}})
        .to_string(),
    )
}

fn start(request_id: &str, id: u64) -> Event {
    call(
        request_id,
        id,
        "start_agent",
        json!({"model": "qwen", "task": "Count the files."}),
    )
}

/// A session with a project's notes, so `hive-project` is served, its process up.
fn session() -> LiveSession {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = crate::notes::NotesStore::load(dir.path());
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.notes_at = Some((
        "E:/p".into(),
        std::sync::Arc::new(parking_lot::Mutex::new(store)),
    ));
    let _ = s.spawned(7, true, now);
    s
}

fn runs(effects: &[Effect]) -> Vec<(String, AgentRunCall)> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Run {
                request_id, call, ..
            } => Some((request_id.clone(), call.clone())),
            _ => None,
        })
        .collect()
}

fn text_of(reply: &Value) -> &str {
    reply["result"]["content"][0]["text"].as_str().unwrap()
}

#[test]
fn a_start_waits_on_the_sessions_card_naming_its_model() {
    let mut s = session();
    let effects = s.on_event(start("r1", 1), Instant::now());
    assert!(runs(&effects).is_empty(), "nothing starts before the card");
    assert!(s.state.needs_you());
    let [card] = s.state.agent_cards.as_slice() else {
        panic!("one card: {:?}", s.state.agent_cards)
    };
    assert_eq!(
        (
            card.request_id.as_str(),
            card.model.as_str(),
            card.task.as_str()
        ),
        ("r1", "qwen", "Count the files.")
    );
    let allowed = s.answer_agent("r1", SiteAnswer::Allow).unwrap();
    assert_eq!(runs(&allowed).len(), 1);
    assert!(s.state.agent_cards.is_empty());
    // Allowed once: the next start asks again.
    s.on_event(start("r2", 2), Instant::now());
    assert_eq!(s.state.agent_cards.len(), 1);
}

#[test]
fn always_allow_lets_every_start_waiting_and_to_come_go() {
    let mut s = session();
    s.on_event(start("r1", 1), Instant::now());
    s.on_event(start("r2", 2), Instant::now());
    let allowed = s.answer_agent("r1", SiteAnswer::Always).unwrap();
    let ids: Vec<String> = runs(&allowed).into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert!(s.any_agent && s.state.agent_cards.is_empty());
    let later = s.on_event(start("r3", 3), Instant::now());
    assert_eq!(runs(&later).len(), 1, "no card once allowed always");
}

#[test]
fn deny_refuses_the_start_and_starts_nothing() {
    let mut s = session();
    s.on_event(start("r1", 1), Instant::now());
    let denied = s.answer_agent("r1", SiteAnswer::Deny).unwrap();
    assert!(runs(&denied).is_empty());
    let reply = replied(&denied, "r1");
    assert!(text_of(&reply).contains("did not allow"), "{reply}");
    assert!(
        s.answer_agent("r1", SiteAnswer::Allow).is_err(),
        "answered once"
    );
}

#[test]
fn the_other_calls_go_to_the_owner_with_no_card() {
    let mut s = session();
    for (name, args) in [
        ("list_agent_models", json!({})),
        ("agent_status", json!({"id": "a1"})),
        ("message_agent", json!({"id": "a1", "text": "more"})),
        ("stop_agent", json!({"id": "a1"})),
    ] {
        let effects = s.on_event(call("r", 1, name, args), Instant::now());
        assert_eq!(runs(&effects).len(), 1, "{name}");
    }
    assert!(s.state.agent_cards.is_empty());
}

#[test]
fn an_agent_may_start_or_drive_none() {
    let mut s = session();
    s.is_agent = true;
    for (name, args) in [
        ("start_agent", json!({"model": "qwen", "task": "t"})),
        ("agent_status", json!({"id": "a1"})),
    ] {
        let effects = s.on_event(call("r", 1, name, args), Instant::now());
        assert!(runs(&effects).is_empty(), "{name}");
        let reply = replied(&effects, "r");
        assert!(text_of(&reply).contains("cannot start or drive"), "{reply}");
    }
    assert!(s.state.agent_cards.is_empty());
}

#[test]
fn the_turns_end_and_the_processs_end_withdraw_a_card() {
    let mut s = session();
    s.on_event(start("r1", 1), Instant::now());
    s.on_event(
        parse(r#"{"type":"result","subtype":"success","session_id":"s"}"#),
        Instant::now(),
    );
    assert!(s.state.agent_cards.is_empty());
    assert!(s.answer_agent("r1", SiteAnswer::Allow).is_err());
    s.on_event(start("r2", 2), Instant::now());
    s.exited(None, Instant::now());
    assert!(s.state.agent_cards.is_empty());
}

#[test]
fn a_bad_call_is_answered_at_once() {
    let mut s = session();
    let effects = s.on_event(
        call("r", 1, "start_agent", json!({"task": "t"})),
        Instant::now(),
    );
    match super::phase7b6_tests::answered(&effects) {
        (id, AnswerBody::Mcp(reply)) => {
            assert_eq!(id, "r");
            assert!(reply.to_string().contains("needs model"), "{reply}");
        }
        other => panic!("{other:?}"),
    }
}

/// Review finding 4: a call the CLI cancels is answered, and the owner told its id, so a wait it
/// holds for it goes.
#[test]
fn a_cancelled_call_tells_the_owner_its_id() {
    let mut s = session();
    s.on_event(
        call("r7", 7, "agent_status", json!({"id": "a1"})),
        Instant::now(),
    );
    let cancel = parse(
        &json!({"type": "control_request", "request_id": "c1",
                "request": {"subtype": "mcp_message", "server_name": SERVER, "message":
                    {"method": "notifications/cancelled", "jsonrpc": "2.0",
                     "params": {"requestId": 7, "reason": "timed out"}}}})
        .to_string(),
    );
    let effects = s.on_event(cancel, Instant::now());
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, Effect::RunCancelled { id } if *id == json!(7))),
        "{effects:?}"
    );
}

/// 7b.42, item 19: the CLI's cancel of a call takes the card waiting on it, an agent's start
/// included. Left up, its Allow started an agent for a call the CLI had withdrawn.
#[test]
fn the_clis_cancel_of_a_start_takes_its_card() {
    let mut s = session();
    s.on_event(start("r1", 1), Instant::now());
    s.on_event(start("r2", 2), Instant::now());
    let cancel = json!({"type": "control_cancel_request", "request_id": "r1"}).to_string();
    s.on_event(parse(&cancel), Instant::now());
    let left: Vec<&str> = s
        .state
        .agent_cards
        .iter()
        .map(|c| c.request_id.as_str())
        .collect();
    assert_eq!(left, ["r2"], "the other start still waits");
    assert!(
        s.answer_agent("r1", SiteAnswer::Allow).is_err(),
        "nothing left to allow"
    );
    assert_eq!(
        runs(&s.answer_agent("r2", SiteAnswer::Allow).unwrap()).len(),
        1
    );
}
