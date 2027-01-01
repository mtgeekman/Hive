//! OpenAI's Codex CLI as Hive drives it (Phase 7b.27, plan-local-models-and-codex; the spec's
//! pillar 1 amendment of 2026-11-11): `codex app-server` speaks JSON-RPC over stdio, one message a
//! line. Hive sends requests (`initialize`, `thread/start`, `turn/start`...) and one
//! notification (`initialized`); the server answers each request, sends notifications as a turn
//! goes (`item/started`, `item/agentMessage/delta`, `turn/completed`...), and asks requests of its
//! own (approvals, a tool call, a question), which Hive answers.
//!
//! What 7b.27 types is what Hive's first Codex sessions need, read as recorded on 0.167.2
//! (`fixtures/codex-0.167.2`); everything else reads as [`Notification::Other`],
//! [`ThreadItem::Other`] or [`ServerRequest::Other`], and a known method whose params do not read
//! is kept whole and flagged, so a parser never fails on a line the CLI added or changed.

use serde::Deserialize;
use serde_json::{Value, json};

/// Who answers what Codex asks (`approvalsReviewer`): the user, on Hive's cards. Left out, Codex
/// 0.180.0 and newer gives an eligible workspace-write session's requests to a reviewer of its own.
const REVIEWER: &str = "user";

/// The Codex versions Hive is tested against: a fixtures folder for each.
pub const TESTED: &[&str] = &["0.167.2", "0.169.0", "0.177.3", "0.179.0", "0.180.0"];

/// The version `codex --version` prints (`codex-cli 0.167.2`), if it reads.
pub fn version_of(output: &str) -> Option<&str> {
    output
        .lines()
        .find_map(|l| l.trim().strip_prefix("codex-cli "))
        .map(str::trim)
        .filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

/// One line from the server.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// The answer to one of Hive's requests.
    Response {
        id: Value,
        result: Option<Value>,
        error: Option<RpcError>,
    },
    Notification(Notification),
    /// A request of the server's, which Hive answers under its `id`.
    Request {
        id: Value,
        request: ServerRequest,
    },
    /// A line that is not JSON, or JSON that is no JSON-RPC message.
    Unreadable {
        line: String,
        why: String,
    },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RpcError {
    #[serde(default)]
    pub code: i64,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub data: Option<Value>,
}

/// A notification. The typed ones are what a session's view needs; `params_unread` marks a
/// known method whose params did not read, kept as `Other`.
#[derive(Debug, Clone, PartialEq)]
pub enum Notification {
    ThreadStarted {
        thread: Thread,
    },
    TurnStarted {
        thread_id: String,
        turn: Turn,
    },
    TurnCompleted {
        thread_id: String,
        turn: Turn,
    },
    ItemStarted {
        thread_id: String,
        turn_id: String,
        item: ThreadItem,
    },
    ItemCompleted {
        thread_id: String,
        turn_id: String,
        item: ThreadItem,
    },
    /// Text streamed into an agent message.
    AgentMessageDelta {
        thread_id: String,
        turn_id: String,
        item_id: String,
        delta: String,
    },
    /// Output streamed from a running command.
    CommandOutputDelta {
        thread_id: String,
        turn_id: String,
        item_id: String,
        delta: String,
    },
    TokenUsage {
        thread_id: String,
        turn_id: String,
        usage: ThreadTokenUsage,
    },
    /// The plan's rate limits, as Codex's own (7b.30 shows them).
    RateLimits {
        rate_limits: Value,
    },
    Other {
        method: String,
        params: Value,
        /// The method is one Hive types, but its params did not read.
        params_unread: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub id: String,
    #[serde(default)]
    pub cwd: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    pub id: String,
    /// `inProgress`, `completed`, `interrupted` or `failed`, as written.
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub error: Option<Value>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
}

/// Token counts: camelCase in the live stream, snake_case in a rollout's `token_count` line.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenCounts {
    #[serde(default, alias = "total_tokens")]
    pub total_tokens: u64,
    #[serde(default, alias = "input_tokens")]
    pub input_tokens: u64,
    #[serde(default, alias = "cached_input_tokens")]
    pub cached_input_tokens: u64,
    #[serde(default, alias = "output_tokens")]
    pub output_tokens: u64,
    #[serde(default, alias = "reasoning_output_tokens")]
    pub reasoning_output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadTokenUsage {
    #[serde(default)]
    pub total: TokenCounts,
    #[serde(default)]
    pub last: TokenCounts,
    #[serde(default)]
    pub model_context_window: Option<u64>,
}

/// One item of a thread: a message, a command, a change, or something Hive does not type.
#[derive(Debug, Clone, PartialEq)]
pub enum ThreadItem {
    UserMessage {
        id: String,
        /// The text parts, joined.
        text: String,
    },
    AgentMessage {
        id: String,
        text: String,
        /// `commentary` or `final_answer`, as written.
        phase: Option<String>,
    },
    CommandExecution {
        id: String,
        command: String,
        cwd: Option<String>,
        status: Option<String>,
        output: Option<String>,
        exit_code: Option<i64>,
    },
    /// A patch: files added, deleted or changed (7b.28).
    FileChange {
        id: String,
        changes: Vec<FileChange>,
        status: Option<String>,
    },
    /// The model's reasoning: its summary parts, which may be empty (7b.28).
    Reasoning { id: String, summary: Vec<String> },
    /// A subagent tool call (7b.28): `spawnAgent`, `wait`, `sendInput`..., naming the child
    /// threads it reaches.
    CollabAgentToolCall {
        id: String,
        /// As the live stream spells it (`spawnAgent`); the rollout's `spawn_agent` is read so.
        tool: String,
        status: Option<String>,
        receiver_thread_ids: Vec<String>,
        prompt: Option<String>,
        model: Option<String>,
        /// Each child thread's state as the call left it, with the nickname Codex gave it.
        agents: Vec<CollabAgent>,
    },
    /// A call on a tool the client named on `thread/start`'s `dynamicTools` (7b.30, probe c13):
    /// Hive's own, under the tool server's name as its namespace. Since 7b.36 also a call on an MCP
    /// server's tool (the stream's `mcpToolCall`, a rollout's `McpToolCall`; 0.169.0, c19), the
    /// server's name as its namespace: the same thing to show.
    DynamicToolCall {
        id: String,
        namespace: Option<String>,
        tool: String,
        arguments: Value,
        status: Option<String>,
        /// The answer's text items, in order; an image item reads as `(an image)`.
        output: Vec<String>,
        /// `false` when the answer said the call failed; `None` before it was answered.
        success: Option<bool>,
    },
    /// An image Codex's built-in `image_gen` made (Codex 0.169.0, probe c18; a ChatGPT plan
    /// that offers it). The stream's `imageGeneration` item, a rollout's `Extension` item of kind
    /// `image_gen.generation`. The picture itself (`result`, base64, a megabyte or more) is not
    /// kept here: it stays in the line, and in the file Codex saved.
    ImageGeneration {
        id: String,
        status: Option<String>,
        /// The prompt as Codex rewrote it for the image model.
        revised_prompt: Option<String>,
        /// Where Codex saved the image, under its `generated_images` folder.
        saved_path: Option<String>,
        /// Whether the line holds the picture (`result` not empty).
        has_image: bool,
        /// Why no image came, when one did not.
        failure: Option<String>,
    },
    /// A compaction of the thread (0.177.3, probe c21): the stream's `contextCompaction`, a
    /// rollout's `ContextCompaction`, the user's or one Hive asked for (`thread/compact/start`).
    ContextCompaction { id: String },
    /// An image the model looked at through Codex's `view_image` tool: a rollout's `ImageView`,
    /// its `file://` address read as a path (seen in the user's 0.177.3 rollouts, 2026-12-14; no
    /// probe records one, so the stream's name for it is not known and a live one stays `Other`).
    ImageView { id: String, path: String },
    Other {
        kind: String,
        id: Option<String>,
        raw: Value,
    },
}

/// A dynamic tool call's answer items as text (7b.30): the rollout's `content_items`, the live
/// stream's `contentItems`.
fn dynamic_output(items: Option<&Value>) -> Vec<String> {
    items
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|item| match item.get("type").and_then(Value::as_str) {
            Some("inputText") => item
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            Some("inputImage") => "(an image)".to_owned(),
            other => format!("({})", other.unwrap_or("an untyped item")),
        })
        .collect()
}

/// An MCP tool call's item (7b.36, c19) as a [`ThreadItem::DynamicToolCall`]: its result's text
/// items, an image as `(an image)`; failed when its status says so or it carries an error, and
/// not yet answered while it runs.
fn mcp_tool_call(id: String, raw: &Value) -> ThreadItem {
    let s = |key: &str| raw.get(key).and_then(Value::as_str).map(str::to_owned);
    let status = s("status");
    let error = raw.get("error").filter(|e| !e.is_null());
    let mut output: Vec<String> = raw
        .pointer("/result/content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|item| match item.get("type").and_then(Value::as_str) {
            Some("text") => item
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            Some("image") => "(an image)".to_owned(),
            other => format!("({})", other.unwrap_or("an untyped item")),
        })
        .collect();
    if let Some(error) = error {
        output.push(
            error
                .get("message")
                .and_then(Value::as_str)
                .map_or_else(|| error.to_string(), str::to_owned),
        );
    }
    let success = match status.as_deref() {
        _ if error.is_some() => Some(false),
        Some("completed") => Some(true),
        Some("failed") => Some(false),
        _ => None,
    };
    ThreadItem::DynamicToolCall {
        id,
        namespace: s("server"),
        tool: s("tool").unwrap_or_default(),
        arguments: raw.get("arguments").cloned().unwrap_or(Value::Null),
        status,
        output,
        success,
    }
}

