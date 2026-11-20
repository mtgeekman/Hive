//! The SDK control channel on the CLI's stdin and stdout: Hive's requests and the CLI's
//! replies, the CLI's permission requests and the messages for a tool server Hive serves, and
//! Hive's answers.
//!
//! Correlation is sans-IO: the owner of a child keeps one [`Requests`] for it, sends what
//! [`Requests::send`] returns, and hands every [`ControlResponse`] to [`Requests::resolve`],
//! so its loop never waits on a reply.

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::event::typed;
use crate::outbound::Outbound;

/// A control request Hive sends. The set Phase 0 saw answered on 2.1.296, the effort setting
/// (p30), the context read (p34) and Remote Control (p35) recorded on 2.1.305, and `initialize`
/// naming a tool server (p36) recorded on 2.1.311.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// Starts the session's control channel. `host_servers` names the tool servers Hive serves
    /// itself over this channel (`sdkMcpServers`, probe p36 on 2.1.311): the CLI then asks Hive
    /// for their tools with `mcp_message` requests. None leaves the field out, as Phase 0 sent it.
    Initialize {
        host_servers: Vec<String>,
    },
    /// Stop: ends the current turn, killing a running tool.
    Interrupt,
    SetPermissionMode {
        mode: String,
    },
    SetModel {
        model: String,
    },
    /// Sets the running process's effort level through the CLI's flag settings layer
    /// (`apply_flag_settings`): in memory, so no settings file is written; the later of this and
    /// a typed `/effort` wins (probes p30 and p30b, 2.1.305).
    SetEffort {
        level: String,
    },
    GetSettings,
    GetContextUsage,
    McpStatus,
    /// Turns Remote Control on or off for the process (probe p35, 2.1.305): the CLI connects the
    /// session to claude.ai through its bridge, so the user can go on with it from the browser or
    /// the phone, where a message starts a turn this process runs. `name` is what claude.ai lists
    /// it as.
    RemoteControl {
        enabled: bool,
        name: Option<String>,
    },
    /// Withdraws a message sent while a turn runs, before the turn takes it in
    /// (`cancel_async_message`, probe p49, 2.1.322): `message` is the uuid Hive gave it. The reply
    /// says whether it was still waiting.
    CancelQueued {
        message: String,
    },
    /// Send now on a waiting message (an `interrupt` with `send_now`, probe p50, 2.1.322): the
    /// running turn stops, a tool it runs included, and the message is answered at once.
    /// Nothing else queued is cancelled. `message` is the uuid Hive gave it.
    SendNow {
        message: String,
    },
}

impl Request {
    /// `initialize` with no tool server of Hive's.
    pub fn initialize() -> Self {
        Self::Initialize {
            host_servers: Vec::new(),
        }
    }

    pub fn subtype(&self) -> &'static str {
        match self {
            Self::Initialize { .. } => "initialize",
            Self::Interrupt => "interrupt",
            Self::SetPermissionMode { .. } => "set_permission_mode",
            Self::SetModel { .. } => "set_model",
            Self::SetEffort { .. } => "apply_flag_settings",
            Self::GetSettings => "get_settings",
            Self::GetContextUsage => "get_context_usage",
            Self::McpStatus => "mcp_status",
            Self::RemoteControl { .. } => "remote_control",
            Self::CancelQueued { .. } => "cancel_async_message",
            Self::SendNow { .. } => "interrupt",
        }
    }

    pub(crate) fn body(&self) -> Value {
        match self {
            Self::Initialize { host_servers } if host_servers.is_empty() => {
                json!({"subtype": "initialize", "hooks": null})
            }
            Self::Initialize { host_servers } => json!({
                "subtype": "initialize",
                "hooks": null,
                "sdkMcpServers": host_servers,
            }),
            Self::SetPermissionMode { mode } => {
                json!({"subtype": "set_permission_mode", "mode": mode})
            }
            Self::SetModel { model } => json!({"subtype": "set_model", "model": model}),
            Self::SetEffort { level } => json!({
                "subtype": "apply_flag_settings",
                "settings": {"effortLevel": level},
            }),
            Self::RemoteControl { enabled, name } => {
                let mut body = json!({"subtype": "remote_control", "enabled": enabled});
                if let Some(name) = name {
                    body["name"] = json!(name);
                }
                body
            }
            Self::CancelQueued { message } => {
                json!({"subtype": "cancel_async_message", "message_uuid": message})
            }
            Self::SendNow { message } => {
                json!({"subtype": "interrupt", "send_now": true, "message_uuid": message})
            }
            other => json!({"subtype": other.subtype()}),
        }
    }

    /// Decodes a success reply's payload by what this request's replies look like.
    fn reply(&self, payload: Value) -> Reply {
        #[derive(Deserialize)]
        struct Interrupt {
            #[serde(default)]
            still_queued: Vec<Value>,
        }
        #[derive(Deserialize)]
        struct Mode {
            #[serde(default)]
            mode: Option<String>,
        }
        #[derive(Deserialize)]
        struct Cancelled {
            cancelled: bool,
        }
        #[derive(Deserialize)]
        struct SendNow {
            #[serde(default, deserialize_with = "crate::json::or_none")]
            send_now: Option<String>,
        }
        #[derive(Deserialize)]
        struct Mcp {
            #[serde(default, rename = "mcpServers")]
            servers: Vec<McpServer>,
        }

        let decoded = match self {
            Self::Initialize { .. } => {
                typed(&payload, |i: InitializeInfo| Reply::Initialize(Box::new(i)))
            }
            Self::Interrupt => typed(&payload, |i: Interrupt| Reply::Interrupt {
                still_queued: i.still_queued,
            }),
            Self::SetPermissionMode { .. } => {
                typed(&payload, |m: Mode| Reply::PermissionMode { mode: m.mode })
            }
            Self::SetModel { .. } => Ok(Reply::Model),
            Self::SetEffort { .. } => Ok(Reply::Effort),
            Self::GetSettings => typed(&payload, Reply::Settings),
            Self::GetContextUsage => typed(&payload, Reply::ContextUsage),
            Self::McpStatus => typed(&payload, |m: Mcp| Reply::McpStatus(m.servers)),
            // Turned off, the reply carries nothing.
            Self::RemoteControl { .. } if payload.is_null() => {
                Ok(Reply::RemoteControl(RemoteControl::default()))
            }
            Self::RemoteControl { .. } => typed(&payload, Reply::RemoteControl),
            Self::CancelQueued { .. } => typed(&payload, |c: Cancelled| Reply::CancelQueued {
                cancelled: c.cancelled,
            }),
            Self::SendNow { .. } => typed(&payload, |s: SendNow| Reply::SendNow {
                outcome: s.send_now,
            }),
        };
        decoded.unwrap_or_else(|error| Reply::BadShape {
            error,
            raw: payload,
        })
    }
}

