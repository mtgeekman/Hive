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
        notes: BTreeMap::new(),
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

// The effort picker (probe p30, CLI 2.1.305): `apply_flag_settings` sets the level on the running
// process, `get_settings` reports the one in force, and a typed `/effort` changes it too.

fn control_reply(request_id: &str, payload: Option<Value>) -> hive_protocol::Event {
    let mut response = json!({"subtype": "success", "request_id": request_id});
    if let Some(payload) = payload {
        response["response"] = payload;
    }
    parse(&json!({"type": "control_response", "response": response}).to_string())
}

fn settings(effort: &str) -> Value {
    json!({"effective": {}, "sources": [],
           "applied": {"model": "claude-haiku-5-5", "effort": effort, "advisor": null}})
}

/// The subtype and id of each control request in `effects`.
fn requests(effects: &[Effect]) -> Vec<(String, String)> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Send(Outbound::Request {
                request_id,
                request,
            }) => Some((request.subtype().to_owned(), request_id.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_level_set_is_read_back_and_the_cli_has_the_last_word() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let set = requests(&s.set_effort("low", now));
    assert_eq!(set[0].0, "apply_flag_settings");
    let read = requests(&s.on_event(control_reply(&set[0].1, None), now));
    assert_eq!(s.state.effort.as_deref(), Some("low"));
    assert_eq!(read[0].0, "get_settings", "read back, as p30 did");
    // The CLI runs at another level than the one asked: it is what shows.
    s.on_event(control_reply(&read[0].1, Some(settings("medium"))), now);
    assert_eq!(s.state.effort.as_deref(), Some("medium"));
}

#[test]
fn one_read_at_a_time() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let first = requests(&s.read_effort(now));
    assert_eq!(first.len(), 1);
    assert!(s.read_effort(now).is_empty(), "a read is on its way");
    s.on_event(control_reply(&first[0].1, Some(settings("high"))), now);
    assert_eq!(s.state.effort.as_deref(), Some("high"));
    assert_eq!(requests(&s.read_effort(now)).len(), 1);
}