/// A child thread a subagent call reached (7b.28).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollabAgent {
    pub thread: String,
    /// `pendingInit`, `running`, `completed`, `errored`, `interrupted`, `shutdown`..., as the
    /// live stream spells it (the rollout's `pending_init` is read so); `None` when not said.
    pub state: Option<String>,
    /// The name Codex gave the agent (`Chandrasekhar`), which the rollout keeps.
    pub nickname: Option<String>,
}

/// The child threads' states of a subagent call: in the live stream `{thread: {status}}`, in a
/// rollout `{thread: "pending_init"}` or `{thread: {"completed": "ok"}}`, each state read in the
/// live stream's spelling.
fn collab_agents(states: Option<&Value>, nicknames: Option<&Value>) -> Vec<CollabAgent> {
    let nickname_of = |thread: &str| {
        nicknames
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|a| a.get("thread_id").and_then(Value::as_str) == Some(thread))
            .and_then(|a| a.get("agent_nickname"))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    states
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(thread, state)| {
            let word = match state {
                Value::String(s) => Some(s.clone()),
                Value::Object(m) => m
                    .get("status")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| m.keys().next().cloned()),
                _ => None,
            };
            CollabAgent {
                thread: thread.clone(),
                state: word.map(|w| camel(&w)),
                nickname: nickname_of(thread),
            }
        })
        .collect()
}

/// One file of a [`ThreadItem::FileChange`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    /// `add`, `delete` or `update`, as written.
    pub kind: String,
    /// The diff, or an added file's whole text.
    pub diff: String,
}

impl ThreadItem {
    pub fn id(&self) -> Option<&str> {
        match self {
            ThreadItem::UserMessage { id, .. }
            | ThreadItem::AgentMessage { id, .. }
            | ThreadItem::CommandExecution { id, .. }
            | ThreadItem::FileChange { id, .. }
            | ThreadItem::Reasoning { id, .. }
            | ThreadItem::CollabAgentToolCall { id, .. }
            | ThreadItem::DynamicToolCall { id, .. }
            | ThreadItem::ImageGeneration { id, .. }
            | ThreadItem::ContextCompaction { id }
            | ThreadItem::ImageView { id, .. } => Some(id),
            ThreadItem::Other { id, .. } => id.as_deref(),
        }
    }

