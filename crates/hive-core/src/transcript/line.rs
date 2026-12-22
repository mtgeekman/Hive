//! One transcript line, parsed into what the render model and the session index read.
//!
//! [`parse`] is total, like the stream parser: every line becomes a [`Line`], never an error
//! or a panic. A `type` Hive has never seen becomes [`Line::Unknown`] with
//! [`UnknownReason::NewType`]; a known type whose fields do not fit becomes `Unknown` with
//! [`UnknownReason::BadShape`]; a line that is not JSON or not UTF-8 becomes
//! [`Line::Unreadable`]. Fields Hive does not read are skipped without being kept.
//!
//! Only `user`, `assistant`, `attachment` and `system` lines carry a `uuid` and take part in
//! the conversation; the other types are small metadata records (Phase 0 survey, 21 types).

use std::fmt;

use hive_protocol::json::null_as_default;
use hive_protocol::message::{ContentBlock, UserContent};
use serde::de::{self, DeserializeOwned, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::transcript::tool_result::{Lenient, ToolUseResult, Usage};

/// Metadata line types Hive knows and does not read. The `api-request` three are 2.1.305's
/// copies of what each API request sent (up to 65 KB a line in its fixtures); 2.1.305 also writes
/// `isolation-latch` (one session in the user's data, 2026-10-21). `tools-used` (the names of the
/// tools a session has used, beside `cost-state`) came with 2.1.311 (two sessions in the user's
/// data, 2026-10-27). 2.1.332 adds `data-flow-records` (the API response ids each request listed,
/// in every probe) and `derived-from` (a fork's parent session, p21), recorded 2026-11-26, and
/// `data-flow-incomplete` (`{v, sessionId, codes}`, in ten sessions of the user's data that day).
/// 2.1.346 adds `api-request-route` (`{provider, credential, sessionId}`, each request's route:
/// `anthropic` and `login` in every probe), recorded 2026-12-11. 2.1.353 adds `call-started`
/// (`{sessionId, timestamp, toolUseId, name, input, promptUuid}`, one per tool call as it starts),
/// recorded 2026-12-20: the call's own `tool_use` already says it, so it is not read.
const IGNORED: &[&str] = &[
    "api-request",
    "api-request-blob",
    "api-request-route",
    "api-request-shape",
    "artifact-autoreact-ledger",
    "artifact-comment-monitor",
    "atis-latch",
    "bridge-session",
    "call-started",
    "cost-state",
    "data-flow-incomplete",
    "data-flow-records",
    "derived-from",
    "dev-mods",
    "file-history-delta",
    "file-history-snapshot",
    "frame-link",
    "isolation-latch",
    "mode",
    "queue-operation",
    "relocated",
    "session-owner",
    "tools-used",
];

/// A session's spend as the CLI last wrote it (`cost-state`, item 158): its running total, which a
/// resume goes on from in the same file, and a fork starts from its parent's. Tokens are by model.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionCost {
    /// Millionths of a dollar, so a tile stays comparable.
    pub micros: u64,
    pub models: Vec<ModelSpend>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ModelSpend {
    pub model: String,
    pub micros: u64,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_creation: u64,
}

#[derive(Deserialize)]
struct RawCostState {
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "totalCostUSD")]
    total: f64,
    #[serde(rename = "modelUsage", default)]
    models: std::collections::BTreeMap<String, RawModelUsage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawModelUsage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
    #[serde(rename = "costUSD", default)]
    cost: f64,
}

/// A `cost-state` line's figures; `None` for any other line or one of another shape, which leaves
/// the session out of its project's total, and the total says how many were.
pub fn cost_state(raw: &[u8]) -> Option<SessionCost> {
    let raw: RawCostState = serde_json::from_slice(raw).ok()?;
    if raw.kind != "cost-state" || !raw.total.is_finite() || raw.total < 0.0 {
        return None;
    }
    let micros = |usd: f64| (usd * 1e6).round() as u64;
    Some(SessionCost {
        micros: micros(raw.total),
        models: raw
            .models
            .into_iter()
            .map(|(model, m)| ModelSpend {
                model,
                micros: micros(m.cost),
                input: m.input_tokens,
                output: m.output_tokens,
                cache_read: m.cache_read_input_tokens,
                cache_creation: m.cache_creation_input_tokens,
            })
            .collect(),
    })
}

/// When a `cost-state` line was written, in milliseconds since the epoch: as its process ended,
/// its `startTime` plus its `totalDuration` (item 211); `None` when it holds neither.
pub fn cost_state_ended(raw: &[u8]) -> Option<u64> {
    #[derive(Deserialize)]
    struct Times {
        #[serde(rename = "startTime")]
        start: Option<f64>,
        #[serde(rename = "totalDuration")]
        duration: Option<f64>,
    }
    let times: Times = serde_json::from_slice(raw).ok()?;
    let start = times.start.filter(|t| t.is_finite() && *t > 0.0)?;
    let duration = times
        .duration
        .filter(|d| d.is_finite() && *d >= 0.0)
        .unwrap_or(0.0);
    Some((start + duration) as u64)
}