#[test]
fn a_typed_effort_command_is_read_when_its_turn_ends() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.prompt(hive_protocol::UserInput::text("hello"), now);
    s.on_event(
        parse(r#"{"type":"system","subtype":"init","session_id":"s"}"#),
        now,
    );
    let ended = s.on_event(parse(r#"{"type":"result","subtype":"success"}"#), now);
    assert!(requests(&ended).is_empty(), "a plain turn reads nothing");
    s.prompt(hive_protocol::UserInput::text("/effort medium"), now);
    let ended = s.on_event(parse(r#"{"type":"result","subtype":"success"}"#), now);
    assert_eq!(requests(&ended)[0].0, "get_settings");
}

/// p38: `applied.model` as the process runs it after a typed `/model`.
fn running(model: &str) -> Value {
    json!({"effective": {}, "sources": [], "applied": {"model": model, "effort": null}})
}

/// A typed `/model`, its turn ended and `get_settings` answered with `model`.
fn typed_model(s: &mut LiveSession, typed: &str, model: &str, now: Instant) {
    s.prompt(hive_protocol::UserInput::text(typed), now);
    let ended = s.on_event(parse(r#"{"type":"result","subtype":"success"}"#), now);
    let read = requests(&ended);
    assert_eq!(read[0].0, "get_settings", "{typed}");
    s.on_event(control_reply(&read[0].1, Some(running(model))), now);
}

#[test]
fn a_typed_model_command_is_read_when_its_turn_ends() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.model = Some("claude-haiku-5-5".into());
    typed_model(&mut s, "/model claude-sonnet-5", "claude-sonnet-5", now);
    assert_eq!(s.state.model.as_deref(), Some("claude-sonnet-5"));
    assert_eq!(s.state.typed_model.as_deref(), Some("claude-sonnet-5"));
}

/// 7b.13, item 116: as p40 recorded it (2.1.311), a `/model` typed while a turn runs is run after
/// that turn's result, with a result of its own: read at the first, `get_settings` still says the
/// old model, so the read goes on to the next.
#[test]
fn a_model_typed_during_a_turn_is_read_after_its_own_result() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.model = Some("claude-haiku-5-5".into());
    s.prompt(hive_protocol::UserInput::text("Count"), now);
    s.on_event(
        parse(r#"{"type":"system","subtype":"init","session_id":"s"}"#),
        now,
    );
    assert!(s.working());
    s.prompt(
        hive_protocol::UserInput::text("/model claude-sonnet-5"),
        now,
    );

    let result = r#"{"type":"result","subtype":"success"}"#;
    let first = requests(&s.on_event(parse(result), now));
    assert_eq!(first[0].0, "get_settings");
    s.on_event(
        control_reply(&first[0].1, Some(running("claude-haiku-5-5"))),
        now,
    );
    assert_eq!(s.state.typed_model, None, "the command has not run yet");

    let second = requests(&s.on_event(parse(result), now));
    assert_eq!(second[0].0, "get_settings");
    s.on_event(
        control_reply(&second[0].1, Some(running("claude-sonnet-5"))),
        now,
    );
    assert_eq!(s.state.typed_model.as_deref(), Some("claude-sonnet-5"));
    assert_eq!(s.state.model.as_deref(), Some("claude-sonnet-5"));

    // Read and found: the next turn's end asks nothing.
    assert!(requests(&s.on_event(parse(result), now)).is_empty());
}

/// 7b.13, item 116: a message sent before it may or may not have a turn of its own, so the reads
/// allow for one; once the model is found, the turns after it are not read.
#[test]
fn a_model_found_ends_the_reads_a_message_before_it_allowed_for() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.model = Some("claude-haiku-5-5".into());
    s.prompt(hive_protocol::UserInput::text("Count"), now);
    s.on_event(
        parse(r#"{"type":"system","subtype":"init","session_id":"s"}"#),
        now,
    );
    s.prompt(hive_protocol::UserInput::text("and more"), now);
    s.prompt(
        hive_protocol::UserInput::text("/model claude-sonnet-5"),
        now,
    );
    let result = r#"{"type":"result","subtype":"success"}"#;
    let first = requests(&s.on_event(parse(result), now));
    s.on_event(
        control_reply(&first[0].1, Some(running("claude-haiku-5-5"))),
        now,
    );
    let second = requests(&s.on_event(parse(result), now));
    s.on_event(
        control_reply(&second[0].1, Some(running("claude-sonnet-5"))),
        now,
    );
    assert_eq!(s.state.typed_model.as_deref(), Some("claude-sonnet-5"));
    assert!(requests(&s.on_event(parse(result), now)).is_empty());
}

/// Review finding 2: from a message's send to its `init` no turn reads as running, yet the command
/// typed then still comes after that message's result.
#[test]
fn a_model_typed_before_the_turn_says_it_began_is_read_after_its_own_result() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.model = Some("claude-haiku-5-5".into());
    s.prompt(hive_protocol::UserInput::text("Count"), now);
    assert!(!s.working());
    s.prompt(
        hive_protocol::UserInput::text("/model claude-sonnet-5"),
        now,
    );
    let result = r#"{"type":"result","subtype":"success"}"#;
    let first = requests(&s.on_event(parse(result), now));
    s.on_event(
        control_reply(&first[0].1, Some(running("claude-haiku-5-5"))),
        now,
    );
    let second = requests(&s.on_event(parse(result), now));
    assert_eq!(second[0].0, "get_settings", "its own result is read");
    s.on_event(
        control_reply(&second[0].1, Some(running("claude-sonnet-5"))),
        now,
    );
    assert_eq!(s.state.typed_model.as_deref(), Some("claude-sonnet-5"));
}

/// Review finding 2: once a turn has ended, a command typed at rest is one read again.
#[test]
fn a_model_typed_after_a_turn_has_ended_is_read_once() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.model = Some("claude-haiku-5-5".into());
    s.prompt(hive_protocol::UserInput::text("Count"), now);
    let result = r#"{"type":"result","subtype":"success"}"#;
    s.on_event(parse(result), now);
    typed_model(&mut s, "/model claude-haiku-5-5", "claude-haiku-5-5", now);
    assert!(requests(&s.on_event(parse(result), now)).is_empty());
}

/// Review finding 6 and re-review finding 2: a read already on its way may have been answered before
/// the command ran, so it spends nothing, and another goes as soon as it is answered: waiting for
/// the next turn's end would be too late, its `init` having already named the new model.
#[test]
fn a_read_already_on_its_way_is_followed_by_one_for_the_typed_model() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.model = Some("claude-haiku-5-5".into());
    let earlier = requests(&s.read_effort(now));
    s.prompt(
        hive_protocol::UserInput::text("/model claude-sonnet-5"),
        now,
    );
    let result = r#"{"type":"result","subtype":"success"}"#;
    assert!(
        requests(&s.on_event(parse(result), now)).is_empty(),
        "one is on its way"
    );
    let again = requests(&s.on_event(
        control_reply(&earlier[0].1, Some(running("claude-haiku-5-5"))),
        now,
    ));
    assert_eq!(again[0].0, "get_settings");
    assert_eq!(s.state.typed_model, None);
    let after = s.on_event(
        control_reply(&again[0].1, Some(running("claude-sonnet-5"))),
        now,
    );
    assert!(requests(&after).is_empty(), "found, so no more");
    assert_eq!(s.state.typed_model.as_deref(), Some("claude-sonnet-5"));
}

/// Third round finding 1: a read that fails is answered too, so the one waiting on it goes.
#[test]
fn a_read_on_its_way_that_fails_is_followed_by_one_for_the_typed_model() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.model = Some("claude-haiku-5-5".into());
    let earlier = requests(&s.read_effort(now));
    s.prompt(
        hive_protocol::UserInput::text("/model claude-sonnet-5"),
        now,
    );
    let result = r#"{"type":"result","subtype":"success"}"#;
    assert!(requests(&s.on_event(parse(result), now)).is_empty());
    let failed = json!({"type": "control_response", "response": {
        "subtype": "error", "request_id": earlier[0].1, "error": "no"}});
    let again = requests(&s.on_event(parse(&failed.to_string()), now));
    assert_eq!(again[0].0, "get_settings");
    s.on_event(
        control_reply(&again[0].1, Some(running("claude-sonnet-5"))),
        now,
    );
    assert_eq!(s.state.typed_model.as_deref(), Some("claude-sonnet-5"));
}

/// Third round finding 2: a read that timed out has no way to send one, and leaves no word that one
/// is owed for a later read to act on, which would spend a later command's read before it ran.
#[test]
fn a_read_on_its_way_that_times_out_leaves_nothing_for_a_later_read() {
    let now = Instant::now();
    let later = now + std::time::Duration::from_secs(60);
    let mut s = LiveSession::new("s", now);
    s.state.model = Some("claude-haiku-5-5".into());
    s.read_effort(now);
    s.prompt(hive_protocol::UserInput::text("/model claude-opus-5"), now);
    let result = r#"{"type":"result","subtype":"success"}"#;
    assert!(requests(&s.on_event(parse(result), now)).is_empty());
    s.tick(later, std::time::Duration::from_secs(30));

    // That command's count is spent at the next turn's end, as a read at rest.
    s.prompt(hive_protocol::UserInput::text("Count"), later);
    s.on_event(
        parse(r#"{"type":"system","subtype":"init","session_id":"s"}"#),
        later,
    );
    s.prompt(
        hive_protocol::UserInput::text("/model claude-sonnet-5"),
        later,
    );
    let first = requests(&s.on_event(parse(result), later));
    let after = s.on_event(
        control_reply(&first[0].1, Some(running("claude-haiku-5-5"))),
        later,
    );
    assert!(
        requests(&after).is_empty(),
        "no read before the command has run"
    );
    let second = requests(&s.on_event(parse(result), later));
    s.on_event(
        control_reply(&second[0].1, Some(running("claude-sonnet-5"))),
        later,
    );
    assert_eq!(s.state.typed_model.as_deref(), Some("claude-sonnet-5"));
}

/// Re-review finding 9: a read that failed takes its purpose with it, so the next read, for something
/// else, is not taken for the typed model's.
#[test]
fn a_typed_models_read_that_fails_does_not_mark_the_next_read() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.model = Some("claude-haiku-5-5".into());
    s.prompt(
        hive_protocol::UserInput::text("/model claude-sonnet-5"),
        now,
    );
    let result = r#"{"type":"result","subtype":"success"}"#;
    let read = requests(&s.on_event(parse(result), now));
    assert_eq!(read[0].0, "get_settings");
    let failed = json!({"type": "control_response", "response": {
        "subtype": "error", "request_id": read[0].1, "error": "no"}});
    s.on_event(parse(&failed.to_string()), now);
    let next = requests(&s.read_effort(now));
    s.on_event(
        control_reply(&next[0].1, Some(running("claude-opus-5"))),
        now,
    );
    assert_eq!(s.state.typed_model, None, "this read was not the command's");
}

/// 7b.14, item 137: as p43 recorded it (2.1.316), two messages sent before the first `init` each have
/// a result of their own, so a command after them is read at the third.
#[test]
fn a_model_typed_after_two_messages_before_init_is_read_at_its_own_result() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.model = Some("claude-haiku-5-5".into());
    s.prompt(hive_protocol::UserInput::text("first"), now);
    s.prompt(hive_protocol::UserInput::text("second"), now);
    s.prompt(
        hive_protocol::UserInput::text("/model claude-sonnet-5"),
        now,
    );
    let result = r#"{"type":"result","subtype":"success"}"#;
    for _ in 0..2 {
        let read = requests(&s.on_event(parse(result), now));
        assert_eq!(read[0].0, "get_settings");
        s.on_event(
            control_reply(&read[0].1, Some(running("claude-haiku-5-5"))),
            now,
        );
    }
    assert_eq!(s.state.typed_model, None, "it has not run yet");
    let own = requests(&s.on_event(parse(result), now));
    assert_eq!(own[0].0, "get_settings", "its own result is read");
    s.on_event(
        control_reply(&own[0].1, Some(running("claude-sonnet-5"))),
        now,
    );
    assert_eq!(s.state.typed_model.as_deref(), Some("claude-sonnet-5"));
    assert!(requests(&s.on_event(parse(result), now)).is_empty());
}

