//! Google's Antigravity CLI as Hive drives it (Phase 7b.38, plan-antigravity; the spec's
//! amendment of 2026-11-27): `agy acp --disable-telemetry` speaks the Agent Client Protocol,
//! JSON-RPC 2.0 over stdio, one message a line. Hive is a plain ACP client, as Zed is: it sends
//! requests (`initialize`, `session/new`, `session/load`, `session/prompt`,
//! `session/set_config_option`) and one notification (`session/cancel`); the agent answers each
//! request (`session/prompt` only as its turn ends), streams `session/update` notifications as a
//! turn goes, and asks one request of its own Hive answers, `session/request_permission`.
//!
//! What is typed is what Hive's sessions need, read as recorded on 1.5.18 (`fixtures/agy-1.5.18`);
//! everything else reads as [`Update::Other`], [`Notification::Other`] or
//! [`AgentRequest::Other`], and a known kind whose fields do not read is kept whole and flagged,
//! so a parser never fails on a line the CLI added or changed. Hive adds no system prompt, tools
//! or history of its own (`_meta.antigravity.systemPrompt` is never sent).

use serde::Deserialize;
use serde_json::{Value, json};

/// The Antigravity CLI versions Hive is tested against: a fixtures folder for each.
pub const TESTED: &[&str] = &[
    "1.5.18", "1.5.21", "1.5.23", "1.5.24", "1.5.30", "1.6.1", "1.6.2", "1.6.7",
];

/// The arguments every `agy` Hive starts runs with: the ACP server, telemetry off.
pub const ARGS: &[&str] = &["acp", "--disable-telemetry"];

/// The ACP protocol version Hive speaks.
pub const PROTOCOL_VERSION: u64 = 1;

/// A token tying one bridge (`hive-app.exe --mcp-bridge`) to one session: random, given by Hive
/// to each session it serves its tools to.
pub fn bridge_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// One of Hive's tool servers as a stdio MCP server agy starts: Hive's own `program` in bridge
/// mode, reaching the running Hive over `pipe`, its session named by `token`.
pub fn bridge_server(server: &str, program: &str, pipe: &str, token: &str) -> Value {
    json!({
        "name": server,
        "command": program,
        "args": ["--mcp-bridge", pipe, token, server],
        "env": [],
    })
}

/// The version `agy --version` prints on its first line (`1.5.18`), if it reads.
pub fn version_of(output: &str) -> Option<&str> {
    let line = output.lines().next()?.trim();
    let parts: Vec<&str> = line.split('.').collect();
    (parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())))
    .then_some(line)
}

/// One line from the agent.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// The answer to one of Hive's requests.
    Response {
        id: Value,
        result: Option<Value>,
        error: Option<RpcError>,
    },
    Notification(Notification),
    /// A request of the agent's, which Hive answers under its `id` (a string on 1.5.18).
    Request {
        id: Value,
        request: AgentRequest,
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

#[derive(Debug, Clone, PartialEq)]
pub enum Notification {
    /// `session/update`: one change to a session as its turn goes, or as a load replays it.
    Update { session_id: String, update: Update },
    /// A notification Hive does not type, kept whole.
    Other { method: String, params: Value },
}

/// What a `session/update` says.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// A piece of the agent's reply.
    AgentMessage(Content),
    /// A piece of the agent's thinking.
    AgentThought(Content),
    /// A piece of the user's prompt, as `session/load` replays a session.
    UserMessage(Content),
    /// A tool call begins (`tool_call`) or changes (`tool_call_update`): both carry the call's
    /// fields as they now stand.
    ToolCall { begins: bool, call: Box<ToolCall> },
    /// The session's commands (its slash commands), each a name and a description.
    Commands(Vec<Command>),
    /// The session's mode changed.
    Mode(String),
    /// The session's config options as they now stand (model, thinking level, mode).
    ConfigOptions(Vec<ConfigOption>),
    /// The context used, in tokens, against the window's size.
    Usage { used: u64, size: u64 },
    /// The session's title, as the agent named it.
    Title(String),
    /// An update kind Hive does not type, or a known one whose fields did not read, kept whole.
    Other {
        kind: Option<String>,
        raw: Value,
        unread: bool,
    },
}

