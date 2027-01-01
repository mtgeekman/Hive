//! The render model: what core hands the UI for one session, per message and per tool row.
//!
//! This is a forward contract (spec, Forward contracts): versioned by [`RENDER_MODEL_VERSION`],
//! with the UI's TypeScript types generated from these Rust types. Items come in file order
//! by [`Item::pos`]; a [`Change`] list tells the UI what to insert, replace or remove as more of
//! the transcript is read (history behind the tail, lines the CLI appends).
//!
//! Item ids are built from the transcript's own identities (`uuid`, `message.id`), which the
//! live stream shares (protocol-findings p21), so live events can merge into the same items.
//! A Codex session's (7b.28, [`codex`]) are its rollout's item ids (`codex:<id>`), which Codex's
//! live stream shares too; `pos` is then a byte offset in the rollout, unpacked when Codex
//! compressed it. Version 14 brought them.

mod findings_text;
pub(crate) use findings_text::report_in_text;
pub(crate) mod agy;
mod build;
pub(crate) mod codex;
pub(crate) mod foreign;
mod messages;
pub(crate) mod script;
mod search;
mod texts;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub use build::{Diagnostics, SessionMeta, Transcript};
pub(crate) use build::{bash_output, command_output, patch_lines, text_of, tool_result_text};
pub(crate) use messages::hive_line;
pub use messages::{MESSAGE_LINE_CHARS, UserMessage};
pub use search::{SEARCH_HITS_MAX, Search, SearchHit};

/// The most of a failed call's error a [`CallRecord`] carries, in characters.
pub const ERROR_CHARS: usize = 200;

/// Bumped on any change to the types below that the UI must know about.
pub const RENDER_MODEL_VERSION: u32 = 17;

/// How much of a tool input or tool result an item carries; the rest is fetched on demand.
pub const PREVIEW_BYTES: usize = 4096;

/// How many lines of a patch a tool row carries; the whole patch is fetched on demand.
pub const PATCH_HEAD_LINES: usize = 10;

/// The longest [`ToolCall::subject`], in bytes.
pub const SUBJECT_BYTES: usize = 300;

/// The longest [`SessionFacts::last_reply`], in bytes: the Focus view's "Last message".
pub const LAST_REPLY_BYTES: usize = 600;
/// The newest tool calls the right panel lists (Phase 7b.7, item 41).
pub const RECENT_CALLS: usize = 10;