/// 7b.14, item 136: a `/effort` typed between a turn's result and a queued `/model`'s own still has
/// that one result to come before its own (p43).
#[test]
fn an_effort_typed_in_the_gap_before_a_queued_models_result_is_read_at_its_own() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.prompt(hive_protocol::UserInput::text("Count"), now);
    s.prompt(
        hive_protocol::UserInput::text("/model claude-sonnet-5"),
        now,
    );
    let result = r#"{"type":"result","subtype":"success"}"#;
    let first = requests(&s.on_event(parse(result), now));
    s.on_event(control_reply(&first[0].1, Some(settings("high"))), now);
    s.prompt(hive_protocol::UserInput::text("/effort low"), now);
    let second = requests(&s.on_event(parse(result), now));
    s.on_event(control_reply(&second[0].1, Some(settings("high"))), now);
    let own = requests(&s.on_event(parse(result), now));
    assert_eq!(own[0].0, "get_settings", "its own result is read");
    s.on_event(control_reply(&own[0].1, Some(settings("low"))), now);
    assert_eq!(s.state.effort.as_deref(), Some("low"));
}

/// A turn Hive did not start, from the other device: the command still waits for that turn's result.
#[test]
fn a_model_typed_during_a_turn_hive_did_not_start_is_read_after_its_own_result() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.model = Some("claude-haiku-5-5".into());
    s.on_event(
        parse(r#"{"type":"system","subtype":"init","session_id":"s"}"#),
        now,
    );
    assert!(s.working());
    s.prompt(
        hive_protocol::UserInput::text("/model claude-sonnet-5"),
        now,
    );
    let result = r#"{"type":"result","subtype":"success"}"#;
    let first = requests(&s.on_event(parse(result), now));
    s.on_event(
        control_reply(&first[0].1, Some(running("claude-haiku-5-5"))),
        now,
    );
    let own = requests(&s.on_event(parse(result), now));
    assert_eq!(own[0].0, "get_settings");
}

