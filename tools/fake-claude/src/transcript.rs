//! Writing the session's transcript in step with the replay, so a test sees the file grow the
//! way the CLI grows it: Hive reads its chat rows from the transcript, and the stream adds only
//! what the file cannot.
//!
//! `FAKE_CLAUDE_TRANSCRIPT` names the file to write and `FAKE_CLAUDE_TRANSCRIPT_FROM` the recorded
//! transcript whose lines are copied into it; set both or neither. Without them fake-claude
//! writes no transcript. `FAKE_CLAUDE_TRANSCRIPT_LAG_MS` delays every write by that much, order
//! kept (the real CLI wrote lines 28 to 165 ms after their stream line, measured 2026-10-20).
//!
//! When recorded lines are copied (released):
//!
//! - A stream line with a `uuid` releases every recorded line up to and including the one with
//!   that `uuid`.
//! - A prompt from the caller while no turn runs releases the lines up to and including the
//!   recorded prompt it stands for. Sent while a turn runs, the prompt joins that turn (probe
//!   p23), so a later stream line releases it.
//! - `result`, and the end of the replay, release the lines up to the next prompt or `enqueue`,
//!   which belong to what comes next (in a session resumed later, another process's turn).
//!
//! The recorded prompts (anchors) are the `user` lines written for the caller's messages (not a
//! tool result, not `isMeta`, no `origin` such as a task notification's, not a line the stream
//! also carries) and the `queued_command` attachments. The caller's n-th message stands for the n-th anchor. When it carries a `uuid`,
//! every copy of the anchor's recorded id is written as the caller's, as the CLI keeps the id
//! Hive gives a message (checked 2026-10-20).
//!
//! A file that already holds lines is taken to hold the recording's first lines (a resumed
//! session): copying starts after them, and prompts are counted from there.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::Value;

/// Where the transcript goes and where its lines come from.
pub struct Config {
    pub dest: PathBuf,
    pub from: PathBuf,
    pub lag: Duration,
}

impl Config {
    /// `None` when no transcript is asked for.
    pub fn from_env() -> Result<Option<Self>, String> {
        let dest = std::env::var_os("FAKE_CLAUDE_TRANSCRIPT").map(PathBuf::from);
        let from = std::env::var_os("FAKE_CLAUDE_TRANSCRIPT_FROM").map(PathBuf::from);
        let (dest, from) = match (dest, from) {
            (None, None) => return Ok(None),
            (Some(dest), Some(from)) => (dest, from),
            _ => {
                return Err(
                    "set FAKE_CLAUDE_TRANSCRIPT and FAKE_CLAUDE_TRANSCRIPT_FROM together".into(),
                );
            }
        };
        let lag = match std::env::var("FAKE_CLAUDE_TRANSCRIPT_LAG_MS") {
            Err(_) => Duration::ZERO,
            Ok(s) => Duration::from_millis(s.parse::<u64>().map_err(|_| {
                format!("FAKE_CLAUDE_TRANSCRIPT_LAG_MS must be whole milliseconds, got {s:?}")
            })?),
        };
        Ok(Some(Self { dest, from, lag }))
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    /// A recorded prompt; holds the id the CLI wrote for it.
    Anchor(String),
    /// A `queue-operation` that enqueues a message.
    Enqueue,
    Plain,
}

pub struct Transcript {
    lines: Vec<String>,
    uuids: Vec<Option<String>>,
    kinds: Vec<Kind>,
    /// Lines before this one are released.
    cursor: usize,
    /// Where this process's part of the recording starts.
    first: usize,
    /// Caller prompts seen.
    prompts: usize,
    renames: Vec<(String, String)>,
    /// Between a turn's `system/init` and its `result`.
    busy: bool,
    lag: Duration,
    sink: Sink,
}

enum Sink {
    Writer {
        lines: mpsc::Sender<(Instant, String)>,
        thread: JoinHandle<io::Result<()>>,
    },
    #[cfg(test)]
    Memory(Vec<String>),
}

impl Transcript {
    /// Reads the recording and opens the file. `stream_uuids` are the uuids of the stream lines
    /// this process will write.
    pub fn open(config: &Config, stream_uuids: &HashSet<String>) -> Result<Self, String> {
        let text = fs::read_to_string(&config.from)
            .map_err(|e| format!("cannot read {}: {e}", config.from.display()))?;
        let present = match fs::read_to_string(&config.dest) {
            Ok(text) => text.lines().filter(|l| !l.trim().is_empty()).count(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
            Err(e) => return Err(format!("cannot read {}: {e}", config.dest.display())),
        };
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&config.dest)
            .map_err(|e| format!("cannot open {}: {e}", config.dest.display()))?;
        let (lines, rx) = mpsc::channel();
        let thread = thread::spawn(move || write_lines(file, rx));
        let mut transcript = Self::from_text(
            &text,
            stream_uuids,
            Sink::Writer { lines, thread },
            config.lag,
        );
        if present > transcript.lines.len() {
            return Err(format!(
                "{} holds {present} lines, more than the {} recorded",
                config.dest.display(),
                transcript.lines.len()
            ));
        }
        transcript.cursor = present;
        transcript.first = present;
        Ok(transcript)
    }