    /// An item as a rollout file keeps it (an `event_msg` `item_completed` line's `item`): the
    /// same item ids as the live stream, but PascalCase types and snake_case fields, a command as
    /// its argument list, a folder as a `file://` address and the changes as a map by path (as
    /// recorded on 0.167.2, `fixtures/codex-0.167.2/rollout`).
    pub fn read_rollout(raw: &Value) -> ThreadItem {
        let s = |key: &str| raw.get(key).and_then(Value::as_str).map(str::to_owned);
        let kind = s("type").unwrap_or_default();
        let id = s("id");
        let other = || ThreadItem::Other {
            kind: kind.clone(),
            id: id.clone(),
            raw: raw.clone(),
        };
        let Some(id_text) = id.clone() else {
            return other();
        };
        let texts = |key: &str| -> Vec<String> {
            raw.get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|p| {
                    p.as_str()
                        .or_else(|| p.get("text").and_then(Value::as_str))
                        .map(str::to_owned)
                })
                .collect()
        };
        match kind.as_str() {
            "ContextCompaction" => ThreadItem::ContextCompaction { id: id_text },
            "ImageView" => match s("path") {
                Some(path) => ThreadItem::ImageView {
                    id: id_text,
                    path: folder_of(&path),
                },
                None => other(),
            },
            "UserMessage" => ThreadItem::UserMessage {
                id: id_text,
                text: texts("content").join("\n"),
            },
            "AgentMessage" => ThreadItem::AgentMessage {
                id: id_text,
                text: texts("content").join(""),
                phase: s("phase"),
            },
            "CommandExecution" => {
                let command = match raw.get("command") {
                    Some(Value::Array(args)) => Some(command_line(args)),
                    Some(Value::String(c)) => Some(c.clone()),
                    _ => None,
                };
                match command {
                    Some(command) => ThreadItem::CommandExecution {
                        id: id_text,
                        command,
                        cwd: s("cwd").map(|c| folder_of(&c)),
                        status: s("status"),
                        output: s("aggregated_output"),
                        exit_code: raw.get("exit_code").and_then(Value::as_i64),
                    },
                    None => other(),
                }
            }
            "FileChange" => match raw.get("changes").and_then(Value::as_object) {
                Some(by_path) => ThreadItem::FileChange {
                    id: id_text,
                    changes: by_path
                        .iter()
                        .map(|(path, change)| {
                            let field = |k: &str| change.get(k).and_then(Value::as_str);
                            FileChange {
                                path: path.clone(),
                                kind: field("type").unwrap_or_default().to_owned(),
                                diff: field("unified_diff")
                                    .or_else(|| field("content"))
                                    .unwrap_or_default()
                                    .to_owned(),
                            }
                        })
                        .collect(),
                    status: s("status"),
                },
                None => other(),
            },
            "Reasoning" => ThreadItem::Reasoning {
                id: id_text,
                summary: texts("summary_text"),
            },
            "CollabAgentToolCall" => match s("tool") {
                Some(tool) => ThreadItem::CollabAgentToolCall {
                    id: id_text,
                    tool: camel(&tool),
                    status: s("status").map(|st| camel(&st)),
                    receiver_thread_ids: texts("receiver_thread_ids"),
                    prompt: s("prompt"),
                    model: s("model"),
                    agents: collab_agents(raw.get("agents_states"), raw.get("receiver_agents")),
                },
                None => other(),
            },
            "DynamicToolCall" => match s("tool") {
                Some(tool) => ThreadItem::DynamicToolCall {
                    id: id_text,
                    namespace: s("namespace"),
                    tool,
                    arguments: raw.get("arguments").cloned().unwrap_or(Value::Null),
                    status: s("status"),
                    output: dynamic_output(raw.get("content_items")),
                    success: raw.get("success").and_then(Value::as_bool),
                },
                None => other(),
            },
            "McpToolCall" if s("tool").is_some() => mcp_tool_call(id_text, raw),
            // The image is an extension's item in a rollout, its fields camelCase as the
            // stream's (0.169.0, c18); another extension stays `Other`.
            "Extension" if s("kind").as_deref() == Some(IMAGE_GEN_KIND) => {
                image_generation(id_text, raw)
            }
            _ => other(),
        }
    }

    fn read(raw: &Value) -> ThreadItem {
        let s = |key: &str| raw.get(key).and_then(Value::as_str).map(str::to_owned);
        let kind = s("type").unwrap_or_default();
        let id = s("id");
        let other = || ThreadItem::Other {
            kind: kind.clone(),
            id: id.clone(),
            raw: raw.clone(),
        };
        let Some(id_text) = id.clone() else {
            return other();
        };
        match kind.as_str() {
            "userMessage" => {
                let text = raw
                    .get("content")
                    .and_then(Value::as_array)
                    .map(|parts| {
                        parts
                            .iter()
                            .filter_map(|p| p.get("text").and_then(Value::as_str))
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                ThreadItem::UserMessage { id: id_text, text }
            }
            "agentMessage" => ThreadItem::AgentMessage {
                id: id_text,
                text: s("text").unwrap_or_default(),
                phase: s("phase"),
            },
            "commandExecution" => match s("command") {
                Some(command) => ThreadItem::CommandExecution {
                    id: id_text,
                    command,
                    cwd: s("cwd"),
                    status: s("status"),
                    output: s("aggregatedOutput"),
                    exit_code: raw.get("exitCode").and_then(Value::as_i64),
                },
                None => other(),
            },
            "fileChange" => match raw.get("changes").and_then(Value::as_array) {
                Some(list) => ThreadItem::FileChange {
                    id: id_text,
                    changes: list
                        .iter()
                        .map(|change| {
                            let field = |k: &str| change.get(k).and_then(Value::as_str);
                            FileChange {
                                path: field("path").unwrap_or_default().to_owned(),
                                kind: change
                                    .pointer("/kind/type")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                                    .to_owned(),
                                diff: field("diff").unwrap_or_default().to_owned(),
                            }
                        })
                        .collect(),
                    status: s("status"),
                },
                None => other(),
            },
            "contextCompaction" => ThreadItem::ContextCompaction { id: id_text },
            "reasoning" => ThreadItem::Reasoning {
                id: id_text,
                summary: raw
                    .get("summary")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|p| p.as_str().map(str::to_owned))
                    .collect(),
            },
            "collabAgentToolCall" => match s("tool") {
                Some(tool) => ThreadItem::CollabAgentToolCall {
                    id: id_text,
                    tool,
                    status: s("status"),
                    receiver_thread_ids: raw
                        .get("receiverThreadIds")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|t| t.as_str().map(str::to_owned))
                        .collect(),
                    prompt: s("prompt"),
                    model: s("model"),
                    agents: collab_agents(raw.get("agentsStates"), None),
                },
                None => other(),
            },
            "dynamicToolCall" => match s("tool") {
                Some(tool) => ThreadItem::DynamicToolCall {
                    id: id_text,
                    namespace: s("namespace"),
                    tool,
                    arguments: raw.get("arguments").cloned().unwrap_or(Value::Null),
                    status: s("status"),
                    output: dynamic_output(raw.get("contentItems")),
                    success: raw.get("success").and_then(Value::as_bool),
                },
                None => other(),
            },
            "imageGeneration" => image_generation(id_text, raw),
            "mcpToolCall" if s("tool").is_some() => mcp_tool_call(id_text, raw),
            _ => other(),
        }
    }
}

/// The rollout `Extension` item kind of a generated image (0.169.0, c18).
pub const IMAGE_GEN_KIND: &str = "image_gen.generation";

