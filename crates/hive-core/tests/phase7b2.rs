//! Phase 7b.2, tool call tracking in core: a call read whole for the inspector, and a shell's
//! result read again for its stdout and stderr apart, which the text the model saw runs together
//! (all 767 shell results with stderr in the user's 300 newest sessions, 2026-10-23).

use std::fs;
use std::path::PathBuf;

use hive_core::transcript::open::{OpenTranscript, Streams};
use serde_json::{Value, json};

fn line(kind: &str, uuid: &str, parent: Option<&str>, fields: Value) -> Value {
    let mut line = json!({
        "type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
        "timestamp": format!("2026-10-23T21:00:0{}.000Z", uuid.len() % 10), "cwd": "E:\\p",
        "version": "2.1.305", "sessionId": "s"
    });
    for (k, v) in fields.as_object().unwrap() {
        line[k] = v.clone();
    }
    line
}

fn session() -> Vec<Value> {
    vec![
        line(
            "user",
            "p1",
            None,
            json!({"message": {"role": "user", "content": "test it"}}),
        ),
        line(
            "assistant",
            "a1",
            Some("p1"),
            json!({"message": {"id": "m1", "model": "claude-opus-5-5", "role": "assistant", "content": [
                {"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "cargo test"}},
                {"type": "tool_use", "id": "t2", "name": "Read", "input": {"file_path": "E:\\p\\a.rs"}}
            ]}}),
        ),
        line(
            "user",
            "r1",
            Some("a1"),
            json!({
                "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1",
                            "content": "running 2 tests\nwarning: unused import", "is_error": true}]},
                "toolUseResult": {"stdout": "running 2 tests", "stderr": "warning: unused import",
                                  "interrupted": false, "isImage": false,
                                  "returnCodeInterpretation": "Tests failed"}
            }),
        ),
        line(
            "user",
            "r2",
            Some("r1"),
            json!({
                "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t2",
                            "content": "1\tfn main() {}"}]},
                "toolUseResult": {"type": "text", "file": {"numLines": 1, "totalLines": 1}}
            }),
        ),
    ]
}

fn opened() -> (tempfile::TempDir, OpenTranscript) {
    let dir = tempfile::tempdir().unwrap();
    let path: PathBuf = dir.path().join("s.jsonl");
    let text: String = session().iter().map(|l| format!("{l}\n")).collect();
    fs::write(&path, text).unwrap();
    let open = OpenTranscript::open(&path).unwrap();
    (dir, open)
}

#[test]
fn a_shells_result_reads_its_stdout_and_stderr_apart() {
    let (_dir, open) = opened();
    let call = open.model().call("t1").unwrap();
    let source = call.result.unwrap().text.source;
    assert_eq!(
        open.shell_streams(source).unwrap(),
        Some(Streams {
            stdout: "running 2 tests".into(),
            stderr: "warning: unused import".into(),
            interrupted: false,
            exit_note: Some("Tests failed".into()),
        })
    );
}

#[test]
fn a_result_that_is_not_a_shells_has_no_streams() {
    let (_dir, open) = opened();
    let source = open.model().call("t2").unwrap().result.unwrap().text.source;
    assert_eq!(open.shell_streams(source).unwrap(), None);
}

#[test]
fn the_calls_list_names_both_with_their_ends() {
    let (_dir, open) = opened();
    let calls = open.model().calls();
    assert_eq!(
        calls
            .iter()
            .map(|c| (c.name.as_str(), c.failed, c.ended.is_some()))
            .collect::<Vec<_>>(),
        [("Bash", true, true), ("Read", false, true)]
    );
}