    fn from_text(text: &str, stream_uuids: &HashSet<String>, sink: Sink, lag: Duration) -> Self {
        let lines: Vec<String> = text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(str::to_owned)
            .collect();
        let values: Vec<Value> = lines
            .iter()
            .map(|l| serde_json::from_str(l).unwrap_or(Value::Null))
            .collect();
        Self {
            uuids: values
                .iter()
                .map(|v| v["uuid"].as_str().map(str::to_owned))
                .collect(),
            kinds: values.iter().map(|v| kind(v, stream_uuids)).collect(),
            lines,
            cursor: 0,
            first: 0,
            prompts: 0,
            renames: Vec::new(),
            busy: false,
            lag,
            sink,
        }
    }

    /// After a stream line is written.
    pub fn on_out(&mut self, msg: &Value) {
        match (msg["type"].as_str(), msg["subtype"].as_str()) {
            (Some("system"), Some("init")) => self.busy = true,
            (Some("result"), _) => {
                self.busy = false;
                self.release(self.boundary());
                return;
            }
            _ => {}
        }
        if let Some(uuid) = msg["uuid"].as_str()
            && let Some(i) =
                (self.cursor..self.lines.len()).find(|&i| self.uuids[i].as_deref() == Some(uuid))
        {
            self.release(i + 1);
        }
    }

    /// After a line from the caller is accepted.
    pub fn on_in(&mut self, msg: &Value) {
        if msg["type"] != "user" {
            return;
        }
        let n = self.prompts;
        self.prompts += 1;
        let Some(anchor) = (self.first..self.lines.len())
            .filter(|&i| matches!(self.kinds[i], Kind::Anchor(_)))
            .nth(n)
        else {
            return;
        };
        if let (Kind::Anchor(recorded), Some(given)) = (&self.kinds[anchor], msg["uuid"].as_str()) {
            self.renames.push((recorded.clone(), given.to_owned()));
        }
        if !self.busy {
            self.release(anchor + 1);
        }
    }

    /// Where what comes next starts: the next prompt or `enqueue`, else the end.
    fn boundary(&self) -> usize {
        (self.cursor..self.lines.len())
            .find(|&i| self.kinds[i] != Kind::Plain)
            .unwrap_or(self.lines.len())
    }

    /// Releases the lines this process wrote last and waits until they are written.
    pub fn finish(mut self) -> io::Result<()> {
        self.release(self.boundary());
        match self.sink {
            Sink::Writer { lines, thread } => {
                drop(lines);
                thread
                    .join()
                    .map_err(|_| io::Error::other("the transcript writer panicked"))?
            }
            #[cfg(test)]
            Sink::Memory(_) => Ok(()),
        }
    }

