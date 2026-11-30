//! Phase 7b.1 review findings on the session engine: an effort read that times out (RV1), a
//! request that needs the user from a tool other than AskUserQuestion (RV4), and, from the
//! re-review, two models picked before the first is answered (RR4).

use std::time::{Duration, Instant};

use hive_protocol::{Outbound, parse};
use serde_json::json;

use super::session::{Effect, LiveSession};

fn reads(effects: &[Effect]) -> usize {
    effects
        .iter()
        .filter(|e| {
            matches!(e, Effect::Send(Outbound::Request { request, .. })
                if request.subtype() == "get_settings")
        })
        .count()
}

/// RV1: a get_settings the CLI never answers is forgotten after the request timeout; the read
/// it held must not keep every later read from going.
#[test]
fn rv1_an_effort_read_that_timed_out_does_not_stop_the_next() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    assert_eq!(reads(&s.read_effort(now)), 1);
    let timeout = Duration::from_secs(30);
    s.tick(now + timeout, timeout);
    assert!(s.state.notice.is_some(), "the timeout is said");
    assert_eq!(
        reads(&s.read_effort(now + timeout)),
        1,
        "the next read goes"
    );
    // Rule pin: while one is on its way, a second still waits for it.
    assert_eq!(reads(&s.read_effort(now + timeout)), 0);
}

fn asks(tool: &str, input: serde_json::Value) -> hive_protocol::Event {
    parse(
        &json!({"type": "control_request", "request_id": "r1", "request": {
            "subtype": "can_use_tool", "tool_name": tool, "input": input,
            "tool_use_id": "toolu_1", "requires_user_interaction": true}})
        .to_string(),
    )
}

/// RV4: another tool may need the user too (a plan to approve); it has no questions, and its
/// request is a permission card with nothing wrong to say.
#[test]
fn rv4_another_tool_that_needs_the_user_is_a_permission_without_a_notice() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(asks("ExitPlanMode", json!({"plan": "1. Do it"})), now);
    assert!(s.state.cards[0].questions.is_empty());
    assert_eq!(s.state.notice, None);
}

/// RV4, the rule kept: AskUserQuestion's questions that do not read still say so.
#[test]
fn rv4_unreadable_ask_user_question_still_says_so() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(asks("AskUserQuestion", json!({"questions": 3})), now);
    assert!(s.state.notice.is_some());
}

/// RV4, the rule kept: a request that needs the user and carries questions is a question card,
/// whatever its tool is called.
#[test]
fn rv4_questions_that_need_the_user_are_asked_whatever_the_tool() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let questions =
        json!([{"question": "Pick one", "options": [{"label": "A"}], "multiSelect": false}]);
    s.on_event(asks("AskUser", json!({"questions": questions})), now);
    assert_eq!(s.state.cards[0].questions.len(), 1);
    assert_eq!(s.state.notice, None);
}

/// RR4: the model a set_model answer applies is the one that request asked for. One value kept
/// for every request applied the second pick at the first answer and nothing at the second.
#[test]
fn rr4_two_models_picked_before_the_first_is_answered_end_on_the_second() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let ids = |effects: Vec<Effect>| -> String {
        match &effects[..] {
            [Effect::Send(Outbound::Request { request_id, .. })] => request_id.clone(),
            other => panic!("{other:?}"),
        }
    };
    let first = ids(s.set_model("opus", now));
    let second = ids(s.set_model("haiku", now));
    let answered = |id: &str| {
        parse(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": id}}).to_string())
    };
    s.on_event(answered(&first), now);
    assert_eq!(s.state.model.as_deref(), Some("opus"));
    s.on_event(answered(&second), now);
    assert_eq!(s.state.model.as_deref(), Some("haiku"));
}

/// 7b.42, item 4: a question's `id` is Codex's and keys its answer. Claude's answers go by a
/// question's text, so an `id` in its input must not reach the card.
#[test]
fn an_id_in_claudes_question_input_keys_nothing() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let questions = json!([{"id": "q1", "question": "Pick one", "options": [{"label": "A"}],
                            "multiSelect": false}]);
    s.on_event(
        asks("AskUserQuestion", json!({"questions": questions})),
        now,
    );
    assert_eq!(s.state.cards[0].questions[0].question, "Pick one");
    assert_eq!(s.state.cards[0].questions[0].id, None);
}

/// 7b.42 review finding 3: an `id` that is not text, which was an unknown field before the card
/// had one of its own, must not cost the card its questions.
#[test]
fn an_id_of_another_shape_in_claudes_question_input_still_reads() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let questions = json!([{"id": 1, "question": "Pick one", "options": [{"label": "A"}],
                            "multiSelect": false}]);
    s.on_event(
        asks("AskUserQuestion", json!({"questions": questions})),
        now,
    );
    assert_eq!(s.state.notice, None);
    assert_eq!(s.state.cards[0].questions.len(), 1);
    assert_eq!(s.state.cards[0].questions[0].id, None);
}