/// Stop ends what runs, and what was queued behind it may never have a result: what is owed goes down
/// to that one, so a later command is not read at turns long past it.
#[test]
fn a_stop_leaves_one_result_owed_at_most() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.prompt(hive_protocol::UserInput::text("one"), now);
    s.on_event(
        parse(r#"{"type":"system","subtype":"init","session_id":"s"}"#),
        now,
    );
    s.prompt(hive_protocol::UserInput::text("two"), now);
    s.prompt(hive_protocol::UserInput::text("three"), now);
    s.interrupt(now).unwrap();
    let result = r#"{"type":"result","subtype":"error_during_execution"}"#;
    s.on_event(parse(result), now);
    s.state.model = Some("claude-haiku-5-5".into());
    typed_model(&mut s, "/model claude-haiku-5-5", "claude-haiku-5-5", now);
    let done = r#"{"type":"result","subtype":"success"}"#;
    assert!(requests(&s.on_event(parse(done), now)).is_empty());
}

/// Re-review finding 7: a message refused has no turn to come, so a command typed next is at rest.
#[test]
fn a_refusal_leaves_no_turn_owed() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.model = Some("claude-haiku-5-5".into());
    s.prompt(hive_protocol::UserInput::text("Count"), now);
    s.refused("no".to_owned(), None);
    typed_model(&mut s, "/model claude-haiku-5-5", "claude-haiku-5-5", now);
    let result = r#"{"type":"result","subtype":"success"}"#;
    assert!(requests(&s.on_event(parse(result), now)).is_empty());
}

