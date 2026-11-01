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