/// A decoded success reply to a [`Request`].
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Initialize(Box<InitializeInfo>),
    /// Turns that were queued behind the interrupted one.
    Interrupt {
        still_queued: Vec<Value>,
    },
    PermissionMode {
        mode: Option<String>,
    },
    Model,
    Effort,
    Settings(Settings),
    ContextUsage(ContextUsage),
    McpStatus(Vec<McpServer>),
    RemoteControl(RemoteControl),
    /// Whether the message was still waiting, and so is withdrawn: false once the turn has taken
    /// it in, or for a message never queued (p49).
    CancelQueued {
        cancelled: bool,
    },
    /// What Send now did, as the CLI says (`send_now`): `stopped` (the turn under way was
    /// stopped, p50), `delivering` (nothing to stop) or `nothing_waiting`; none from a CLI that
    /// does not report it.
    SendNow {
        outcome: Option<String>,
    },
    /// The reply did not have the shape this request's replies had on the tested version.
    BadShape {
        error: String,
        raw: Value,
    },
}

/// What turning Remote Control on returns (probe p35, 2.1.305): the session's link on claude.ai,
/// and the bridge it runs through. Turned off, nothing.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct RemoteControl {
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub session_url: Option<String>,
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub connect_url: Option<String>,
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub environment_id: Option<String>,
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub bridge_epoch: Option<u64>,
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub bridge_session_id: Option<String>,
}

/// What `initialize` returns: what the composer lists and what the session runs as.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct InitializeInfo {
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub commands: Vec<SlashCommand>,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub agents: Vec<AgentInfo>,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub models: Vec<ModelInfo>,
    #[serde(default)]
    pub account: Option<Account>,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub claude_code_version: Option<String>,
    #[serde(default)]
    pub current_permission_mode: Option<String>,
    #[serde(default)]
    pub output_style: Option<String>,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub available_output_styles: Vec<String>,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub capabilities: Vec<String>,
}

/// What `get_settings` returns, typed for what the process runs with now; the settings layers
/// it also lists are not read.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Settings {
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub applied: Applied,
}

/// The values in force, whichever layer set them: `--effort`, the flag settings layer or a
/// typed `/effort` (probe p30, 2.1.305).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Applied {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

/// What `get_context_usage` returns, typed for the right panel's breakdown (Phase 7b.3): the
/// totals, the CLI's own parts, the messages part by kind, the skills listed, and the memory files,
/// MCP tools and agents (Phase 7b.13, whose p42 is the first to record them not empty). The rest
/// (the grid) is not read. Shape from probes p03 (2.1.296 and 2.1.305), p34 (2.1.305) and p42
/// (2.1.311). A list or a group that does not read is empty, and the totals still read.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ContextUsage {
    #[serde(rename = "totalTokens")]
    pub total_tokens: u64,
    #[serde(rename = "maxTokens")]
    pub max_tokens: u64,
    /// Whole percent, as the CLI rounds it.
    #[serde(default)]
    pub percentage: Option<f64>,
    #[serde(default, rename = "autoCompactThreshold")]
    pub auto_compact_threshold: Option<u64>,
    #[serde(default, deserialize_with = "crate::json::or_default")]
    pub categories: Vec<ContextCategory>,
    #[serde(
        default,
        rename = "messageBreakdown",
        deserialize_with = "crate::json::or_default"
    )]
    pub message_breakdown: MessageBreakdown,
    #[serde(default, deserialize_with = "crate::json::or_default")]
    pub skills: ContextSkills,
    #[serde(
        default,
        rename = "memoryFiles",
        deserialize_with = "crate::json::or_default"
    )]
    pub memory_files: Vec<ContextMemoryFile>,
    #[serde(
        default,
        rename = "mcpTools",
        deserialize_with = "crate::json::or_default"
    )]
    pub mcp_tools: Vec<ContextMcpTool>,
    #[serde(default, deserialize_with = "crate::json::or_default")]
    pub agents: Vec<ContextAgent>,
}

/// A memory file in the context, as p42 recorded it: its path as the CLI gives it (relative to the
/// session's folder when inside it) and its tokens.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ContextMemoryFile {
    pub path: String,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub tokens: u64,
    /// `Project`, `User` and the like, as p42 recorded it (item 184).
    #[serde(default, rename = "type", deserialize_with = "crate::json::or_none")]
    pub kind: Option<String>,
}

/// An MCP tool in the context. One not loaded costs no tokens until it is asked for.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ContextMcpTool {
    pub name: String,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub tokens: u64,
    #[serde(default, rename = "isLoaded")]
    pub is_loaded: Option<bool>,
    /// The server it comes from, as p42 recorded it (item 184).
    #[serde(
        default,
        rename = "serverName",
        deserialize_with = "crate::json::or_none"
    )]
    pub server_name: Option<String>,
}

/// A custom agent listed in the context.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ContextAgent {
    #[serde(rename = "agentType")]
    pub agent_type: String,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub tokens: u64,
    /// Where it is defined, `flagSettings` and the like, as p42 recorded it (item 184).
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub source: Option<String>,
}

/// One of the CLI's parts of the context: the system prompt, its tools, skills, messages, the
/// autocompact buffer, the space left.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ContextCategory {
    pub name: String,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub tokens: u64,
    /// `used`, `deferred` (tools loaded only when asked for), `buffer` or `free`, as written.
    #[serde(default)]
    pub kind: Option<String>,
}