/// One row of the chat.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// Stable across changes: `reply:<message id>`, `line:<uuid>`, `command:<uuid>`,
    /// `compaction:<uuid>`, `retries:<uuid of the parent the retries share>` or
    /// `offset:<byte offset>`.
    pub id: String,
    /// File offset of the item's first line; items are ordered by it.
    pub pos: u64,
    /// The first line's timestamp, as the CLI wrote it.
    pub time: Option<String>,
    /// Part of a branch the conversation left: a rewind, an edited prompt, a retried or
    /// withdrawn reply. The UI folds a run of these into one "earlier attempt" row.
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
    /// A note from the CLI: an API error, a model fallback, a background task's report, a turn
    /// the user stopped.
    Notice(Notice),
    /// A subagent's report handed back to the session, which the CLI files as a queued message
    /// from a peer: never the user's message.
    Handback(Handback),
    /// A message of the parent session's, copied into a subagent's transcript by the CLI as
    /// background (2.1.353 on): the subagent is told it is context, and nobody sent it here.
    Background(Background),
    /// A line Hive could not read; never dropped silently.
    Unreadable(Unreadable),
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Prompt {
    pub text: String,
    pub attachments: Vec<AttachmentRef>,
    pub queued: bool,
    /// The id the message was sent with: the prompt line's `uuid`, or a queued message's
    /// `source_uuid`. Hive gives each message it sends an id, which the CLI keeps, so the row
    /// Hive shows while a message is on its way finds the one read from the transcript.
    pub source: Option<String>,
    /// What it tells, when Hive sent it and not the user (`messages::hive_line`): the chat shows
    /// such a message as this one line until it is opened (7b.51).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub told: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Handback {
    /// The subagent's id.
    pub agent: Option<String>,
    /// The subagent type, when written.
    pub name: Option<String>,
    /// Markdown source.
    pub report: String,
    /// The tool call that started the subagent, once read: its row shows the report (in
    /// [`ToolCall::reports`]), so the chat shows no row of this one's.
    pub call: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Background {
    pub text: String,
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
    /// Tokens in the context the reply was given (its usage's input, cache creation and cache
    /// read), as the session's facts read theirs; the Active agents bar shows an agent's newest
    /// (7b.32). `None` when the reply's lines say none, as a Codex reply's do.
    #[ts(optional = nullable)]
    pub context: Option<u64>,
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
    /// The reply went on with another model from here.
    Fallback {
        from: Option<String>,
        to: Option<String>,
    },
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
    /// What the call acts on, for a one-line row: a file path, a command's first line, a
    /// search pattern, a side job's description. `None` for a tool Hive does not summarize.
    pub subject: Option<String>,
    /// On an Agent or Task call: the subagent type asked for.
    pub agent: Option<String>,
    /// On an Agent or Task call: the model it asked for (its `model` input), when it named one
    /// (7b.45, t555).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub asked_model: Option<String>,
    /// The call asked to run in the background (`run_in_background`).
    pub background: bool,
    /// The side job the call starts, if it starts one: `agent` (a subagent) or `shell` (a shell
    /// run in the background, or a Monitor). The one rule for the chat's side-job rows and the
    /// facts' side jobs, which add skills (see [`SideJob::kind`]).
    pub job: Option<String>,
    /// Where that side job stands: `started` (no end read), `done`, `failed` or `stopped`, from
    /// its result or, for a job run in the background, the task notification that ended it.
    pub job_state: Option<String>,
    /// When the call's line was written.
    pub time: Option<String>,
    /// The input as JSON text.
    pub input: Preview,
    /// `None` until the tool's result has been read (or if it never came).
    pub result: Option<Box<ToolOutcome>>,
    /// The reports the subagent this call started handed back, oldest first: one, or one more
    /// each time it was resumed. Its result only points at them.
    pub reports: Vec<Report>,
    /// On a SendMessage call that resumed a subagent: the call that started that subagent, whose
    /// side job it ran again (item 245). `None` otherwise, or until both are read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub resumed_call: Option<String>,
    /// On a Code Mode script's call (`REPL`, 2.1.323 on): its code and the tool calls it made
    /// (7b.33). `None` on every other call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub script: Option<Box<Script>>,
}

/// A Code Mode script: the JavaScript the model wrote, and the tool calls it made, each with its
/// result, in the order the CLI wrote them (7b.33). The script's output is its call's result.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Script {
    /// At most [`SCRIPT_CODE_BYTES`]; `code_cut` says whether more was left out.
    pub code: String,
    pub code_cut: bool,
    pub calls: Vec<ToolCall>,
}

/// The most of a script's code a row carries.
pub const SCRIPT_CODE_BYTES: usize = 64 * 1024;

/// One tool call, for the session's table and timeline of calls (Phase 7b.2): what it was, when
/// it ran, how it ended and how big it was, with no previews, so a session of thousands of calls
/// stays small. The inspector reads the call whole by its id ([`Transcript::call`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CallRecord {
    pub id: String,
    pub name: String,
    /// As the call's row shows it.
    pub subject: Option<String>,
    /// The reply item that made it.
    pub item: String,
    /// When the call's line was written, and its result's; `ended` is `None` until the result
    /// is read.
    pub started: Option<String>,
    pub ended: Option<String>,
    /// The result says the tool failed.
    pub failed: bool,
    /// A failed call's error: its result's first line, cut to [`ERROR_CHARS`] (Phase 7b.3, so
    /// the table shows why without opening each call); `None` for a call that did not fail.
    pub error: Option<String>,
    /// The side job it started (`agent`, `shell`), as on the call.
    pub job: Option<String>,
    /// The input's bytes, and the result's text's once read.
    pub input_bytes: u64,
    pub output_bytes: Option<u64>,
}