/// A line and how many lone-surrogate escapes were replaced to read it.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub line: Line,
    pub repaired: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    /// A conversation line: `user`, `assistant`, `attachment` or `system`.
    Message(Box<Message>),
    /// A metadata line Hive reads.
    Meta(Meta),
    /// A metadata line type Hive knows and does not read; holds the type.
    Ignored(String),
    Unknown(Unknown),
    /// Not JSON, or not UTF-8; holds the reason.
    Unreadable(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Unknown {
    /// The line's `type`, when it has a string one.
    pub kind: Option<String>,
    pub reason: UnknownReason,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UnknownReason {
    NewType,
    /// The type is known but the fields did not fit; the message says which.
    BadShape(String),
}

/// The envelope every conversation line carries, and its body.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub uuid: String,
    pub parent: Option<String>,
    /// On a `compact_boundary`: the line the conversation continues from across the boundary.
    pub logical_parent: Option<String>,
    pub sidechain: bool,
    /// `isMeta`: injected by the CLI, not typed by the user.
    pub meta: bool,
    /// On a user line another session or the parent session put there (`origin`, top-level): who.
    /// A SendMessage to a subagent arrives so in the subagent's transcript, marked `isMeta`,
    /// `origin: {kind: "coordinator"}` (probe p48, 2.1.318; the user's report, 2026-11-08).
    pub from_other: Option<FromOther>,
    pub timestamp: Option<String>,
    pub cwd: Option<String>,
    /// The CLI version that wrote the line.
    pub version: Option<String>,
    /// The git branch of the working directory when the line was written.
    pub git_branch: Option<String>,
    /// `permissionMode`: the mode the session was in when the line was written, on a prompt
    /// (`default`, `auto`, `acceptEdits`, `plan` and others; the user's transcripts, 2026-11-05).
    pub permission_mode: Option<String>,
    /// `isVirtual`: a line the CLI wrote for a tool call a Code Mode script made, after the
    /// script ran (7b.33): its reply is `<synthetic>` and its call ids start `repl_`.
    pub is_virtual: bool,
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    User(User),
    Assistant(Assistant),
    Attachment(Attachment),
    System(System),
}

#[derive(Debug, Clone, PartialEq)]
pub struct User {
    pub content: UserContent,
    /// The summary that opens the conversation after a compaction.
    pub compact_summary: bool,
    /// On a tool result: the assistant line that issued the tool call.
    pub source_tool_assistant: Option<String>,
    /// On a hidden line the CLI wrote for a tool call (`sourceToolUseID`): a skill's
    /// instructions name the Skill call that loaded them (2.1.286 to 2.1.305, the user's
    /// transcripts).
    pub source_tool_use: Option<String>,
    /// On a tool result: what the CLI's structured copy of it says (`toolUseResult`).
    pub tool_use_result: Option<ToolUseResult>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Assistant {
    /// `message.id`: one reply spans several lines sharing it.
    pub id: Option<String>,
    pub model: Option<String>,
    pub content: Vec<ContentBlock>,
    /// Set on a reply the CLI wrote itself to report an API error: the error code.
    pub api_error: Option<String>,
    /// `message.usage`: the input side of the tokens this message cost.
    pub usage: Option<Usage>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Attachment {
    /// `attachment.type`: 44 kinds seen, most of them reminders and context.
    pub kind: String,
    /// On a `queued_command`: the message the user queued while the session was busy, as a list
    /// of blocks when it holds an image (5 lines in the user's transcripts, 2026-08).
    pub prompt: Option<UserContent>,
    /// On a `queued_command`: the id the message was sent with.
    pub source_uuid: Option<String>,
    /// On a `queued_command` a subagent's `SubagentHandback` call wrote: its report.
    pub handback: Option<Handback>,
    /// On a `queued_command` another session or the parent session sent: who, and its words.
    pub from_other: Option<FromOther>,
    /// On a `queued_command` with a `forwardedIntent`: a copy of one of the parent session's
    /// messages, which the CLI puts in a subagent's transcript as background (2.1.353 on).
    pub forwarded: bool,
    /// On a `poll_events`: the events delivered to a Code Mode session, each an `<event>` element
    /// as text; a script's output is a `repl-eval` one (7b.33).
    pub events: Vec<String>,
}

/// A message queued by someone other than the user, and not a hand-back: `origin.kind` is `peer`
/// or `coordinator` (2 and 28 in the user's subagent transcripts, 2026-11-01).
#[derive(Debug, Clone, PartialEq)]
pub struct FromOther {
    /// Who it is from, to read in a sentence.
    pub who: String,
    /// `origin.body`: the words without the frame the `prompt` has round them.
    pub body: Option<String>,
}

/// A subagent's report, handed back to the session that started it. The CLI files it as a
/// queued message from a peer (`origin: {kind: "peer", handback: true}`); seen in the Claude
/// desktop app's sessions from 2.1.280 to 2.1.305 (207 in the user's transcripts, 2026-10-23).
/// Hive's own runs have no `SubagentHandback` tool (probes p31 and p32, not kept).
#[derive(Debug, Clone, PartialEq)]
pub struct Handback {
    /// The subagent's id (`origin.senderTaskId`, else `from`), which the result of the Agent call
    /// that started it names as `agentId`.
    pub agent: Option<String>,
    /// The subagent type (`origin.name`), when written.
    pub name: Option<String>,
    /// The report: `handbackReportText` when written, else the text under the frame in `body`.
    pub report: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct System {
    pub subtype: String,
    pub level: Option<String>,
    pub content: Option<String>,
    /// On an `api_error`: the error's message.
    pub error: Option<String>,
    pub retry_attempt: Option<u32>,
    pub max_retries: Option<u32>,
    /// On a `model_refusal_fallback`: the assistant lines the fallback withdrew.
    pub retracted: Vec<String>,
    /// On a `stop_hook_summary`: how many hooks reported errors.
    pub hook_errors: usize,
    /// On a `compact_boundary`: `auto` or `manual`.
    pub trigger: Option<String>,
    /// On a `compact_boundary`: the context's size after it, in tokens (`postTokens`, on every
    /// boundary in the user's data from 2.1.111 to 2.1.308, read 2026-10-23).
    pub post_tokens: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Meta {
    CustomTitle(String),
    AiTitle(String),
    AgentName(String),
    LastPrompt {
        prompt: Option<String>,
        leaf: Option<String>,
    },
    /// `permission-mode`: the mode the session went to (7b.21 review finding 7), written when it
    /// changes, beside the `permissionMode` each prompt carries.
    PermissionMode(String),
    /// `repl-mode`: whether the session runs in Code Mode (2.1.323 on, experimental), where the
    /// model writes JavaScript that calls its tools. Such a session resumes only in a terminal
    /// with Code Mode on (7b.33; the CLI's refusal, 2026-11-16).
    ReplMode(bool),
}

impl Line {
    /// Whether the line, and every content block in it, is a modeled type. Hive counts the
    /// lines where it is not.
    pub fn is_fully_known(&self) -> bool {
        match self {
            Self::Message(m) => match &m.body {
                Body::User(user) => user.content.is_known(),
                Body::Assistant(a) => a.content.iter().all(ContentBlock::is_known),
                Body::Attachment(_) | Body::System(_) => true,
            },
            Self::Meta(_) | Self::Ignored(_) => true,
            Self::Unknown(_) | Self::Unreadable(_) => false,
        }
    }
}

/// Parses one line (without its newline). Never fails and never panics.
pub fn parse(bytes: &[u8]) -> Parsed {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => return unreadable(format!("not UTF-8: {e}")),
    };
    let (head, repaired) = match hive_protocol::json::from_str::<Head>(text) {
        Ok(read) => read,
        Err(e) => return unreadable(format!("not JSON: {e}")),
    };
    let (line, read_repaired) = match head.kind.as_deref() {
        Some(kind @ ("user" | "assistant" | "attachment" | "system")) => message(text, kind),
        Some(kind @ "custom-title") => meta(text, kind, |raw: RawCustomTitle| {
            Meta::CustomTitle(raw.custom_title)
        }),
        Some(kind @ "ai-title") => meta(text, kind, |raw: RawAiTitle| Meta::AiTitle(raw.ai_title)),
        Some(kind @ "agent-name") => meta(text, kind, |raw: RawAgentName| {
            Meta::AgentName(raw.agent_name)
        }),
        Some(kind @ "permission-mode") => meta(text, kind, |raw: RawPermissionMode| {
            Meta::PermissionMode(raw.permission_mode)
        }),
        Some(kind @ "repl-mode") => {
            meta(text, kind, |raw: RawReplMode| Meta::ReplMode(raw.repl_mode))
        }
        Some(kind @ "last-prompt") => meta(text, kind, |raw: RawLastPrompt| Meta::LastPrompt {
            prompt: raw.last_prompt,
            leaf: raw.leaf_uuid,
        }),
        Some(kind) if IGNORED.contains(&kind) => (Line::Ignored(kind.to_owned()), 0),
        Some(kind) => (
            Line::Unknown(Unknown {
                kind: Some(kind.to_owned()),
                reason: UnknownReason::NewType,
            }),
            0,
        ),
        None => (
            Line::Unknown(Unknown {
                kind: None,
                reason: UnknownReason::BadShape("no string `type` field".into()),
            }),
            0,
        ),
    };
    // Skipping a field does not check its escapes, so the second read can need a repair the
    // first did not.
    Parsed {
        line,
        repaired: repaired.max(read_repaired),
    }
}

fn unreadable(reason: String) -> Parsed {
    Parsed {
        line: Line::Unreadable(reason),
        repaired: 0,
    }
}

/// A conversation line of type `kind`, and the escapes repaired to read it.
fn message(text: &str, kind: &str) -> (Line, usize) {
    typed(text, kind, |raw: RawMessage| match raw.into_message(kind) {
        Ok(message) => Line::Message(Box::new(message)),
        Err(why) => Line::Unknown(Unknown {
            kind: Some(kind.to_owned()),
            reason: UnknownReason::BadShape(why.into()),
        }),
    })
}

fn meta<R: DeserializeOwned>(
    text: &str,
    kind: &str,
    wrap: impl FnOnce(R) -> Meta,
) -> (Line, usize) {
    typed(text, kind, |raw| Line::Meta(wrap(raw)))
}

/// Deserializes the line, whose type is `kind`, as `R` and wraps it, with the escapes
/// repaired to read it; a line whose fields do not fit is a bad shape.
fn typed<R: DeserializeOwned>(
    text: &str,
    kind: &str,
    wrap: impl FnOnce(R) -> Line,
) -> (Line, usize) {
    match hive_protocol::json::from_str::<R>(text) {
        Ok((raw, repaired)) => (wrap(raw), repaired),
        Err(e) => (
            Line::Unknown(Unknown {
                kind: Some(kind.to_owned()),
                reason: UnknownReason::BadShape(e.to_string()),
            }),
            0,
        ),
    }
}

#[derive(Deserialize)]
struct Head {
    #[serde(rename = "type", default, deserialize_with = "string_or_none")]
    kind: Option<String>,
}

/// A `type` that is not a string counts as missing rather than failing the head, and is counted as
/// a changed shape (7b.13, item 115); `null` is how JavaScript writes a missing one.
fn string_or_none<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => Some(s),
        Value::Null => None,
        _ => {
            hive_protocol::json::changed_shape("a transcript line's text");
            None
        }
    })
}

/// A queued message: text, or a list of blocks. Any other shape counts as missing rather than
/// failing the line, and is counted as a changed shape; an attachment's `prompt` is small enough
/// to read whole first.
fn prompt_or_none<'de, D: Deserializer<'de>>(d: D) -> Result<Option<UserContent>, D::Error> {
    let value = Value::deserialize(d)?;
    if value.is_null() {
        return Ok(None);
    }
    let read = match value {
        Value::String(s) => Some(UserContent::Text(s)),
        // A list with nothing to show, of blocks of no known kind, is no message.
        Value::Array(_) => serde_json::from_value::<Vec<ContentBlock>>(value)
            .ok()
            .filter(|blocks| {
                blocks.iter().any(|b| {
                    matches!(
                        b,
                        ContentBlock::Text(_) | ContentBlock::Image(_) | ContentBlock::Document(_)
                    )
                })
            })
            .map(UserContent::Blocks),
        _ => None,
    };
    if read.is_none() {
        hive_protocol::json::changed_shape("a transcript line's text");
    }
    Ok(read)
}

/// A count that is not a whole number counts as missing rather than failing the line, and is counted
/// the same way.
fn count_or_none<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    let value = Value::deserialize(d)?;
    let count = value.as_u64();
    if count.is_none() && !value.is_null() {
        hive_protocol::json::changed_shape("a transcript line's count");
    }
    Ok(count)
}

