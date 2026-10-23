//! Phase 7b.1: AskUserQuestion's question card (probe p29, CLI 2.1.305). The CLI asks the host
//! through `can_use_tool` even in auto mode; the user's answers go back as an allow whose input
//! carries them.

use std::collections::BTreeMap;
use std::time::Instant;

use hive_protocol::{Outbound, parse};
use serde_json::{Value, json};

use super::Choice;
use super::session::{Effect, LiveSession};

/// p29's first request, as recorded.
fn questions() -> Value {
    json!([
        {"question": "Pick a color", "header": "Color", "multiSelect": false,
         "options": [{"label": "Red", "description": "Warm"}, {"label": "Blue", "description": "Cool"}]},
        {"question": "Pick sizes", "header": "Sizes", "multiSelect": true,
         "options": [{"label": "Small", "description": "S"}, {"label": "Large", "description": "L"}]}
    ])
}

fn asks(request: &str, input: Value, flagged: bool) -> hive_protocol::Event {
    let mut ask = json!({"subtype": "can_use_tool", "tool_name": "AskUserQuestion",
                         "display_name": "AskUserQuestion", "input": input,
                         "tool_use_id": format!("toolu_{request}")});
    if flagged {
        ask["requires_user_interaction"] = json!(true);
    }
    parse(&json!({"type": "control_request", "request_id": request, "request": ask}).to_string())
}

fn bash_asks(request: &str) -> hive_protocol::Event {
    parse(
        &json!({"type": "control_request", "request_id": request, "request": {
            "subtype": "can_use_tool", "tool_name": "Bash",
            "input": {"command": "touch x"}, "tool_use_id": "toolu_b"}})
        .to_string(),
    )
}

fn answers(pairs: &[(&str, &str)]) -> Choice {
    Choice::Answers {
        answers: pairs
            .iter()
            .map(|(q, a)| ((*q).to_owned(), (*a).to_owned()))
            .collect::<BTreeMap<_, _>>(),
    }
}

/// The control_response line an effect writes.
fn sent(effects: &[Effect]) -> Value {
    let [Effect::Send(Outbound::Answer(answer))] = effects else {
        panic!("{effects:?}")
    };
    Outbound::Answer(answer.clone()).to_value()
}

#[test]
fn a_question_request_is_a_question_card_and_its_answers_go_back_in_its_input() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(asks("r1", json!({"questions": questions()}), true), now);
    let card = &s.state.cards[0];
    assert_eq!(card.questions.len(), 2);
    assert_eq!(card.questions[1].question, "Pick sizes");
    assert!(card.questions[1].multi_select);
    assert_eq!(card.questions[0].header.as_deref(), Some("Color"));
    assert!(s.state.needs_you());

    let effects = s
        .answer(
            "r1",
            answers(&[("Pick a color", "Blue"), ("Pick sizes", "Small, Large")]),
            now,
        )
        .unwrap();
    // As p29 sent it.
    assert_eq!(
        sent(&effects)["response"]["response"],
        json!({"behavior": "allow", "updatedInput": {
            "questions": questions(),
            "answers": {"Pick a color": "Blue", "Pick sizes": "Small, Large"}}})
    );
    assert!(s.state.cards.is_empty());
    assert_eq!(s.state.decisions[0].choice, "answered");
    assert_eq!(s.state.notice, None);
}

#[test]
fn a_question_is_not_allowed_without_answers_and_a_permission_is_not_answered() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(asks("q", json!({"questions": questions()}), true), now);
    s.on_event(bash_asks("p"), now);
    assert!(s.answer("q", Choice::Allow, now).is_err());
    assert!(s.answer("q", Choice::Always, now).is_err());
    assert!(
        s.answer("p", answers(&[("Pick a color", "Blue")]), now)
            .is_err()
    );
    assert_eq!(s.state.cards.len(), 2, "a refused answer leaves both cards");
    // Skip is a deny, as on a permission card.
    let effects = s
        .answer(
            "q",
            Choice::Deny {
                message: Some("Skipped.".into()),
            },
            now,
        )
        .unwrap();
    assert_eq!(
        sent(&effects)["response"]["response"],
        json!({"behavior": "deny", "message": "Skipped."})
    );
    // The permission card still answers as before.
    assert!(s.answer("p", Choice::Allow, now).is_ok());
}

#[test]
fn answers_must_be_to_the_questions_asked_and_say_something() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(asks("q", json!({"questions": questions()}), true), now);
    assert!(s.answer("q", answers(&[]), now).is_err());
    assert!(
        s.answer("q", answers(&[("Pick a fruit", "Pear")]), now)
            .is_err()
    );
    assert!(
        s.answer("q", answers(&[("Pick a color", "  ")]), now)
            .is_err()
    );
    assert_eq!(s.state.cards.len(), 1);
    // One question answered is enough; typed text is an answer too (p29's "Mango").
    assert!(
        s.answer("q", answers(&[("Pick a color", "Mauve")]), now)
            .is_ok()
    );
}

#[test]
fn questions_are_read_from_ask_user_question_without_the_flag() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(asks("q", json!({"questions": questions()}), false), now);
    assert_eq!(s.state.cards[0].questions.len(), 2);
}

#[test]
fn unreadable_questions_show_as_a_permission_with_a_notice() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(asks("q", json!({"questions": "not a list"}), true), now);
    assert!(s.state.cards[0].questions.is_empty());
    assert!(
        s.state
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("could not read the questions")),
        "{:?}",
        s.state.notice
    );
    // As a permission card it answers as one.
    assert!(s.answer("q", Choice::Allow, now).is_ok());
}

#[test]
fn a_permission_card_carries_no_questions() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(bash_asks("p"), now);
    assert!(s.state.cards[0].questions.is_empty());
    assert_eq!(s.state.notice, None);
}