/// 7b.13, item 116: the reads stop when the command's turn has passed, found or not: a `/model`
/// that changes nothing does not read at every turn after it.
#[test]
fn a_model_typed_during_a_turn_that_changes_nothing_stops_being_read() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.model = Some("claude-haiku-5-5".into());
    s.prompt(hive_protocol::UserInput::text("Count"), now);
    s.on_event(
        parse(r#"{"type":"system","subtype":"init","session_id":"s"}"#),
        now,
    );
    s.prompt(
        hive_protocol::UserInput::text("/model claude-haiku-5-5"),
        now,
    );
    let result = r#"{"type":"result","subtype":"success"}"#;
    for _ in 0..2 {
        let read = requests(&s.on_event(parse(result), now));
        assert_eq!(read[0].0, "get_settings");
        s.on_event(
            control_reply(&read[0].1, Some(running("claude-haiku-5-5"))),
            now,
        );
    }
    assert!(requests(&s.on_event(parse(result), now)).is_empty());
    assert_eq!(s.state.typed_model, None);
}

/// 7b.13, item 116: typed when nothing runs, its own result is the next, and one read does, as p38.
#[test]
fn a_model_typed_at_rest_is_read_once() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.model = Some("claude-haiku-5-5".into());
    typed_model(&mut s, "/model claude-haiku-5-5", "claude-haiku-5-5", now);
    let result = r#"{"type":"result","subtype":"success"}"#;
    assert!(requests(&s.on_event(parse(result), now)).is_empty());
}