/// A content block: text, an image, or another kind kept whole.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Text(String),
    Image { mime_type: String, data: String },
    Other(Value),
}

impl Content {
    fn read(v: &Value) -> Self {
        match v["type"].as_str() {
            Some("text") => match v["text"].as_str() {
                Some(t) => Self::Text(t.to_owned()),
                None => Self::Other(v.clone()),
            },
            Some("image") => match (v["mimeType"].as_str(), v["data"].as_str()) {
                (Some(m), Some(d)) => Self::Image {
                    mime_type: m.to_owned(),
                    data: d.to_owned(),
                },
                _ => Self::Other(v.clone()),
            },
            _ => Self::Other(v.clone()),
        }
    }

    /// The block's text, if it is text.
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(t) => Some(t),
            _ => None,
        }
    }
}

/// A tool call as it now stands. `kind` is ACP's (`execute`, `edit`, `read`...); `name` and
/// `args` are agy's own tool (`run_command`, `{"CommandLine": ...}`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ToolCall {
    pub id: String,
    pub title: Option<String>,
    pub kind: Option<String>,
    /// `pending`, `in_progress`, `completed` or `failed`.
    pub status: Option<String>,
    pub name: Option<String>,
    pub raw_input: Option<Value>,
    pub raw_output: Option<Value>,
    /// The call's output, its text blocks joined.
    pub output: Option<String>,
}