    fn release(&mut self, end: usize) {
        let due = Instant::now() + self.lag;
        while self.cursor < end {
            let mut line = self.lines[self.cursor].clone();
            for (from, to) in &self.renames {
                line = line.replace(from.as_str(), to);
            }
            match &mut self.sink {
                // The writer stops only on a write error, which finish reports.
                Sink::Writer { lines, .. } => {
                    let _ = lines.send((due, line));
                }
                #[cfg(test)]
                Sink::Memory(written) => written.push(line),
            }
            self.cursor += 1;
        }
    }
}

fn write_lines(mut file: File, lines: mpsc::Receiver<(Instant, String)>) -> io::Result<()> {
    for (due, line) in lines {
        let now = Instant::now();
        if due > now {
            thread::sleep(due - now);
        }
        // One write per line, as the CLI appends whole lines.
        file.write_all(format!("{line}\n").as_bytes())?;
        file.flush()?;
    }
    Ok(())
}

fn kind(line: &Value, stream_uuids: &HashSet<String>) -> Kind {
    match line["type"].as_str() {
        Some("queue-operation") if line["operation"] == "enqueue" => Kind::Enqueue,
        Some("attachment") if line["attachment"]["type"] == "queued_command" => {
            match line["attachment"]["source_uuid"].as_str() {
                Some(id) => Kind::Anchor(id.to_owned()),
                None => Kind::Plain,
            }
        }
        Some("user") => {
            let tool_result = line["message"]["content"]
                .as_array()
                .is_some_and(|blocks| blocks.iter().any(|b| b["type"] == "tool_result"));
            // A line with an `origin` is one the CLI wrote itself, such as a task notification.
            let from_cli = line.get("origin").is_some() || line["isMeta"] == true;
            match line["uuid"].as_str() {
                Some(uuid) if !from_cli && !tool_result && !stream_uuids.contains(uuid) => {
                    Kind::Anchor(uuid.to_owned())
                }
                _ => Kind::Plain,
            }
        }
        _ => Kind::Plain,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::{self, Dir, Step};
    use std::path::Path;

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/cli-2.1.296")
    }

    fn steps(probe: &str, proc_name: &str) -> Vec<Step> {
        let text = fs::read_to_string(fixtures().join(format!("stream/{probe}.jsonl"))).unwrap();
        script::load(&text, proc_name).unwrap()
    }

    fn stream_uuids(steps: &[Step]) -> HashSet<String> {
        steps
            .iter()
            .filter(|s| s.dir == Dir::Out)
            .filter_map(|s| s.msg["uuid"].as_str().map(str::to_owned))
            .collect()
    }

    /// The probe's one session transcript, if it recorded exactly one.
    fn only_transcript(probe: &str) -> Option<String> {
        let dir = fixtures().join("transcripts").join(probe);
        let files: Vec<PathBuf> = fs::read_dir(dir)
            .ok()?
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
            .collect();
        match files.as_slice() {
            [one] => Some(fs::read_to_string(one).unwrap()),
            _ => None,
        }
    }

    fn memory(probe: &str, steps: &[Step]) -> Transcript {
        let text = only_transcript(probe).unwrap();
        Transcript::from_text(
            &text,
            &stream_uuids(steps),
            Sink::Memory(Vec::new()),
            Duration::ZERO,
        )
    }

    /// Drives the transcript through a process's steps, as the replay does, and returns the
    /// cursor after each step.
    fn drive(t: &mut Transcript, steps: &[Step]) -> Vec<usize> {
        steps
            .iter()
            .map(|s| {
                match s.dir {
                    Dir::Out => t.on_out(&s.msg),
                    Dir::In => t.on_in(&s.msg),
                }
                t.cursor
            })
            .collect()
    }

    #[test]
    fn every_one_process_fixture_has_one_recorded_prompt_per_caller_message() {
        let mut checked = 0;
        for entry in fs::read_dir(fixtures().join("stream")).unwrap() {
            let path = entry.unwrap().path();
            let probe = path.file_stem().unwrap().to_string_lossy().into_owned();
            let text = fs::read_to_string(&path).unwrap();
            if text.contains("\"proc\":\"b\"") || text.contains("\"proc\": \"b\"") {
                continue;
            }
            let Some(transcript) = only_transcript(&probe) else {
                continue;
            };
            let steps = script::load(&text, "main").unwrap();
            let sent = steps
                .iter()
                .filter(|s| s.dir == Dir::In && s.msg["type"] == "user")
                .count();
            let t = Transcript::from_text(
                &transcript,
                &stream_uuids(&steps),
                Sink::Memory(Vec::new()),
                Duration::ZERO,
            );
            let anchors = t
                .kinds
                .iter()
                .filter(|k| matches!(k, Kind::Anchor(_)))
                .count();
            assert_eq!(anchors, sent, "{probe}");
            checked += 1;
        }
        assert!(checked >= 15, "checked {checked}");
    }

    #[test]
    fn a_message_sent_mid_turn_lands_with_the_turn_it_joined() {
        // p23: a prompt, a second message while its Bash tool runs, a third after.
        let steps = steps("p23-queued", "main");
        let mut t = memory("p23-queued", &steps);
        let anchors: Vec<usize> = (0..t.kinds.len())
            .filter(|&i| matches!(t.kinds[i], Kind::Anchor(_)))
            .collect();
        assert_eq!(anchors.len(), 3);
        assert!(t.lines[anchors[1]].contains("queued_command"));
        let cursors = drive(&mut t, &steps);
        let user_steps: Vec<usize> = (0..steps.len())
            .filter(|&i| steps[i].dir == Dir::In && steps[i].msg["type"] == "user")
            .collect();
        // The first prompt lands when it is sent: no turn runs.
        assert_eq!(cursors[user_steps[0]], anchors[0] + 1);
        // The second is sent mid-turn: nothing lands with it.
        assert_eq!(cursors[user_steps[1]], cursors[user_steps[1] - 1]);
        assert!(cursors[user_steps[1]] <= anchors[1]);
        // It has landed by the turn's result, and the third prompt's enqueue has not.
        let result = (0..steps.len())
            .find(|&i| steps[i].msg["type"] == "result")
            .unwrap();
        assert!(cursors[result] > anchors[1]);
        assert!(cursors[result] < anchors[2]);
        assert_eq!(t.kinds[cursors[result]], Kind::Enqueue);
        t.finish().unwrap();
    }

    #[test]
    fn the_caller_uuid_replaces_the_recorded_prompt_id_everywhere() {
        let steps = steps("p10", "main");
        let mut t = memory("p10", &steps);
        let Kind::Anchor(recorded) = t
            .kinds
            .iter()
            .find(|k| matches!(k, Kind::Anchor(_)))
            .unwrap()
            .clone()
        else {
            unreachable!()
        };
        let given = "00000000-0000-4000-8000-00000000c0de";
        for s in &steps {
            match s.dir {
                Dir::Out => t.on_out(&s.msg),
                Dir::In => {
                    let mut msg = s.msg.clone();
                    if msg["type"] == "user" && t.prompts == 0 {
                        msg["uuid"] = given.into();
                    }
                    t.on_in(&msg);
                }
            }
        }
        t.release(t.lines.len());
        let Sink::Memory(written) = &t.sink else {
            unreachable!()
        };
        let all = written.join("\n");
        assert!(!all.contains(&recorded), "the recorded id is gone");
        // The prompt line and the reply that names it as its parent both carry the new id.
        assert!(all.matches(given).count() >= 2, "{all}");
        assert_eq!(written.len(), t.lines.len());
    }

    #[test]
    fn a_resumed_file_continues_after_the_lines_it_holds() {
        let tmp = tempfile::tempdir().unwrap();
        let from = tmp.path().join("from.jsonl");
        let dest = tmp.path().join("dest.jsonl");
        let recorded = only_transcript("p10").unwrap();
        fs::write(&from, &recorded).unwrap();
        let lines: Vec<&str> = recorded.lines().collect();
        fs::write(&dest, format!("{}\n{}\n", lines[0], lines[1])).unwrap();
        let config = Config {
            dest: dest.clone(),
            from,
            lag: Duration::ZERO,
        };
        let steps = steps("p10", "main");
        let mut t = Transcript::open(&config, &stream_uuids(&steps)).unwrap();
        assert_eq!((t.cursor, t.first), (2, 2));
        drive(&mut t, &steps);
        t.finish().unwrap();
        assert_eq!(fs::read_to_string(&dest).unwrap(), recorded);
    }

    #[test]
    fn the_end_of_a_replay_leaves_the_next_process_its_turn() {
        // p21: main ran the session's first turn; b resumed it later in the same file.
        let steps = steps("p21-resume-fork", "main");
        let text = fs::read_to_string(
            fixtures()
                .join("transcripts/p21-resume-fork/e3237d8e-a848-4f97-b264-69515f6a5e6d.jsonl"),
        )
        .unwrap();
        let mut t = Transcript::from_text(
            &text,
            &stream_uuids(&steps),
            Sink::Memory(Vec::new()),
            Duration::ZERO,
        );
        drive(&mut t, &steps);
        t.release(t.boundary());
        let Sink::Memory(written) = &t.sink else {
            unreachable!()
        };
        assert!(written.len() < t.lines.len(), "b's lines are left for b");
        assert!(written.iter().any(|l| l.contains("quince")));
        assert!(
            !written
                .iter()
                .any(|l| l.contains("What word did I ask you"))
        );
    }

    #[test]
    fn a_file_longer_than_the_recording_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let from = tmp.path().join("from.jsonl");
        fs::write(&from, "{}\n").unwrap();
        let dest = tmp.path().join("dest.jsonl");
        fs::write(&dest, "{}\n{}\n").unwrap();
        let config = Config {
            dest,
            from,
            lag: Duration::ZERO,
        };
        let Err(err) = Transcript::open(&config, &HashSet::new()) else {
            panic!("a file longer than the recording was accepted")
        };
        assert!(err.contains("more than"), "{err}");
    }
}
