//! What a side job leaves behind for the sheet that opens it (Phase 7b.1): a subagent's own
//! transcript, found by the meta file beside it that names the tool call that started it, and a
//! background task's output file (a shell run in the background, a Monitor), read from its end.
//! Both are the CLI's files: read only, never written.

use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::claude_paths::{self, subagents_of};

/// The most of a task's output read when it is first shown: its end.
pub const OUTPUT_TAIL: u64 = 64 * 1024;
/// The most read at once as the output grows.
pub const OUTPUT_STEP: u64 = 256 * 1024;

/// The subagent the tool call `tool_use_id` started in the session whose transcript is
/// `transcript`: its id and its transcript. `None` when no meta file names that call (a
/// subagent whose transcript the CLI has not written yet, or a version that writes none).
pub fn find_agent(transcript: &Path, tool_use_id: &str) -> io::Result<Option<(String, PathBuf)>> {
    #[derive(Deserialize)]
    struct Meta {
        #[serde(default, rename = "toolUseId")]
        tool_use_id: Option<String>,
    }
    let dir = subagents_of(transcript);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    for entry in entries {
        // An entry that does not list is passed over, as a meta file that does not read is.
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(agent) = name
            .strip_prefix("agent-")
            .and_then(|n| n.strip_suffix(".meta.json"))
        else {
            continue;
        };
        // A meta file that does not read, or cannot be opened at all (locked, a folder of that
        // name: 7b.43), names no call; the others are still looked at.
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(meta) = serde_json::from_slice::<Meta>(&bytes) else {
            continue;
        };
        if meta.tool_use_id.as_deref() == Some(tool_use_id) {
            return Ok(Some((
                agent.to_owned(),
                dir.join(format!("agent-{agent}.jsonl")),
            )));
        }
    }
    Ok(None)
}

/// Some of a task's output: the text from byte `from` to byte `to` of its file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TaskOutput {
    pub text: String,
    pub from: u64,
    /// Where the next read starts.
    pub to: u64,
    /// The file holds output before `from` that was not read.
    pub cut: bool,
}

/// The output of task `task` of the session whose transcript is `transcript`: from byte `from`
/// when the UI has read up to there, else the file's end ([`OUTPUT_TAIL`]); a file shorter than
/// `from` was written again and is read from its end. Nothing yet when the file does not exist.
pub fn read_output(transcript: &Path, task: &str, from: Option<u64>) -> io::Result<TaskOutput> {
    read_from(&output_of(transcript, task)?, from)
}

/// [`read_output`] of the file at `path`.
fn read_from(path: &Path, from: Option<u64>) -> io::Result<TaskOutput> {
    let mut file = match claude_paths::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(TaskOutput {
                text: String::new(),
                from: 0,
                to: 0,
                cut: false,
            });
        }
        Err(e) => return Err(e),
    };
    let len = file.metadata()?.len();
    let (start, tail) = match from {
        Some(from) if from <= len => (from, false),
        _ => (len.saturating_sub(OUTPUT_TAIL), true),
    };
    let end = len.min(start + OUTPUT_STEP);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::with_capacity((end - start) as usize);
    file.take(end - start).read_to_end(&mut bytes)?;
    // A tail starts where a line does, and any read ends where one does unless the file ends
    // there, so no line or character is cut in two.
    let skip = if tail && start > 0 {
        bytes.iter().position(|&b| b == b'\n').map_or(0, |i| i + 1)
    } else {
        0
    };
    let keep = if end < len {
        bytes
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(bytes.len(), |i| i + 1)
    } else {
        bytes.len()
    };
    let keep = keep.max(skip);
    Ok(TaskOutput {
        text: String::from_utf8_lossy(&bytes[skip..keep]).into_owned(),
        from: start + skip as u64,
        to: start + keep as u64,
        cut: start + skip as u64 > 0,
    })
}

