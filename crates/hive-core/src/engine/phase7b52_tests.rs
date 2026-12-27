//! Phase 7b.52 in the engine: a session's `message_user` leaves the user a message at once, with
//! no card, and the open ones go out for the pane; an agent, or a session started with the
//! messages off, is served no such tool.

use std::sync::Arc;
use std::time::Instant;

use hive_protocol::{Answer, AnswerBody, Event, Outbound, parse};
use parking_lot::Mutex;
use serde_json::{Value, json};

use super::session::{Effect, LiveSession};
use crate::inbox::{InboxMessage, InboxStore, TOOL};
use crate::notes::NotesStore;
use crate::project_tools::SERVER;

fn message(method: &str, params: Value) -> Event {
    parse(
        &json!({"type": "control_request", "request_id": "r1",
                "request": {"subtype": "mcp_message", "server_name": SERVER, "message":
                    {"method": method, "jsonrpc": "2.0", "id": 1, "params": params}}})
        .to_string(),
    )
}

fn leave(args: Value) -> Event {
    message("tools/call", json!({"name": TOOL, "arguments": args}))
}

fn session() -> (tempfile::TempDir, LiveSession) {
    let dir = tempfile::tempdir().unwrap();
    let (notes, _) = NotesStore::load(dir.path());
    let (inbox, _) = InboxStore::load(dir.path());
    let now = Instant::now();
    let mut s = LiveSession::new("s7", now);
    s.notes_at = Some(("E:\\marigold".into(), Arc::new(Mutex::new(notes))));
    s.inbox = Some(Arc::new(Mutex::new(inbox)));
    s.spawned(7, true, now);
    (dir, s)
}

fn result(effects: &[Effect]) -> &Value {
    let replies: Vec<&Value> = effects
        .iter()
        .filter_map(|e| match e {
            Effect::Send(Outbound::Answer(Answer {
                body: AnswerBody::Mcp(reply),
                ..
            })) => Some(reply),
            _ => None,
        })
        .collect();
    assert_eq!(replies.len(), 1, "{effects:?}");
    &replies[0]["result"]
}

fn sent(effects: &[Effect]) -> Option<&Vec<InboxMessage>> {
    effects.iter().find_map(|e| match e {
        Effect::Inbox(open) => Some(open),
        _ => None,
    })
}

#[test]
fn a_message_is_left_at_once_and_a_held_one_sends_nothing_out() {
    let (_dir, mut s) = session();
    let now = Instant::now();
    let left = s.on_event(
        leave(json!({"title": "Schema", "text": "Two ways.", "wants_answer": true})),
        now,
    );
    assert!(!result(&left)["isError"].as_bool().unwrap_or(false));
    let open = sent(&left).expect("the pane is told");
    assert_eq!(open.len(), 1);
    assert_eq!(
        (open[0].session.as_str(), open[0].project.as_str()),
        ("s7", "E:\\marigold")
    );
    assert!(open[0].wants_answer && !open[0].read);
    assert!(s.state.proposals.is_empty(), "no card");
    let held = s.on_event(leave(json!({"title": "Disk", "text": "Full."})), now);
    let said = result(&held)["content"][0]["text"].as_str().unwrap();
    assert!(said.contains("Not left yet"), "{said}");
    assert!(sent(&held).is_none());
}

#[test]
fn an_agent_and_a_session_with_the_messages_off_are_served_no_such_tool() {
    let listed = |s: &mut LiveSession| {
        let out = s.on_event(message("tools/list", json!({})), Instant::now());
        result(&out)["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == TOOL)
    };
    for chat in [false, true] {
        let (_dir, mut s) = session();
        s.chat = chat;
        assert!(listed(&mut s), "chat {chat}");
        s.features.inbox = false;
        assert!(!listed(&mut s), "off, chat {chat}");
        s.features.inbox = true;
        s.is_agent = true;
        assert!(!listed(&mut s), "an agent, chat {chat}");
        let asked = s.on_event(leave(json!({"title": "a", "text": "b"})), Instant::now());
        assert_eq!(result(&asked)["isError"], true);
        assert!(sent(&asked).is_none());
    }
}