impl ToolCall {
    fn read(v: &Value) -> Option<Self> {
        let id = v["toolCallId"].as_str()?.to_owned();
        let s = |k: &str| v[k].as_str().map(str::to_owned);
        let some = |k: &str| v.get(k).filter(|x| !x.is_null()).cloned();
        let texts: Vec<String> = v["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| match c["type"].as_str() {
                Some("content") => Content::read(&c["content"]).text().map(str::to_owned),
                _ => None,
            })
            .collect();
        Some(Self {
            id,
            title: s("title"),
            kind: s("kind"),
            status: s("status"),
            name: s("name"),
            raw_input: some("rawInput"),
            raw_output: some("rawOutput"),
            output: (!texts.is_empty()).then(|| texts.concat()),
        })
    }

    /// Whether the call has ended, done or failed.
    pub fn ended(&self) -> bool {
        matches!(self.status.as_deref(), Some("completed" | "failed"))
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Command {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

/// One of a session's config options: an id (`model`, `thought_level`, `mode`), its category, its
/// value and the values it may take.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigOption {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub current_value: Option<String>,
    #[serde(default)]
    pub options: Vec<OptionValue>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct OptionValue {
    pub value: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// A request of the agent's.
#[derive(Debug, Clone, PartialEq)]
pub enum AgentRequest {
    /// `session/request_permission`: a tool call waits on the user's choice of one of `options`.
    Permission {
        session_id: String,
        call: Box<ToolCall>,
        options: Vec<PermissionOption>,
    },
    /// A request Hive does not type (Hive offers no file system or terminal to the agent), kept
    /// whole; Hive answers it with an error.
    Other { method: String, params: Value },
}

/// A permission choice: its id, its label, and its kind (`allow_once`, `allow_always`,
/// `reject_once`, `reject_always`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionOption {
    pub option_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: String,
}

/// Reads one line from the agent. Never fails: what does not read is [`Message::Unreadable`] or an
/// `Other`.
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
    let method = value.get("method").and_then(Value::as_str);
    let id = value.get("id").filter(|i| !i.is_null()).cloned();
    match (method, id) {
        (Some(method), Some(id)) => Message::Request {
            id,
            request: request(method, &value["params"]),
        },
        (Some(method), None) => Message::Notification(notification(method, &value["params"])),
        (None, Some(id)) => Message::Response {
            id,
            result: value.get("result").cloned(),
            error: value
                .get("error")
                .and_then(|e| RpcError::deserialize(e).ok()),
        },
        (None, None) => Message::Unreadable {
            line: line.to_owned(),
            why: "no method and no id".into(),
        },
    }
}

fn request(method: &str, params: &Value) -> AgentRequest {
    let other = || AgentRequest::Other {
        method: method.to_owned(),
        params: params.clone(),
    };
    if method != "session/request_permission" {
        return other();
    }
    let (Some(session_id), Some(call), Ok(options)) = (
        params["sessionId"].as_str(),
        ToolCall::read(&params["toolCall"]),
        Vec::<PermissionOption>::deserialize(&params["options"]),
    ) else {
        return other();
    };
    AgentRequest::Permission {
        session_id: session_id.to_owned(),
        call: Box::new(call),
        options,
    }
}

fn notification(method: &str, params: &Value) -> Notification {
    match (method, params["sessionId"].as_str()) {
        ("session/update", Some(session_id)) => Notification::Update {
            session_id: session_id.to_owned(),
            update: update(&params["update"]),
        },
        _ => Notification::Other {
            method: method.to_owned(),
            params: params.clone(),
        },
    }
}

fn update(u: &Value) -> Update {
    let kind = u["sessionUpdate"].as_str();
    let read = match kind {
        Some("agent_message_chunk") => Some(Update::AgentMessage(Content::read(&u["content"]))),
        Some("agent_thought_chunk") => Some(Update::AgentThought(Content::read(&u["content"]))),
        Some("user_message_chunk") => Some(Update::UserMessage(Content::read(&u["content"]))),
        Some("tool_call") => ToolCall::read(u).map(|call| Update::ToolCall {
            begins: true,
            call: Box::new(call),
        }),
        Some("tool_call_update") => ToolCall::read(u).map(|call| Update::ToolCall {
            begins: false,
            call: Box::new(call),
        }),
        Some("available_commands_update") => Vec::<Command>::deserialize(&u["availableCommands"])
            .ok()
            .map(Update::Commands),
        Some("current_mode_update") => u["currentModeId"]
            .as_str()
            .map(|m| Update::Mode(m.to_owned())),
        Some("config_option_update") => Vec::<ConfigOption>::deserialize(&u["configOptions"])
            .ok()
            .map(Update::ConfigOptions),
        Some("usage_update") => match (u["used"].as_u64(), u["size"].as_u64()) {
            (Some(used), Some(size)) => Some(Update::Usage { used, size }),
            _ => None,
        },
        Some("session_info_update") => u["title"].as_str().map(|t| Update::Title(t.to_owned())),
        _ => {
            return Update::Other {
                kind: kind.map(str::to_owned),
                raw: u.clone(),
                unread: false,
            };
        }
    };
    read.unwrap_or_else(|| Update::Other {
        kind: kind.map(str::to_owned),
        raw: u.clone(),
        unread: true,
    })
}

impl Message {
    /// Whether every part of the message is a typed kind that read: a fixture test holds every
    /// recorded line to it.
    pub fn is_fully_known(&self) -> bool {
        match self {
            Self::Unreadable { .. } => false,
            Self::Response { .. } => true,
            Self::Notification(Notification::Other { .. }) => false,
            Self::Notification(Notification::Update { update, .. }) => {
                !matches!(update, Update::Other { .. })
            }
            Self::Request { request, .. } => !matches!(request, AgentRequest::Other { .. }),
        }
    }
}

/// What `session/new` (and, for its options, `session/load`) answers: the session's id and its
/// config options as they start.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SessionSetup {
    pub session_id: Option<String>,
    pub config_options: Vec<ConfigOption>,
    /// The plan the account is on (`_meta.antigravity.tier.name`, as "Google AI Pro").
    pub tier: Option<String>,
}

impl SessionSetup {
    pub fn read(result: &Value) -> Self {
        Self {
            session_id: result["sessionId"].as_str().map(str::to_owned),
            config_options: Vec::<ConfigOption>::deserialize(&result["configOptions"])
                .unwrap_or_default(),
            tier: result["_meta"]["antigravity"]["tier"]["name"]
                .as_str()
                .map(str::to_owned),
        }
    }
}

