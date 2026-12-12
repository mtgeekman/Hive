//! Lines the CLI writes to stdout, parsed into [`Event`]s.
//!
//! [`parse`] is total: every line becomes an event, never an error or a panic. A line whose
//! `type` (or `subtype`) is new becomes [`Event::Unknown`] with reason
//! [`UnknownReason::NewType`]; a known type whose fields do not fit (a field changed type, an
//! identifier went missing) becomes `Unknown` with [`UnknownReason::BadShape`]; a line that is
//! not JSON becomes [`Event::NotJson`]. Fields Hive does not read are ignored, and every field
//! it reads is optional unless the event means nothing without it.
//!
//! Shapes are from Claude Code 2.1.296, 2.1.305, 2.1.311 and 2.1.316, the tested versions
//! (`reference/protocol-findings` in the wiki; `system/task_progress`, a subagent's own tasks, a
//! permission request's `agent_id` and `command_lifecycle` first appear on 2.1.305).

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::control::{CliRequest, ControlResponse};
use crate::message::{ContentBlock, UserContent};

/// One line of the CLI's stdout.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    System(System),
    Assistant(AssistantLine),
    User(UserLine),
    Stream(StreamLine),
    Result(TurnResult),
    RateLimit(RateLimitLine),
    /// What became of a message sent with an id (2.1.305; probe p28).
    CommandLifecycle(CommandLifecycle),
    /// A predicted next prompt, sent after a turn's `result` by a process started with
    /// `--prompt-suggestions` (probe p55, 2.1.346, 7b.47): none after a reply that invites no next
    /// step.
    PromptSuggestion(PromptSuggestion),
    /// The CLI asks Hive something (a permission). Every one needs an answer.
    ControlRequest(CliRequest),
    /// The CLI no longer waits on a request it made (probe p44, 2.1.316): one the other device
    /// answered, under Remote Control.
    ControlCancel {
        request_id: String,
    },
    /// The CLI answers one of Hive's control requests.
    ControlResponse(ControlResponse),
    Unknown(Unknown),
    NotJson {
        line: String,
        error: String,
    },
}

