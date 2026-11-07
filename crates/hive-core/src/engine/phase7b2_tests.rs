//! Phase 7b.2: a question's options with previews (probe p33, CLI 2.1.305). The card carries each
//! option's preview, and an answer that picks an option with one tells the CLI which preview was
//! chosen, in `annotations`, as the CLI's own picker does; the model then reads "selected
//! preview" in the tool result.

use std::collections::BTreeMap;
use std::time::Instant;

use hive_protocol::{Outbound, parse};
use serde_json::{Value, json};

use super::Choice;
use super::session::{Effect, LiveSession};

const GRID: &str = "# Grid\n\n| Tile A | Tile B | Tile C |\n|--------|--------|--------|\n| Tile D | Tile E | Tile F |";

/// p33's request, as recorded, with a multiSelect question added whose options carry previews.
fn questions() -> Value {
    json!([
        {"question": "Pick a layout", "header": "Layout", "multiSelect": false,
         "options": [{"label": "Grid", "description": "Tiles in rows", "preview": GRID},
                     {"label": "List", "description": "One per line", "preview": "# List\n\n- First item\n- Second item"}]},
        {"question": "Pick extras", "header": "Extras", "multiSelect": true,
         "options": [{"label": "Icons", "preview": "icons"}, {"label": "Labels", "preview": "labels"}]}
    ])
}

fn asks(input: Value) -> hive_protocol::Event {
    parse(
        &json!({"type": "control_request", "request_id": "r1", "request": {
            "subtype": "can_use_tool", "tool_name": "AskUserQuestion", "display_name": "AskUserQuestion",
            "input": input, "tool_use_id": "toolu_r1", "requires_user_interaction": true}})
        .to_string(),
    )
}

fn answer(pairs: &[(&str, &str)]) -> Value {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(asks(json!({"questions": questions()})), now);
    let choice = Choice::Answers {
        answers: pairs
            .iter()
            .map(|(q, a)| ((*q).to_owned(), (*a).to_owned()))
            .collect::<BTreeMap<_, _>>(),
        notes: BTreeMap::new(),
    };
    let effects = s.answer("r1", choice, now).unwrap();
    let [Effect::Send(Outbound::Answer(answer))] = effects.as_slice() else {
        panic!("{effects:?}")
    };
    Outbound::Answer(answer.clone()).to_value()["response"]["response"]["updatedInput"].clone()
}

#[test]
fn a_cards_options_carry_their_previews() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(asks(json!({"questions": questions()})), now);
    let options = &s.state.cards[0].questions[0].options;
    assert_eq!(options[0].preview.as_deref(), Some(GRID));
    assert_eq!(options[1].description.as_deref(), Some("One per line"));
}

#[test]
fn an_option_picked_with_a_preview_sends_the_preview_chosen() {
    // As p33 sent it.
    assert_eq!(
        answer(&[("Pick a layout", "Grid")]),
        json!({"questions": questions(), "answers": {"Pick a layout": "Grid"},
               "annotations": {"Pick a layout": {"preview": GRID}}})
    );
}

#[test]
fn an_answer_with_no_preview_chosen_sends_no_annotation() {
    // Typed text (Other), and a multiSelect question, even with one option picked: previews
    // belong to single-choice questions.
    assert_eq!(
        answer(&[("Pick a layout", "Mosaic"), ("Pick extras", "Icons")]),
        json!({"questions": questions(),
               "answers": {"Pick a layout": "Mosaic", "Pick extras": "Icons"}})
    );
}

#[test]
fn an_option_with_a_preview_of_another_type_is_still_read() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let odd = json!([{"question": "Q", "header": 7, "multiSelect": false,
                      "options": [{"label": "A", "preview": {"html": "<b>a</b>"}},
                                  {"label": "B", "description": ["b"], "preview": "b"}]}]);
    s.on_event(asks(json!({"questions": odd})), now);
    let card = &s.state.cards[0];
    let q = &card.questions[0];
    assert_eq!(q.header, None);
    assert_eq!(q.options[0].preview, None);
    assert_eq!(
        (
            q.options[1].description.as_deref(),
            q.options[1].preview.as_deref()
        ),
        (None, Some("b"))
    );
    assert_eq!(s.state.notice, None, "the questions were read");
}