/// Every field Hive reads from the four conversation line types, in one struct: one pass over
/// the line, with nothing buffered (`serde(flatten)` would buffer the whole line first).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMessage {
    uuid: String,
    #[serde(default)]
    parent_uuid: Option<String>,
    #[serde(default)]
    logical_parent_uuid: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    is_sidechain: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    is_meta: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    is_virtual: bool,
    /// Who put a user line there, when not the user (read whole: a few fields).
    #[serde(default)]
    origin: Option<Value>,
    #[serde(default)]
    timestamp: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default, deserialize_with = "string_or_none")]
    git_branch: Option<String>,
    #[serde(default, deserialize_with = "string_or_none")]
    permission_mode: Option<String>,
    // user and assistant
    #[serde(default)]
    message: Option<RawInner>,
    // user
    #[serde(default, deserialize_with = "null_as_default")]
    is_compact_summary: bool,
    #[serde(default, rename = "sourceToolAssistantUUID")]
    source_tool_assistant_uuid: Option<String>,
    #[serde(
        default,
        rename = "sourceToolUseID",
        deserialize_with = "string_or_none"
    )]
    source_tool_use_id: Option<String>,
    #[serde(default)]
    tool_use_result: Lenient<ToolUseResult>,
    // assistant (a string) and system (an object)
    #[serde(default)]
    error: Option<Value>,
    #[serde(default, deserialize_with = "null_as_default")]
    is_api_error_message: bool,
    // attachment
    #[serde(default)]
    attachment: Option<AttachmentBody>,
    // system
    #[serde(default)]
    subtype: Option<String>,
    #[serde(default)]
    level: Option<String>,
    #[serde(default, deserialize_with = "string_or_none")]
    content: Option<String>,
    #[serde(default)]
    retry_attempt: Option<u32>,
    #[serde(default)]
    max_retries: Option<u32>,
    #[serde(default, deserialize_with = "null_as_default")]
    retracted_message_uuids: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    hook_errors: Vec<IgnoredAny>,
    #[serde(default)]
    compact_metadata: Option<CompactMetadata>,
}