/// A line Hive could not map to a modeled type, kept whole.
#[derive(Debug, Clone, PartialEq)]
pub struct Unknown {
    pub reason: UnknownReason,
    pub raw: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UnknownReason {
    /// The `type` or `subtype` is not one Hive models.
    NewType,
    /// The type is modeled but the fields did not fit; the message says which.
    BadShape(String),
}

/// `system` lines.
#[derive(Debug, Clone, PartialEq)]
pub enum System {
    /// Start of every turn (not of the process).
    Init(Init),
    /// Busy and idle transitions, and permission mode changes.
    Status(Status),
    TaskStarted(TaskStarted),
    TaskUpdated(TaskUpdated),
    TaskNotification(TaskNotification),
    /// The full list of background tasks after every change.
    BackgroundTasksChanged(BackgroundTasks),
    ThinkingTokens(ThinkingTokens),
    /// A subagent's step, as it starts each tool (2.1.305; p27).
    TaskProgress(TaskProgress),
    /// Where Remote Control's connection to claude.ai stands: `ready`, then `connected` (2.1.305;
    /// p35 had `connected` about 0.4 s after the reply to the request, 76 s before the other
    /// device sent anything). The 2.1.305 binary also writes `failed` (with a `failure_kind`) and
    /// `policy_disabled`, each with a `detail` saying why; no recording holds either.
    BridgeState(BridgeState),
    /// The CLI's own one-line summary of a turn just ended: where the work stands and what it
    /// needs (2.1.305; seen first in p35, after a turn started remotely).
    PostTurnSummary(PostTurnSummary),
    /// The CLI's one-line note of what a turn is doing (2.1.316; seen first in p44). Hive shows
    /// nothing of it.
    TaskSummary(TaskSummary),
    /// A compaction ended: what it was asked by, and the context's tokens before and after it
    /// (2.1.322; seen first in p52, a `/compact` on a local server's session, 7b.31).
    CompactBoundary(CompactBoundary),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CompactBoundary {
    /// The transcript's boundary line's own `uuid` (p52): the compaction row's id (7b.47, t721).
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub uuid: Option<String>,
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub compact_metadata: Option<CompactMetadata>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CompactMetadata {
    /// `manual` for a `/compact`; the CLI's own compaction says otherwise.
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub trigger: Option<String>,
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub pre_tokens: Option<u64>,
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub post_tokens: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Init {
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default, rename = "permissionMode")]
    pub permission_mode: Option<String>,
    #[serde(default)]
    pub claude_code_version: Option<String>,
    /// Feature flags such as `interrupt_receipt_v1`: what this CLI build supports, for feature
    /// detection on an untested version (spec, CLI versions default).
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub capabilities: Vec<String>,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub tools: Vec<String>,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub slash_commands: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Status {
    /// `requesting` while a request is in flight, null otherwise.
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default, rename = "permissionMode")]
    pub permission_mode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TaskStarted {
    pub task_id: String,
    /// The `tool_use` that started the task; side-job hexes are keyed on it.
    #[serde(default)]
    pub tool_use_id: Option<String>,
    /// `local_agent` for subagents, `local_bash` for shells and monitors.
    #[serde(default)]
    pub task_type: Option<String>,
    #[serde(default)]
    pub is_backgrounded: Option<bool>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub subagent_type: Option<String>,
    /// A task a subagent started itself, not the session (2.1.305; `parent_task_id` names the
    /// subagent's task). Absent on the session's own tasks.
    #[serde(default)]
    pub owned_by_subagent: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TaskUpdated {
    pub task_id: String,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub patch: TaskPatch,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct TaskPatch {
    #[serde(default)]
    pub status: Option<String>,
    /// Milliseconds since the Unix epoch.
    #[serde(default)]
    pub end_time: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TaskNotification {
    pub task_id: String,
    #[serde(default)]
    pub tool_use_id: Option<String>,
    /// `completed` or `stopped`.
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub output_file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BackgroundTasks {
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub tasks: Vec<BackgroundTask>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BackgroundTask {
    pub task_id: String,
    #[serde(default)]
    pub task_type: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub subagent_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TaskSummary {
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PostTurnSummary {
    /// `blocked`, ...
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub status_category: Option<String>,
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub status_detail: Option<String>,
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub needs_action: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BridgeState {
    pub state: String,
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub bridge_epoch: Option<u64>,
    /// Why, when the CLI says.
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ThinkingTokens {
    #[serde(default)]
    pub estimated_tokens: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TaskProgress {
    pub task_id: String,
    /// What the subagent is doing now: `Running Sleep for 12 seconds`.
    #[serde(default)]
    pub description: Option<String>,
    /// The tool the subagent last started.
    #[serde(default)]
    pub last_tool_name: Option<String>,
}

/// One content block of an assistant reply. A reply spans several lines that share
/// `message.id`, one per block (thinking, then text, then tool uses).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AssistantLine {
    #[serde(default)]
    pub uuid: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    /// Set on a subagent's lines: the `Agent` tool use that started it.
    #[serde(default)]
    pub parent_tool_use_id: Option<String>,
    pub message: AssistantMessage,
    /// Set when the turn failed before the model answered, e.g. `authentication_failed`.
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AssistantMessage {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub content: Vec<ContentBlock>,
    #[serde(default)]
    pub stop_reason: Option<String>,
    /// The API's token counts for the request this reply answers (Phase 7b.27, item 264: an
    /// agent's context); a shape that does not read is none, and counted.
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub usage: Option<MessageUsage>,
}

/// An assistant message's token counts: what its request sent is the context at that moment.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct MessageUsage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub cache_creation_input_tokens: u64,
    #[serde(default)]
    pub cache_read_input_tokens: u64,
}

impl MessageUsage {
    /// The context the request sent: every input token, cached or not.
    pub fn context(&self) -> u64 {
        self.input_tokens + self.cache_creation_input_tokens + self.cache_read_input_tokens
    }
}

/// A user line: tool results, interrupt markers, and Hive's own messages echoed back.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct UserLine {
    #[serde(default)]
    pub uuid: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub parent_tool_use_id: Option<String>,
    pub message: UserMessage,
    #[serde(default, rename = "isSynthetic")]
    pub is_synthetic: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct UserMessage {
    pub content: UserContent,
}

/// A `stream_event` line: one partial-message event from the model's response stream.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StreamLine {
    #[serde(default)]
    pub uuid: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub parent_tool_use_id: Option<String>,
    pub event: StreamEvent,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    MessageStart {
        id: Option<String>,
    },
    ContentBlockStart {
        index: u32,
        block: ContentBlock,
    },
    ContentBlockDelta {
        index: u32,
        delta: Delta,
    },
    ContentBlockStop {
        index: u32,
    },
    MessageDelta {
        stop_reason: Option<String>,
    },
    MessageStop,
    /// A keepalive the model's server sends while a reply is slow to start (probe p51 on 2.1.332,
    /// a local server's, twenty seconds in). It carries nothing.
    Ping,
    /// A stream event type Hive does not model, or a known one whose fields did not fit.
    Unknown(Value),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Delta {
    Text(String),
    Thinking(String),
    /// A fragment of a tool use's input JSON.
    InputJson(String),
    Signature,
    Unknown(Value),
}

/// The end of a turn, including turns the CLI starts by itself (a background task finishing).
/// Detect turn ends with [`Event::ends_turn`], which also counts a result line that no longer
/// parses.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TurnResult {
    /// `success` or `error_during_execution`.
    #[serde(default)]
    pub subtype: Option<String>,
    #[serde(default)]
    pub is_error: Option<bool>,
    /// `completed`, `aborted_tools`, `aborted_streaming` or `api_error`.
    #[serde(default)]
    pub terminal_reason: Option<String>,
    #[serde(default)]
    pub result: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub uuid: Option<String>,
    #[serde(default)]
    pub num_turns: Option<u32>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub total_cost_usd: Option<f64>,
}

/// A message sent with an id moving on: `queued` when the CLI takes it, `started` when its turn
/// begins, `completed` after that turn's `result` (2.1.305; p28). A message sent while a turn
/// streams stays queued until that turn's `result`, then starts a turn of its own. The CLI writes
/// these only for a message that carries a `uuid`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CommandLifecycle {
    /// The id the message was sent with.
    #[serde(default)]
    pub command_uuid: Option<String>,
    /// `queued`, `started` or `completed`, as written: a new state is not a new kind of line.
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub uuid: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
}

/// A `prompt_suggestion` line: `{suggestion, uuid, session_id, written_at}` (probe p55).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PromptSuggestion {
    pub suggestion: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RateLimitLine {
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub rate_limit_info: RateLimitInfo,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct RateLimitInfo {
    #[serde(default)]
    pub status: Option<String>,
    /// Seconds since the Unix epoch.
    #[serde(default, rename = "resetsAt")]
    pub resets_at: Option<i64>,
    #[serde(default, rename = "rateLimitType")]
    pub rate_limit_type: Option<String>,
    /// How much of the plan's usage windows is used (`unifiedWindows`; every tested version).
    /// One that does not read leaves the rest of the line as read.
    #[serde(
        default,
        rename = "unifiedWindows",
        deserialize_with = "crate::json::or_none"
    )]
    pub windows: Option<UsageWindows>,
}

/// The plan's usage windows, each read on its own.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct UsageWindows {
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub five_hour: Option<UsageWindow>,
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub seven_day: Option<UsageWindow>,
    /// The week's Fable limit, which Claude Code's `/usage` calls "Current week (Fable)" (7b.32:
    /// p53, a Fable turn on 2.1.322, matched the user's `/usage` on 2026-11-14). Only a
    /// process whose turns run on Fable reports it; the Haiku probes never held it.
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub seven_day_overage_included: Option<UsageWindow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct UsageWindow {
    /// The share used, 0 to 1.
    pub utilization: f64,
    /// Seconds since the Unix epoch.
    #[serde(default, rename = "resetsAt")]
    pub resets_at: Option<i64>,
}

/// Parses one stdout line. Never fails and never panics; see the module docs.
pub fn parse(line: &str) -> Event {
    parse_counted(line).0
}

/// [`parse`], plus how many lone-surrogate escapes were replaced to read the line (see
/// [`crate::json`]). Owners count these.
pub fn parse_counted(line: &str) -> (Event, usize) {
    match crate::json::from_str::<Value>(line) {
        Ok((value, repaired)) => (from_value(value), repaired),
        Err(e) => (
            Event::NotJson {
                line: line.to_owned(),
                error: e.to_string(),
            },
            0,
        ),
    }
}

fn from_value(value: Value) -> Event {
    let kind = value.get("type").and_then(Value::as_str);
    let parsed = match kind {
        Some("system") => return system(value),
        Some("assistant") => typed(&value, Event::Assistant),
        Some("user") => typed(&value, Event::User),
        Some("stream_event") => typed(&value, Event::Stream),
        Some("result") => typed(&value, Event::Result),
        Some("rate_limit_event") => typed(&value, Event::RateLimit),
        Some("command_lifecycle") => typed(&value, Event::CommandLifecycle),
        Some("prompt_suggestion") => typed(&value, Event::PromptSuggestion),
        Some("control_request") => match CliRequest::from_value(&value) {
            Some(request) => Ok(Event::ControlRequest(request)),
            None => Err("a control_request needs a string request_id and request.subtype".into()),
        },
        Some("control_cancel_request") => match value.get("request_id").and_then(Value::as_str) {
            Some(id) => Ok(Event::ControlCancel {
                request_id: id.to_owned(),
            }),
            None => Err("a control_cancel_request needs a string request_id".into()),
        },
        Some("control_response") => match ControlResponse::from_value(&value) {
            Ok(Some(response)) => Ok(Event::ControlResponse(response)),
            Ok(None) => return new_type(value),
            Err(e) => Err(e),
        },
        Some(_) => return new_type(value),
        None => Err("no string `type` field".into()),
    };
    parsed.unwrap_or_else(|reason| {
        Event::Unknown(Unknown {
            reason: UnknownReason::BadShape(reason),
            raw: value,
        })
    })
}

fn system(value: Value) -> Event {
    let parsed = match value.get("subtype").and_then(Value::as_str) {
        Some("init") => typed(&value, System::Init),
        Some("status") => typed(&value, System::Status),
        Some("task_started") => typed(&value, System::TaskStarted),
        Some("task_updated") => typed(&value, System::TaskUpdated),
        Some("task_notification") => typed(&value, System::TaskNotification),
        Some("background_tasks_changed") => typed(&value, System::BackgroundTasksChanged),
        Some("thinking_tokens") => typed(&value, System::ThinkingTokens),
        Some("task_progress") => typed(&value, System::TaskProgress),
        Some("bridge_state") => typed(&value, System::BridgeState),
        Some("post_turn_summary") => typed(&value, System::PostTurnSummary),
        Some("task_summary") => typed(&value, System::TaskSummary),
        Some("compact_boundary") => typed(&value, System::CompactBoundary),
        _ => return new_type(value),
    };
    match parsed {
        Ok(system) => Event::System(system),
        Err(reason) => Event::Unknown(Unknown {
            reason: UnknownReason::BadShape(reason),
            raw: value,
        }),
    }
}

fn new_type(raw: Value) -> Event {
    Event::Unknown(Unknown {
        reason: UnknownReason::NewType,
        raw,
    })
}

/// Deserializes `value` as `T` and wraps it; the error is the reason for a bad shape.
pub(crate) fn typed<T: DeserializeOwned, U>(
    value: &Value,
    wrap: impl FnOnce(T) -> U,
) -> Result<U, String> {
    T::deserialize(value).map(wrap).map_err(|e| e.to_string())
}

impl<'de> Deserialize<'de> for StreamEvent {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(Self::from_value(value))
    }
}

impl StreamEvent {
    fn from_value(value: Value) -> Self {
        #[derive(Deserialize)]
        struct Start {
            #[serde(default)]
            message: StartMessage,
        }
        #[derive(Default, Deserialize)]
        struct StartMessage {
            #[serde(default)]
            id: Option<String>,
        }
        #[derive(Deserialize)]
        struct BlockStart {
            index: u32,
            content_block: ContentBlock,
        }
        #[derive(Deserialize)]
        struct BlockDelta {
            index: u32,
            delta: Delta,
        }
        #[derive(Deserialize)]
        struct BlockStop {
            index: u32,
        }
        #[derive(Deserialize)]
        struct MessageDelta {
            #[serde(default)]
            delta: MessageDeltaInner,
        }
        #[derive(Default, Deserialize)]
        struct MessageDeltaInner {
            #[serde(default)]
            stop_reason: Option<String>,
        }

        let parsed = match value.get("type").and_then(Value::as_str) {
            Some("message_start") => {
                typed(&value, |s: Start| Self::MessageStart { id: s.message.id })
            }
            Some("content_block_start") => typed(&value, |s: BlockStart| Self::ContentBlockStart {
                index: s.index,
                block: s.content_block,
            }),
            Some("content_block_delta") => typed(&value, |d: BlockDelta| Self::ContentBlockDelta {
                index: d.index,
                delta: d.delta,
            }),
            Some("content_block_stop") => typed(&value, |s: BlockStop| Self::ContentBlockStop {
                index: s.index,
            }),
            Some("message_delta") => typed(&value, |d: MessageDelta| Self::MessageDelta {
                stop_reason: d.delta.stop_reason,
            }),
            Some("message_stop") => Ok(Self::MessageStop),
            Some("ping") => Ok(Self::Ping),
            _ => return Self::Unknown(value),
        };
        parsed.unwrap_or(Self::Unknown(value))
    }

    /// Whether this event, and any block or delta inside it, is a modeled type.
    pub fn is_known(&self) -> bool {
        match self {
            Self::Unknown(_) => false,
            Self::ContentBlockStart { block, .. } => block.is_known(),
            Self::ContentBlockDelta { delta, .. } => !matches!(delta, Delta::Unknown(_)),
            _ => true,
        }
    }
}

impl<'de> Deserialize<'de> for Delta {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let text = |field: &str| value.get(field).and_then(Value::as_str).map(str::to_owned);
        let parsed = match value.get("type").and_then(Value::as_str) {
            Some("text_delta") => text("text").map(Self::Text),
            Some("thinking_delta") => text("thinking").map(Self::Thinking),
            Some("input_json_delta") => text("partial_json").map(Self::InputJson),
            Some("signature_delta") => Some(Self::Signature),
            _ => None,
        };
        Ok(parsed.unwrap_or(Self::Unknown(value)))
    }
}

impl Event {
    /// A short name for the event's type, for logs and counters: `system/init`,
    /// `stream_event`, `unknown`, and so on.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::System(System::Init(_)) => "system/init",
            Self::System(System::Status(_)) => "system/status",
            Self::System(System::TaskStarted(_)) => "system/task_started",
            Self::System(System::TaskUpdated(_)) => "system/task_updated",
            Self::System(System::TaskNotification(_)) => "system/task_notification",
            Self::System(System::BackgroundTasksChanged(_)) => "system/background_tasks_changed",
            Self::System(System::ThinkingTokens(_)) => "system/thinking_tokens",
            Self::System(System::TaskProgress(_)) => "system/task_progress",
            Self::System(System::BridgeState(_)) => "system/bridge_state",
            Self::System(System::PostTurnSummary(_)) => "system/post_turn_summary",
            Self::System(System::TaskSummary(_)) => "system/task_summary",
            Self::System(System::CompactBoundary(_)) => "system/compact_boundary",
            Self::Assistant(_) => "assistant",
            Self::User(_) => "user",
            Self::Stream(_) => "stream_event",
            Self::Result(_) => "result",
            Self::RateLimit(_) => "rate_limit_event",
            Self::CommandLifecycle(_) => "command_lifecycle",
            Self::PromptSuggestion(_) => "prompt_suggestion",
            Self::ControlRequest(_) => "control_request",
            Self::ControlCancel { .. } => "control_cancel_request",
            Self::ControlResponse(_) => "control_response",
            Self::Unknown(_) => "unknown",
            Self::NotJson { .. } => "not_json",
        }
    }

    /// Whether this line ends a turn: a `result` line, including one whose fields no longer fit
    /// (so a CLI change to a minor field cannot leave a session looking busy forever). Owners
    /// track busy and idle with this, not by matching [`Event::Result`].
    pub fn ends_turn(&self) -> bool {
        match self {
            Self::Result(_) => true,
            Self::Unknown(unknown) => {
                unknown.raw.get("type").and_then(Value::as_str) == Some("result")
            }
            _ => false,
        }
    }

    /// Whether the line, and everything nested in it (content blocks, stream deltas, control
    /// request kinds), is a modeled type. Hive counts the lines where it is not.
    pub fn is_fully_known(&self) -> bool {
        match self {
            Self::Unknown(_) | Self::NotJson { .. } => false,
            Self::Assistant(line) => line.message.content.iter().all(ContentBlock::is_known),
            Self::User(line) => line.message.content.is_known(),
            Self::Stream(line) => line.event.is_known(),
            Self::ControlRequest(request) => request.is_known(),
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::TextBlock;
    use serde_json::json;

    fn event(value: Value) -> Event {
        parse(&value.to_string())
    }

    #[test]
    fn system_lines() {
        let status = event(json!({
            "type": "system", "subtype": "status", "status": null,
            "permissionMode": "acceptEdits", "uuid": "u", "session_id": "s"
        }));
        assert_eq!(
            status,
            Event::System(System::Status(Status {
                status: None,
                permission_mode: Some("acceptEdits".into())
            }))
        );
        let updated = event(json!({
            "type": "system", "subtype": "task_updated", "task_id": "t1",
            "patch": {"status": "completed", "end_time": 1792257773198u64}
        }));
        let Event::System(System::TaskUpdated(updated)) = updated else {
            panic!("{updated:?}")
        };
        assert_eq!(updated.patch.end_time, Some(1792257773198));
    }

    /// 7b.47 (t635): a suggestion line, as p55 recorded it, is read; one with no text is not.
    #[test]
    fn a_prompt_suggestion_is_read() {
        let read = event(json!({
            "type": "prompt_suggestion", "suggestion": "start with step 1",
            "uuid": "u", "session_id": "s", "written_at": "2026-12-12T16:29:09.664Z"
        }));
        assert_eq!(
            read,
            Event::PromptSuggestion(PromptSuggestion {
                suggestion: "start with step 1".into()
            })
        );
        assert!(read.is_fully_known());
        assert_eq!(read.kind(), "prompt_suggestion");
        let bad = event(json!({"type": "prompt_suggestion", "suggestion": null}));
        assert!(matches!(
            bad,
            Event::Unknown(Unknown {
                reason: UnknownReason::BadShape(_),
                ..
            })
        ));
    }

    #[test]
    fn new_types_and_subtypes_are_unknown() {
        for value in [
            json!({"type": "keep_alive"}),
            json!({"type": "system", "subtype": "compact_frobnicate"}),
            json!({"type": "system"}),
            json!({"type": "control_response", "response": {"subtype": "maybe", "request_id": "r"}}),
        ] {
            let e = event(value.clone());
            assert_eq!(
                e,
                Event::Unknown(Unknown {
                    reason: UnknownReason::NewType,
                    raw: value
                })
            );
            assert!(!e.is_fully_known());
        }
    }

    #[test]
    fn bad_shapes_are_unknown_with_the_reason() {
        for value in [
            json!({"type": "assistant"}),
            json!({"type": "system", "subtype": "task_started", "task_id": 7}),
            json!({"type": "control_request", "request": {"subtype": "can_use_tool"}}),
            json!({"no_type": true}),
            json!([1, 2]),
        ] {
            let e = event(value.clone());
            let Event::Unknown(Unknown {
                reason: UnknownReason::BadShape(reason),
                raw,
            }) = e
            else {
                panic!("{value} gave {e:?}")
            };
            assert_eq!(raw, value);
            assert!(!reason.is_empty());
        }
    }

    #[test]
    fn not_json_keeps_the_line() {
        let e = parse("warning: something {");
        assert!(matches!(e, Event::NotJson { ref line, .. } if line == "warning: something {"));
        assert_eq!(e.kind(), "not_json");
    }

    #[test]
    fn r2_1_a_lone_surrogate_line_still_parses_and_ends_the_turn() {
        // A tool output cut mid-emoji: JavaScript writes the high half alone.
        let line = r#"{"type":"result","subtype":"success","result":"cut \ud83d"}"#;
        let (e, repaired) = parse_counted(line);
        assert!(matches!(e, Event::Result(_)), "{e:?}");
        assert!(e.ends_turn());
        assert_eq!(repaired, 1);
        assert_eq!(parse(line).kind(), "result");
    }

    #[test]
    fn lines_without_a_lone_surrogate_are_not_repaired() {
        let pair = r#"{"type":"result","result":"\ud83d\ude00"}"#;
        assert!(matches!(parse_counted(pair), (Event::Result(_), 0)));
        let escaped_text = r#"{"type":"result","result":"\\ud83d"}"#;
        assert!(matches!(parse_counted(escaped_text), (Event::Result(_), 0)));
        let cut = r#"{"type":"result","result":"\ud83d"#;
        assert!(matches!(parse_counted(cut), (Event::NotJson { .. }, 0)));
    }

    #[test]
    fn stream_events_and_deltas() {
        let delta = event(json!({
            "type": "stream_event",
            "event": {"type": "content_block_delta", "index": 1,
                      "delta": {"type": "text_delta", "text": "ok"}},
            "session_id": "s", "parent_tool_use_id": null, "uuid": "u"
        }));
        let Event::Stream(line) = &delta else {
            panic!("{delta:?}")
        };
        assert_eq!(
            line.event,
            StreamEvent::ContentBlockDelta {
                index: 1,
                delta: Delta::Text("ok".into())
            }
        );
        let start = event(json!({
            "type": "stream_event",
            "event": {"type": "content_block_start", "index": 0,
                      "content_block": {"type": "text", "text": ""}}
        }));
        let Event::Stream(line) = start else { panic!() };
        assert_eq!(
            line.event,
            StreamEvent::ContentBlockStart {
                index: 0,
                block: ContentBlock::Text(TextBlock { text: "".into() })
            }
        );
        let stop = event(json!({
            "type": "stream_event",
            "event": {"type": "message_delta", "delta": {"stop_reason": "end_turn"}}
        }));
        let Event::Stream(line) = stop else { panic!() };
        assert_eq!(
            line.event,
            StreamEvent::MessageDelta {
                stop_reason: Some("end_turn".into())
            }
        );
    }

    #[test]
    fn nested_unknowns_keep_the_line_known_but_not_fully() {
        let delta = event(json!({
            "type": "stream_event",
            "event": {"type": "content_block_delta", "index": 0,
                      "delta": {"type": "citations_delta", "citation": {}}}
        }));
        assert_eq!(delta.kind(), "stream_event");
        assert!(!delta.is_fully_known());
        let new_event = event(json!({"type": "stream_event", "event": {"type": "heartbeat"}}));
        assert_eq!(new_event.kind(), "stream_event");
        assert!(!new_event.is_fully_known());
        // A server's keepalive, which p51 recorded on 2.1.332, is modeled.
        let ping = event(json!({"type": "stream_event", "event": {"type": "ping"}}));
        assert!(ping.is_fully_known());
        let assistant = event(json!({
            "type": "assistant",
            "message": {"id": "m", "content": [{"type": "redacted_thinking", "data": "x"}]}
        }));
        assert_eq!(assistant.kind(), "assistant");
        assert!(!assistant.is_fully_known());
    }

    #[test]
    fn f2_a_result_ends_the_turn_even_when_unreadable() {
        assert!(event(json!({"type": "result", "subtype": "success"})).ends_turn());
        // A changed field type makes the line a bad shape, but the turn still ended.
        let bad = event(json!({"type": "result", "duration_ms": 2008.4}));
        assert!(matches!(bad, Event::Unknown(_)), "{bad:?}");
        assert!(bad.ends_turn());
        assert!(!event(json!({"type": "assistant", "message": {"content": []}})).ends_turn());
        assert!(!event(json!({"type": "hive_new_type"})).ends_turn());
        assert!(!event(json!({"type": "system", "subtype": "result"})).ends_turn());
        assert!(!parse("result").ends_turn());
    }

    #[test]
    fn results_tolerate_missing_fields() {
        let result = event(json!({"type": "result"}));
        assert_eq!(result.kind(), "result");
        let full = event(json!({
            "type": "result", "subtype": "error_during_execution", "is_error": true,
            "terminal_reason": "aborted_tools", "num_turns": 1, "total_cost_usd": 0.05
        }));
        let Event::Result(full) = full else { panic!() };
        assert_eq!(full.terminal_reason.as_deref(), Some("aborted_tools"));
        assert_eq!(full.is_error, Some(true));
    }

    /// As p10 recorded it on 2.1.305: the plan's usage windows ride on the rate limit line.
    #[test]
    fn a_rate_limit_line_carries_the_plans_usage_windows() {
        let line = |windows: Value| {
            let read = event(json!({
                "type": "rate_limit_event", "uuid": "u", "session_id": "s",
                "rate_limit_info": {"status": "allowed", "resetsAt": 1792635000,
                                    "rateLimitType": "five_hour", "unifiedWindows": windows}
            }));
            let Event::RateLimit(read) = read else {
                panic!("{read:?}")
            };
            assert_eq!(read.rate_limit_info.status.as_deref(), Some("allowed"));
            read.rate_limit_info.windows
        };
        let both = line(
            json!({"five_hour": {"utilization": 0.03, "resetsAt": 1792635000},
                               "seven_day": {"utilization": 0.52, "resetsAt": 1792764000}}),
        )
        .unwrap();
        assert_eq!(
            both.five_hour,
            Some(UsageWindow {
                utilization: 0.03,
                resets_at: Some(1792635000)
            })
        );
        assert_eq!(both.seven_day.unwrap().utilization, 0.52);
        // A window that does not read is none; the other and the line still read.
        let one = line(json!({"five_hour": "soon", "seven_day": {"utilization": 0.5}})).unwrap();
        assert_eq!(
            (one.five_hour, one.seven_day.unwrap().resets_at),
            (None, None)
        );
        assert_eq!(line(json!("x")), None);
    }
}