/// A generated image's item, from the stream's or the rollout's fields (both camelCase on
/// 0.169.0). A field of another shape reads as missing.
fn image_generation(id: String, raw: &Value) -> ThreadItem {
    let s = |key: &str| raw.get(key).and_then(Value::as_str).map(str::to_owned);
    let failure = match raw.get("failure") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(other) => Some(
            other
                .get("message")
                .or_else(|| other.get("type"))
                .and_then(Value::as_str)
                .map_or_else(|| other.to_string(), str::to_owned),
        ),
    };
    ThreadItem::ImageGeneration {
        id,
        status: s("status"),
        revised_prompt: s("revisedPrompt"),
        saved_path: s("savedPath"),
        // Looked at where it lies: the picture is a megabyte and more (review finding 9).
        has_image: raw
            .get("result")
            .and_then(Value::as_str)
            .is_some_and(|r| !r.is_empty()),
        failure,
    }
}

/// A command's argument list as one line, an argument with a space or a quote in double quotes.
fn command_line(args: &[Value]) -> String {
    args.iter()
        .filter_map(Value::as_str)
        .map(|a| {
            if a.is_empty() || a.contains([' ', '"', '\t']) {
                format!("\"{}\"", a.replace('"', "\\\""))
            } else {
                a.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A folder as Codex's rollout writes it (`file:///E:/p`, `%20` for a space), as a path
/// (`E:/p`); a path stays.
fn folder_of(cwd: &str) -> String {
    let Some(rest) = cwd.strip_prefix("file:///") else {
        return cwd.to_owned();
    };
    let decoded = percent_decoded(rest);
    // A Windows drive (`E:/p`) keeps no leading slash; elsewhere the path is absolute.
    if decoded.as_bytes().get(1) == Some(&b':') {
        decoded
    } else {
        format!("/{decoded}")
    }
}

fn percent_decoded(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(Some(hi)), Some(Some(lo))) = (
                bytes.get(i + 1).map(|b| hex(*b)),
                bytes.get(i + 2).map(|b| hex(*b)),
            )
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `spawn_agent` as `spawnAgent`.
fn camel(snake: &str) -> String {
    let mut out = String::with_capacity(snake.len());
    let mut up = false;
    for c in snake.chars() {
        if c == '_' {
            up = true;
        } else if up {
            out.extend(c.to_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    out
}

pub mod rollout;

/// A request of the server's.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerRequest {
    /// `item/commandExecution/requestApproval`: a command to run, waiting on the user.
    CommandApproval(CommandApproval),
    /// Any other: `item/fileChange/requestApproval`, `item/tool/call`, a question... (7b.28 types
    /// the ones a session's cards need).
    Other { method: String, params: Value },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandApproval {
    pub thread_id: String,
    pub turn_id: String,
    pub item_id: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    /// Why the model asks, in its words, when it said (c04: "May I create c04.txt...").
    #[serde(default)]
    pub reason: Option<String>,
    /// What the user may answer, as the server lists it.
    #[serde(default)]
    pub available_decisions: Vec<Value>,
}

/// Reads one line from the server. Never fails: what does not read is [`Message::Unreadable`] or
/// an `Other`.
pub fn parse(line: &str) -> Message {
    let value: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => {
            return Message::Unreadable {
                line: line.to_owned(),
                why: e.to_string(),
            };
        }
    };
    let method = value
        .get("method")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let id = value.get("id").cloned();
    let params = value.get("params").cloned().unwrap_or(Value::Null);
    match (method, id) {
        (Some(method), Some(id)) => Message::Request {
            id,
            request: server_request(method, params),
        },
        (Some(method), None) => Message::Notification(notification(method, params)),
        (None, Some(id)) if value.get("result").is_some() || value.get("error").is_some() => {
            Message::Response {
                id,
                result: value.get("result").cloned(),
                error: value
                    .get("error")
                    .and_then(|e| serde_json::from_value(e.clone()).ok()),
            }
        }
        _ => Message::Unreadable {
            line: line.to_owned(),
            why: "no method, and no result or error".into(),
        },
    }
}

fn server_request(method: String, params: Value) -> ServerRequest {
    if method == "item/commandExecution/requestApproval"
        && let Ok(approval) = serde_json::from_value(params.clone())
    {
        return ServerRequest::CommandApproval(approval);
    }
    ServerRequest::Other { method, params }
}

fn notification(method: String, params: Value) -> Notification {
    let text = |key: &str| params.get(key).and_then(Value::as_str).map(str::to_owned);
    let typed = match method.as_str() {
        "thread/started" => params
            .get("thread")
            .and_then(|t| serde_json::from_value(t.clone()).ok())
            .map(|thread| Notification::ThreadStarted { thread }),
        "turn/started" | "turn/completed" => text("threadId")
            .zip(
                params
                    .get("turn")
                    .and_then(|t| serde_json::from_value::<Turn>(t.clone()).ok()),
            )
            .map(|(thread_id, turn)| {
                if method == "turn/started" {
                    Notification::TurnStarted { thread_id, turn }
                } else {
                    Notification::TurnCompleted { thread_id, turn }
                }
            }),
        "item/started" | "item/completed" => {
            match (text("threadId"), text("turnId"), params.get("item")) {
                (Some(thread_id), Some(turn_id), Some(item)) if item.is_object() => {
                    let item = ThreadItem::read(item);
                    Some(if method == "item/started" {
                        Notification::ItemStarted {
                            thread_id,
                            turn_id,
                            item,
                        }
                    } else {
                        Notification::ItemCompleted {
                            thread_id,
                            turn_id,
                            item,
                        }
                    })
                }
                _ => None,
            }
        }
        "item/agentMessage/delta" | "item/commandExecution/outputDelta" => {
            match (
                text("threadId"),
                text("turnId"),
                text("itemId"),
                text("delta"),
            ) {
                (Some(thread_id), Some(turn_id), Some(item_id), Some(delta)) => {
                    Some(if method == "item/agentMessage/delta" {
                        Notification::AgentMessageDelta {
                            thread_id,
                            turn_id,
                            item_id,
                            delta,
                        }
                    } else {
                        Notification::CommandOutputDelta {
                            thread_id,
                            turn_id,
                            item_id,
                            delta,
                        }
                    })
                }
                _ => None,
            }
        }
        "thread/tokenUsage/updated" => match (
            text("threadId"),
            text("turnId"),
            params
                .get("tokenUsage")
                .and_then(|u| serde_json::from_value(u.clone()).ok()),
        ) {
            (Some(thread_id), Some(turn_id), Some(usage)) => Some(Notification::TokenUsage {
                thread_id,
                turn_id,
                usage,
            }),
            _ => None,
        },
        "account/rateLimits/updated" => params
            .get("rateLimits")
            .cloned()
            .map(|rate_limits| Notification::RateLimits { rate_limits }),
        _ => {
            return Notification::Other {
                method,
                params,
                params_unread: false,
            };
        }
    };
    typed.unwrap_or(Notification::Other {
        method,
        params,
        params_unread: true,
    })
}

/// One of Codex's three presets, the mode picker's choices for a Codex session (7b.29): how far
/// the sandbox reaches and when Codex asks. Recorded on 0.167.2: Read only in probe c10 (the
/// model could not write the file), Full access in c11 (a command ran with no approval asked),
/// the default in c04.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Preset {
    /// A read-only sandbox; approval asked for anything past it.
    ReadOnly,
    /// A sandbox that writes in the folder; approval asked for anything past it. Hive's setup
    /// since 7b.28.
    #[default]
    Default,
    /// The same sandbox, and Codex never asks: what reaches past it fails (probe c23 on 0.177.3,
    /// the user's request of 2026-12-15).
    Sandboxed,
    /// No sandbox, and Codex never asks.
    FullAccess,
}

impl Preset {
    pub const ALL: [Preset; 4] = [
        Preset::ReadOnly,
        Preset::Default,
        Preset::Sandboxed,
        Preset::FullAccess,
    ];

    /// The name the UI's mode picker and a `Target`'s mode give it.
    pub fn name(self) -> &'static str {
        match self {
            Preset::ReadOnly => "read-only",
            Preset::Default => "workspace-write",
            Preset::Sandboxed => "sandboxed",
            Preset::FullAccess => "full-access",
        }
    }

    /// The preset of that name; `None` for any other, a Claude mode included.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == name)
    }

    /// The preset a rollout's `turn_context` records (`approval_policy`, and `sandbox_policy`'s
    /// `type`, kebab-case there); `None` for a pairing that is none of the three.
    pub fn recorded(approval: &str, sandbox: &str) -> Option<Self> {
        match (approval, sandbox) {
            ("on-request", "read-only") => Some(Preset::ReadOnly),
            ("on-request", "workspace-write") => Some(Preset::Default),
            ("never", "workspace-write") => Some(Preset::Sandboxed),
            ("never", "danger-full-access") => Some(Preset::FullAccess),
            _ => None,
        }
    }

    fn approval(self) -> &'static str {
        match self {
            Preset::ReadOnly | Preset::Default => "on-request",
            Preset::Sandboxed | Preset::FullAccess => "never",
        }
    }

    /// `thread/start`'s and `thread/resume`'s `sandbox`, a mode.
    fn sandbox_mode(self) -> &'static str {
        match self {
            Preset::ReadOnly => "read-only",
            Preset::Default | Preset::Sandboxed => "workspace-write",
            Preset::FullAccess => "danger-full-access",
        }
    }

    /// `turn/start`'s `sandboxPolicy`, a policy.
    fn sandbox_policy(self) -> Value {
        match self {
            Preset::ReadOnly => json!({"type": "readOnly"}),
            Preset::Default | Preset::Sandboxed => json!({"type": "workspaceWrite"}),
            Preset::FullAccess => json!({"type": "dangerFullAccess"}),
        }
    }
}

/// What a Codex session runs its turns on (7b.29): each `turn/start` carries all of it, so a
/// change takes effect from the next turn.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TurnSettings {
    /// A model's id from `model/list`; `None` for Codex's default.
    pub model: Option<String>,
    /// One of the model's reasoning efforts; `None` for the model's default.
    pub effort: Option<String>,
    pub preset: Preset,
}

