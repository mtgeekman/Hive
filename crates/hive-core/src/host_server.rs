//! What each of Hive's own tool servers says over a process's control channel (probe p36 on
//! 2.1.311; two named in one `initialize`, p37): the MCP handshake, the tool list, a call read into
//! the server's own tool, a cancel, and a call's result. A server says what it is with a
//! [`Server`]: the preview pane's (`preview_tools`, Phase 7b.6) and the project's notes
//! (`project_tools`, Phase 7b.7).

use serde_json::{Value, json};

/// One of Hive's tool servers.
pub struct Server<T> {
    /// Its tools are `mcp__<name>__<tool>`. The CLI keeps servers by name, so each is named so
    /// that a user's own server is unlikely to share it.
    pub name: &'static str,
    /// What the server tells the model about itself (MCP's `instructions`).
    pub instructions: &'static str,
    /// The tools, as `tools/list` answers them.
    pub tools: fn() -> Value,
    /// Reads a call's arguments into the server's own tool, or says what is wrong with them.
    pub read: fn(&str, &Value) -> Result<T, String>,
}

/// What a server makes of one JSON-RPC message.
#[derive(Debug, Clone, PartialEq)]
pub enum Handled<T> {
    /// The reply, ready to send.
    Reply(Value),
    /// A tool call to run: the reply waits for its [`Outcome`] (made with [`result`]).
    Call { id: Value, tool: T },
    /// The CLI gave up on the request `id` (Stop, say): the reply to send now, and the call it
    /// drops.
    Cancelled { reply: Value, id: Value },
}

/// What a tool call came to.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Text(String),
    /// A PNG, base64, and words to go with it.
    Image {
        png_base64: String,
        text: String,
    },
    /// The call could not do what it asked; the model is told why.
    Error(String),
    /// A page tool found the page it would act on is on a host the session may not act on, at
    /// `address` (item 150): the preview's server turns this into a site card, not an answer.
    Refused {
        address: String,
    },
}

/// Reads one message from the CLI to `server`.
pub fn handle<T>(message: &Value, server: &Server<T>) -> Handled<T> {
    let id = message.get("id").cloned();
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let Some(id) = id else {
        // A notification wants no reply in JSON-RPC, but the CLI waits for an answer to every
        // control request: an empty result, as p36 recorded the CLI taking.
        let reply = json!({"jsonrpc": "2.0", "result": {}});
        return match method {
            "notifications/cancelled" => Handled::Cancelled {
                reply,
                id: params.get("requestId").cloned().unwrap_or(Value::Null),
            },
            _ => Handled::Reply(reply),
        };
    };
    match method {
        "initialize" => {
            let version = params
                .get("protocolVersion")
                .cloned()
                .unwrap_or_else(|| json!("2025-06-18"));
            Handled::Reply(ok(
                &id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": server.name, "version": env!("CARGO_PKG_VERSION")},
                    "instructions": server.instructions,
                }),
            ))
        }
        "ping" => Handled::Reply(ok(&id, json!({}))),
        "tools/list" => Handled::Reply(ok(&id, json!({"tools": (server.tools)()}))),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match (server.read)(name, &args) {
                Ok(tool) => Handled::Call { id, tool },
                Err(why) => Handled::Reply(result(&id, &Outcome::Error(why))),
            }
        }
        other => Handled::Reply(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32601,
                "message": format!("Hive's {} server has no method {other}", server.name),
            },
        })),
    }
}

fn ok(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// A tool call's reply, from what its run came to.
pub fn result(id: &Value, outcome: &Outcome) -> Value {
    let body = match outcome {
        Outcome::Text(text) => json!({"content": [{"type": "text", "text": text}]}),
        Outcome::Image { png_base64, text } => json!({"content": [
            {"type": "image", "data": png_base64, "mimeType": "image/png"},
            {"type": "text", "text": text},
        ]}),
        Outcome::Error(why) => {
            json!({"content": [{"type": "text", "text": why}], "isError": true})
        }
        Outcome::Refused { address } => json!({
            "content": [{"type": "text", "text": format!("The page at {address} is refused.")}],
            "isError": true,
        }),
    };
    ok(id, body)
}
