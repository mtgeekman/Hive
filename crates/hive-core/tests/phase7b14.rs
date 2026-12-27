//! Phase 7b.14: what the chat reads of a transcript.

use std::fs;
use std::path::PathBuf;

use hive_core::render::{Item, ItemBody};
use hive_core::transcript::open::{OpenTranscript, Payload};
use serde_json::{Value, json};

fn write(dir: &tempfile::TempDir, lines: &[Value]) -> PathBuf {
    let text: String = lines
        .iter()
        .map(|l| format!("{}\n", serde_json::to_string(l).unwrap()))
        .collect();
    let path = dir.path().join("s.jsonl");
    fs::write(&path, text).unwrap();
    path
}

fn envelope(kind: &str, uuid: &str, parent: Option<&str>, fields: Value) -> Value {
    let mut line = json!({"type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
                          "timestamp": "2026-10-18T10:00:00.000Z", "sessionId": "s"});
    for (k, v) in fields.as_object().unwrap() {
        line[k] = v.clone();
    }
    line
}

fn prompt(uuid: &str, text: &str) -> Value {
    envelope(
        "user",
        uuid,
        None,
        json!({"message": {"role": "user", "content": text}}),
    )
}

fn queued(uuid: &str, parent: &str, prompt: Value) -> Value {
    envelope(
        "attachment",
        uuid,
        Some(parent),
        json!({"attachment": {"type": "queued_command", "prompt": prompt, "commandMode": "prompt",
                              "source_uuid": "sent-1"}}),
    )
}

fn prompts(items: &[Item]) -> Vec<&hive_core::render::Prompt> {
    items
        .iter()
        .filter_map(|i| match &i.body {
            ItemBody::Prompt(p) => Some(p),
            _ => None,
        })
        .collect()
}

const IMAGE: &str = "aGVsbG8=";

fn image() -> Value {
    json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": IMAGE}})
}

/// Item 123: five such lines in the user's transcripts, where the message vanished from the chat.
#[test]
fn a_queued_message_with_an_image_shows_its_text_and_its_image() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        &dir,
        &[
            prompt("p1", "first"),
            queued(
                "q1",
                "p1",
                json!([image(), {"type": "text", "text": "and look at this"}]),
            ),
        ],
    );
    let open = OpenTranscript::open(&path).unwrap();
    let items = open.model().items();
    let shown = prompts(&items);
    assert_eq!(shown.len(), 2, "{items:?}");
    let q = shown[1];
    assert_eq!(q.text, "and look at this");
    assert!(q.queued);
    assert_eq!(q.source.as_deref(), Some("sent-1"));
    assert_eq!(q.attachments.len(), 1);
    assert_eq!(q.attachments[0].kind, "image");
    assert_eq!(q.attachments[0].media_type.as_deref(), Some("image/png"));
    assert_eq!(
        open.payload(q.attachments[0].source).unwrap(),
        Payload::Data {
            media_type: Some("image/png".into()),
            base64: IMAGE.into()
        }
    );
}

#[test]
fn a_queued_image_with_no_text_still_shows() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        &dir,
        &[prompt("p1", "first"), queued("q1", "p1", json!([image()]))],
    );
    let open = OpenTranscript::open(&path).unwrap();
    let items = open.model().items();
    let shown = prompts(&items);
    assert_eq!(shown.len(), 2, "{items:?}");
    assert_eq!(shown[1].text, "");
    assert_eq!(shown[1].attachments.len(), 1);
}

/// The shape every other queued message has still reads as it did.
#[test]
fn a_queued_string_is_read_as_before() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        &dir,
        &[
            prompt("p1", "first"),
            queued("q1", "p1", json!("also this")),
        ],
    );
    let open = OpenTranscript::open(&path).unwrap();
    let items = open.model().items();
    let shown = prompts(&items);
    assert_eq!(shown[1].text, "also this");
    assert!(shown[1].attachments.is_empty());
}

/// A prompt of neither shape stays hidden and does not cost the line.
#[test]
fn a_queued_prompt_of_another_shape_stays_hidden() {
    let dir = tempfile::tempdir().unwrap();
    for odd in [json!({"not": "a prompt"}), json!(5), json!([1, 2])] {
        let path = write(
            &dir,
            &[prompt("p1", "first"), queued("q1", "p1", odd.clone())],
        );
        let open = OpenTranscript::open(&path).unwrap();
        let items = open.model().items();
        assert_eq!(prompts(&items).len(), 1, "{odd}");
    }
}

