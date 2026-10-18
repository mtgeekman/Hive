//! Loading one process's rows from a stream fixture.
//!
//! A stream fixture (`fixtures/cli-<version>/stream/<probe>.jsonl`) holds one row per line a
//! recorded `claude` process read or wrote: `{"t_ms", "proc", "dir", "msg"}`, where `dir` is
//! `in` (Hive wrote it to the CLI's stdin) or `out` (the CLI wrote it to stdout), and `msg` is
//! the parsed JSON line, or the raw text when the line was not JSON.

use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    In,
    Out,
}

#[derive(Debug, Clone)]
pub struct Step {
    pub t_ms: u64,
    pub dir: Dir,
    pub msg: Value,
}

#[derive(Deserialize)]
struct Row {
    t_ms: u64,
    proc: String,
    dir: String,
    msg: Value,
}

/// The steps of process `proc_name`, in file order.
pub fn load(text: &str, proc_name: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let row: Row = serde_json::from_str(line)
            .map_err(|e| format!("fixture line {} is not a stream row: {e}", n + 1))?;
        if row.proc != proc_name {
            continue;
        }
        let dir = match row.dir.as_str() {
            "in" => Dir::In,
            "out" => Dir::Out,
            other => return Err(format!("fixture line {} has unknown dir {other:?}", n + 1)),
        };
        steps.push(Step {
            t_ms: row.t_ms,
            dir,
            msg: row.msg,
        });
    }
    if steps.is_empty() {
        return Err(format!("the fixture has no rows for process {proc_name:?}"));
    }
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = concat!(
        r#"{"t_ms": 1, "proc": "main", "dir": "in", "msg": {"type": "user"}}"#,
        "\n",
        r#"{"t_ms": 2, "proc": "b", "dir": "out", "msg": {"type": "result"}}"#,
        "\n\n",
        r#"{"t_ms": 3, "proc": "main", "dir": "out", "msg": "not json"}"#,
        "\r\n",
    );

    #[test]
    fn keeps_only_the_named_process_in_file_order() {
        let steps = load(TEXT, "main").unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!((steps[0].t_ms, steps[0].dir), (1, Dir::In));
        assert_eq!((steps[1].t_ms, steps[1].dir), (3, Dir::Out));
        assert_eq!(steps[1].msg, Value::String("not json".into()));
    }

    #[test]
    fn a_process_with_no_rows_is_an_error() {
        let err = load(TEXT, "c").unwrap_err();
        assert!(err.contains("\"c\""), "{err}");
    }

    #[test]
    fn an_unknown_dir_is_an_error_not_a_skip() {
        let text = r#"{"t_ms": 1, "proc": "main", "dir": "note", "msg": "spawned"}"#;
        let err = load(text, "main").unwrap_err();
        assert!(err.contains("unknown dir"), "{err}");
    }

    #[test]
    fn a_malformed_row_names_its_line() {
        let text = "{\"t_ms\": 1, \"proc\": \"main\", \"dir\": \"in\", \"msg\": {}}\n{oops\n";
        let err = load(text, "main").unwrap_err();
        assert!(err.contains("line 2"), "{err}");
    }
}
