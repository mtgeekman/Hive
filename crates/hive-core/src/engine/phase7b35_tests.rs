//! Phase 7b.35 in the engine: an MCP server's question to the user (MCP elicitation), from probe
//! p54's recorded request (2.1.325): a card with its form, answered with what the user filled in
//! or that they declined, as the recording showed the server receiving.

use std::time::Instant;

use hive_protocol::{Answer, AnswerBody, ElicitAnswer, Event, Outbound, parse};
use serde_json::{Value, json};

use super::session::{Effect, LiveSession};
use crate::elicit::{ElicitReply, FieldValue, Value_};

/// The request p54 recorded, as the CLI sent it.
fn p54(request_id: &str, mode: &str) -> Event {
    parse(
        &json!({"type": "control_request", "request_id": request_id, "request": {
            "subtype": "elicitation", "mcp_server_name": "hive-ask",
            "message": "Which colour should the probe use?", "mode": mode,
            "requested_schema": {"type": "object", "properties": {
                "colour": {"type": "string", "title": "Colour", "enum": ["red", "green", "blue"]},
                "note": {"type": "string", "title": "Note", "description": "Anything else."},
                "loud": {"type": "boolean", "title": "Loud"}},
                "required": ["colour"]},
            "property_order": ["colour", "note", "loud"]}})
        .to_string(),
    )
}

fn session() -> LiveSession {
    let now = Instant::now();
    let mut s = LiveSession::new("s7", now);
    s.spawned(7, true, now);
    s
}

fn sent(effects: &[Effect]) -> Vec<(String, ElicitAnswer)> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Send(Outbound::Answer(Answer {
                request_id,
                body: AnswerBody::Elicitation(answer),
            })) => Some((request_id.clone(), answer.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_servers_question_is_a_card_until_the_user_answers() {
    let mut s = session();
    let asked = s.on_event(p54("e1", "form"), Instant::now());
    assert!(sent(&asked).is_empty(), "nothing is answered for the user");
    assert_eq!(s.state.elicitations.len(), 1);
    assert!(s.state.needs_you());
    let card = &s.state.elicitations[0];
    assert_eq!(card.server, "hive-ask");
    assert_eq!(card.fields.len(), 3);
    assert_eq!(
        s.state.notice, None,
        "no word of a question Hive does not handle"
    );

    let filled = ElicitReply::Accept {
        values: vec![
            FieldValue {
                name: "colour".into(),
                value: Value_::Text("green".into()),
            },
            FieldValue {
                name: "loud".into(),
                value: Value_::Boolean(true),
            },
        ],
    };
    let answered = s.answer_elicitation("e1", filled).unwrap();
    let sent = sent(&answered);
    let [(id, ElicitAnswer::Accept(content))] = sent.as_slice() else {
        panic!("{answered:?}")
    };
    assert_eq!(id, "e1");
    assert_eq!(
        Value::Object(content.clone()),
        json!({"colour": "green", "loud": true})
    );
    assert!(s.state.elicitations.is_empty());
    assert!(!s.state.needs_you());
}

#[test]
fn a_form_that_is_not_right_is_refused_and_the_card_stays() {
    let mut s = session();
    s.on_event(p54("e1", "form"), Instant::now());
    let missing = ElicitReply::Accept { values: vec![] };
    let why = s.answer_elicitation("e1", missing).unwrap_err();
    assert!(why.contains("Colour must be filled in"), "{why}");
    assert_eq!(s.state.elicitations.len(), 1, "the user puts it right");
    let declined = s.answer_elicitation("e1", ElicitReply::Decline).unwrap();
    assert_eq!(sent(&declined), [("e1".to_owned(), ElicitAnswer::Decline)]);
    assert!(
        s.answer_elicitation("e1", ElicitReply::Cancel)
            .unwrap_err()
            .contains("no longer asked")
    );
}

#[test]
fn a_question_ends_with_its_turn_its_process_or_the_clis_cancel() {
    let now = Instant::now();
    let mut s = session();
    s.on_event(p54("e1", "form"), now);
    s.on_event(
        parse(&json!({"type": "control_cancel_request", "request_id": "e1"}).to_string()),
        now,
    );
    assert!(s.state.elicitations.is_empty(), "the CLI's cancel");
    s.on_event(p54("e2", "form"), now);
    s.exited(None, now);
    assert!(s.state.elicitations.is_empty(), "the process's end");
}

/// Deferred from 7b.35, done in 7b.36: the turn's end takes a question still waiting away, as it
/// does a site's or a proposal's card, and an answer after it is refused, with nothing sent.
#[test]
fn a_question_still_waiting_goes_with_its_turns_end() {
    let now = Instant::now();
    let mut s = session();
    s.on_event(super::phase6_tests::turn_starts(), now);
    s.on_event(p54("e1", "form"), now);
    assert_eq!(s.state.elicitations.len(), 1);
    s.on_event(super::phase6_tests::turn_ends(), now);
    assert!(s.state.elicitations.is_empty(), "the turn's end");
    assert!(s.answer_elicitation("e1", ElicitReply::Decline).is_err());
}

/// MCP's url mode asks the user to open an address: Hive shows no card for it, declines it at
/// once, and says so, naming the server.
#[test]
fn a_url_question_is_declined_and_said() {
    let mut s = session();
    let asked = s.on_event(p54("e1", "url"), Instant::now());
    assert_eq!(sent(&asked), [("e1".to_owned(), ElicitAnswer::Decline)]);
    assert!(s.state.elicitations.is_empty());
    let notice = s.state.notice.clone().unwrap();
    assert!(
        notice.contains("hive-ask") && notice.contains("url mode"),
        "{notice}"
    );
}