/// One model of `model/list` (7b.29, probe c09).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexModel {
    /// What `thread/start` and `turn/start` take as `model`.
    pub id: String,
    #[serde(default, deserialize_with = "crate::json::or_default")]
    pub display_name: String,
    #[serde(default, deserialize_with = "crate::json::or_default")]
    pub description: String,
    #[serde(default, deserialize_with = "crate::json::or_default")]
    pub is_default: bool,
    #[serde(default, deserialize_with = "crate::json::or_default")]
    pub hidden: bool,
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub default_reasoning_effort: Option<String>,
    #[serde(default, deserialize_with = "crate::json::or_default")]
    pub supported_reasoning_efforts: Vec<EffortOption>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffortOption {
    pub reasoning_effort: String,
    #[serde(default, deserialize_with = "crate::json::or_default")]
    pub description: String,
}

/// One page of `model/list`'s answer: its models (a hidden one or one that does not read left
/// out, the second counted) and the cursor of the next page, if there is one.
pub fn models_page(result: &Value) -> (Vec<CodexModel>, usize, Option<String>) {
    let mut unread = 0;
    let models = result
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| match serde_json::from_value::<CodexModel>(m.clone()) {
            Ok(model) => Some(model),
            Err(_) => {
                unread += 1;
                None
            }
        })
        .filter(|m| !m.hidden)
        .collect();
    let next = result
        .get("nextCursor")
        .and_then(Value::as_str)
        .filter(|c| !c.is_empty())
        .map(str::to_owned);
    (models, unread, next)
}

/// A line Hive sends the server.
#[derive(Debug, Clone, PartialEq)]
pub enum Outbound {
    Request {
        id: u64,
        method: &'static str,
        params: Value,
    },
    Notification {
        method: &'static str,
    },
    /// Hive's answer to the server's request `id`.
    Answer {
        id: Value,
        result: Value,
    },
    /// Hive's refusal of the server's request `id`, one it does not serve (7b.28).
    Refuse {
        id: Value,
        message: String,
    },
}

impl Outbound {
    /// `initialize`, naming Hive as the client and opting into the experimental API, which
    /// `thread/start`'s `dynamicTools` needs (7b.30, probe c13).
    pub fn initialize(id: u64, version: &str) -> Self {
        Outbound::Request {
            id,
            method: "initialize",
            params: json!({
                "clientInfo": {"name": "hive", "version": version},
                "capabilities": {"experimentalApi": true, "requestAttestation": false},
            }),
        }
    }

    /// The notification that follows `initialize`'s answer.
    pub fn initialized() -> Self {
        Outbound::Notification {
            method: "initialized",
        }
    }

