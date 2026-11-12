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

/// The Codex versions Hive is tested against: a fixtures folder for each.
pub const TESTED: &[&str] = &["0.167.2"];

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

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenCounts {
    #[serde(default)]
    pub total_tokens: u64,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub cached_input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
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
    Other {
        kind: String,
        id: Option<String>,
        raw: Value,
    },
}

impl ThreadItem {
    pub fn id(&self) -> Option<&str> {
        match self {
            ThreadItem::UserMessage { id, .. }
            | ThreadItem::AgentMessage { id, .. }
            | ThreadItem::CommandExecution { id, .. } => Some(id),
            ThreadItem::Other { id, .. } => id.as_deref(),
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
            _ => other(),
        }
    }
}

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
}

impl Outbound {
    /// `initialize`, naming Hive as the client.
    pub fn initialize(id: u64, version: &str) -> Self {
        Outbound::Request {
            id,
            method: "initialize",
            params: json!({"clientInfo": {"name": "hive", "version": version}}),
        }
    }

    /// The notification that follows `initialize`'s answer.
    pub fn initialized() -> Self {
        Outbound::Notification {
            method: "initialized",
        }
    }

    /// `turn/start` with the user's text.
    pub fn turn_start(id: u64, thread_id: &str, text: &str) -> Self {
        Outbound::Request {
            id,
            method: "turn/start",
            params: json!({"threadId": thread_id, "input": [{"type": "text", "text": text}]}),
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

    pub fn to_value(&self) -> Value {
        match self {
            Outbound::Request { id, method, params } => {
                json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
            }
            Outbound::Notification { method } => json!({"jsonrpc": "2.0", "method": method}),
            Outbound::Answer { id, result } => {
                json!({"jsonrpc": "2.0", "id": id, "result": result})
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
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"clientInfo": {"name": "hive", "version": "0.11.0"}}})
        );
        assert_eq!(
            Outbound::initialized().to_line(),
            r#"{"jsonrpc":"2.0","method":"initialized"}"#
        );
        assert_eq!(
            Outbound::turn_start(3, "t", "hi").to_value()["params"],
            json!({"threadId": "t", "input": [{"type": "text", "text": "hi"}]})
        );
        assert_eq!(
            Outbound::Answer {
                id: json!(0),
                result: json!({"decision": "accept"})
            }
            .to_value(),
            json!({"jsonrpc": "2.0", "id": 0, "result": {"decision": "accept"}})
        );
    }
}