/// The messages part by kind of message.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageBreakdown {
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub tool_call_tokens: u64,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub tool_result_tokens: u64,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub attachment_tokens: u64,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub assistant_message_tokens: u64,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub user_message_tokens: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct ContextSkills {
    /// Each skill's frontmatter as the model is given it.
    #[serde(
        default,
        rename = "skillFrontmatter",
        deserialize_with = "crate::json::or_default"
    )]
    pub listed: Vec<ListedSkill>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ListedSkill {
    pub name: String,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub tokens: u64,
    /// `built-in`, `projectSettings` and the like, and the file, as p34 on 2.1.316 recorded them
    /// (item 184); a built-in skill has no path.
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub source: Option<String>,
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SlashCommand {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, rename = "argumentHint")]
    pub argument_hint: Option<String>,
    /// The other names it answers to: `usage` has `cost` and `stats` (probe p39, 2.1.311).
    #[serde(default, deserialize_with = "crate::json::or_default")]
    pub aliases: Vec<String>,
    /// Absent on project and user commands.
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub builtin: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AgentInfo {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ModelInfo {
    /// What `set_model` and `--model` take, e.g. `default` or `haiku`.
    pub value: String,
    #[serde(default, rename = "displayName")]
    pub display_name: Option<String>,
    #[serde(default, rename = "resolvedModel")]
    pub resolved_model: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, rename = "supportsEffort")]
    pub supports_effort: Option<bool>,
    #[serde(
        default,
        rename = "supportedEffortLevels",
        deserialize_with = "crate::json::null_as_default"
    )]
    pub supported_effort_levels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Account {
    /// `none` when the CLI is not logged in.
    #[serde(default, rename = "tokenSource")]
    pub token_source: Option<String>,
    #[serde(default, rename = "apiProvider")]
    pub api_provider: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct McpServer {
    pub name: String,
    /// `pending`, `connected` or `needs-auth`.
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
}

/// The CLI's reply to one of Hive's requests.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlResponse {
    pub request_id: String,
    /// The success payload (null when the reply carries none), or the error.
    pub result: Result<Value, ControlError>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ControlError {
    pub message: String,
    /// For example `invalid_mode`.
    pub code: Option<String>,
}

impl ControlResponse {
    /// `Ok(None)` for a subtype other than `success` or `error`.
    pub(crate) fn from_value(value: &Value) -> Result<Option<Self>, String> {
        let response = value.get("response");
        let field = |name: &str| response.and_then(|r| r.get(name));
        let text = |name: &str| field(name).and_then(Value::as_str).map(str::to_owned);
        let result = match field("subtype").and_then(Value::as_str) {
            Some("success") => Ok(field("response").cloned().unwrap_or(Value::Null)),
            Some("error") => Err(ControlError {
                message: text("error").unwrap_or_default(),
                code: text("error_code"),
            }),
            Some(_) => return Ok(None),
            None => return Err("a control_response needs response.subtype".into()),
        };
        let request_id =
            text("request_id").ok_or("a control_response needs response.request_id")?;
        Ok(Some(Self { request_id, result }))
    }
}

/// A control request from the CLI. Every one needs an answer, or the CLI waits forever.
#[derive(Debug, Clone, PartialEq)]
pub struct CliRequest {
    pub request_id: String,
    pub kind: CliRequestKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CliRequestKind {
    /// May the model use this tool? Answered with a [`PermissionAnswer`]. Boxed: it is the
    /// largest event by far and the rarest.
    CanUseTool(Box<PermissionRequest>),
    /// A JSON-RPC message for a tool server Hive serves over this channel (named in
    /// `initialize`; probe p36, 2.1.311): the MCP handshake, `tools/list`, `tools/call`. Answered
    /// with [`AnswerBody::Mcp`], a notification too: the CLI waits for every answer.
    McpMessage { server: String, message: Value },
    /// An MCP server's question to the user (MCP elicitation, probe p54, 2.1.325): one of the
    /// user's servers asked the CLI, which hands it to Hive. Answered with
    /// [`AnswerBody::Elicitation`]. Boxed, as [`CliRequestKind::CanUseTool`] is.
    Elicitation(Box<ElicitationRequest>),
    /// A subtype Hive does not handle. The driver answers it with an error itself, as the
    /// CLI does for subtypes it does not know.
    Unsupported { subtype: String, raw: Value },
    /// A known subtype whose fields did not fit. The driver answers it with an error itself.
    Malformed {
        subtype: String,
        error: String,
        raw: Value,
    },
}

impl CliRequest {
    /// `None` when the line lacks a request id or subtype, so no answer can be addressed.
    pub(crate) fn from_value(value: &Value) -> Option<Self> {
        let request_id = value.get("request_id")?.as_str()?.to_owned();
        let request = value.get("request")?;
        let subtype = request.get("subtype")?.as_str()?.to_owned();
        let kind = match subtype.as_str() {
            "can_use_tool" => match typed(request, |p| CliRequestKind::CanUseTool(Box::new(p))) {
                Ok(kind) => kind,
                Err(error) => CliRequestKind::Malformed {
                    subtype,
                    error,
                    raw: value.clone(),
                },
            },
            "elicitation" => match typed(request, |e| CliRequestKind::Elicitation(Box::new(e))) {
                Ok(kind) => kind,
                Err(error) => CliRequestKind::Malformed {
                    subtype,
                    error,
                    raw: value.clone(),
                },
            },
            "mcp_message" => match (
                request.get("server_name").and_then(Value::as_str),
                request.get("message").filter(|m| m.is_object()),
            ) {
                (Some(server), Some(message)) => CliRequestKind::McpMessage {
                    server: server.to_owned(),
                    message: message.clone(),
                },
                _ => CliRequestKind::Malformed {
                    subtype,
                    error: "an mcp_message needs a server_name and a message object".to_owned(),
                    raw: value.clone(),
                },
            },
            _ => CliRequestKind::Unsupported {
                subtype,
                raw: value.clone(),
            },
        };
        Some(Self { request_id, kind })
    }

    /// The error answer an unsupported or malformed request gets (the driver sends it
    /// itself); `None` for a request the owner answers.
    pub fn automatic_answer(&self) -> Option<Answer> {
        let message = match &self.kind {
            CliRequestKind::CanUseTool(_)
            | CliRequestKind::McpMessage { .. }
            | CliRequestKind::Elicitation(_) => return None,
            CliRequestKind::Unsupported { subtype, .. } => {
                format!("Unsupported control request subtype: {subtype} (Hive)")
            }
            CliRequestKind::Malformed { subtype, error, .. } => {
                format!("Hive could not read the {subtype} request: {error}")
            }
        };
        Some(Answer {
            request_id: self.request_id.clone(),
            body: AnswerBody::Error(message),
        })
    }

    pub(crate) fn is_known(&self) -> bool {
        matches!(
            self.kind,
            CliRequestKind::CanUseTool(_)
                | CliRequestKind::McpMessage { .. }
                | CliRequestKind::Elicitation(_)
        )
    }
}

/// An `elicitation` request (probe p54, 2.1.325): which server asks, what it says, and the form it
/// wants filled. `mode` was `form` in every recording; MCP also names `url`, which asks the user to
/// open an address, and Hive shows no card for it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ElicitationRequest {
    #[serde(rename = "mcp_server_name")]
    pub server: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub mode: Option<String>,
    /// A JSON Schema object of flat properties (strings, numbers, booleans, choices), as MCP
    /// restricts it; read into fields by the engine.
    #[serde(default)]
    pub requested_schema: Value,
    /// The properties in the order the server listed them.
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub property_order: Vec<String>,
}

/// The user's answer to an elicitation, as MCP's `ElicitResult` has it.
#[derive(Debug, Clone, PartialEq)]
pub enum ElicitAnswer {
    /// The form, filled: an object of the properties' values.
    Accept(serde_json::Map<String, Value>),
    /// The user said no.
    Decline,
    /// The user dismissed it without saying.
    Cancel,
}

impl ElicitAnswer {
    fn body(&self) -> Value {
        match self {
            ElicitAnswer::Accept(content) => json!({"action": "accept", "content": content}),
            ElicitAnswer::Decline => json!({"action": "decline"}),
            ElicitAnswer::Cancel => json!({"action": "cancel"}),
        }
    }
}

/// A `can_use_tool` request: the permission card's contents.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PermissionRequest {
    pub tool_name: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub input: Value,
    /// `addRules`, `addDirectories` and `setMode` entries, sent back as they are. `null` reads
    /// as none (re-review RR3, RV6's sibling).
    #[serde(
        default,
        rename = "permission_suggestions",
        deserialize_with = "crate::json::null_as_default"
    )]
    pub suggestions: Vec<Value>,
    #[serde(default)]
    pub blocked_path: Option<String>,
    /// Ties the card to the assistant's `tool_use` block.
    #[serde(default)]
    pub tool_use_id: Option<String>,
    /// The subagent asking, as its task id; `None` when the session itself asks. A subagent run
    /// in the background can ask after its parent's turn has ended (probe p27, 2.1.305).
    #[serde(default)]
    pub agent_id: Option<String>,
    /// Set on AskUserQuestion's requests: the CLI is asking the user something, not asking for
    /// permission, and asks even in auto mode (probe p29, 2.1.305). `null` reads as false, as
    /// the protocol's other flags do (review RV6).
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub requires_user_interaction: bool,
    /// The tool server the tool is from, for an MCP tool (probe p36, 2.1.311).
    #[serde(default, deserialize_with = "crate::json::or_none")]
    pub mcp_server: Option<McpServerRef>,
}