    /// `thread/start` in `cwd`, on the session's model (Codex's default when none) and preset
    /// (7b.29; Hive's standard setup of 7b.28 is [`Preset::Default`]), with Hive's tools as
    /// `dynamicTools` when there are any (7b.30). Codex keeps them with the thread (c13: the
    /// rollout's `session_meta`), so a resume names none.
    pub fn thread_start(id: u64, cwd: &str, settings: &TurnSettings, tools: &[Value]) -> Self {
        let mut params = json!({
            "cwd": cwd,
            "approvalPolicy": settings.preset.approval(),
            "approvalsReviewer": REVIEWER,
            "sandbox": settings.preset.sandbox_mode(),
        });
        if let Some(model) = &settings.model {
            params["model"] = json!(model);
        }
        if !tools.is_empty() {
            params["dynamicTools"] = json!(tools);
        }
        Outbound::Request {
            id,
            method: "thread/start",
            params,
        }
    }

    /// `thread/resume` of `thread` in `cwd`, set up as [`Outbound::thread_start`].
    pub fn thread_resume(id: u64, thread: &str, cwd: &str, settings: &TurnSettings) -> Self {
        let mut params = json!({
            "threadId": thread,
            "cwd": cwd,
            "approvalPolicy": settings.preset.approval(),
            "approvalsReviewer": REVIEWER,
            "sandbox": settings.preset.sandbox_mode(),
        });
        if let Some(model) = &settings.model {
            params["model"] = json!(model);
        }
        Outbound::Request {
            id,
            method: "thread/resume",
            params,
        }
    }

    /// `turn/start` with the user's text, carrying the session's settings as they are now
    /// (7b.29): the preset always, the model and effort when chosen.
    pub fn turn_start(id: u64, thread_id: &str, text: &str, settings: &TurnSettings) -> Self {
        let mut params = json!({
            "threadId": thread_id,
            "input": [{"type": "text", "text": text}],
            "approvalPolicy": settings.preset.approval(),
            "approvalsReviewer": REVIEWER,
            "sandboxPolicy": settings.preset.sandbox_policy(),
        });
        if let Some(model) = &settings.model {
            params["model"] = json!(model);
        }
        if let Some(effort) = &settings.effort {
            params["effort"] = json!(effort);
        }
        Outbound::Request {
            id,
            method: "turn/start",
            params,
        }
    }

    /// `windowsSandbox/readiness`: whether Codex's Windows sandbox is set up (7b.29, c09).
    pub fn sandbox_readiness(id: u64) -> Self {
        Outbound::Request {
            id,
            method: "windowsSandbox/readiness",
            params: json!({}),
        }
    }

    /// `model/list`, one page of the models a session may run on, the hidden left out (7b.29).
    pub fn model_list(id: u64, cursor: Option<&str>) -> Self {
        let mut params = json!({"limit": 100, "includeHidden": false});
        if let Some(cursor) = cursor {
            params["cursor"] = json!(cursor);
        }
        Outbound::Request {
            id,
            method: "model/list",
            params,
        }
    }

    /// `turn/interrupt`: Stop.
    pub fn turn_interrupt(id: u64, thread_id: &str, turn_id: &str) -> Self {
        Outbound::Request {
            id,
            method: "turn/interrupt",
            params: json!({"threadId": thread_id, "turnId": turn_id}),
        }
    }

    /// `turn/steer` (probe c22 on 0.177.3): a message slipped into the running turn `turn_id`.
    /// Codex answers at once and the model reads it at its next step, as a `userMessage` item of
    /// the same turn; with no turn running it answers "no active turn to steer".
    pub fn turn_steer(id: u64, thread_id: &str, turn_id: &str, text: &str) -> Self {
        Outbound::Request {
            id,
            method: "turn/steer",
            params: json!({
                "threadId": thread_id,
                "expectedTurnId": turn_id,
                "input": [{"type": "text", "text": text}],
            }),
        }
    }