fn from_origin(uuid: &str, parent: &str, prompt: &str, origin: Value) -> Value {
    envelope(
        "attachment",
        uuid,
        Some(parent),
        json!({"attachment": {"type": "queued_command", "prompt": prompt, "origin": origin}}),
    )
}

fn notices(items: &[Item]) -> Vec<(&str, &str)> {
    items
        .iter()
        .filter_map(|i| match &i.body {
            ItemBody::Notice(n) => Some((n.subtype.as_str(), n.text.as_str())),
            _ => None,
        })
        .collect()
}

/// Item 125: 2 peer messages and 28 from a parent session in the user's subagent transcripts,
/// 2026-11-01, each read as a message the user typed.
#[test]
fn a_message_from_another_session_is_not_the_users() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        &dir,
        &[
            prompt("p1", "first"),
            from_origin(
                "q1",
                "p1",
                "<agent-message from=\"a1\">\nAdding one more.\n</agent-message>",
                json!({"kind": "peer", "from": "a1", "name": "general-purpose",
                       "senderTaskId": "a1", "body": "Adding one more."}),
            ),
            from_origin(
                "q2",
                "q1",
                "Harness update.",
                json!({"kind": "coordinator"}),
            ),
        ],
    );
    let open = OpenTranscript::open(&path).unwrap();
    let items = open.model().items();
    assert_eq!(prompts(&items).len(), 1, "{items:?}");
    assert_eq!(
        notices(&items),
        vec![
            ("message", "From general-purpose: Adding one more."),
            ("message", "From the parent session: Harness update."),
        ]
    );
}

#[test]
fn a_peer_with_no_name_or_body_is_named_by_its_id_and_shows_its_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        &dir,
        &[
            prompt("p1", "first"),
            from_origin("q1", "p1", "hello", json!({"kind": "peer", "from": "a1"})),
            from_origin("q2", "q1", "again", json!({"kind": "peer"})),
        ],
    );
    let open = OpenTranscript::open(&path).unwrap();
    let items = open.model().items();
    assert_eq!(
        notices(&items),
        vec![
            ("message", "From a1: hello"),
            ("message", "From another session: again"),
        ]
    );
}

/// A message the user typed says so, or says nothing; a kind Hive has not seen reads as before.
#[test]
fn a_human_origin_and_an_unknown_one_stay_the_users() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        &dir,
        &[
            prompt("p1", "first"),
            from_origin("q1", "p1", "typed", json!({"kind": "human"})),
            from_origin("q2", "q1", "other", json!({"kind": "something-new"})),
        ],
    );
    let open = OpenTranscript::open(&path).unwrap();
    let items = open.model().items();
    assert_eq!(prompts(&items).len(), 3, "{items:?}");
    assert!(notices(&items).is_empty());
}

/// A hand-back is still filed as one: the peer it comes from has `handback` set.
#[test]
fn a_hand_back_is_not_a_message_from_another_session() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        &dir,
        &[
            prompt("p1", "first"),
            from_origin(
                "q1",
                "p1",
                "<agent-message>",
                json!({"kind": "peer", "handback": true, "from": "a1", "handbackReportText": "done"}),
            ),
        ],
    );
    let open = OpenTranscript::open(&path).unwrap();
    let items = open.model().items();
    assert!(notices(&items).is_empty(), "{items:?}");
    assert!(
        items
            .iter()
            .any(|i| matches!(i.body, ItemBody::Handback(_))),
        "{items:?}"
    );
}

/// 7b.51 (the user's request of 2026-12-26): a message Hive sent carries the line the chat folds
/// it to, sent at rest or while a turn ran; the user's own carries none.
#[test]
fn a_message_of_hives_carries_its_line() {
    let dir = tempfile::tempdir().unwrap();
    let news = "[From Hive, not the user: news of an agent you started.]\n\nAgent 0b1c2d3e-4f50 waits on an answer.";
    let path = write(&dir, &[prompt("p1", news), queued("q1", "p1", json!(news))]);
    let open = OpenTranscript::open(&path).unwrap();
    let items = open.model().items();
    let told: Vec<_> = prompts(&items).iter().map(|p| p.told.as_deref()).collect();
    let line = Some("Agent 0b1c2d3e waits on an answer.");
    assert_eq!(told, [line, line]);

    let path = write(&dir, &[prompt("p1", "Fix the rail.")]);
    let open = OpenTranscript::open(&path).unwrap();
    assert_eq!(prompts(&open.model().items())[0].told, None);
}