/// `message` on a user or assistant line.
#[derive(Deserialize)]
struct RawInner {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default, deserialize_with = "user_content_or_none")]
    content: Option<UserContent>,
    #[serde(default)]
    usage: Lenient<Usage>,
}

impl RawMessage {
    /// The line as a conversation line of type `kind`, or why it does not fit that type.
    fn into_message(self, kind: &str) -> Result<Message, &'static str> {
        let body = match kind {
            "user" => Body::User(User {
                content: self
                    .message
                    .and_then(|m| m.content)
                    .ok_or("a user line needs `message.content`")?,
                compact_summary: self.is_compact_summary,
                source_tool_assistant: self.source_tool_assistant_uuid,
                source_tool_use: self.source_tool_use_id,
                tool_use_result: self.tool_use_result.0,
            }),
            "assistant" => {
                let message = self.message.ok_or("an assistant line needs `message`")?;
                let content = match message.content {
                    Some(UserContent::Blocks(blocks)) => blocks,
                    Some(UserContent::Text(_)) => {
                        return Err("an assistant line's content is a list of blocks");
                    }
                    None => Vec::new(),
                };
                let error = match self.error {
                    Some(Value::String(code)) => code,
                    _ => String::new(),
                };
                Body::Assistant(Assistant {
                    id: message.id,
                    model: message.model,
                    content,
                    api_error: self.is_api_error_message.then_some(error),
                    usage: message.usage.0,
                })
            }
            "attachment" => {
                let attachment = self
                    .attachment
                    .ok_or("an attachment line needs `attachment`")?;
                Body::Attachment(Attachment {
                    kind: attachment.kind,
                    prompt: attachment.prompt,
                    source_uuid: attachment.source_uuid,
                    handback: attachment.origin.as_ref().and_then(handback),
                    from_other: attachment.origin.as_ref().and_then(from_other),
                    forwarded: attachment.forwarded_intent.is_some(),
                    events: attachment.envelopes,
                })
            }
            _ => Body::System(System {
                subtype: self
                    .subtype
                    .ok_or("a system line needs a string `subtype`")?,
                level: self.level,
                content: self.content,
                error: self
                    .error
                    .as_ref()
                    .and_then(|e| e.get("message"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                retry_attempt: self.retry_attempt,
                max_retries: self.max_retries,
                retracted: self.retracted_message_uuids,
                hook_errors: self.hook_errors.len(),
                trigger: self
                    .compact_metadata
                    .as_ref()
                    .and_then(|m| m.trigger.clone()),
                post_tokens: self.compact_metadata.and_then(|m| m.post_tokens),
            }),
        };
        Ok(Message {
            uuid: self.uuid,
            parent: self.parent_uuid,
            logical_parent: self.logical_parent_uuid,
            sidechain: self.is_sidechain,
            meta: self.is_meta,
            from_other: self.origin.as_ref().and_then(from_other),
            timestamp: self.timestamp,
            cwd: self.cwd,
            version: self.version,
            git_branch: self.git_branch,
            permission_mode: self.permission_mode,
            is_virtual: self.is_virtual,
            body,
        })
    }
}

#[derive(Deserialize)]
struct AttachmentBody {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default, deserialize_with = "prompt_or_none")]
    prompt: Option<UserContent>,
    #[serde(default, deserialize_with = "string_or_none")]
    source_uuid: Option<String>,
    /// Who queued the message, when not the user: read whole, since only a peer's hand-back has
    /// one and each is a few kilobytes.
    #[serde(default)]
    origin: Option<Value>,
    /// Only whether it is there is read, so its shape does not matter.
    #[serde(default, rename = "forwardedIntent")]
    forwarded_intent: Option<IgnoredAny>,
    /// A `poll_events` attachment's events; a list of another shape reads as none.
    #[serde(default, deserialize_with = "texts_or_none")]
    envelopes: Vec<String>,
}

