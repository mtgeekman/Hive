//! Phase 7b.31: the message list's search box (the user's request, 2026-11-12) matches the whole
//! text of the user's messages, not only the first line the list shows, without regard to case.

use std::fs;

use hive_core::transcript::open::OpenTranscript;
use serde_json::json;

fn transcript_line(
    kind: &str,
    uuid: &str,
    parent: Option<&str>,
    fields: serde_json::Value,
) -> String {
    let mut line = json!({
        "type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
        "timestamp": "2026-11-13T10:00:00.000Z", "cwd": "E:/p", "version": "2.1.322",
        "sessionId": "s"
    });
    for (k, v) in fields.as_object().unwrap() {
        line[k] = v.clone();
    }
    format!("{line}\n")
}

fn prompt(uuid: &str, parent: Option<&str>, text: &str) -> String {
    transcript_line(
        "user",
        uuid,
        parent,
        json!({"message": {"role": "user", "content": text}}),
    )
}

fn reply(uuid: &str, parent: &str, text: &str) -> String {
    transcript_line(
        "assistant",
        uuid,
        Some(parent),
        json!({"message": {"id": format!("m-{uuid}"), "model": "claude-opus-5-5", "role": "assistant",
               "content": [{"type": "text", "text": text}]}}),
    )
}

fn session() -> (tempfile::TempDir, OpenTranscript) {
    let mut text = prompt(
        "p1",
        None,
        "Look at the flight model.\nThen check the RUDDER trim.",
    );
    text += &reply("a1", "p1", "The rudder trim is fine.");
    text += &prompt("p2", Some("a1"), "Now the landing gear.");
    text += &reply("a2", "p2", "Done.");
    text += &transcript_line(
        "user",
        "c1",
        Some("a2"),
        json!({"message": {"role": "user", "content": "<command-name>/effort</command-name>\n<command-message>effort</command-message>\n<command-args>rudder</command-args>"}}),
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    fs::write(&path, text).unwrap();
    let mut open = OpenTranscript::open(&path).unwrap();
    while !open.history_done() {
        open.read_history().unwrap();
    }
    (dir, open)
}

#[test]
fn a_search_matches_a_messages_whole_text_without_regard_to_case() {
    let (_dir, open) = session();
    let model = open.model();
    let ids: Vec<String> = model.user_messages().into_iter().map(|m| m.item).collect();
    assert_eq!(ids.len(), 2, "two messages: {ids:?}");
    // Past the first line the list shows, and in another case; not the reply that says it too,
    // nor the slash command whose args do.
    assert_eq!(model.user_messages_matching("rudder"), vec![ids[0].clone()]);
    assert_eq!(
        model.user_messages_matching("LANDING"),
        vec![ids[1].clone()]
    );
    assert_eq!(model.user_messages_matching("the"), ids);
    assert!(model.user_messages_matching("aileron").is_empty());
}

#[test]
fn an_empty_search_matches_every_message() {
    let (_dir, open) = session();
    let model = open.model();
    let ids: Vec<String> = model.user_messages().into_iter().map(|m| m.item).collect();
    assert_eq!(model.user_messages_matching(""), ids);
}