/// Which tool server an MCP tool's permission request is for: its name, and where it runs
/// (`sdk` for a server its host serves over the control channel).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct McpServerRef {
    pub name: String,
    #[serde(default)]
    pub source: Option<String>,
}

impl PermissionRequest {
    /// Whether the tool is one of the host's own server `server`'s (served over this channel).
    pub fn from_host_server(&self, server: &str) -> bool {
        self.mcp_server
            .as_ref()
            .is_some_and(|s| s.name == server && s.source.as_deref() == Some("sdk"))
    }
}

impl PermissionRequest {
    /// The suggestions "Always allow" sends: the `addRules` ones only. On 2.1.296, sending
    /// the `addDirectories` and `setMode` suggestions too also switched the session to
    /// `acceptEdits`.
    pub fn always_rules(&self) -> Vec<Value> {
        self.suggestions
            .iter()
            .filter(|s| is_rule(s))
            .cloned()
            .collect()
    }

    /// Whether "Always allow" can be offered: the CLI suggested at least one rule.
    pub fn can_allow_always(&self) -> bool {
        self.suggestions.iter().any(is_rule)
    }
}

fn is_rule(suggestion: &Value) -> bool {
    suggestion.get("type").and_then(Value::as_str) == Some("addRules")
}

/// What goes beside one question's answer (`annotations`): the user's note, and the preview of
/// the option chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Annotation {
    pub notes: Option<String>,
    pub preview: Option<String>,
}

/// Hive's answer to a permission request.
#[derive(Debug, Clone, PartialEq)]
pub enum PermissionAnswer {
    Allow {
        updated_input: Value,
    },
    /// Allow, and have the CLI save these rules (it writes the settings file itself).
    AllowAlways {
        updated_input: Value,
        rules: Vec<Value>,
    },
    /// The model is told `message` and replies.
    Deny {
        message: String,
    },
}

impl PermissionAnswer {
    pub fn allow(request: &PermissionRequest) -> Self {
        Self::Allow {
            updated_input: request.input.clone(),
        }
    }

    pub fn allow_always(request: &PermissionRequest) -> Self {
        Self::AllowAlways {
            updated_input: request.input.clone(),
            rules: request.always_rules(),
        }
    }

    pub fn deny(message: impl Into<String>) -> Self {
        Self::Deny {
            message: message.into(),
        }
    }

    /// Answers an AskUserQuestion request: an allow whose input carries the user's answers, and
    /// anything added to them, each keyed by its question's text. A multiSelect answer is its
    /// labels joined with ", ", and any text is taken as an answer (probe p29, 2.1.305); the
    /// preview of an option chosen reaches the model as "selected preview" (p33). `None` when
    /// the request's input is not an object, so has no questions to answer.
    pub fn answers(
        request: &PermissionRequest,
        answers: &BTreeMap<String, String>,
        annotations: &BTreeMap<String, Annotation>,
    ) -> Option<Self> {
        let mut input = request.input.clone();
        let fields = input.as_object_mut()?;
        fields.insert("answers".into(), json!(answers));
        let annotations: Map<String, Value> = annotations
            .iter()
            .map(|(question, annotation)| {
                let mut fields = Map::new();
                if let Some(notes) = &annotation.notes {
                    fields.insert("notes".into(), json!(notes));
                }
                if let Some(preview) = &annotation.preview {
                    fields.insert("preview".into(), json!(preview));
                }
                (question.clone(), Value::Object(fields))
            })
            .collect();
        if !annotations.is_empty() {
            fields.insert("annotations".into(), Value::Object(annotations));
        }
        Some(Self::Allow {
            updated_input: input,
        })
    }

    fn body(&self) -> Value {
        match self {
            Self::Allow { updated_input } => {
                json!({"behavior": "allow", "updatedInput": updated_input})
            }
            Self::AllowAlways {
                updated_input,
                rules,
            } => json!({
                "behavior": "allow",
                "updatedInput": updated_input,
                "updatedPermissions": rules,
            }),
            Self::Deny { message } => json!({"behavior": "deny", "message": message}),
        }
    }
}

/// Hive's reply to a [`CliRequest`].
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub request_id: String,
    pub body: AnswerBody,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AnswerBody {
    Permission(PermissionAnswer),
    /// A host tool server's JSON-RPC reply to an `mcp_message`, sent as `mcp_response`.
    Mcp(Value),
    /// The user's answer to an `elicitation` (7b.35, probe p54).
    Elicitation(ElicitAnswer),
    Error(String),
}

