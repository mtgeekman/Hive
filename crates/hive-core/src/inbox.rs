//! The messages sessions leave the user (7b.52, the user's request of 2026-12-26): a decision, a
//! blocker or a surprise an hour into a long run, which would scroll away in the chat. Each stays
//! in Hive's Messages pane, over every project, until the user replies or dismisses it.
//!
//! One of Hive's own files (`inbox.json`), loaded through `versioned` and written through
//! `layout::write_whole`, so it needs no pillar 1 exception. Hive holds the session to checking
//! for a message already there, rather than asking it to: with some of its own open, a new one is
//! not left until the call names every one of them ([`Post::differs_from`]), which it can do only
//! having been shown them. The same words again are refused, answered or dismissed ones included.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::layout::write_whole;
use crate::versioned::{self, Words};

pub const INBOX_VERSION: u32 = 1;
const FILE: &str = "inbox.json";
/// The tool's name.
pub const TOOL: &str = "message_user";

/// The most a message's title may hold, in characters.
pub const TITLE_MAX_CHARS: usize = 100;
/// The most a message's text may hold, in characters.
pub const TEXT_MAX_CHARS: usize = 2_000;
/// The most messages one session may have open: past it, it is telling the user too much.
pub const OPEN_MAX: usize = 10;
/// How many answered and dismissed messages are kept, newest, for a repeat to be known by.
const CLOSED_KEPT: usize = 200;

/// Where a message stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Standing {
    #[default]
    Open,
    Answered,
    Dismissed,
}

/// One message a session left the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct InboxMessage {
    pub id: String,
    /// The key of the project the session is in, or of its chat folder.
    pub project: String,
    pub session: String,
    pub title: String,
    pub text: String,
    /// The session would like an answer; it did not wait for one.
    #[serde(default)]
    pub wants_answer: bool,
    /// When it was left, or last changed by the session.
    pub at_ms: u64,
    /// The user has seen it as it now reads.
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub standing: Standing,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct InboxFile {
    #[serde(default)]
    version: u32,
    /// The last number an id was given.
    #[serde(default)]
    next: u64,
    #[serde(default)]
    messages: Vec<InboxMessage>,
}

/// The one store the window state and the session engine share.
pub type Shared = Arc<Mutex<InboxStore>>;

pub struct InboxStore {
    dir: PathBuf,
    file: InboxFile,
    /// Why saving is refused: the file is a newer Hive's, or could not be read or moved aside.
    read_only: Option<String>,
}

/// A session's call of [`TOOL`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Post {
    pub title: String,
    pub text: String,
    pub wants_answer: bool,
    /// The session's own open message this one takes the place of.
    pub update: Option<String>,
    /// The session's open messages it has checked this one against.
    pub differs_from: Vec<String>,
}

/// What a call came to: the answer for the model, and whether a message was left or changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Posted {
    pub text: String,
    pub changed: bool,
}

