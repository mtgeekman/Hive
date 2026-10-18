//! The render model: what core hands the UI for one session, per message and per tool row.
//!
//! This is a forward contract (spec, Forward contracts): versioned by [`RENDER_MODEL_VERSION`],
//! with the UI's TypeScript types generated from these Rust types. Items come in file order
//! by [`Item::pos`]; a [`Change`] list tells the UI what to insert, replace or remove as more of
//! the transcript is read (history behind the tail, lines the CLI appends).
//!
//! Item ids are built from the transcript's own identities (`uuid`, `message.id`), which the
//! live stream shares (protocol-findings p21), so live events can merge into the same items.

mod build;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub use build::{Diagnostics, SessionMeta, Transcript};
pub(crate) use build::{command_output, text_of, tool_result_text};

/// Bumped on any change to the types below that the UI must know about.
pub const RENDER_MODEL_VERSION: u32 = 1;

/// How much of a tool input or tool result an item carries; the rest is fetched on demand.
pub const PREVIEW_BYTES: usize = 4096;

/// One row of the chat.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// Stable across changes: `reply:<message id>`, `line:<uuid>`, `command:<uuid>`,
    /// `compaction:<uuid>` or `offset:<byte offset>`.
    pub id: String,
    /// File offset of the item's first line; items are ordered by it.
    pub pos: u64,
    /// The first line's timestamp, as the CLI wrote it.
    pub time: Option<String>,
    /// Part of a branch the conversation left: a rewind, an edited prompt, a retried or
    /// withdrawn reply. The UI is to fold a run of these into one "earlier attempt" row.
    pub abandoned: bool,
    pub body: ItemBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ItemBody {
    /// A message the user sent (or queued while the session was busy).
    Prompt(Prompt),
    /// One assistant message: every line sharing its `message.id`, with tool results attached.
    Reply(Reply),
    /// A slash command and what it printed.
    Command(Command),
    /// Where the conversation was compacted, with the summary that continues it.
    Compaction(Compaction),
    /// A note from the CLI: an API error, a model fallback, a background task's report.
    Notice(Notice),
    /// A line Hive could not read; never dropped silently.
    Unreadable(Unreadable),
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Prompt {
    pub text: String,
    pub attachments: Vec<AttachmentRef>,
    pub queued: bool,
}

/// An image or document sent with a prompt; its data stays on disk until asked for.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentRef {
    /// `image` or `document`.
    pub kind: String,
    pub media_type: Option<String>,
    pub title: Option<String>,
    pub source: PayloadRef,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    pub model: Option<String>,
    pub blocks: Vec<ReplyBlock>,
    /// Set when the CLI wrote this reply itself to report an API error: the error code.
    pub api_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ReplyBlock {
    /// Markdown source.
    Text {
        text: String,
    },
    /// Empty when the thinking was redacted.
    Thinking {
        text: String,
    },
    Tool(Box<ToolCall>),
    /// A block type Hive does not model.
    #[serde(rename_all = "camelCase")]
    Unknown {
        block_type: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// The input as JSON text.
    pub input: Preview,
    /// `None` until the tool's result has been read (or if it never came).
    pub result: Option<ToolOutcome>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutcome {
    pub text: Preview,
    pub is_error: bool,
    /// Images in the result; their data stays on disk.
    pub images: u32,
}

/// The first [`PREVIEW_BYTES`] of a payload.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub text: String,
    /// Bytes in the whole payload; more than `text` holds when it was cut.
    pub full_len: u64,
    /// Where the whole payload is.
    pub source: PayloadRef,
}

/// A content block's place on disk: the line's byte range and the block's index in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PayloadRef {
    pub offset: u64,
    pub len: u64,
    pub block: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Command {
    /// As typed, with its slash: `/model`.
    pub name: String,
    pub args: String,
    pub output: Option<Preview>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Compaction {
    /// `auto` or `manual`.
    pub trigger: Option<String>,
    pub summary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    /// The `system` subtype (`api_error`, `model_refusal_fallback`, ...) or `task` for a
    /// background task's report. Not `kind`: that is the item body's tag.
    pub subtype: String,
    /// `error`, `warning`, `info`, ... as the CLI wrote it.
    pub level: Option<String>,
    pub text: String,
    /// Consecutive retries of one API error fold into one notice.
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Unreadable {
    pub reason: String,
    pub len: u64,
}

/// What the UI applies to its copy of the items.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Change {
    /// Insert the item at its `pos`, or replace the item with its id (moving it if its `pos`
    /// changed).
    Upsert {
        item: Item,
    },
    Remove {
        id: String,
    },
}
