//! Phase 7b.2 review findings in core: a shell's streams on a line with a lone surrogate escape
//! (RV2), which the render model reads (the line reader repairs them) but the streams reader
//! refused.

use std::fs;

use hive_core::transcript::open::{OpenTranscript, Streams};

/// A JSON escape for half of a surrogate pair, written without the escape in this source.
fn lone() -> String {
    format!("{}u{}", '\\', "d83d")
}

#[test]
fn rv2_a_shells_streams_read_past_a_lone_surrogate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    let envelope = |kind: &str, uuid: &str, parent: &str| {
        format!(
            r#""type":"{kind}","uuid":"{uuid}","parentUuid":{parent},"isSidechain":false,"timestamp":"2026-10-23T21:00:00.000Z","cwd":"E:\\p","version":"2.1.305","sessionId":"s""#
        )
    };
    let lines = [
        format!(
            r#"{{{},"message":{{"role":"user","content":"go"}}}}"#,
            envelope("user", "p1", "null")
        ),
        format!(
            r#"{{{},"message":{{"id":"m1","model":"claude-opus-5-5","role":"assistant","content":[{{"type":"tool_use","id":"t1","name":"Bash","input":{{"command":"echo"}}}}]}}}}"#,
            envelope("assistant", "a1", r#""p1""#)
        ),
        format!(
            r#"{{{},"message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"t1","content":"half {l}"}}]}},"toolUseResult":{{"stdout":"half {l}","stderr":"","interrupted":false,"isImage":false}}}}"#,
            envelope("user", "r1", r#""a1""#),
            l = lone()
        ),
    ];
    fs::write(&path, lines.join("\n") + "\n").unwrap();
    let open = OpenTranscript::open(&path).unwrap();
    let call = open
        .model()
        .call("t1")
        .expect("the line reader reads the call");
    let source = call.result.expect("and its result").text.source;
    let streams = open.shell_streams(source).unwrap().unwrap();
    assert_eq!(
        streams,
        Streams {
            stdout: "half \u{fffd}".into(),
            stderr: String::new(),
            interrupted: false,
            exit_note: None,
        }
    );
}