/// One report a subagent handed back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// When the hand-back's line was written.
    pub time: Option<String>,
    /// Markdown source.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutcome {
    pub text: Preview,
    pub is_error: bool,
    /// The images in the result, each addressed on its own (Phase 7b.3, for its thumbnail);
    /// their data stays on disk.
    pub images: Vec<AttachmentRef>,
    /// When the result's line was written; with the call's time, how long the tool ran.
    pub time: Option<String>,
    /// What the CLI's structured copy of the result adds, for the results Hive summarizes.
    pub detail: Option<ToolDetail>,
    /// The result only says a job began in the background (an asynchronous subagent, a shell
    /// run in the background); how it ended comes later, in a task notification.
    pub launched: bool,
    /// The background task the result names: for a shell run in the background or a Monitor,
    /// the one it started, whose output the CLI writes to a file of its own (a call that acts on
    /// a task, such as TaskStop, names that one; only shell side jobs read it).
    pub task: Option<String>,
    /// The subagent the result names (`agentId`): an Agent call's, which its hand-backs name
    /// too. Core files them under the call; the UI gets them in [`ToolCall::reports`].
    #[serde(skip)]
    #[ts(skip)]
    pub agent: Option<String>,
    /// The subagent a SendMessage's result says it resumed (`resumedAgentId`).
    #[serde(skip)]
    #[ts(skip)]
    pub resumed: Option<String>,
    /// A Code Mode script's run (`evalId`), whose output core reads from its `repl-eval` event
    /// in place of this result's "(dispatched #N)" (7b.33).
    #[serde(skip)]
    #[ts(skip)]
    pub eval: Option<u32>,
}

/// A tool result's summary, read from its shape rather than the tool's name, so it does not
/// depend on the call having been read first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ToolDetail {
    /// A file read: lines read, and the file's length.
    Lines { lines: u32, total: Option<u32> },
    /// A search: files that matched, and matching lines when the search showed content.
    Matches { files: u32, lines: Option<u32> },
    /// An edit or a write. `head` is the patch's first [`PATCH_HEAD_LINES`] lines, each
    /// starting with `+`, `-`, a space, or `@@` for a hunk's header; `more` counts the rest.
    Patch {
        added: u32,
        removed: u32,
        /// The file was created, not changed.
        created: bool,
        head: Vec<String>,
        more: u32,
    },
    /// AskUserQuestion answered: each question and its answer, in the order written.
    Answers { answers: Vec<Answered> },
    /// A review's report (ReportFindings, item 163): its level and findings, ranked as given, and
    /// how many of them could not be read.
    #[serde(rename_all = "camelCase")]
    Findings {
        level: Option<String>,
        findings: Vec<Finding>,
        left_out: u32,
    },
    /// Files the session sent the user (SendUserFile, 7b.52): what it said of them, each file, and
    /// how many could not be read. What is at each path now is [`crate::sent_files`]'s to say.
    #[serde(rename_all = "camelCase")]
    Sent {
        caption: Option<String>,
        files: Vec<SentFile>,
        left_out: u32,
    },
}

/// One file a session sent the user: its whole path, and its size in bytes when it was sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SentFile {
    pub path: String,
    pub size: Option<u64>,
}