impl Answer {
    pub fn permission(request: &CliRequest, answer: PermissionAnswer) -> Self {
        Self {
            request_id: request.request_id.clone(),
            body: AnswerBody::Permission(answer),
        }
    }

    /// The user's answer to the `elicitation` request `request_id`.
    pub fn elicitation(request_id: &str, answer: ElicitAnswer) -> Self {
        Self {
            request_id: request_id.to_owned(),
            body: AnswerBody::Elicitation(answer),
        }
    }

    /// A host tool server's reply to the `mcp_message` request `request_id`.
    pub fn mcp(request_id: &str, reply: Value) -> Self {
        Self {
            request_id: request_id.to_owned(),
            body: AnswerBody::Mcp(reply),
        }
    }

    pub(crate) fn to_value(&self) -> Value {
        let response = match &self.body {
            AnswerBody::Permission(answer) => json!({
                "subtype": "success",
                "request_id": self.request_id,
                "response": answer.body(),
            }),
            AnswerBody::Mcp(reply) => json!({
                "subtype": "success",
                "request_id": self.request_id,
                "response": {"mcp_response": reply},
            }),
            AnswerBody::Elicitation(answer) => json!({
                "subtype": "success",
                "request_id": self.request_id,
                "response": answer.body(),
            }),
            AnswerBody::Error(message) => json!({
                "subtype": "error",
                "request_id": self.request_id,
                "error": message,
            }),
        };
        json!({"type": "control_response", "response": response})
    }
}

/// The control requests one child has not answered yet.
#[derive(Debug, Default)]
pub struct Requests {
    next: u64,
    pending: HashMap<String, Request>,
}

/// A reply matched to the request it answers.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub request_id: String,
    pub request: Request,
    pub reply: Result<Reply, ControlError>,
}

impl Requests {
    /// Gives `request` the next id (`hive-1`, `hive-2`, ...) and returns the id and the
    /// message to send.
    pub fn send(&mut self, request: Request) -> (String, Outbound) {
        self.next += 1;
        let request_id = format!("hive-{}", self.next);
        self.pending.insert(request_id.clone(), request.clone());
        let message = Outbound::Request {
            request_id: request_id.clone(),
            request,
        };
        (request_id, message)
    }