/// How a turn ended: `session/prompt`'s answer.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TurnEnd {
    /// `end_turn`, `cancelled`, `max_tokens`, `max_turn_requests` or `refusal`.
    pub stop_reason: Option<String>,
    pub usage: Option<Usage>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cached_read_tokens: u64,
    #[serde(default)]
    pub cached_write_tokens: u64,
    #[serde(default)]
    pub thought_tokens: u64,
    #[serde(default)]
    pub total_tokens: u64,
}

impl TurnEnd {
    pub fn read(result: &Value) -> Self {
        Self {
            stop_reason: result["stopReason"].as_str().map(str::to_owned),
            usage: result.get("usage").and_then(|u| Usage::deserialize(u).ok()),
        }
    }

    pub fn cancelled(&self) -> bool {
        self.stop_reason.as_deref() == Some("cancelled")
    }
}

/// A prompt block Hive sends: text, or an image.
#[derive(Debug, Clone, PartialEq)]
pub enum PromptBlock {
    Text(String),
    Image { mime_type: String, data: String },
}

impl PromptBlock {
    fn to_value(&self) -> Value {
        match self {
            Self::Text(t) => json!({"type": "text", "text": t}),
            Self::Image { mime_type, data } => {
                json!({"type": "image", "mimeType": mime_type, "data": data})
            }
        }
    }
}

/// A message Hive writes to the agent.
#[derive(Debug, Clone, PartialEq)]
pub enum Outbound {
    Request {
        id: u64,
        method: &'static str,
        params: Value,
    },
    Notification {
        method: &'static str,
        params: Value,
    },
    /// The answer to one of the agent's requests.
    Answer {
        id: Value,
        result: Option<Value>,
        error: Option<(i64, String)>,
    },
}

impl Outbound {
    /// `initialize`: protocol 1, no file system or terminal offered (the agent uses its own).
    pub fn initialize(id: u64, version: &str) -> Self {
        Self::Request {
            id,
            method: "initialize",
            params: json!({
                "protocolVersion": PROTOCOL_VERSION,
                "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false},
                "clientInfo": {"name": "hive", "version": version},
            }),
        }
    }

    /// `session/new` in `cwd`, given `servers`: Hive's own tool servers as stdio MCP servers
    /// (the spec's note of 2026-12-01), or none.
    pub fn session_new(id: u64, cwd: &str, servers: &[Value]) -> Self {
        Self::Request {
            id,
            method: "session/new",
            params: json!({"cwd": cwd, "mcpServers": servers}),
        }
    }

    /// `session/load`: resumes `session` in a new process, given `servers` as a new one is; the
    /// agent replays it as updates.
    pub fn session_load(id: u64, session: &str, cwd: &str, servers: &[Value]) -> Self {
        Self::Request {
            id,
            method: "session/load",
            params: json!({"sessionId": session, "cwd": cwd, "mcpServers": servers}),
        }
    }

    /// `session/fork` (agy 1.5.23+): a new session holding `session`'s conversation, ready for
    /// prompts at once and replaying nothing (probe a13); it answers as `session/new` does.
    pub fn session_fork(id: u64, session: &str, cwd: &str, servers: &[Value]) -> Self {
        Self::Request {
            id,
            method: "session/fork",
            params: json!({"sessionId": session, "cwd": cwd, "mcpServers": servers}),
        }
    }

    pub fn prompt(id: u64, session: &str, blocks: &[PromptBlock]) -> Self {
        Self::Request {
            id,
            method: "session/prompt",
            params: json!({"sessionId": session, "prompt": blocks.iter().map(PromptBlock::to_value).collect::<Vec<_>>()}),
        }
    }

    /// `session/set_config_option`: a model, a thinking level or a mode.
    pub fn set_option(id: u64, session: &str, config: &str, value: &str) -> Self {
        Self::Request {
            id,
            method: "session/set_config_option",
            params: json!({"sessionId": session, "configId": config, "value": value}),
        }
    }

    /// `session/cancel`: Stop. The prompt then answers `cancelled`.
    pub fn cancel(session: &str) -> Self {
        Self::Notification {
            method: "session/cancel",
            params: json!({"sessionId": session}),
        }
    }