/// The output file of task `task`: in the CLI's task folder for the session's project and id.
fn output_of(transcript: &Path, task: &str) -> io::Result<PathBuf> {
    let session = transcript.file_stem().and_then(|s| s.to_str());
    let folder = transcript
        .parent()
        .and_then(Path::file_name)
        .and_then(|f| f.to_str());
    let (Some(session), Some(folder)) = (session, folder) else {
        return Err(io::Error::other(
            "the session's transcript has no project folder",
        ));
    };
    claude_paths::task_output(folder, session, task)
        .ok_or_else(|| io::Error::other(format!("{task} is not a task id")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(dir: &Path) -> PathBuf {
        let project = dir.join("E--p");
        fs::create_dir_all(project.join("s1").join("subagents")).unwrap();
        project.join("s1.jsonl")
    }

    #[test]
    fn a_subagent_is_found_by_the_call_that_started_it() {
        let dir = tempfile::tempdir().unwrap();
        let transcript = session(dir.path());
        let agents = subagents_of(&transcript);
        fs::write(
            agents.join("agent-a1.meta.json"),
            r#"{"toolUseId":"toolu_1"}"#,
        )
        .unwrap();
        fs::write(
            agents.join("agent-a2.meta.json"),
            r#"{"toolUseId":"toolu_2"}"#,
        )
        .unwrap();
        fs::write(agents.join("agent-a3.meta.json"), "not json").unwrap();
        // Item 79: a description cut mid-emoji, as the CLI's JSON.stringify writes it, breaks
        // nothing here: a field Meta does not keep is skipped unread. Pinned, not fixed.
        fs::write(
            agents.join("agent-a4.meta.json"),
            r#"{"description": "cut \ud83d", "toolUseId": "toolu_4"}"#,
        )
        .unwrap();
        fs::write(agents.join("agent-a2.jsonl"), "").unwrap();
        // 7b.43: a meta file that cannot be read at all (here a folder of that name) names no
        // call either, and the others are still looked at. It ended the whole search.
        fs::create_dir(agents.join("agent-a0.meta.json")).unwrap();
        assert_eq!(
            find_agent(&transcript, "toolu_2").unwrap(),
            Some(("a2".into(), agents.join("agent-a2.jsonl")))
        );
        assert_eq!(find_agent(&transcript, "toolu_9").unwrap(), None);
        assert_eq!(
            find_agent(&transcript, "toolu_4").unwrap().unwrap().0,
            "a4",
            "a lone surrogate in the meta file"
        );
        // A session with no subagents has no folder for them.
        let other = dir.path().join("E--p").join("s2.jsonl");
        assert_eq!(find_agent(&other, "toolu_1").unwrap(), None);
    }

    fn output(lines: usize) -> (tempfile::TempDir, PathBuf, String) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t1.output");
        let text: String = (0..lines).map(|i| format!("line {i:06}\n")).collect();
        fs::write(&path, &text).unwrap();
        (dir, path, text)
    }

    #[test]
    fn a_short_output_is_read_whole_and_then_as_it_grows() {
        let (_dir, path, text) = output(3);
        let first = read_from(&path, None).unwrap();
        assert_eq!(
            (first.text.as_str(), first.from, first.cut),
            (text.as_str(), 0, false)
        );
        assert_eq!(first.to, text.len() as u64);
        let mut more = fs::OpenOptions::new().append(true).open(&path).unwrap();
        io::Write::write_all(&mut more, b"line 000003\n").unwrap();
        let next = read_from(&path, Some(first.to)).unwrap();
        assert_eq!(next.text, "line 000003\n");
        assert_eq!(next.from, first.to);
        // Nothing new reads as nothing.
        assert_eq!(read_from(&path, Some(next.to)).unwrap().text, "");
    }

    #[test]
    fn a_long_output_shows_its_end_from_a_whole_line() {
        // 12 bytes a line: well over the tail.
        let (_dir, path, text) = output(20_000);
        let tail = read_from(&path, None).unwrap();
        assert!(tail.cut);
        assert!(tail.text.starts_with("line "), "{:?}", &tail.text[..20]);
        assert!(tail.text.len() as u64 <= OUTPUT_TAIL);
        assert_eq!(tail.to, text.len() as u64);
        assert_eq!(&text[tail.from as usize..], tail.text);
    }

    #[test]
    fn a_big_step_ends_on_a_whole_line() {
        let (_dir, path, text) = output(40_000);
        let step = read_from(&path, Some(0)).unwrap();
        assert!(step.to <= OUTPUT_STEP && step.to < text.len() as u64);
        assert!(step.text.ends_with('\n'));
        assert_eq!(&text[..step.to as usize], step.text);
    }

    #[test]
    fn an_output_written_again_is_read_from_its_end_and_a_missing_one_is_empty() {
        let (_dir, path, _) = output(3);
        let gone_past = read_from(&path, Some(10_000)).unwrap();
        assert_eq!(gone_past.from, 0);
        assert_eq!(gone_past.text.lines().count(), 3);
        let missing = read_from(&path.with_file_name("none.output"), None).unwrap();
        assert_eq!((missing.text.as_str(), missing.to), ("", 0));
    }
}
