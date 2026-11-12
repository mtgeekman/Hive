//! fake-codex: stands in for `codex app-server` by replaying a recorded fixture
//! (`fixtures/codex-<version>/stream/<probe>.jsonl`, rows `{t_ms, proc, dir, msg}`), so Hive's
//! tests never run the real Codex CLI (Phase 7b.27).
//!
//! Hive spawns it as it would spawn `codex`, so it is configured through the environment:
//!
//! - `FAKE_CODEX_FIXTURE` (required): the stream fixture to replay.
//! - `FAKE_CODEX_PROC`: which recorded process to replay; default `main`.
//!
//! `fake-codex --version` prints the fixture folder's version as the CLI does (`codex-cli
//! 0.167.2`, from `index.json` beside `stream/`) and exits 0. Otherwise its first argument must be
//! `app-server`.
//!
//! The replay: each recorded `out` row is written in order. Each `in` row waits for one line
//! from stdin, which must be the same kind of message: a request or notification of the same
//! method, or an answer to the same server request. The recording's request ids are mapped to
//! the ones the caller sent, so a recorded answer goes out under the caller's id. Text in the
//! caller's lines (a prompt, a thread id) may differ. After the last row it waits for stdin to
//! close; a line then is input the recording never took.
//!
//! Exit codes: 0 the recording finished and stdin closed; 2 bad configuration; 3 the caller
//! strayed from the recording (wrong input or extra input); 4 stdin closed while the recording
//! still expected input; 5 an I/O error.

use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::Value;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fixture = match std::env::var_os("FAKE_CODEX_FIXTURE") {
        Some(f) => PathBuf::from(f),
        None => return fail(2, "FAKE_CODEX_FIXTURE is not set"),
    };
    if args.first().map(String::as_str) == Some("--version") {
        return match version(&fixture) {
            Ok(v) => {
                println!("codex-cli {v}");
                ExitCode::SUCCESS
            }
            Err(e) => fail(2, &e),
        };
    }
    if args.first().map(String::as_str) != Some("app-server") {
        return fail(2, &format!("fake-codex runs as app-server, not {args:?}"));
    }
    let proc_name = std::env::var("FAKE_CODEX_PROC").unwrap_or_else(|_| "main".into());
    let rows = match load(&fixture, &proc_name) {
        Ok(rows) => rows,
        Err(e) => return fail(2, &e),
    };
    match replay(&rows, io::stdin().lock(), io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, why)) => fail(code, &why),
    }
}

fn fail(code: u8, why: &str) -> ExitCode {
    eprintln!("fake-codex: {why}");
    ExitCode::from(code)
}

/// The version `index.json` beside the fixture's `stream/` folder records.
fn version(fixture: &Path) -> Result<String, String> {
    let index = fixture
        .parent()
        .and_then(Path::parent)
        .map(|d| d.join("index.json"))
        .ok_or("the fixture is not in a stream/ folder")?;
    let text = std::fs::read_to_string(&index).map_err(|e| format!("{}: {e}", index.display()))?;
    let value: Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", index.display()))?;
    value["version"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{} names no version", index.display()))
}

#[derive(Debug, Clone, PartialEq)]
struct Row {
    input: bool,
    msg: Value,
}

fn load(fixture: &Path, proc_name: &str) -> Result<Vec<Row>, String> {
    let text =
        std::fs::read_to_string(fixture).map_err(|e| format!("{}: {e}", fixture.display()))?;
    let mut rows = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let row: Value =
            serde_json::from_str(line).map_err(|e| format!("fixture line {}: {e}", n + 1))?;
        if row["proc"].as_str() != Some(proc_name) {
            continue;
        }
        match row["dir"].as_str() {
            Some("in") => rows.push(Row {
                input: true,
                msg: row["msg"].clone(),
            }),
            Some("out") => rows.push(Row {
                input: false,
                msg: row["msg"].clone(),
            }),
            _ => {}
        }
    }
    if rows.is_empty() {
        return Err(format!("the fixture has no rows of process {proc_name}"));
    }
    Ok(rows)
}

/// What kind of message a line is, as the replay matches it: a request or notification by its
/// method, an answer to a server request by its id.
fn kind_of(msg: &Value) -> String {
    match (msg["method"].as_str(), msg.get("id")) {
        (Some(method), Some(_)) => format!("request {method}"),
        (Some(method), None) => format!("notification {method}"),
        (None, Some(id)) => format!("answer to {id}"),
        _ => "unreadable".into(),
    }
}

