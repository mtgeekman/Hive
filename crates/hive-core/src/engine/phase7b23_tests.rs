//! Phase 7b.23, item 239: a note the user writes beside a question's answer goes to the CLI as
//! that question's `annotations.<question>.notes` (probe p29), beside the preview chosen (p33).

use std::collections::BTreeMap;
use std::time::Instant;

use hive_protocol::{Outbound, parse};
use serde_json::{Value, json};

use super::Choice;
use super::session::{Effect, LiveSession};

fn questions() -> Value {
    json!([
        {"question": "Pick a layout", "header": "Layout", "multiSelect": false,
         "options": [{"label": "Grid", "preview": "# Grid"}, {"label": "List"}]},
        {"question": "Pick extras", "header": "Extras", "multiSelect": true,
         "options": [{"label": "Icons"}, {"label": "Labels"}]}
    ])
}

fn asking() -> LiveSession {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(
        parse(
            &json!({"type": "control_request", "request_id": "r1", "request": {
                "subtype": "can_use_tool", "tool_name": "AskUserQuestion", "display_name": "AskUserQuestion",
                "input": {"questions": questions()}, "tool_use_id": "toolu_r1", "requires_user_interaction": true}})
            .to_string(),
        ),
        now,
    );
    s
}

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(q, a)| ((*q).to_owned(), (*a).to_owned()))
        .collect()
}

fn choice(answers: &[(&str, &str)], notes: &[(&str, &str)]) -> Choice {
    Choice::Answers {
        answers: map(answers),
        notes: map(notes),
    }
}

/// The input the CLI is handed back, or the refusal.
fn sent(choice: Choice) -> Result<Value, String> {
    let mut s = asking();
    let effects = s.answer("r1", choice, Instant::now())?;
    let [Effect::Send(Outbound::Answer(answer))] = effects.as_slice() else {
        panic!("{effects:?}")
    };
    Ok(Outbound::Answer(answer.clone()).to_value()["response"]["response"]["updatedInput"].clone())
}

#[test]
fn a_note_goes_beside_its_answer_and_its_preview() {
    let input = sent(choice(
        &[("Pick a layout", "Grid"), ("Pick extras", "Icons")],
        &[
            ("Pick a layout", "Grid, but narrower"),
            ("Pick extras", "Discuss Labels"),
        ],
    ))
    .unwrap();
    assert_eq!(
        input["annotations"],
        json!({"Pick a layout": {"notes": "Grid, but narrower", "preview": "# Grid"},
               "Pick extras": {"notes": "Discuss Labels"}})
    );
}

#[test]
fn a_blank_note_sends_nothing() {
    let input = sent(choice(
        &[("Pick extras", "Icons")],
        &[("Pick extras", "  \n"), ("Pick a layout", " ")],
    ))
    .unwrap();
    assert_eq!(input.get("annotations"), None);
}

#[test]
fn answers_with_no_notes_are_sent_as_before() {
    let input = sent(choice(&[("Pick a layout", "Grid")], &[])).unwrap();
    assert_eq!(
        input["annotations"],
        json!({"Pick a layout": {"preview": "# Grid"}})
    );
}

#[test]
fn a_note_on_a_question_not_answered_is_refused() {
    let refused = sent(choice(
        &[("Pick a layout", "List")],
        &[("Pick extras", "Later")],
    ));
    assert_eq!(
        refused,
        Err("The note on \"Pick extras\" has no answer beside it.".into())
    );
}

#[test]
fn the_ui_may_leave_notes_out() {
    let choice: Choice =
        serde_json::from_value(json!({"kind": "answers", "answers": {"Pick a layout": "List"}}))
            .unwrap();
    assert_eq!(
        choice,
        Choice::Answers {
            answers: map(&[("Pick a layout", "List")]),
            notes: BTreeMap::new()
        }
    );
}