/// 7b.13, item 116: `/effort` shares the read, and the same timing.
#[test]
fn an_effort_typed_during_a_turn_is_read_after_its_own_result() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.prompt(hive_protocol::UserInput::text("Count"), now);
    s.on_event(
        parse(r#"{"type":"system","subtype":"init","session_id":"s"}"#),
        now,
    );
    s.prompt(hive_protocol::UserInput::text("/effort high"), now);
    let result = r#"{"type":"result","subtype":"success"}"#;
    let settings = |effort: &str| json!({"effective": {}, "sources": [], "applied": {"model": null, "effort": effort}});
    let first = requests(&s.on_event(parse(result), now));
    s.on_event(control_reply(&first[0].1, Some(settings("medium"))), now);
    assert_eq!(s.state.effort.as_deref(), Some("medium"));
    let second = requests(&s.on_event(parse(result), now));
    assert_eq!(second[0].0, "get_settings", "the command's own result");
    s.on_event(control_reply(&second[0].1, Some(settings("high"))), now);
    assert_eq!(s.state.effort.as_deref(), Some("high"));
    assert!(requests(&s.on_event(parse(result), now)).is_empty());
}

#[test]
fn only_the_model_command_reads_the_model_back() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.model = Some("claude-haiku-5-5".into());
    // A word that begins the same is a message.
    s.prompt(hive_protocol::UserInput::text("/modelling clay"), now);
    let ended = s.on_event(parse(r#"{"type":"result","subtype":"success"}"#), now);
    assert!(requests(&ended).is_empty());
    // A read for the effort level is no news of the model, whatever it reports.
    let read = requests(&s.read_effort(now));
    s.on_event(control_reply(&read[0].1, Some(settings("high"))), now);
    assert_eq!(s.state.typed_model, None);
}

#[test]
fn a_typed_model_that_changed_nothing_is_not_news() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.model = Some("claude-haiku-5-5".into());
    typed_model(&mut s, "/model nonsense", "claude-haiku-5-5", now);
    assert_eq!(s.state.typed_model, None);
}

/// Review finding 6: after a pick the state holds the picker's alias until the next init, and
/// `get_settings` answers with the id it runs as.
#[test]
fn a_typed_model_that_changed_nothing_is_not_news_after_a_pick() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.info = Some(super::SessionInfo {
        version: None,
        models: vec![super::ModelChoice {
            value: "haiku".into(),
            label: "Haiku".into(),
            description: None,
            resolved: Some("claude-haiku-5-5".into()),
            efforts: Vec::new(),
        }],
        commands: Vec::new(),
    });
    s.state.model = Some("haiku".into());
    typed_model(&mut s, "/model nonsense", "claude-haiku-5-5", now);
    assert_eq!(s.state.typed_model, None);
    assert_eq!(s.state.model.as_deref(), Some("haiku"));
    // A real move from the alias still is news.
    typed_model(&mut s, "/model claude-sonnet-5", "claude-sonnet-5", now);
    assert_eq!(s.state.typed_model.as_deref(), Some("claude-sonnet-5"));
}

#[test]
fn a_pick_or_the_process_ending_ends_a_typed_model() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    typed_model(&mut s, "/model claude-sonnet-5", "claude-sonnet-5", now);
    let set = requests(&s.set_model("haiku", now));
    s.on_event(control_reply(&set[0].1, None), now);
    assert_eq!(s.state.model.as_deref(), Some("haiku"));
    assert_eq!(s.state.typed_model, None);

    typed_model(&mut s, "/model claude-sonnet-5", "claude-sonnet-5", now);
    s.exited(None, now);
    assert_eq!(s.state.typed_model, None);
}