/// A list of strings; any other shape reads as an empty list and is counted as a changed shape.
fn texts_or_none<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let value = Value::deserialize(d)?;
    if value.is_null() {
        return Ok(Vec::new());
    }
    match serde_json::from_value::<Vec<String>>(value) {
        Ok(texts) => Ok(texts),
        Err(_) => {
            hive_protocol::json::changed_shape("a transcript line's events");
            Ok(Vec::new())
        }
    }
}

/// The frame's last words in a hand-back's `body`; under them, the report with every line
/// indented two spaces (every hand-back in the user's transcripts, 2.1.280 to 2.1.305; where
/// `handbackReportText` is written too, the two agree exactly).
const REPORT_FOLLOWS: &str = "The report follows:\n";

/// Who else an `origin` says queued the message, if not the user and not a hand-back; a kind Hive
/// has not seen reads as the user's, as every message did before.
fn from_other(origin: &Value) -> Option<FromOther> {
    let text = |name: &str| origin.get(name).and_then(Value::as_str).map(str::to_owned);
    let who = match text("kind").as_deref() {
        Some("peer") if origin.get("handback").and_then(Value::as_bool) != Some(true) => {
            text("name")
                .or(text("from"))
                .unwrap_or_else(|| "another session".to_owned())
        }
        Some("coordinator") => "the parent session".to_owned(),
        _ => return None,
    };
    Some(FromOther {
        who,
        body: text("body"),
    })
}

/// The hand-back an `origin` describes, if it describes one; a field of another type reads as
/// absent.
fn handback(origin: &Value) -> Option<Handback> {
    let text = |name: &str| origin.get(name).and_then(Value::as_str);
    if text("kind") != Some("peer") || origin.get("handback").and_then(Value::as_bool) != Some(true)
    {
        return None;
    }
    let report = match (text("handbackReportText"), text("body")) {
        (Some(report), _) => report.to_owned(),
        (None, Some(body)) => match body.split_once(REPORT_FOLLOWS) {
            Some((_, framed)) => framed
                .split('\n')
                .map(|line| line.strip_prefix("  ").unwrap_or(line))
                .collect::<Vec<_>>()
                .join("\n"),
            None => body.to_owned(),
        },
        (None, None) => String::new(),
    };
    Some(Handback {
        agent: text("senderTaskId").or(text("from")).map(str::to_owned),
        name: text("name").map(str::to_owned),
        report,
    })
}