/// One finding of a review's report, in the CLI's words; `None` where it does not say. `outcome`
/// comes on a later call, once the finding has been dealt with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub file: Option<String>,
    pub line: Option<u32>,
    pub short_summary: Option<String>,
    pub summary: Option<String>,
    pub failure_scenario: Option<String>,
    pub category: Option<String>,
    pub verdict: Option<String>,
    pub outcome: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Answered {
    pub question: String,
    pub answer: String,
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
    /// For an image inside a tool result (Phase 7b.3): its index in the result's content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub part: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Command {
    /// As typed, with its slash: `/model`; a `!` command is named `!`, its line the args (item
    /// 146).
    pub name: String,
    pub args: String,
    pub output: Option<Preview>,
    /// What a `!` command wrote to stderr, and its exit code when not 0; a slash command has none.
    pub errors: Option<Box<Preview>>,
    /// The id the message was sent with, as [`Prompt::source`] (Phase 7b.10): what the row Hive
    /// shows while a typed command is on its way finds.
    pub source: Option<String>,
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
    /// The `system` subtype (`api_error`, `model_refusal_fallback`, ...), `task` for a
    /// background task's report or `interrupt` for a turn the user stopped. Not `kind`: that
    /// is the item body's tag.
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

/// What a session's history says beside its rows: the right panel's facts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionFacts {
    /// The newest reply's model.
    pub model: Option<String>,
    /// Tokens in the context the newest reply was given.
    pub context: Option<u64>,
    /// The git branch on the newest line that names one.
    pub branch: Option<String>,
    /// The permission mode on the newest line that records one: the mode a resume starts in
    /// when the user has picked none (item 210).
    pub mode: Option<String>,
    /// Files the session edited or wrote, the most recently changed first.
    pub files: Vec<ChangedFile>,
    /// Subagents, background shells and skills the session started, the newest first.
    pub jobs: Vec<SideJob>,
    /// The newest reply's text, cut to [`LAST_REPLY_BYTES`]; `None` when no reply read has
    /// text.
    pub last_reply: Option<String>,
    /// The newest tool calls, the newest first, at most [`RECENT_CALLS`] (Phase 7b.7, item 41):
    /// the right panel lists them, each opening whole in the inspector.
    pub calls: Vec<CallRecord>,
    /// The session runs in Code Mode (its newest `repl-mode` line, 7b.33): only a terminal with
    /// Code Mode on resumes it, so Hive offers that in place of Resume and Fork.
    pub code_mode: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChangedFile {
    pub path: String,
    pub added: u32,
    pub removed: u32,
    pub created: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SideJob {
    /// The tool call that started it.
    pub id: String,
    /// `agent`, `shell` or `skill`. A skill run in the session has no end of its own: it is
    /// `started` until a prompt, a command or a background job's notice after it shows its turn
    /// has ended; a forked one is `done` once its call's result is read (see [`Skill`] for what
    /// it ran).
    pub kind: String,
    /// The subagent type, the shell's command or the skill's name.
    pub name: String,
    /// The subagent's description.
    pub detail: Option<String>,
    /// Where the job stands, as on the call: `started` (no end read), `done`, `failed` or
    /// `stopped`.
    pub state: String,
    /// When the call that started it was written.
    pub started: Option<String>,
    /// When the notification or result that ended it was written; `None` while `started`, and
    /// for a skill run in the session.
    pub ended: Option<String>,
    /// A shell's background task, whose output its sheet shows; `None` for the others, and until
    /// the call's result is read.
    pub task: Option<String>,
    /// A skill's: whether it ran in a fork (its result names one) or not (its result says it
    /// launched in the session, or the call failed); `None` until its result is read, and for the
    /// other kinds. The active
    /// agents pane shows forks (item 238).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub forked: Option<bool>,
    /// A subagent's: how many times a SendMessage resumed it (item 245); its state and end are
    /// the newest resume's. `None` when none has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub resumes: Option<u32>,
    /// A subagent's own id, as its call's result names it (`agentId`), which is also its task's:
    /// a resume a SendMessage started reports it under the SendMessage's call, so the task lines
    /// are matched to the job by it too (the user's report, 2026-12-15). `None` until the result
    /// is read, and for the other kinds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub agent: Option<String>,
    /// A subagent's: the model its call asked for, when it named one (7b.45, t555); the model it
    /// ran on is its own transcript's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model: Option<String>,
}

/// A Skill call with no result read yet, as [`crate::skill_fork::running_fork`] looks for its
/// fork (item 240).
#[derive(Debug, Clone, PartialEq)]
pub struct SkillWaiting {
    pub skill: String,
    /// When the reply that made the call was written.
    pub called: String,
    /// The forks the session's other Skill results name.
    pub claimed: Vec<String>,
}

/// What a Skill call ran, for its sheet (Phase 7b.3). Most skills run in the session itself:
/// the call's result says the skill launched, and the CLI gives the model the skill's
/// instructions in a hidden message after it. A skill whose frontmatter asks for a fork runs in
/// a subagent of its own, and the call's result names it (`agentId`, with `status: "forked"`;
/// 11 of 525 Skill calls in the user's transcripts, 2026-10-24).
#[derive(Debug, Clone, PartialEq)]
pub enum Skill {
    Forked { agent: String },
    Turn(SkillTurn),
}

/// A skill run in the session: the rows of the turn that loaded it, as far as read.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SkillTurn {
    /// The skill's instructions: the hidden user line that names the call (`sourceToolUseID`),
    /// cut to a preview that points at the whole. `None` until read (a skill that failed to
    /// load has none).
    pub instructions: Option<Preview>,
    /// The items from the reply that made the call to the end of its turn, from the asked
    /// position on.
    pub items: Vec<Item>,
    /// A prompt typed, a command or a background job's notice written as a user line after the
    /// call shows its turn has ended (one rule with the skill's [`SideJob::state`]).
    pub ended: bool,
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