/// `text` as two messages are compared: its words, without regard to case or spacing.
fn words(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

impl InboxStore {
    /// Loads `dir/inbox.json`, and anything the user should be told about how it was found.
    pub fn load(dir: &Path) -> (Self, Option<String>) {
        let words = Words {
            what: "messages from sessions",
            fresh: "with none",
        };
        let loaded = versioned::load::<InboxFile>(&dir.join(FILE), INBOX_VERSION, &words);
        let store = InboxStore {
            dir: dir.to_owned(),
            file: loaded.value,
            read_only: loaded.read_only,
        };
        (store, loaded.notice)
    }

    /// The messages neither answered nor dismissed, newest first.
    pub fn open(&self) -> Vec<InboxMessage> {
        let mut open: Vec<InboxMessage> = self
            .file
            .messages
            .iter()
            .filter(|m| m.standing == Standing::Open)
            .cloned()
            .collect();
        open.sort_by_key(|m| std::cmp::Reverse(m.at_ms));
        open
    }

    /// Writes the file after `change`; a change that cannot be saved is not made, so a refusal is
    /// true and a retry leaves no second copy.
    fn change(&mut self, change: impl FnOnce(&mut InboxFile)) -> Result<(), String> {
        let mut file = self.file.clone();
        change(&mut file);
        file.version = INBOX_VERSION;
        let closed = |m: &InboxMessage| m.standing != Standing::Open;
        let mut over = file
            .messages
            .iter()
            .filter(|m| closed(m))
            .count()
            .saturating_sub(CLOSED_KEPT);
        file.messages.retain(|m| {
            let go = over > 0 && closed(m);
            over -= usize::from(go);
            !go
        });
        let saved = match &self.read_only {
            Some(why) => Err(io::Error::new(io::ErrorKind::PermissionDenied, why.clone())),
            None => write_whole(&self.dir, FILE, &file),
        };
        saved.map_err(|e| format!("the messages were not saved, so nothing changed: {e}"))?;
        self.file = file;
        Ok(())
    }

    /// Runs `session`'s call.
    pub fn post(
        &mut self,
        project: &str,
        session: &str,
        post: Post,
        now_ms: u64,
    ) -> Result<Posted, String> {
        let title = post.title.split_whitespace().collect::<Vec<_>>().join(" ");
        let text = post.text.trim().to_owned();
        if title.is_empty() || text.is_empty() {
            return Err(format!("{TOOL} needs a title and a text."));
        }
        for (what, value, max) in [
            ("title", &title, TITLE_MAX_CHARS),
            ("text", &text, TEXT_MAX_CHARS),
        ] {
            let chars = value.chars().count();
            if chars > max {
                return Err(format!(
                    "The {what} is at most {max} characters; this one has {chars}."
                ));
            }
        }
        let mine: Vec<&InboxMessage> = self
            .file
            .messages
            .iter()
            .filter(|m| m.session == session)
            .collect();
        let same =
            |m: &InboxMessage| words(&m.text) == words(&text) && words(&m.title) == words(&title);
        if let Some(there) = mine.iter().rev().find(|m| same(m)) {
            let stands = match there.standing {
                Standing::Open => "it is still in front of the user",
                Standing::Answered => "the user answered it",
                Standing::Dismissed => "the user dismissed it",
            };
            return Err(format!(
                "Not left: your message {} says exactly this, and {stands}.",
                there.id
            ));
        }
        let open: Vec<&&InboxMessage> = mine
            .iter()
            .filter(|m| m.standing == Standing::Open)
            .collect();
        if let Some(id) = &post.update {
            let Some(there) = open.iter().find(|m| &m.id == id) else {
                return Err(format!(
                    "You have no open message {id}: the user answered or dismissed it, or it was \
                     never yours. Leave a new one if there is still something to say."
                ));
            };
            let id = there.id.clone();
            self.change(|file| {
                for m in file.messages.iter_mut().filter(|m| m.id == id) {
                    m.title = title.clone();
                    m.text = text.clone();
                    m.wants_answer = post.wants_answer;
                    m.at_ms = now_ms;
                    m.read = false;
                }
            })?;
            return Ok(Posted {
                text: format!("Message {id} now says this, shown to the user as new. Carry on."),
                changed: true,
            });
        }
        if open.iter().any(|m| !post.differs_from.contains(&m.id)) {
            let list: String = open
                .iter()
                .map(|m| format!("\n\n{} \"{}\"\n{}", m.id, m.title, m.text))
                .collect();
            let ids: Vec<&str> = open.iter().map(|m| m.id.as_str()).collect();
            return Ok(Posted {
                text: format!(
                    "Not left yet: you have messages the user has not answered. If one of them \
                     is about this, do nothing, or call again with update and its id to replace \
                     it. If none is, call again with differs_from {}.{list}",
                    serde_json::json!(ids)
                ),
                changed: false,
            });
        }
        if open.len() >= OPEN_MAX {
            return Err(format!(
                "Not left: {OPEN_MAX} of your messages wait on the user already. Replace one \
                 with update."
            ));
        }
        let id = format!("m{}", self.file.next + 1);
        let message = InboxMessage {
            id: id.clone(),
            project: project.to_owned(),
            session: session.to_owned(),
            title,
            text,
            wants_answer: post.wants_answer,
            at_ms: now_ms,
            read: false,
            standing: Standing::Open,
        };
        self.change(|file| {
            file.next += 1;
            file.messages.push(message);
        })?;
        Ok(Posted {
            text: format!(
                "Left for the user as {id}. A reply comes to you as a message of theirs. Carry on."
            ),
            changed: true,
        })
    }

    /// The user has the pane in front of them: every open message is read.
    pub fn read_all(&mut self) -> Result<(), String> {
        if self.open().iter().all(|m| m.read) {
            return Ok(());
        }
        self.change(|file| file.messages.iter_mut().for_each(|m| m.read = true))
    }

    /// The user answered or dismissed `id`. One closed already stays as it is.
    pub fn close(&mut self, id: &str, answered: bool) -> Result<(), String> {
        let standing = if answered {
            Standing::Answered
        } else {
            Standing::Dismissed
        };
        self.change(|file| {
            for m in &mut file.messages {
                if m.id == id && m.standing == Standing::Open {
                    m.standing = standing;
                    m.read = true;
                }
            }
        })
    }
}

/// The tool, as the project server lists it.
pub fn tool() -> serde_json::Value {
    use serde_json::json;
    json!({
        "name": TOOL,
        "description": "Leave the user a message that stays in Hive until answered or dismissed; \
            you carry on. Only for a decision, blocker, surprise or risk they could miss, never \
            progress.",
        "inputSchema": {"type": "object", "properties": {
            "title": {"type": "string"},
            "text": {"type": "string"},
            "wants_answer": {"type": "boolean"},
            "update": {"type": "string", "description": "Your open message to replace, by id."},
            "differs_from": {"type": "array", "items": {"type": "string"}},
        }, "required": ["title", "text"]},
    })
}

/// A call read from its arguments.
pub fn read_call(args: &serde_json::Value) -> Result<Post, String> {
    use serde_json::Value;
    let text = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("{TOOL} needs {key}, a string."))
    };
    let update = match args.get("update") {
        None | Some(Value::Null) => None,
        Some(Value::String(id)) => Some(id.trim().to_owned()).filter(|id| !id.is_empty()),
        Some(_) => return Err(format!("{TOOL}'s update is a message's id, a string.")),
    };
    let differs_from = match args.get("differs_from") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(ids)) => ids
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        Some(_) => return Err(format!("{TOOL}'s differs_from is a list of ids.")),
    };
    Ok(Post {
        title: text("title")?,
        text: text("text")?,
        wants_answer: args
            .get("wants_answer")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        update,
        differs_from,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(title: &str, text: &str) -> Post {
        Post {
            title: title.into(),
            text: text.into(),
            wants_answer: false,
            update: None,
            differs_from: Vec::new(),
        }
    }

    fn store() -> (tempfile::TempDir, InboxStore) {
        let dir = tempfile::tempdir().unwrap();
        let (store, notice) = InboxStore::load(dir.path());
        assert_eq!(notice, None);
        (dir, store)
    }

    #[test]
    fn a_message_is_kept_until_closed_and_survives_a_restart() {
        let (dir, mut store) = store();
        let left = store
            .post("p", "s", say(" Schema\n choice ", "Two ways."), 5)
            .unwrap();
        assert!(left.changed && left.text.contains("m1"), "{}", left.text);
        let (mut again, _) = InboxStore::load(dir.path());
        let open = again.open();
        assert_eq!(
            (open.len(), open[0].title.as_str(), open[0].read),
            (1, "Schema choice", false)
        );
        again.read_all().unwrap();
        assert!(again.open()[0].read, "read is not closed");
        again.close("m1", true).unwrap();
        assert!(again.open().is_empty());
        // An id is never given twice.
        again.post("p", "s", say("Next", "x"), 6).unwrap();
        assert_eq!(again.open()[0].id, "m2");
    }

    #[test]
    fn with_messages_open_a_new_one_waits_until_each_was_checked() {
        let (_dir, mut store) = store();
        store.post("p", "s", say("Schema", "Two ways."), 1).unwrap();
        let held = store
            .post("p", "s", say("Disk", "Nearly full."), 2)
            .unwrap();
        assert!(!held.changed && held.text.contains("m1 \"Schema\"\nTwo ways."));
        assert!(held.text.contains("differs_from [\"m1\"]"), "{}", held.text);
        assert_eq!(store.open().len(), 1);
        let mut checked = say("Disk", "Nearly full.");
        checked.differs_from = vec!["m1".into()];
        assert!(store.post("p", "s", checked, 3).unwrap().changed);
        // An old list is not enough: there is one it has not been shown.
        let mut stale = say("Tests", "One is flaky.");
        stale.differs_from = vec!["m1".into()];
        assert!(!store.post("p", "s", stale, 4).unwrap().changed);
        // Another session's are its own.
        assert!(store.post("p", "t", say("Hi", "x"), 5).unwrap().changed);
        assert_eq!(store.open()[0].session, "t", "newest first");
    }

    #[test]
    fn the_same_words_are_refused_open_answered_or_dismissed() {
        let (_dir, mut store) = store();
        store.post("p", "s", say("Schema", "Two ways."), 1).unwrap();
        let mut again = say("schema", " Two\nways. ");
        again.differs_from = vec!["m1".into()];
        let refused = |store: &mut InboxStore| store.post("p", "s", again.clone(), 2).unwrap_err();
        assert!(refused(&mut store).contains("still in front of the user"));
        store.close("m1", false).unwrap();
        assert!(refused(&mut store).contains("dismissed"));
        // Closed once, it stays as it was closed.
        store.close("m1", true).unwrap();
        assert!(refused(&mut store).contains("dismissed"));
        assert!(store.post("p", "s", say("Schema", "A third."), 3).is_ok());
    }

    #[test]
    fn an_update_replaces_only_the_sessions_own_open_message_and_is_new_again() {
        let (_dir, mut store) = store();
        store.post("p", "s", say("Schema", "Two ways."), 1).unwrap();
        store.read_all().unwrap();
        let mut update = say("Schema", "Three ways.");
        update.update = Some("m1".into());
        assert!(store.post("p", "t", update.clone(), 2).is_err(), "not its");
        assert!(store.post("p", "s", update.clone(), 3).unwrap().changed);
        let open = store.open();
        assert_eq!(
            (open.len(), open[0].text.as_str(), open[0].read),
            (1, "Three ways.", false)
        );
        assert_eq!(open[0].at_ms, 3);
        store.close("m1", true).unwrap();
        update.text = "Four ways.".into();
        assert!(store.post("p", "s", update, 4).is_err(), "answered");
    }

    #[test]
    fn a_session_keeps_so_many_open_and_an_empty_or_long_one_is_refused() {
        let (_dir, mut store) = store();
        for n in 0..=OPEN_MAX {
            let mut post = say("n", &n.to_string());
            post.differs_from = store.open().into_iter().map(|m| m.id).collect();
            assert_eq!(store.post("p", "s", post, 1).is_ok(), n < OPEN_MAX, "{n}");
        }
        assert!(store.post("p", "t", say("t", "  "), 1).is_err());
        assert!(store.post("p", "t", say("", "x"), 1).is_err());
        let long = "x".repeat(TEXT_MAX_CHARS + 1);
        assert!(store.post("p", "t", say("t", &long), 1).is_err());
        assert!(store.post("p", "t", say("t", &long[1..]), 1).is_ok());
    }

    #[test]
    fn closed_ones_are_kept_to_a_number_and_open_ones_all() {
        let (_dir, mut store) = store();
        store.post("p", "old", say("Open", "x"), 1).unwrap();
        for n in 0..CLOSED_KEPT + 3 {
            store.post("p", "s", say("n", &n.to_string()), 1).unwrap();
            store.close(&format!("m{}", n + 2), false).unwrap();
        }
        assert_eq!(store.file.messages.len(), CLOSED_KEPT + 1);
        assert_eq!(store.open()[0].id, "m1");
    }

    #[test]
    fn a_newer_hives_file_is_shown_and_never_written() {
        let dir = tempfile::tempdir().unwrap();
        let newer = r#"{"version": 99, "next": 1, "messages": [{"id": "m1", "project": "p",
            "session": "s", "title": "t", "text": "x", "atMs": 1}]}"#;
        std::fs::write(dir.path().join(FILE), newer).unwrap();
        let (mut store, notice) = InboxStore::load(dir.path());
        assert!(notice.is_some());
        assert_eq!(store.open().len(), 1);
        assert!(store.close("m1", true).is_err());
        assert_eq!(store.open().len(), 1, "not saved, so not made");
    }
}