#[derive(Deserialize)]
struct CompactMetadata {
    #[serde(default, deserialize_with = "string_or_none")]
    trigger: Option<String>,
    #[serde(default, rename = "postTokens", deserialize_with = "count_or_none")]
    post_tokens: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCustomTitle {
    custom_title: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAiTitle {
    ai_title: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAgentName {
    agent_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPermissionMode {
    permission_mode: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawReplMode {
    #[serde(default, deserialize_with = "null_as_default")]
    repl_mode: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLastPrompt {
    #[serde(default, deserialize_with = "string_or_none")]
    last_prompt: Option<String>,
    #[serde(default)]
    leaf_uuid: Option<String>,
}

/// A user message's content: a string, or a list of blocks. Read directly rather than through
/// an untagged enum, which would buffer every block (tool results run to megabytes) first.
fn user_content<'de, D: Deserializer<'de>>(d: D) -> Result<UserContent, D::Error> {
    struct Content;
    impl<'de> Visitor<'de> for Content {
        type Value = UserContent;

        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("a string or a list of content blocks")
        }

        fn visit_str<E: de::Error>(self, s: &str) -> Result<UserContent, E> {
            Ok(UserContent::Text(s.to_owned()))
        }

        fn visit_string<E: de::Error>(self, s: String) -> Result<UserContent, E> {
            Ok(UserContent::Text(s))
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<UserContent, A::Error> {
            let mut blocks = Vec::new();
            while let Some(block) = seq.next_element::<ContentBlock>()? {
                blocks.push(block);
            }
            Ok(UserContent::Blocks(blocks))
        }
    }
    d.deserialize_any(Content)
}

fn user_content_or_none<'de, D: Deserializer<'de>>(d: D) -> Result<Option<UserContent>, D::Error> {
    user_content(d).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(value: Value) -> Line {
        parse(serde_json::to_string(&value).unwrap().as_bytes()).line
    }

    fn envelope(kind: &str) -> Value {
        json!({
            "type": kind, "uuid": "u1", "parentUuid": "u0", "isSidechain": false,
            "timestamp": "2026-10-18T10:00:00.000Z", "cwd": "E:\\p", "version": "2.1.296",
            "sessionId": "s", "userType": "external", "entrypoint": "cli", "gitBranch": "main"
        })
    }

    fn with(kind: &str, fields: Value) -> Value {
        let mut v = envelope(kind);
        for (k, x) in fields.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    }

    #[test]
    fn a_user_prompt_and_its_envelope() {
        let Line::Message(m) = line(with(
            "user",
            json!({"message": {"role": "user", "content": "hi"}, "promptId": "p"}),
        )) else {
            panic!()
        };
        assert_eq!(m.uuid, "u1");
        assert_eq!(m.parent.as_deref(), Some("u0"));
        assert_eq!(m.cwd.as_deref(), Some("E:\\p"));
        assert_eq!(m.version.as_deref(), Some("2.1.296"));
        assert!(!m.meta && !m.sidechain);
        assert_eq!(
            m.body,
            Body::User(User {
                content: UserContent::Text("hi".into()),
                compact_summary: false,
                source_tool_assistant: None,
                source_tool_use: None,
                tool_use_result: None,
            })
        );
    }

    #[test]
    fn a_tool_result_names_its_assistant_line() {
        let Line::Message(m) = line(with(
            "user",
            json!({
                "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": "ok"}]},
                "sourceToolAssistantUUID": "a1", "toolUseResult": {"stdout": "ok", "stderr": ""}
            }),
        )) else {
            panic!()
        };
        let Body::User(user) = m.body else { panic!() };
        assert_eq!(user.source_tool_assistant.as_deref(), Some("a1"));
        assert_eq!(user.source_tool_use, None);
        assert!(
            matches!(user.content, UserContent::Blocks(ref b) if matches!(b[0], ContentBlock::ToolResult(_)))
        );
    }

    #[test]
    fn a_skills_instructions_name_the_call_that_loaded_them() {
        let read = |id: Value| {
            let Line::Message(m) = line(with(
                "user",
                json!({"isMeta": true, "sourceToolUseID": id,
                       "message": {"role": "user", "content": [{"type": "text", "text": "Do it."}]}}),
            )) else {
                panic!()
            };
            assert!(m.meta);
            let Body::User(user) = m.body else { panic!() };
            user.source_tool_use
        };
        assert_eq!(read(json!("toolu_s1")).as_deref(), Some("toolu_s1"));
        // One that is not a string names none, and the line still reads.
        assert_eq!(read(json!(7)), None);
    }

    #[test]
    fn assistant_lines_keep_id_model_and_blocks() {
        let Line::Message(m) = line(with(
            "assistant",
            json!({"message": {"id": "msg_1", "model": "claude-haiku-5-5", "role": "assistant",
                               "content": [{"type": "text", "text": "a"}, {"type": "hive_new_block"}]},
                   "requestId": "r"}),
        )) else {
            panic!()
        };
        let Body::Assistant(a) = m.body else { panic!() };
        assert_eq!(a.id.as_deref(), Some("msg_1"));
        assert_eq!(a.model.as_deref(), Some("claude-haiku-5-5"));
        assert_eq!(a.content.len(), 2);
        assert!(matches!(a.content[1], ContentBlock::Unknown(_)));
        assert_eq!(a.api_error, None);
    }

    #[test]
    fn an_api_error_reply_carries_its_code() {
        let Line::Message(m) = line(with(
            "assistant",
            json!({"message": {"id": "m", "model": "<synthetic>", "content": [{"type": "text", "text": "x"}]},
                   "isApiErrorMessage": true, "error": "authentication_failed"}),
        )) else {
            panic!()
        };
        let Body::Assistant(a) = m.body else { panic!() };
        assert_eq!(a.api_error.as_deref(), Some("authentication_failed"));
    }

    #[test]
    fn system_lines_by_subtype() {
        let system = |fields: Value| {
            let Line::Message(m) = line(with("system", fields)) else {
                panic!()
            };
            let Body::System(s) = m.body else { panic!() };
            (m.logical_parent, s)
        };
        let (logical, s) = system(json!({
            "subtype": "compact_boundary", "content": "Conversation compacted", "level": "info",
            "logicalParentUuid": "u9", "parentUuid": null,
            "compactMetadata": {"trigger": "auto", "preTokens": 404076, "postTokens": 35766}
        }));
        assert_eq!(logical.as_deref(), Some("u9"));
        assert_eq!(
            (s.subtype.as_str(), s.trigger.as_deref(), s.post_tokens),
            ("compact_boundary", Some("auto"), Some(35766))
        );
        // A size that is not a count is unknown; the line still reads.
        let (_, s) = system(json!({
            "subtype": "compact_boundary", "compactMetadata": {"trigger": "manual", "postTokens": "35k"}
        }));
        assert_eq!(
            (s.trigger.as_deref(), s.post_tokens),
            (Some("manual"), None)
        );
        let (_, s) = system(json!({
            "subtype": "api_error", "level": "error", "retryAttempt": 2, "maxRetries": 10,
            "retryInMs": 1200.5, "error": {"message": "overloaded", "status": 529}
        }));
        assert_eq!(
            (s.error.as_deref(), s.retry_attempt, s.max_retries),
            (Some("overloaded"), Some(2), Some(10))
        );
        let (_, s) = system(json!({
            "subtype": "model_refusal_fallback", "content": "x", "retractedMessageUuids": ["a1", "a2"]
        }));
        assert_eq!(s.retracted, ["a1", "a2"]);
        let (_, s) = system(
            json!({"subtype": "stop_hook_summary", "hookErrors": ["e1", {"x": 1}], "hookCount": 2}),
        );
        assert_eq!(s.hook_errors, 2);
    }

    #[test]
    fn attachments_keep_their_kind_and_a_queued_prompt() {
        let Line::Message(m) = line(with(
            "attachment",
            json!({"attachment": {"type": "queued_command", "prompt": "also this", "commandMode": "prompt", "source_uuid": "u-sent"}}),
        )) else {
            panic!()
        };
        assert_eq!(
            m.body,
            Body::Attachment(Attachment {
                kind: "queued_command".into(),
                prompt: Some(UserContent::Text("also this".into())),
                source_uuid: Some("u-sent".into()),
                handback: None,
                from_other: None,
                forwarded: false,
                events: Vec::new(),
            })
        );
        let Line::Message(m) = line(with(
            "attachment",
            json!({"attachment": {"type": "hook_additional_context", "content": ["x"], "prompt": {"not": "a string"}}}),
        )) else {
            panic!()
        };
        assert!(
            matches!(m.body, Body::Attachment(Attachment { ref kind, prompt: None, source_uuid: None, handback: None, from_other: None, .. }) if kind == "hook_additional_context")
        );
    }

    #[test]
    fn a_handback_carries_its_subagent_and_report() {
        let framed = "[Subagent hand-back] The text below is the final report. The report follows:\n  Found it.\n  \n  - one";
        let parsed = |origin: Value| {
            let Line::Message(m) = line(with(
                "attachment",
                json!({"attachment": {"type": "queued_command", "prompt": "<agent-message>", "origin": origin}}),
            )) else {
                panic!()
            };
            let Body::Attachment(a) = m.body else {
                panic!()
            };
            a.handback
        };
        // The report under the frame, its lines' two-space indent taken off.
        assert_eq!(
            parsed(
                json!({"kind": "peer", "senderTaskId": "ag1", "from": "ag1", "name": "Explore", "body": framed, "handback": true})
            ),
            Some(Handback {
                agent: Some("ag1".into()),
                name: Some("Explore".into()),
                report: "Found it.\n\n- one".into(),
            })
        );
        // `handbackReportText` when written; `from` when there is no `senderTaskId`.
        assert_eq!(
            parsed(
                json!({"kind": "peer", "from": "ag2", "body": framed, "handback": true, "handbackReportText": "Exact."})
            ),
            Some(Handback {
                agent: Some("ag2".into()),
                name: None,
                report: "Exact.".into(),
            })
        );
        // A body with no frame is the report.
        assert_eq!(
            parsed(json!({"kind": "peer", "body": "Plain.", "handback": true})).map(|h| h.report),
            Some("Plain.".into())
        );
        // Not a hand-back: another session's message, a field of the wrong type, no origin.
        assert_eq!(
            parsed(json!({"kind": "peer", "from": "s2", "body": "hi"})),
            None
        );
        assert_eq!(
            parsed(json!({"kind": "peer", "handback": "yes", "body": "x"})),
            None
        );
        assert_eq!(parsed(json!("not an object")), None);
        assert_eq!(parsed(Value::Null), None);
    }

    #[test]
    fn metadata_lines_hive_reads() {
        assert_eq!(
            line(json!({"type": "custom-title", "customTitle": "T", "sessionId": "s"})),
            Line::Meta(Meta::CustomTitle("T".into()))
        );
        assert_eq!(
            line(json!({"type": "ai-title", "aiTitle": "A"})),
            Line::Meta(Meta::AiTitle("A".into()))
        );
        assert_eq!(
            line(json!({"type": "agent-name", "agentName": "N"})),
            Line::Meta(Meta::AgentName("N".into()))
        );
        assert_eq!(
            line(json!({"type": "last-prompt", "lastPrompt": "go", "leafUuid": "u5"})),
            Line::Meta(Meta::LastPrompt {
                prompt: Some("go".into()),
                leaf: Some("u5".into())
            })
        );
        assert_eq!(
            line(json!({"type": "queue-operation", "operation": "enqueue"})),
            Line::Ignored("queue-operation".into())
        );
        // Seen in the user's data on 2.1.305 (2026-10-21's no-write corpus check).
        assert_eq!(
            line(json!({"type": "isolation-latch", "side": "connectors", "sessionId": "s"})),
            Line::Ignored("isolation-latch".into())
        );
        // Seen in the user's data on 2.1.332 (2026-11-26's no-write corpus check, 10 sessions).
        assert_eq!(
            line(json!({"type": "data-flow-incomplete", "v": 1, "sessionId": "s", "codes": []})),
            Line::Ignored("data-flow-incomplete".into())
        );
        // Seen in the user's data on 2.1.311 (2026-10-27's no-write corpus check).
        assert_eq!(
            line(json!({"type": "tools-used", "tools": ["Bash", "Edit"], "sessionId": "s"})),
            Line::Ignored("tools-used".into())
        );
        // New on 2.1.353 (its fixtures, 2026-12-20): a tool call as it starts.
        assert_eq!(
            line(
                json!({"type": "call-started", "sessionId": "s", "toolUseId": "t", "name": "Bash", "input": {}})
            ),
            Line::Ignored("call-started".into())
        );
        // New on 2.1.318 (its fixtures, 2026-11-05): the account and organization a session runs as.
        assert_eq!(
            line(
                json!({"type": "session-owner", "accountUuid": "a", "organizationUuid": "o", "sessionId": "s"})
            ),
            Line::Ignored("session-owner".into())
        );
    }

    #[test]
    fn new_types_and_bad_shapes_are_unknown() {
        assert_eq!(
            line(json!({"type": "hive_new_type", "uuid": "x"})),
            Line::Unknown(Unknown {
                kind: Some("hive_new_type".into()),
                reason: UnknownReason::NewType
            })
        );
        for bad in [
            with("user", json!({"message": {"content": 5}})),
            with("assistant", json!({"message": "not an object"})),
            json!({"type": "user", "message": {"content": "no uuid"}}),
            with("system", json!({"subtype": 3})),
            json!({"type": "custom-title", "customTitle": null}),
            json!({"no_type": true}),
            json!({"type": 7}),
        ] {
            let Line::Unknown(Unknown {
                reason: UnknownReason::BadShape(why),
                ..
            }) = line(bad.clone())
            else {
                panic!("{bad}")
            };
            assert!(!why.is_empty());
        }
    }

    #[test]
    fn unreadable_lines_say_why() {
        for (bytes, why) in [
            (&b"{\"type\":\"user\""[..], "not JSON"),
            (b"[1, 2", "not JSON"),
            (b"{\"type\":\"x\xff\"}", "not UTF-8"),
        ] {
            let Line::Unreadable(reason) = parse(bytes).line else {
                panic!()
            };
            assert!(reason.starts_with(why), "{reason}");
        }
    }

    #[test]
    fn a_lone_surrogate_is_repaired_and_counted() {
        let text = r#"{"type":"custom-title","customTitle":"cut \ud83d"}"#;
        let parsed = parse(text.as_bytes());
        assert_eq!(
            parsed.line,
            Line::Meta(Meta::CustomTitle("cut \u{fffd}".into()))
        );
        assert_eq!(parsed.repaired, 1);
    }

    /// Item 158: as the CLI wrote it, 2.1.316.
    #[test]
    fn a_cost_state_line_reads_by_model() {
        let raw = json!({"type": "cost-state", "sessionId": "s", "totalCostUSD": 60.41139989,
        "modelUsage": {
            "claude-opus-5-5": {"inputTokens": 534443, "outputTokens": 590574,
                "thinkingTokens": 259732, "cacheReadInputTokens": 99859977,
                "cacheCreationInputTokens": 3332597, "webSearchRequests": 0, "costUSD": 55.2803664},
            "claude-sonnet-5-5": {"outputTokens": 1}
        }});
        let cost = cost_state(raw.to_string().as_bytes()).unwrap();
        assert_eq!(cost.micros, 60_411_400);
        assert_eq!(cost.models[0].model, "claude-opus-5-5");
        assert_eq!(cost.models[0].cache_read, 99_859_977);
        assert_eq!(cost.models[0].micros, 55_280_366);
        assert_eq!(cost.models[1].output, 1);
    }

    #[test]
    fn another_line_or_shape_has_no_cost() {
        for raw in [
            json!({"type": "user", "totalCostUSD": 1.0}),
            json!({"type": "cost-state"}),
            json!({"type": "cost-state", "totalCostUSD": "a lot"}),
            json!({"type": "cost-state", "totalCostUSD": -1.0}),
            json!({"type": "cost-state", "totalCostUSD": 1.0, "modelUsage": "x"}),
        ] {
            assert_eq!(cost_state(raw.to_string().as_bytes()), None, "{raw}");
        }
        assert_eq!(cost_state(b"not json"), None);
    }
}