fn replay(rows: &[Row], stdin: impl BufRead, mut stdout: impl Write) -> Result<(), (u8, String)> {
    let io_error = |e: io::Error| (5u8, format!("I/O: {e}"));
    let mut lines = stdin.lines();
    // The recording's ids for the caller's requests, to the caller's own.
    let mut ids: HashMap<String, Value> = HashMap::new();
    for row in rows {
        if row.input {
            let line = match lines.next() {
                Some(line) => line.map_err(io_error)?,
                None => {
                    return Err((
                        4,
                        format!("stdin closed; the recording expected {}", kind_of(&row.msg)),
                    ));
                }
            };
            let got: Value =
                serde_json::from_str(&line).map_err(|e| (3, format!("not JSON: {e}: {line}")))?;
            let (want, have) = (kind_of(&row.msg), kind_of(&got));
            if want != have {
                return Err((3, format!("expected {want}, got {have}")));
            }
            if row.msg["method"].is_string()
                && let (Some(recorded), Some(sent)) = (row.msg.get("id"), got.get("id"))
            {
                ids.insert(recorded.to_string(), sent.clone());
            }
            continue;
        }
        let mut msg = row.msg.clone();
        let answers_caller = msg.get("method").is_none();
        if answers_caller
            && let Some(id) = msg.get("id").map(Value::to_string)
            && let Some(sent) = ids.get(&id)
        {
            msg["id"] = sent.clone();
        }
        writeln!(stdout, "{msg}").map_err(io_error)?;
        stdout.flush().map_err(io_error)?;
    }
    match lines.next() {
        None => Ok(()),
        Some(Ok(line)) => Err((3, format!("input after the recording ended: {line}"))),
        Some(Err(e)) => Err(io_error(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rows() -> Vec<Row> {
        vec![
            Row {
                input: true,
                msg: json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
            },
            Row {
                input: false,
                msg: json!({"id": 1, "result": {"codexHome": "C:\\Users\\USER\\.codex"}}),
            },
            Row {
                input: true,
                msg: json!({"jsonrpc": "2.0", "method": "initialized"}),
            },
            Row {
                input: false,
                msg: json!({"method": "item/commandExecution/requestApproval", "id": 0, "params": {}}),
            },
            Row {
                input: true,
                msg: json!({"jsonrpc": "2.0", "id": 0, "result": {"decision": "accept"}}),
            },
            Row {
                input: false,
                msg: json!({"method": "turn/completed", "params": {}}),
            },
        ]
    }

    fn run(input: &str) -> (Result<(), (u8, String)>, String) {
        let mut out = Vec::new();
        let result = replay(&rows(), input.as_bytes(), &mut out);
        (result, String::from_utf8(out).unwrap())
    }

    #[test]
    fn the_recording_replays_with_answers_under_the_callers_ids() {
        let (result, out) = run(concat!(
            r#"{"jsonrpc":"2.0","id":41,"method":"initialize","params":{"clientInfo":{"name":"hive"}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"initialized"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":0,"result":{"decision":"accept"}}"#,
            "\n",
        ));
        assert_eq!(result, Ok(()));
        let lines: Vec<Value> = out
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(
            lines[0]["id"],
            json!(41),
            "the answer goes under the caller's id"
        );
        assert_eq!(
            lines[1]["id"],
            json!(0),
            "the server's own request keeps its id"
        );
        assert_eq!(lines[2]["method"], "turn/completed");
    }

    #[test]
    fn a_caller_that_strays_or_stops_early_or_says_more_is_told() {
        let (result, _) = run(r#"{"jsonrpc":"2.0","id":1,"method":"thread/start","params":{}}"#);
        assert_eq!(result.unwrap_err().0, 3, "another method");
        let (result, _) = run(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#);
        assert_eq!(result.unwrap_err().0, 4, "stdin closed early");
        let (result, _) = run(concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"initialized"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":0,"result":{}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"turn/start"}"#,
            "\n",
        ));
        assert_eq!(result.unwrap_err().0, 3, "input after the end");
    }

    #[test]
    fn the_version_comes_from_the_index_beside_the_stream_folder() {
        let tmp = std::env::temp_dir().join(format!("fake-codex-{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("stream")).unwrap();
        std::fs::write(tmp.join("index.json"), r#"{"version": "0.167.2"}"#).unwrap();
        assert_eq!(
            version(&tmp.join("stream").join("c01.jsonl")).unwrap(),
            "0.167.2"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