#[test]
fn a_refused_level_says_so_and_reads_nothing() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let set = requests(&s.set_effort("xhigh", now));
    let refused = parse(
        &json!({"type": "control_response", "response": {
            "subtype": "error", "request_id": set[0].1, "error": "bad level"}})
        .to_string(),
    );
    assert!(requests(&s.on_event(refused, now)).is_empty());
    assert_eq!(s.state.effort, None);
    assert!(
        s.state
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("bad level"))
    );
}

#[test]
fn a_process_that_ends_leaves_the_level_unknown() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.state.effort = Some("high".into());
    let read = requests(&s.read_effort(now));
    s.exited(None, now);
    assert_eq!(s.state.effort, None);
    // The read that was on its way is gone with the process; the next one goes.
    assert_eq!(read.len(), 1);
    assert_eq!(requests(&s.read_effort(now)).len(), 1);
}

/// Phase 7b.47, t635: the CLI's suggested next prompt (p55), one assertion per place that drops
/// it, since each is the other's backstop on a turn Hive sends.
#[test]
fn t635_a_suggestion_is_kept_trimmed_and_dropped_at_each_new_turn() {
    let now = Instant::now();
    let suggest = |text: &str| {
        parse(&json!({"type": "prompt_suggestion", "suggestion": text, "uuid": "u", "session_id": "s"}).to_string())
    };
    let mut s = LiveSession::new("s", now);
    s.on_event(suggest("  start with step 1\n"), now);
    assert_eq!(s.state.suggestion.as_deref(), Some("start with step 1"));
    s.on_event(suggest("   "), now);
    assert_eq!(s.state.suggestion, None, "a blank one is none");

    // Sending a message drops it at once, before the CLI says anything.
    s.on_event(suggest("start with step 1"), now);
    s.prompt(hive_protocol::UserInput::text("start with step 1"), now);
    assert_eq!(s.state.suggestion, None);

    // A turn Hive did not send drops it at the turn's start.
    s.on_event(suggest("look at the current styles"), now);
    s.on_event(
        parse(r#"{"type":"system","subtype":"init","session_id":"s"}"#),
        now,
    );
    assert_eq!(s.state.suggestion, None);

    // And the process's end.
    s.on_event(suggest("look at the current styles"), now);
    s.exited(None, now);
    assert_eq!(s.state.suggestion, None);
}

/// Phase 7b.47, t721: Hive's own `/compact` tags the row its boundary names, once; a boundary
/// with nothing pending (the user's own, the CLI's) tags none, and the turn's result or the
/// process's end drops what is pending.
#[test]
fn t721_only_hives_own_compaction_names_its_row() {
    let now = Instant::now();
    let boundary = |uuid: &str| {
        parse(
            &json!({"type": "system", "subtype": "compact_boundary", "session_id": "s", "uuid": uuid,
                    "compact_metadata": {"trigger": "manual", "pre_tokens": 14168, "post_tokens": 3283}})
            .to_string(),
        )
    };
    let mut s = LiveSession::new("s", now);
    s.on_event(boundary("users"), now);
    assert!(s.state.auto_compacted.is_empty(), "the user's own");

    s.auto_pending = Some(10);
    s.on_event(boundary("hives"), now);
    let row = "compaction:hives".to_owned();
    assert_eq!(s.state.auto_compacted, BTreeMap::from([(row.clone(), 10)]));
    assert_eq!(s.auto_named, vec![(row, 10)]);
    s.on_event(boundary("next"), now);
    assert_eq!(s.state.auto_compacted.len(), 1, "once");

    s.auto_pending = Some(10);
    s.on_event(parse(r#"{"type":"result","subtype":"success"}"#), now);
    assert_eq!(s.auto_pending, None, "a turn that ended with no boundary");
    s.auto_pending = Some(10);
    s.exited(None, now);
    assert_eq!(s.auto_pending, None, "the process ended");

    // The user's message lets Hive compact again later.
    s.auto_done = true;
    s.prompt(hive_protocol::UserInput::text("hello"), now);
    assert!(!s.auto_done);
}