    /// Matches a reply to its request; `None` when no request with that id is pending.
    pub fn resolve(&mut self, response: ControlResponse) -> Option<Resolved> {
        let request = self.pending.remove(&response.request_id)?;
        let reply = response.result.map(|payload| request.reply(payload));
        Some(Resolved {
            request_id: response.request_id,
            request,
            reply,
        })
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// Where `request_id` comes in the order of what was asked; 0 for an id not made here.
    pub fn order(request_id: &str) -> u64 {
        request_id
            .strip_prefix("hive-")
            .and_then(|n| n.parse().ok())
            .unwrap_or(0)
    }

    /// The request `request_id` names, while it waits for its reply.
    pub fn get(&self, request_id: &str) -> Option<&Request> {
        self.pending.get(request_id)
    }

    /// Stops waiting for the reply to `request_id` (it timed out); a reply that comes later is
    /// then not matched.
    pub fn forget(&mut self, request_id: &str) -> Option<Request> {
        self.pending.remove(request_id)
    }

    /// Takes every pending request, for failing them when the child exits.
    pub fn drain(&mut self) -> Vec<(String, Request)> {
        let mut pending: Vec<_> = self.pending.drain().collect();
        pending.sort_by(|a, b| a.0.cmp(&b.0));
        pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Event, parse};

    #[test]
    fn requests_are_ordered_as_they_were_asked() {
        let mut requests = Requests::default();
        let (first, _) = requests.send(Request::Interrupt);
        for _ in 0..9 {
            requests.send(Request::Interrupt);
        }
        let (eleventh, _) = requests.send(Request::Interrupt);
        assert!(
            Requests::order(&first) < Requests::order(&eleventh),
            "by number, not as text"
        );
        assert_eq!(Requests::order("an id Hive never made"), 0);
    }

    fn permission_request() -> CliRequest {
        let line = json!({
            "type": "control_request", "request_id": "cli-7",
            "request": {
                "subtype": "can_use_tool", "tool_name": "Bash", "display_name": "Bash",
                "input": {"command": "touch x", "description": "Create x"},
                "description": "Create x",
                "permission_suggestions": [
                    {"type": "addRules", "rules": [{"toolName": "Bash", "ruleContent": "touch x"}],
                     "behavior": "allow", "destination": "localSettings"},
                    {"type": "addDirectories", "directories": ["E:\\x"], "destination": "session"},
                    {"type": "setMode", "mode": "acceptEdits", "destination": "session"}
                ],
                "blocked_path": "E:\\x\\x", "tool_use_id": "toolu_1"
            }
        });
        let Event::ControlRequest(request) = parse(&line.to_string()) else {
            panic!()
        };
        request
    }

    #[test]
    fn permission_answers_have_the_recorded_shapes() {
        let request = permission_request();
        let CliRequestKind::CanUseTool(ref permission) = request.kind else {
            panic!("{:?}", request.kind)
        };
        assert_eq!(permission.tool_use_id.as_deref(), Some("toolu_1"));

        let allow = Answer::permission(&request, PermissionAnswer::allow(permission));
        assert_eq!(
            allow.to_value(),
            json!({"type": "control_response", "response": {
                "subtype": "success", "request_id": "cli-7",
                "response": {"behavior": "allow",
                             "updatedInput": {"command": "touch x", "description": "Create x"}}
            }})
        );
        let deny = Answer::permission(&request, PermissionAnswer::deny("No."));
        assert_eq!(
            deny.to_value()["response"]["response"],
            json!({"behavior": "deny", "message": "No."})
        );
    }

    #[test]
    fn answers_carry_a_note_and_the_preview_chosen_as_recorded() {
        let request = permission_request();
        let CliRequestKind::CanUseTool(ref permission) = request.kind else {
            panic!()
        };
        let answers = BTreeMap::from([
            ("Pick a fruit".to_owned(), "Mango".to_owned()),
            ("Pick a layout".to_owned(), "Grid".to_owned()),
        ]);
        let annotations = BTreeMap::from([
            (
                "Pick a fruit".to_owned(),
                Annotation {
                    notes: Some("Neither option; I typed my own.".into()),
                    preview: None,
                },
            ),
            (
                "Pick a layout".to_owned(),
                Annotation {
                    notes: None,
                    preview: Some("# Grid".into()),
                },
            ),
        ]);
        let answer = PermissionAnswer::answers(permission, &answers, &annotations).unwrap();
        // p29's note and p33's preview, as recorded.
        assert_eq!(
            Answer::permission(&request, answer).to_value()["response"]["response"]["updatedInput"]
                ["annotations"],
            json!({"Pick a fruit": {"notes": "Neither option; I typed my own."},
                   "Pick a layout": {"preview": "# Grid"}})
        );
        let bare = PermissionAnswer::answers(permission, &answers, &BTreeMap::new()).unwrap();
        let sent = Answer::permission(&request, bare).to_value();
        assert_eq!(
            sent["response"]["response"]["updatedInput"].get("annotations"),
            None
        );
    }

    #[test]
    fn always_allow_sends_only_the_add_rules_suggestions() {
        let request = permission_request();
        let CliRequestKind::CanUseTool(ref permission) = request.kind else {
            panic!()
        };
        assert!(permission.can_allow_always());
        let always = Answer::permission(&request, PermissionAnswer::allow_always(permission));
        let sent = &always.to_value()["response"]["response"]["updatedPermissions"];
        assert_eq!(
            sent,
            &json!([{"type": "addRules", "rules": [{"toolName": "Bash", "ruleContent": "touch x"}],
                     "behavior": "allow", "destination": "localSettings"}])
        );
    }

    /// Probe p54 (2.1.325): an MCP server's question, as the CLI hands it over, and the answers
    /// the recording showed the server receiving.
    #[test]
    fn an_elicitation_is_read_and_answered_as_p54_recorded() {
        let asked = parse(
            &json!({"type": "control_request", "request_id": "e1", "request": {
                "subtype": "elicitation", "mcp_server_name": "hive-ask",
                "message": "Which colour should the probe use?", "mode": "form",
                "requested_schema": {"type": "object", "properties": {
                    "colour": {"type": "string", "enum": ["red", "green"]}}, "required": ["colour"]},
                "property_order": ["colour"]}})
            .to_string(),
        );
        let Event::ControlRequest(request) = asked else {
            panic!()
        };
        assert!(request.is_known());
        assert_eq!(request.automatic_answer(), None);
        let CliRequestKind::Elicitation(asked) = &request.kind else {
            panic!("{:?}", request.kind)
        };
        assert_eq!(asked.server, "hive-ask");
        assert_eq!(asked.mode.as_deref(), Some("form"));
        assert_eq!(asked.property_order, ["colour"]);
        assert_eq!(asked.requested_schema["required"], json!(["colour"]));
        let mut content = serde_json::Map::new();
        content.insert("colour".into(), json!("green"));
        assert_eq!(
            Answer::elicitation("e1", ElicitAnswer::Accept(content)).to_value(),
            json!({"type": "control_response", "response": {"subtype": "success",
                "request_id": "e1", "response": {"action": "accept", "content": {"colour": "green"}}}})
        );
        assert_eq!(
            Answer::elicitation("e1", ElicitAnswer::Decline).to_value()["response"]["response"],
            json!({"action": "decline"})
        );
        assert_eq!(
            Answer::elicitation("e1", ElicitAnswer::Cancel).to_value()["response"]["response"],
            json!({"action": "cancel"})
        );
        // One with no server to name is malformed, answered with an error.
        let bare = parse(
            &json!({"type": "control_request", "request_id": "e2",
                    "request": {"subtype": "elicitation"}})
            .to_string(),
        );
        let Event::ControlRequest(bare) = bare else {
            panic!()
        };
        assert!(matches!(bare.kind, CliRequestKind::Malformed { .. }));
    }

    #[test]
    fn unsupported_and_malformed_requests_get_an_automatic_error() {
        let unsupported = parse(
            &json!({"type": "control_request", "request_id": "c1",
                    "request": {"subtype": "hive_never_seen"}})
            .to_string(),
        );
        let Event::ControlRequest(unsupported) = unsupported else {
            panic!()
        };
        assert!(!unsupported.is_known());
        let answer = unsupported.automatic_answer().unwrap().to_value();
        assert_eq!(answer["response"]["subtype"], "error");
        assert_eq!(answer["response"]["request_id"], "c1");

        // can_use_tool without a tool name.
        let malformed = parse(
            &json!({"type": "control_request", "request_id": "c2",
                    "request": {"subtype": "can_use_tool", "input": {}}})
            .to_string(),
        );
        let Event::ControlRequest(malformed) = malformed else {
            panic!()
        };
        assert!(matches!(malformed.kind, CliRequestKind::Malformed { .. }));
        assert_eq!(
            malformed.automatic_answer().unwrap().to_value()["response"]["request_id"],
            "c2"
        );
        assert_eq!(permission_request().automatic_answer(), None);
    }

    #[test]
    fn requests_get_counter_ids_and_resolve_by_id() {
        let mut requests = Requests::default();
        let (init_id, init) = requests.send(Request::initialize());
        let (mode_id, _) = requests.send(Request::SetPermissionMode {
            mode: "plan".into(),
        });
        assert_eq!((init_id.as_str(), mode_id.as_str()), ("hive-1", "hive-2"));
        assert_eq!(
            init.to_value(),
            json!({"type": "control_request", "request_id": "hive-1",
                   "request": {"subtype": "initialize", "hooks": null}})
        );
        assert_eq!(requests.pending(), 2);

        let error = ControlResponse {
            request_id: "hive-2".into(),
            result: Err(ControlError {
                message: "Cannot set permission mode".into(),
                code: Some("invalid_mode".into()),
            }),
        };
        let resolved = requests.resolve(error).unwrap();
        assert_eq!(
            resolved.request,
            Request::SetPermissionMode {
                mode: "plan".into()
            }
        );
        assert!(resolved.reply.is_err());
        assert_eq!(
            requests.resolve(ControlResponse {
                request_id: "hive-2".into(),
                result: Ok(Value::Null)
            }),
            None,
            "a second reply to the same id is not matched"
        );
        assert_eq!(
            requests.drain(),
            vec![("hive-1".into(), Request::initialize())]
        );
        assert_eq!(requests.pending(), 0);
    }

    #[test]
    fn context_usage_is_read_for_the_readout_and_a_changed_shape_is_flagged() {
        let mut requests = Requests::default();
        let (id, _) = requests.send(Request::GetContextUsage);
        let reply = |payload: Value| ControlResponse {
            request_id: id.clone(),
            result: Ok(payload),
        };
        let recorded = json!({"categories": [], "totalTokens": 31250, "maxTokens": 1000000,
            "percentage": 3, "autoCompactThreshold": 967000, "model": "claude-sonnet-5-5"});
        let resolved = requests.resolve(reply(recorded)).unwrap();
        assert_eq!(
            resolved.reply,
            Ok(Reply::ContextUsage(ContextUsage {
                total_tokens: 31250,
                max_tokens: 1000000,
                percentage: Some(3.0),
                auto_compact_threshold: Some(967000),
                categories: Vec::new(),
                message_breakdown: MessageBreakdown::default(),
                skills: ContextSkills::default(),
                memory_files: Vec::new(),
                mcp_tools: Vec::new(),
                agents: Vec::new(),
            }))
        );
        let (id2, _) = requests.send(Request::GetContextUsage);
        let changed = ControlResponse {
            request_id: id2,
            result: Ok(json!({"totals": 5})),
        };
        assert!(matches!(
            requests.resolve(changed).unwrap().reply,
            Ok(Reply::BadShape { .. })
        ));
    }

    /// As p34 recorded it after a turn (2.1.305): the parts, the messages by kind and the skills.
    #[test]
    fn context_usage_reads_the_parts_the_messages_and_the_skills() {
        let read = |payload: Value| match Request::GetContextUsage.reply(payload) {
            Reply::ContextUsage(usage) => usage,
            other => panic!("{other:?}"),
        };
        let usage = read(json!({
            "totalTokens": 24436, "maxTokens": 1000000, "autoCompactThreshold": 967000,
            "categories": [
                {"id": "system_prompt", "name": "System prompt", "tokens": 3276, "color": "promptBorder", "kind": "used"},
                {"id": "system_tools_deferred", "name": "System tools (deferred)", "tokens": 15502, "isDeferred": true, "kind": "deferred"},
                {"id": "messages", "name": "Messages", "tokens": 3949, "kind": "used"}],
            "messageBreakdown": {"toolCallTokens": 0, "toolResultTokens": 0, "attachmentTokens": 26501,
                                 "assistantMessageTokens": 7, "userMessageTokens": 6, "toolCallsByType": []},
            "skills": {"totalSkills": 2, "tokens": 511, "skillFrontmatter": [
                {"name": "dataviz", "source": "built-in", "tokens": 482},
                {"name": "hive-probe", "source": "projectSettings", "path": "E:/s/SKILL.md", "tokens": 29}]}
        }));
        let parts: Vec<(&str, u64, Option<&str>)> = usage
            .categories
            .iter()
            .map(|c| (c.name.as_str(), c.tokens, c.kind.as_deref()))
            .collect();
        assert_eq!(
            parts,
            [
                ("System prompt", 3276, Some("used")),
                ("System tools (deferred)", 15502, Some("deferred")),
                ("Messages", 3949, Some("used"))
            ]
        );
        assert_eq!(usage.message_breakdown.attachment_tokens, 26501);
        assert_eq!(usage.message_breakdown.user_message_tokens, 6);
        assert_eq!(usage.skills.listed[1].name, "hive-probe");
        // A part that does not read empties its list; the totals still read.
        let odd = read(
            json!({"totalTokens": 5, "maxTokens": 10, "categories": [{"tokens": 1}],
                              "messageBreakdown": "none", "skills": {"skillFrontmatter": 3}}),
        );
        assert_eq!(
            (
                odd.total_tokens,
                odd.categories.len(),
                odd.skills.listed.len()
            ),
            (5, 0, 0)
        );
        assert_eq!(odd.message_breakdown, MessageBreakdown::default());
    }

    #[test]
    fn a_forgotten_request_is_not_matched_by_a_late_reply() {
        let mut requests = Requests::default();
        let (id, _) = requests.send(Request::GetContextUsage);
        assert_eq!(requests.forget(&id), Some(Request::GetContextUsage));
        assert_eq!(requests.forget(&id), None);
        let late = ControlResponse {
            request_id: id,
            result: Ok(Value::Null),
        };
        assert_eq!(requests.resolve(late), None);
    }

    /// Item 78: `null` where a list or a flag may be missing reads as missing does.
    #[test]
    fn null_lists_and_flags_in_the_replies_read_as_empty() {
        let info: InitializeInfo = serde_json::from_value(json!({
            "commands": [{"name": "c", "builtin": null}],
            "agents": null,
            "models": [{"value": "haiku", "supportedEffortLevels": null}],
            "available_output_styles": null,
            "capabilities": null,
        }))
        .unwrap();
        assert!(!info.commands[0].builtin);
        assert!(info.agents.is_empty());
        assert!(info.models[0].supported_effort_levels.is_empty());
    }

    #[test]
    fn a_commands_aliases_read_as_recorded_and_a_changed_shape_loses_only_them() {
        let read = |command: Value| serde_json::from_value::<SlashCommand>(command).unwrap();
        let usage = read(json!({"name": "usage", "aliases": ["cost", "stats"], "builtin": true}));
        assert_eq!(usage.aliases, ["cost", "stats"]);
        assert!(read(json!({"name": "mine"})).aliases.is_empty());
        assert!(
            read(json!({"name": "mine", "aliases": null}))
                .aliases
                .is_empty()
        );
        assert!(
            read(json!({"name": "mine", "aliases": "cost"}))
                .aliases
                .is_empty()
        );
    }

    /// Item 256: the replies p49 and p50 recorded (2.1.322), and a cancel's reply of the wrong
    /// shape kept as such, not read as withdrawn.
    #[test]
    fn a_cancel_and_a_send_now_reply_decode() {
        let cancel = Request::CancelQueued {
            message: "u1".into(),
        };
        assert_eq!(
            cancel.reply(json!({"cancelled": true})),
            Reply::CancelQueued { cancelled: true }
        );
        assert_eq!(
            cancel.reply(json!({"cancelled": false})),
            Reply::CancelQueued { cancelled: false }
        );
        assert!(matches!(
            cancel.reply(json!({"withdrawn": true})),
            Reply::BadShape { .. }
        ));
        let now = Request::SendNow {
            message: "u1".into(),
        };
        assert_eq!(
            now.reply(json!({"still_queued": ["u1"], "send_now": "stopped"})),
            Reply::SendNow {
                outcome: Some("stopped".into())
            }
        );
        assert_eq!(
            now.reply(json!({"still_queued": []})),
            Reply::SendNow { outcome: None }
        );
    }

    #[test]
    fn replies_decode_by_request() {
        let interrupt = Request::Interrupt.reply(json!({"still_queued": []}));
        assert_eq!(
            interrupt,
            Reply::Interrupt {
                still_queued: vec![]
            }
        );
        let mcp = Request::McpStatus.reply(json!({"mcpServers": [
            {"name": "codegraph", "status": "connected", "scope": "user", "source": "user",
             "config": {"type": "stdio", "command": "x", "args": []}}
        ]}));
        assert_eq!(
            mcp,
            Reply::McpStatus(vec![McpServer {
                name: "codegraph".into(),
                status: Some("connected".into()),
                scope: Some("user".into())
            }])
        );
        assert_eq!(
            Request::SetModel {
                model: "sonnet".into()
            }
            .reply(Value::Null),
            Reply::Model
        );
        let effort = Request::SetEffort {
            level: "low".into(),
        };
        assert_eq!(
            effort.body(),
            json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": "low"}})
        );
        assert_eq!(effort.reply(Value::Null), Reply::Effort);
        // As p30 recorded it after the flag layer set low.
        let settings = Request::GetSettings.reply(json!({
            "effective": {"effortLevel": "low"},
            "sources": [{"source": "flagSettings", "settings": {"effortLevel": "low"}}],
            "applied": {"model": "claude-haiku-5-5", "effort": "low", "advisor": null,
                        "ultracode": false}
        }));
        assert_eq!(
            settings,
            Reply::Settings(Settings {
                applied: Applied {
                    model: Some("claude-haiku-5-5".into()),
                    effort: Some("low".into()),
                }
            })
        );
        // A reply without `applied` (the p03 fixtures have one, on 2.1.296 and 2.1.305): nothing
        // is known, which is not a changed shape.
        assert_eq!(
            Request::GetSettings.reply(json!({"effective": {}, "sources": []})),
            Reply::Settings(Settings::default())
        );
        let bad = Request::initialize().reply(json!({"commands": "not a list"}));
        assert!(matches!(bad, Reply::BadShape { .. }));
    }

    #[test]
    fn control_responses_from_the_cli() {
        let success = parse(
            &json!({"type": "control_response",
                    "response": {"subtype": "success", "request_id": "hive-3"}})
            .to_string(),
        );
        assert_eq!(
            success,
            Event::ControlResponse(ControlResponse {
                request_id: "hive-3".into(),
                result: Ok(Value::Null)
            })
        );
        let error = parse(
            &json!({"type": "control_response", "response": {
                "subtype": "error", "request_id": "hive-4",
                "error": "Unsupported control request subtype: x"}})
            .to_string(),
        );
        let Event::ControlResponse(error) = error else {
            panic!()
        };
        assert_eq!(
            error.result.unwrap_err().message,
            "Unsupported control request subtype: x"
        );
    }

    #[test]
    fn remote_control_is_asked_with_its_name_and_answers_its_link_or_nothing() {
        let on = Request::RemoteControl {
            enabled: true,
            name: Some("atlas: the rail".into()),
        };
        assert_eq!(
            on.body(),
            json!({"subtype": "remote_control", "enabled": true, "name": "atlas: the rail"})
        );
        let off = Request::RemoteControl {
            enabled: false,
            name: None,
        };
        assert_eq!(
            off.body(),
            json!({"subtype": "remote_control", "enabled": false})
        );
        // As p35 recorded them (the link and the bridge's id sanitized).
        assert_eq!(
            on.reply(
                json!({"session_url": "https://example.invalid/remote-control",
                            "connect_url": "https://example.invalid/remote-control",
                            "environment_id": "", "bridge_epoch": 1,
                            "bridge_session_id": "remote-control-REDACTED"})
            ),
            Reply::RemoteControl(RemoteControl {
                session_url: Some("https://example.invalid/remote-control".into()),
                connect_url: Some("https://example.invalid/remote-control".into()),
                environment_id: Some(String::new()),
                bridge_epoch: Some(1),
                bridge_session_id: Some("remote-control-REDACTED".into()),
            })
        );
        assert_eq!(
            off.reply(Value::Null),
            Reply::RemoteControl(RemoteControl::default())
        );
        // A field of another shape reads as none; the rest still read.
        let Reply::RemoteControl(odd) = on.reply(json!({"session_url": 7, "bridge_epoch": 2}))
        else {
            panic!("a remote control reply")
        };
        assert_eq!((odd.session_url, odd.bridge_epoch), (None, Some(2)));
    }

    #[test]
    fn initialize_names_the_host_servers_only_when_there_are_some() {
        assert_eq!(
            Request::initialize().body(),
            json!({"subtype": "initialize", "hooks": null})
        );
        let hosted = Request::Initialize {
            host_servers: vec!["hive-preview".into()],
        };
        assert_eq!(
            hosted.body(),
            json!({"subtype": "initialize", "hooks": null, "sdkMcpServers": ["hive-preview"]})
        );
        assert_eq!(hosted.subtype(), "initialize");
    }

    #[test]
    fn an_mcp_message_without_its_server_or_message_is_malformed_and_answered_with_an_error() {
        for request in [
            json!({"subtype": "mcp_message", "message": {"method": "tools/list"}}),
            json!({"subtype": "mcp_message", "server_name": "hive-preview"}),
            json!({"subtype": "mcp_message", "server_name": "hive-preview", "message": "tools/list"}),
        ] {
            let line = json!({"type": "control_request", "request_id": "r1", "request": request});
            let Event::ControlRequest(cli) = parse(&line.to_string()) else {
                panic!("a control request")
            };
            assert!(
                matches!(cli.kind, CliRequestKind::Malformed { ref subtype, .. } if subtype == "mcp_message"),
                "{cli:?}"
            );
            assert!(cli.automatic_answer().is_some());
        }
    }

    #[test]
    fn a_host_servers_reply_goes_as_its_mcp_response() {
        let reply = json!({"jsonrpc": "2.0", "id": 1, "result": {"tools": []}});
        assert_eq!(
            Answer::mcp("r9", reply.clone()).to_value(),
            json!({"type": "control_response", "response": {
                "subtype": "success", "request_id": "r9", "response": {"mcp_response": reply}}})
        );
    }

    #[test]
    fn only_the_hosts_own_server_is_from_the_host() {
        let permission = |server: Value| -> PermissionRequest {
            serde_json::from_value(json!({"tool_name": "mcp__x__y", "mcp_server": server})).unwrap()
        };
        let ours = permission(json!({"name": "hive-preview", "source": "sdk"}));
        assert!(ours.from_host_server("hive-preview"));
        // A server of the same name the user configured runs elsewhere, not over this channel.
        assert!(
            !permission(json!({"name": "hive-preview", "source": "stdio"}))
                .from_host_server("hive-preview")
        );
        assert!(
            !permission(json!({"name": "other", "source": "sdk"})).from_host_server("hive-preview")
        );
        // A field of another shape reads as none, and the request still reads.
        assert!(!permission(json!("hive-preview")).from_host_server("hive-preview"));
        assert!(!permission(Value::Null).from_host_server("hive-preview"));
    }
}
