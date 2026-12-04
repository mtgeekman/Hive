//! What Hive keeps of an Antigravity session while it runs (7b.38, plan-antigravity; the user's
//! choice of 2026-12-01): `agy` keeps the conversation itself, in files Hive cannot read (their
//! steps are Google's own protobuf), so Hive builds the chat's rows from the session's ACP stream,
//! or from `session/load`'s replay of it. The engine writes each whole item, as it ends, as one
//! line of this [`Log`], held in memory while Hive runs. Since 2026-12-02 (the user's choice) Hive
//! also keeps a copy of each session's log in its own folder, saved when its rows settle (a turn's
//! end, a load's answer, the process ending), which the session opens to after a restart
//! ([`crate::agy_sessions::AgySessions::save_log`]). The render model reads the log as it reads a
//! transcript file, by byte offset ([`crate::render::agy`]).

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One whole item of an Antigravity session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Entry {
    /// A prompt the user sent, or one a load replayed; `images` it carried.
    Prompt {
        id: String,
        text: String,
        #[serde(default)]
        images: u32,
    },
    /// The agent's reply text, whole.
    Reply { id: String, text: String },
    /// The agent's thinking, whole.
    Thought { id: String, text: String },
    /// A tool call that ended: agy's tool (`name`, as `run_command` or `mcp_<server>_<tool>`),
    /// ACP's kind of it, its title, its input and its output.
    Tool {
        id: String,
        name: String,
        title: Option<String>,
        #[serde(rename = "toolKind")]
        tool_kind: Option<String>,
        failed: bool,
        input: Value,
        output: Option<String>,
        /// When Hive first saw the call, and when it ended, in milliseconds since the epoch
        /// (7b.45): the timeline's place for it. None in a row written before, or one a load
        /// replayed, whose time Hive does not know.
        #[serde(default, rename = "startedMs", skip_serializing_if = "Option::is_none")]
        started_ms: Option<u64>,
        #[serde(default, rename = "endedMs", skip_serializing_if = "Option::is_none")]
        ended_ms: Option<u64>,
    },
    /// Something the session should say in its chat: a refused load, an error.
    Notice { id: String, text: String },
}

impl Entry {
    pub fn id(&self) -> &str {
        match self {
            Self::Prompt { id, .. }
            | Self::Reply { id, .. }
            | Self::Thought { id, .. }
            | Self::Tool { id, .. }
            | Self::Notice { id, .. } => id,
        }
    }
}

/// A session's lines, one JSON [`Entry`] each, shared by the engine that writes them and the
/// transcript that reads them.
#[derive(Debug, Clone, Default)]
pub struct Log(Arc<parking_lot::Mutex<Vec<u8>>>);

impl Log {
    pub fn new() -> Self {
        Self::default()
    }

    /// A log holding `bytes`, lines as [`Log::push`] wrote them: Hive's copy of a past session.
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        Self(Arc::new(parking_lot::Mutex::new(bytes)))
    }

    /// Appends `entry` as one line.
    pub fn push(&self, entry: &Entry) {
        let mut line = serde_json::to_vec(entry).unwrap_or_default();
        line.push(b'\n');
        self.0.lock().extend_from_slice(&line);
    }

    /// The bytes from `at` to the end.
    pub fn from(&self, at: u64) -> Vec<u8> {
        let bytes = self.0.lock();
        bytes
            .get(at as usize..)
            .map(<[u8]>::to_vec)
            .unwrap_or_default()
    }

    /// The log's length in bytes.
    pub fn len(&self) -> u64 {
        self.0.lock().len() as u64
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether the log holds any row but a notice: the conversation is in it already, so a load
    /// of the session replays nothing into it again.
    pub fn has_rows(&self) -> bool {
        self.from(0)
            .split(|b| *b == b'\n')
            .filter(|l| !l.is_empty())
            .any(|l| !matches!(serde_json::from_slice::<Entry>(l), Ok(Entry::Notice { .. })))
    }
}

/// Each open Antigravity session's log, by session id, shared by the engine, which makes and
/// renames them, and the window state, which opens a session's rows from its log.
#[derive(Debug, Clone, Default)]
pub struct Logs(Arc<parking_lot::Mutex<std::collections::HashMap<String, Log>>>);

impl Logs {
    pub fn insert(&self, session: &str, log: Log) {
        self.0.lock().insert(session.to_owned(), log);
    }

    pub fn get(&self, session: &str) -> Option<Log> {
        self.0.lock().get(session).cloned()
    }

    /// Lets go of session `id`'s log (Remove from Hive).
    pub fn remove(&self, id: &str) {
        self.0.lock().remove(id);
    }

    /// A new session takes the id agy named it by.
    pub fn rename(&self, from: &str, to: &str) {
        let mut logs = self.0.lock();
        if let Some(log) = logs.remove(from) {
            logs.insert(to.to_owned(), log);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_one_line_read_back_from_its_offset() {
        let log = Log::new();
        log.push(&Entry::Prompt {
            id: "p1".into(),
            text: "hi".into(),
            images: 0,
        });
        let first = log.len();
        log.push(&Entry::Reply {
            id: "r1".into(),
            text: "hello\nthere".into(),
        });
        let tail = log.from(first);
        assert_eq!(tail.iter().filter(|b| **b == b'\n').count(), 1);
        let read: Entry = serde_json::from_slice(tail.strip_suffix(b"\n").unwrap()).unwrap();
        assert_eq!(read.id(), "r1");
        assert!(log.from(log.len() + 5).is_empty());
    }
}