    /// `thread/compact/start` (7b.47, t721; probe c21 on 0.177.3): Codex compacts the thread in a
    /// turn of its own, whose `contextCompaction` item is the compaction.
    pub fn thread_compact(id: u64, thread_id: &str) -> Self {
        Outbound::Request {
            id,
            method: "thread/compact/start",
            params: json!({"threadId": thread_id}),
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            Outbound::Request { id, method, params } => {
                json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
            }
            Outbound::Notification { method } => json!({"jsonrpc": "2.0", "method": method}),
            Outbound::Answer { id, result } => {
                json!({"jsonrpc": "2.0", "id": id, "result": result})
            }
            Outbound::Refuse { id, message } => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": message}})
            }
        }
    }

    pub fn to_line(&self) -> String {
        self.to_value().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_line_reads_and_another_does_not() {
        assert_eq!(version_of("codex-cli 0.167.2\n"), Some("0.167.2"));
        assert_eq!(version_of("WARNING: x\ncodex-cli 0.168.0"), Some("0.168.0"));
        assert_eq!(version_of("2.1.322 (Claude Code)"), None);
        assert_eq!(version_of("codex-cli dev-build"), None);
    }

    #[test]
    fn a_line_is_a_response_a_notification_or_a_request_by_its_fields() {
        let response = parse(r#"{"id":2,"result":{"thread":{"id":"t1"}}}"#);
        assert!(
            matches!(response, Message::Response { ref id, result: Some(_), error: None } if *id == json!(2))
        );
        let error = parse(r#"{"id":3,"error":{"code":-32600,"message":"bad"}}"#);
        let Message::Response { error: Some(e), .. } = error else {
            panic!("{error:?}")
        };
        assert_eq!((e.code, e.message.as_str()), (-32600, "bad"));
        let request = parse(
            r#"{"method":"item/commandExecution/requestApproval","id":0,"params":{"threadId":"t","turnId":"u","itemId":"exec-1","command":"echo hive","availableDecisions":["accept","cancel"]}}"#,
        );
        let Message::Request {
            id,
            request: ServerRequest::CommandApproval(a),
        } = request
        else {
            panic!("{request:?}")
        };
        assert_eq!(
            (id, a.item_id.as_str(), a.command.as_deref()),
            (json!(0), "exec-1", Some("echo hive"))
        );
        assert_eq!(a.available_decisions.len(), 2);
        assert!(matches!(parse("not json"), Message::Unreadable { .. }));
        assert!(matches!(
            parse(r#"{"jsonrpc":"2.0"}"#),
            Message::Unreadable { .. }
        ));
    }

    #[test]
    fn items_read_as_recorded_on_0_167_2_and_an_unknown_one_is_kept() {
        let Message::Notification(Notification::ItemCompleted { item, turn_id, .. }) = parse(
            r#"{"method":"item/completed","params":{"item":{"type":"commandExecution","id":"exec-1","command":"pwsh -Command 'echo hive'","cwd":"E:\\p","status":"completed","aggregatedOutput":"hive\r\n","exitCode":0},"threadId":"t","turnId":"u"}}"#,
        ) else {
            panic!("an item")
        };
        assert_eq!(turn_id, "u");
        assert_eq!(
            item,
            ThreadItem::CommandExecution {
                id: "exec-1".into(),
                command: "pwsh -Command 'echo hive'".into(),
                cwd: Some("E:\\p".into()),
                status: Some("completed".into()),
                output: Some("hive\r\n".into()),
                exit_code: Some(0),
            }
        );
        let Message::Notification(Notification::ItemStarted { item, .. }) = parse(
            r#"{"method":"item/started","params":{"item":{"type":"userMessage","id":"m1","content":[{"type":"text","text":"Reply"},{"type":"image","url":"x"}]},"threadId":"t","turnId":"u"}}"#,
        ) else {
            panic!("an item")
        };
        assert_eq!(
            item,
            ThreadItem::UserMessage {
                id: "m1".into(),
                text: "Reply".into()
            }
        );
        let Message::Notification(Notification::ItemCompleted { item, .. }) = parse(
            r#"{"method":"item/completed","params":{"item":{"type":"webSearch","id":"w1","query":"x"},"threadId":"t","turnId":"u"}}"#,
        ) else {
            panic!("an item")
        };
        assert!(matches!(item, ThreadItem::Other { ref kind, .. } if kind == "webSearch"));
        assert_eq!(item.id(), Some("w1"));
    }

    /// 7b.28: the live shapes of a file change, a reasoning item and a subagent call, as
    /// recorded in c05 and c07.
    #[test]
    fn a_file_change_reasoning_and_a_subagent_call_read_live() {
        let item = |line: &str| match parse(line) {
            Message::Notification(Notification::ItemCompleted { item, .. }) => item,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            item(
                r#"{"method":"item/completed","params":{"threadId":"t","turnId":"u","item":{"type":"fileChange","id":"exec-1","changes":[{"path":"E:\\p\\c05.txt","kind":{"type":"add"},"diff":"hive\n"}],"status":"completed"}}}"#
            ),
            ThreadItem::FileChange {
                id: "exec-1".into(),
                changes: vec![FileChange {
                    path: "E:\\p\\c05.txt".into(),
                    kind: "add".into(),
                    diff: "hive\n".into()
                }],
                status: Some("completed".into()),
            }
        );
        assert_eq!(
            item(
                r#"{"method":"item/completed","params":{"threadId":"t","turnId":"u","item":{"type":"reasoning","id":"rs_1","summary":["Thinking"],"content":[]}}}"#
            ),
            ThreadItem::Reasoning {
                id: "rs_1".into(),
                summary: vec!["Thinking".into()]
            }
        );
        assert_eq!(
            item(
                r#"{"method":"item/completed","params":{"threadId":"t","turnId":"u","item":{"type":"collabAgentToolCall","id":"exec-2","tool":"spawnAgent","status":"completed","senderThreadId":"t","receiverThreadIds":["c1"],"prompt":"Reply ok","model":"gpt-5.6-luna","agentsStates":{}}}}"#
            ),
            ThreadItem::CollabAgentToolCall {
                id: "exec-2".into(),
                tool: "spawnAgent".into(),
                status: Some("completed".into()),
                receiver_thread_ids: vec!["c1".into()],
                prompt: Some("Reply ok".into()),
                model: Some("gpt-5.6-luna".into()),
                agents: Vec::new(),
            }
        );
    }

    #[test]
    fn a_rollout_folder_reads_as_a_path() {
        assert_eq!(folder_of("file:///E:/My%20Project"), "E:/My Project");
        assert_eq!(folder_of("file:///home/me/p"), "/home/me/p");
        assert_eq!(folder_of("E:\\p"), "E:\\p");
        assert_eq!(
            folder_of("file:///E:/100%"),
            "E:/100%",
            "a bare percent stays"
        );
        assert_eq!(camel("spawn_agent"), "spawnAgent");
        assert_eq!(camel("completed"), "completed");
    }

    #[test]
    fn a_turn_its_deltas_and_its_tokens_read_and_a_changed_shape_is_kept_and_flagged() {
        let Message::Notification(Notification::TurnCompleted { thread_id, turn }) = parse(
            r#"{"method":"turn/completed","params":{"threadId":"t","turn":{"id":"u","status":"completed","error":null,"durationMs":3902}}}"#,
        ) else {
            panic!("a turn")
        };
        assert_eq!(
            (thread_id.as_str(), turn.status.as_deref(), turn.duration_ms),
            ("t", Some("completed"), Some(3902))
        );
        let Message::Notification(Notification::AgentMessageDelta { delta, .. }) = parse(
            r#"{"method":"item/agentMessage/delta","params":{"threadId":"t","turnId":"u","itemId":"m","delta":"ok"}}"#,
        ) else {
            panic!("a delta")
        };
        assert_eq!(delta, "ok");
        let Message::Notification(Notification::TokenUsage { usage, .. }) = parse(
            r#"{"method":"thread/tokenUsage/updated","params":{"threadId":"t","turnId":"u","tokenUsage":{"total":{"totalTokens":11886,"inputTokens":11881},"last":{},"modelContextWindow":258400}}}"#,
        ) else {
            panic!("tokens")
        };
        assert_eq!(
            (usage.total.input_tokens, usage.model_context_window),
            (11881, Some(258400))
        );
        let changed = parse(r#"{"method":"turn/completed","params":{"threadId":"t","turn":"u"}}"#);
        assert!(
            matches!(
                changed,
                Message::Notification(Notification::Other {
                    params_unread: true,
                    ..
                })
            ),
            "{changed:?}"
        );
        let new = parse(r#"{"method":"thread/compacted","params":{"threadId":"t"}}"#);
        assert!(matches!(
            new,
            Message::Notification(Notification::Other {
                params_unread: false,
                ..
            })
        ));
    }

    #[test]
    fn what_hive_sends_is_json_rpc() {
        assert_eq!(
            Outbound::initialize(1, "0.11.0").to_value(),
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"clientInfo": {"name": "hive", "version": "0.11.0"}, "capabilities": {"experimentalApi": true, "requestAttestation": false}}})
        );
        assert_eq!(
            Outbound::initialized().to_line(),
            r#"{"jsonrpc":"2.0","method":"initialized"}"#
        );
        // turn/start's params: each_turn_carries_the_preset_and_what_was_chosen (7b.29).
        assert_eq!(
            Outbound::Answer {
                id: json!(0),
                result: json!({"decision": "accept"})
            }
            .to_value(),
            json!({"jsonrpc": "2.0", "id": 0, "result": {"decision": "accept"}})
        );
    }

    #[test]
    fn a_preset_goes_by_its_name_and_reads_back_from_a_rollout() {
        for preset in Preset::ALL {
            assert_eq!(Preset::named(preset.name()), Some(preset));
            assert_eq!(
                Preset::recorded(preset.approval(), preset.sandbox_mode()),
                Some(preset)
            );
        }
        // A Claude mode is no preset, nor a pairing Hive never runs.
        assert_eq!(Preset::named("default"), None);
        assert_eq!(Preset::named("acceptEdits"), None);
        assert_eq!(Preset::recorded("untrusted", "read-only"), None);
        assert_eq!(
            Preset::recorded("never", "workspace-write"),
            Some(Preset::Sandboxed),
            "c23"
        );
        assert_eq!(Preset::named("sandboxed"), Some(Preset::Sandboxed));
        assert_eq!(Preset::default(), Preset::Default);
    }

    #[test]
    fn each_turn_carries_the_preset_and_what_was_chosen() {
        let plain = Outbound::turn_start(3, "t", "hi", &TurnSettings::default()).to_value();
        assert_eq!(
            plain["params"],
            json!({"threadId": "t", "input": [{"type": "text", "text": "hi"}],
                "approvalPolicy": "on-request", "approvalsReviewer": "user",
                "sandboxPolicy": {"type": "workspaceWrite"}})
        );
        // As probe c10 sent them, and c11's Full access.
        let read_only = TurnSettings {
            model: Some("gpt-5.6-luna".into()),
            effort: Some("low".into()),
            preset: Preset::ReadOnly,
        };
        let params = Outbound::turn_start(3, "t", "hi", &read_only).to_value()["params"].clone();
        assert_eq!(params["model"], "gpt-5.6-luna");
        assert_eq!(params["effort"], "low");
        assert_eq!(params["approvalPolicy"], "on-request");
        assert_eq!(params["sandboxPolicy"], json!({"type": "readOnly"}));
        let full = TurnSettings {
            preset: Preset::FullAccess,
            ..TurnSettings::default()
        };
        let params = Outbound::turn_start(3, "t", "hi", &full).to_value()["params"].clone();
        assert_eq!(params["approvalPolicy"], "never");
        assert_eq!(params["sandboxPolicy"], json!({"type": "dangerFullAccess"}));
        assert!(params.get("model").is_none() && params.get("effort").is_none());
        // As probe c23 sent it: the default's sandbox, with nothing asked.
        let sandboxed = TurnSettings {
            preset: Preset::Sandboxed,
            ..TurnSettings::default()
        };
        let params = Outbound::turn_start(3, "t", "hi", &sandboxed).to_value()["params"].clone();
        assert_eq!(params["approvalPolicy"], "never");
        assert_eq!(params["sandboxPolicy"], json!({"type": "workspaceWrite"}));
    }

    /// 7b.30: Hive's tools go on `thread/start` as `dynamicTools`, as c13 recorded them taken;
    /// none named leaves the field out, as before.
    #[test]
    fn a_thread_starts_with_hives_tools_when_it_has_some() {
        let tools = [
            json!({"type": "namespace", "name": "hive-preview", "description": "d",
            "tools": [{"type": "function", "name": "list_tabs", "description": "l",
                "inputSchema": {"type": "object"}}]}),
        ];
        let start = Outbound::thread_start(2, "C:/p", &TurnSettings::default(), &tools).to_value();
        assert_eq!(start["params"]["dynamicTools"], json!(tools));
        let bare = Outbound::thread_start(2, "C:/p", &TurnSettings::default(), &[]).to_value();
        assert!(bare["params"].get("dynamicTools").is_none());
    }

    #[test]
    fn a_thread_starts_and_resumes_on_the_model_and_preset() {
        let start = Outbound::thread_start(2, "C:/p", &TurnSettings::default(), &[]).to_value();
        // Hive's setup of 7b.28 for the default preset, unchanged.
        assert_eq!(
            start["params"],
            json!({"cwd": "C:/p", "approvalPolicy": "on-request", "approvalsReviewer": "user",
                "sandbox": "workspace-write"})
        );
        let settings = TurnSettings {
            model: Some("gpt-6-luna".into()),
            effort: Some("high".into()),
            preset: Preset::ReadOnly,
        };
        let resume = Outbound::thread_resume(2, "t", "C:/p", &settings).to_value();
        assert_eq!(
            resume["params"],
            json!({"threadId": "t", "cwd": "C:/p", "approvalPolicy": "on-request",
                "approvalsReviewer": "user", "sandbox": "read-only", "model": "gpt-6-luna"})
        );
    }

    /// Codex 0.180.0 sends a workspace-write session's approvals to a reviewer of its own when no
    /// one is named, so no card would come: every request that sets who is asked names the user.
    #[test]
    fn the_user_reviews_what_codex_asks() {
        for preset in [
            Preset::Default,
            Preset::ReadOnly,
            Preset::Sandboxed,
            Preset::FullAccess,
        ] {
            let settings = TurnSettings {
                preset,
                ..TurnSettings::default()
            };
            for request in [
                Outbound::thread_start(1, "C:/p", &settings, &[]),
                Outbound::thread_resume(1, "t", "C:/p", &settings),
                Outbound::turn_start(1, "t", "hi", &settings),
            ] {
                let sent = request.to_value();
                assert_eq!(sent["params"]["approvalsReviewer"], "user", "{sent}");
            }
        }
    }

    #[test]
    fn a_model_page_leaves_out_the_hidden_and_counts_what_does_not_read() {
        let result = json!({"data": [
            {"id": "a", "displayName": "A", "isDefault": true, "defaultReasoningEffort": "low",
             "supportedReasoningEfforts": [{"reasoningEffort": "low", "description": "d"}]},
            {"id": "h", "hidden": true},
            {"displayName": "no id"},
            // A field of another shape reads as absent, never as a lost model.
            {"id": "b", "supportedReasoningEfforts": "all", "isDefault": "yes"}
        ], "nextCursor": "p2"});
        let (models, unread, next) = models_page(&result);
        let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(unread, 1);
        assert_eq!(next.as_deref(), Some("p2"));
        assert!(models[0].is_default && !models[1].is_default);
        assert!(models[1].supported_reasoning_efforts.is_empty());
        assert_eq!(models_page(&json!({"data": [], "nextCursor": ""})).2, None);
        assert_eq!(models_page(&json!({})).0, Vec::new());
        assert_eq!(
            Outbound::model_list(4, Some("p2")).to_value()["params"],
            json!({"limit": 100, "includeHidden": false, "cursor": "p2"})
        );
    }
}