    /// The answer to a permission request: the option chosen, or none (the card was dropped).
    pub fn permission(id: Value, option: Option<&str>) -> Self {
        let outcome = match option {
            Some(o) => json!({"outcome": "selected", "optionId": o}),
            None => json!({"outcome": "cancelled"}),
        };
        Self::Answer {
            id,
            result: Some(json!({ "outcome": outcome })),
            error: None,
        }
    }

    /// The answer to a request Hive does not serve.
    pub fn refuse(id: Value, method: &str) -> Self {
        Self::Answer {
            id,
            result: None,
            error: Some((-32601, format!("Hive does not serve {method}"))),
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            Self::Request { id, method, params } => {
                json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
            }
            Self::Notification { method, params } => {
                json!({"jsonrpc": "2.0", "method": method, "params": params})
            }
            Self::Answer { id, result, error } => match error {
                Some((code, message)) => {
                    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
                }
                None => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            },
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
    fn the_version_is_the_first_lines_number() {
        assert_eq!(version_of("1.5.18\n"), Some("1.5.18"));
        assert_eq!(version_of("agy 1.5.18"), None);
        assert_eq!(version_of(""), None);
    }

    #[test]
    fn a_permission_request_reads_its_call_and_options() {
        let line = r#"{"jsonrpc":"2.0","id":"1","method":"session/request_permission","params":{"sessionId":"s","toolCall":{"sessionUpdate":"tool_call","toolCallId":"c1","name":"run_command","status":"pending","kind":"execute","title":"echo hive","rawInput":{"CommandLine":"echo hive"}},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]}}"#;
        let Message::Request { id, request } = parse(line) else {
            panic!()
        };
        assert_eq!(id, json!("1"));
        let AgentRequest::Permission { call, options, .. } = request else {
            panic!()
        };
        assert_eq!(call.title.as_deref(), Some("echo hive"));
        assert_eq!(call.kind.as_deref(), Some("execute"));
        assert_eq!(options[1].kind, "reject_once");
        assert_eq!(
            Outbound::permission(id, Some("allow")).to_value(),
            json!({"jsonrpc": "2.0", "id": "1", "result": {"outcome": {"outcome": "selected", "optionId": "allow"}}})
        );
    }

    #[test]
    fn a_tool_calls_output_is_its_text_blocks() {
        let u = json!({"sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed", "content": [{"type": "content", "content": {"type": "text", "text": "hive\r\n"}}]});
        let Update::ToolCall { begins, call } = update(&u) else {
            panic!()
        };
        assert!(!begins);
        assert!(call.ended());
        assert_eq!(call.output.as_deref(), Some("hive\r\n"));
    }

    #[test]
    fn unknown_and_misshapen_updates_are_kept_whole() {
        let new = update(&json!({"sessionUpdate": "plan", "entries": []}));
        assert!(matches!(new, Update::Other { unread: false, .. }));
        let bad = update(&json!({"sessionUpdate": "usage_update", "used": "lots"}));
        assert!(matches!(bad, Update::Other { unread: true, .. }));
        assert!(matches!(parse("not json"), Message::Unreadable { .. }));
        assert!(matches!(
            parse(r#"{"jsonrpc":"2.0","id":"2","method":"fs/read_text_file","params":{}}"#),
            Message::Request {
                request: AgentRequest::Other { .. },
                ..
            }
        ));
    }

    #[test]
    fn hive_offers_no_tools_and_no_system_prompt() {
        let new = Outbound::session_new(2, "E:/p", &[]).to_value();
        assert_eq!(new["params"]["mcpServers"], json!([]));
        assert!(new["params"].get("_meta").is_none());
        let init = Outbound::initialize(1, "0.17.1").to_value();
        assert_eq!(init["params"]["clientCapabilities"]["terminal"], false);
        assert!(ARGS.contains(&"--disable-telemetry"));
    }

    #[test]
    fn a_turns_end_reads_its_reason_and_usage() {
        let end = TurnEnd::read(
            &json!({"stopReason": "cancelled", "usage": {"inputTokens": 9575, "outputTokens": 2, "totalTokens": 9577}}),
        );
        assert!(end.cancelled());
        assert_eq!(end.usage.unwrap().total_tokens, 9577);
    }
}
