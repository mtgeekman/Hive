//! What each of Hive's own tool servers says over a process's control channel (probe p36 on
//! 2.1.311; two named in one `initialize`, p37): the MCP handshake, the tool list, a call read into
//! the server's own tool, a cancel, and a call's result. A server says what it is with a
//! [`Server`]: the preview pane's (`preview_tools`, Phase 7b.6) and the project's notes
//! (`project_tools`, Phase 7b.7).

use serde_json::{Value, json};

/// One of Hive's tool servers.
pub struct Server<'a, T> {
    /// Its tools are `mcp__<name>__<tool>`. The CLI keeps servers by name, so each is named so
    /// that a user's own server is unlikely to share it.
    pub name: &'static str,
    /// What the server tells the model about itself (MCP's `instructions`).
    pub instructions: &'a str,
    /// The tools, as `tools/list` answers them. Borrowed, so a server made for one session can
    /// serve the tools its switches leave (7b.45).
    pub tools: &'a dyn Fn() -> Value,
    /// Reads a call's arguments into the server's own tool, or says what is wrong with them.
    pub read: &'a dyn Fn(&str, &Value) -> Result<T, String>,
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
pub fn handle<T>(message: &Value, server: &Server<'_, T>) -> Handled<T> {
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

/// The longest description Codex takes for a `dynamicTools` namespace, in characters: past it
/// `thread/start` is refused ("dynamic tool namespace description must be at most 1024
/// characters", 0.167.2, the user's hand check of 2026-11-12).
pub const CODEX_DESCRIPTION_MAX: usize = 1024;

/// `server`'s tools as one of Codex's `dynamicTools` namespaces (7b.30, probe c13): the
/// namespace is the server's name, its description what Codex is told about the server (at most
/// [`CODEX_DESCRIPTION_MAX`]: a server's own instructions may be longer, and say what is true of
/// a Claude session only), and each tool a function with the schema `tools/list` gives it.
pub fn codex_namespace<T>(server: &Server<'_, T>, description: &str) -> Value {
    let tools: Vec<Value> = (server.tools)()
        .as_array()
        .into_iter()
        .flatten()
        .map(|tool| {
            json!({
                "type": "function",
                "name": tool.get("name").cloned().unwrap_or(Value::Null),
                "description": tool.get("description").cloned().unwrap_or_else(|| json!("")),
                "inputSchema": tool
                    .get("inputSchema")
                    .cloned()
                    .unwrap_or_else(|| json!({"type": "object"})),
            })
        })
        .collect();
    json!({
        "type": "namespace",
        "name": server.name,
        "description": description,
        "tools": tools,
    })
}

/// A tool call's JSON-RPC reply, as Codex's `item/tool/call` takes it (`DynamicToolCallResponse`,
/// 7b.30): text stays text, an image goes as a `data:` URL, and `isError` or a JSON-RPC error is
/// a call that did not succeed. A part Codex has no item for is named in text, not dropped.
pub fn codex_answer(reply: &Value) -> Value {
    if let Some(error) = reply.get("error") {
        let why = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("The call failed.");
        return json!({"contentItems": [{"type": "inputText", "text": why}], "success": false});
    }
    let result = reply.get("result").unwrap_or(&Value::Null);
    let items: Vec<Value> = result
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|part| match part.get("type").and_then(Value::as_str) {
            Some("text") => json!({"type": "inputText",
                "text": part.get("text").and_then(Value::as_str).unwrap_or_default()}),
            Some("image") => {
                let mime = part
                    .get("mimeType")
                    .and_then(Value::as_str)
                    .unwrap_or("image/png");
                let data = part.get("data").and_then(Value::as_str).unwrap_or_default();
                json!({"type": "inputImage", "imageUrl": format!("data:{mime};base64,{data}")})
            }
            other => json!({"type": "inputText", "text": format!(
                "Hive left out a part of the answer Codex takes no item for ({}).",
                other.unwrap_or("untyped")
            )}),
        })
        .collect();
    let failed = result.get("isError").and_then(Value::as_bool) == Some(true);
    json!({"contentItems": items, "success": !failed})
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

/// 7b.30: what Codex is given of a server, and what it is told of a call.
#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> Value {
        json!([{"name": "list_tabs", "description": "Lists.", "inputSchema": {"type": "object",
            "properties": {}}, "annotations": {"readOnlyHint": true}}, {"name": "bare"}])
    }

    const SERVER: Server<'static, ()> = Server {
        name: "hive-test",
        instructions: "What it is.",
        tools: &tools,
        read: &|_, _| Ok(()),
    };

    #[test]
    fn a_server_is_one_namespace_of_functions() {
        assert_eq!(
            codex_namespace(&SERVER, "What it is."),
            json!({"type": "namespace", "name": "hive-test", "description": "What it is.",
            "tools": [
                {"type": "function", "name": "list_tabs", "description": "Lists.",
                    "inputSchema": {"type": "object", "properties": {}}},
                {"type": "function", "name": "bare", "description": "",
                    "inputSchema": {"type": "object"}},
            ]})
        );
    }

    #[test]
    fn each_outcome_reads_as_codex_takes_it() {
        let id = json!(4);
        let text = codex_answer(&result(&id, &Outcome::Text("two tabs".into())));
        assert_eq!(
            text,
            json!({"contentItems": [{"type": "inputText", "text": "two tabs"}], "success": true})
        );
        let image = codex_answer(&result(
            &id,
            &Outcome::Image {
                png_base64: "iVBO".into(),
                text: "the page".into(),
            },
        ));
        assert_eq!(
            image["contentItems"],
            json!([{"type": "inputImage", "imageUrl": "data:image/png;base64,iVBO"},
                {"type": "inputText", "text": "the page"}])
        );
        assert_eq!(image["success"], true);
        let error = codex_answer(&result(&id, &Outcome::Error("no tab 9".into())));
        assert_eq!(error["success"], false);
        assert_eq!(error["contentItems"][0]["text"], "no tab 9");
        let refused = codex_answer(&result(
            &id,
            &Outcome::Refused {
                address: "https://x.test/".into(),
            },
        ));
        assert_eq!(refused["success"], false);
    }

    #[test]
    fn a_jsonrpc_error_or_an_unknown_part_is_said() {
        let error =
            json!({"jsonrpc": "2.0", "id": 1, "error": {"code": -32601, "message": "no method"}});
        assert_eq!(
            codex_answer(&error),
            json!({"contentItems": [{"type": "inputText", "text": "no method"}], "success": false})
        );
        let odd = json!({"jsonrpc": "2.0", "id": 1, "result": {"content": [{"type": "audio"}]}});
        let text = codex_answer(&odd)["contentItems"][0]["text"].clone();
        assert!(text.as_str().unwrap().contains("(audio)"), "{text}");
    }

    /// The user's hand check (2026-11-12): Codex refused a new thread, "dynamic tool namespace
    /// description must be at most 1024 characters", the project's being 1320. Every namespace
    /// Hive gives Codex fits, and says what Codex is told of it.
    #[test]
    fn every_namespace_codex_is_given_fits_its_limit() {
        for namespace in [
            crate::preview_tools::codex_tools(),
            crate::project_tools::codex_tools(crate::project_tools::Served::ALL),
            crate::project_tools::codex_tools(crate::project_tools::Served {
                tasks: false,
                agents: true,
                notes: true,
                commands: true,
                inbox: true,
            }),
        ] {
            let description = namespace["description"].as_str().unwrap();
            assert!(
                !description.is_empty() && description.chars().count() <= CODEX_DESCRIPTION_MAX,
                "{}: {} characters",
                namespace["name"],
                description.chars().count()
            );
        }
    }

    /// What one of Hive's servers costs a session: its instructions, held from the start, and
    /// its `tools/list`, the schemas a session loads (all of them, up front, in a Codex one), in
    /// characters of compact JSON.
    fn sizes(handle: &dyn Fn(&Value) -> Value) -> (usize, usize) {
        let init = handle(&json!({"method": "initialize", "jsonrpc": "2.0", "id": 0,
            "params": {}}));
        let list = handle(&json!({"method": "tools/list", "jsonrpc": "2.0", "id": 1}));
        let instructions = init["result"]["instructions"].as_str().unwrap_or_default();
        (
            instructions.chars().count(),
            list["result"]["tools"].to_string().chars().count(),
        )
    }

    /// A server's handler, its reply taken out.
    type Handler<'a> = &'a dyn Fn(&Value) -> Value;

    fn reply<T: std::fmt::Debug>(handled: Handled<T>) -> Value {
        match handled {
            Handled::Reply(reply) => reply,
            other => panic!("not a reply: {other:?}"),
        }
    }

    /// 7b.35 (the tool token cost plan, sub-phase A): each server's instructions and tool list
    /// against a ceiling, so a change that makes them cost more is seen, and a sub-phase that
    /// makes them cost less lowers its ceiling. The sizes are printed (`--nocapture`).
    #[test]
    fn each_server_stays_within_its_size_budget() {
        // (server, its handler, instructions ceiling, tool list ceiling), in characters.
        // 7b.35 F: the instructions cut to routing (908 and 1,803 before).
        // 7b.40: measured at 313 and 3,512.
        const CHAT_INSTRUCTIONS_MAX: usize = 350;
        // 7b.52: 500 more for message_user, as below.
        const CHAT_TOOLS_MAX: usize = 4_100;
        let budgets: [(&str, Handler, usize, usize); 6] = [
            // 2026-12-16: an agent's message for its parent, measured at 248 and 311 (643 as Codex takes it).
            (
                "hive-agent",
                &|m| reply(crate::agent_tools::handle(m)),
                260,
                400,
            ),
            (
                "hive-preview",
                &|m| reply(crate::preview_tools::handle(m)),
                500,
                // 7b.35 B: read_page's selector and offset, paid once per load, against about
                // 14,000 characters off every default read; D: screenshot's click rule, said
                // once here in place of about 280 characters with every picture; E: console's
                // lines and line_chars, against up to 300,000 characters off a full console.
                // 7b.37: viewport, the user's request (a page size for a session's checks), its
                // description trimmed to one line: about 330 characters.
                // 7b.47 (t679, the user's choice of 2026-12-08: raise it, the descriptions being
                // as short as they go): read_page's format, outline and section, about 380
                // characters, against a long page read by one section in place of all of it.
                6_750,
            ),
            (
                "hive-project",
                &|m| {
                    reply(crate::project_tools::handle_with(
                        m,
                        crate::project_tools::Served::ALL,
                    ))
                },
                800,
                // 7b.35 G: the eighteen editor tools merged into seven (19,540 before). 200 more
                // for message_agent's answer (2026-12-16, the user's choice).
                // 500 more for message_user (7b.52, 2026-12-27, the user's choice).
                15_100,
            ),
            (
                "hive-project, task lists off",
                &|m| {
                    reply(crate::project_tools::handle_with(
                        m,
                        crate::project_tools::Served {
                            tasks: false,
                            agents: true,
                            notes: true,
                            commands: true,
                            inbox: true,
                        },
                    ))
                },
                600,
                // 7b.35 G, as above (16,585 before); 200 more for message_agent's answer.
                // And 500 for message_user, as above.
                12_100,
            ),
            (
                // 7b.35 H: the task lists off, and nothing to run an agent on.
                "hive-project, neither",
                &|m| {
                    reply(crate::project_tools::handle_with(
                        m,
                        crate::project_tools::Served {
                            tasks: false,
                            agents: false,
                            notes: true,
                            commands: true,
                            inbox: true,
                        },
                    ))
                },
                500,
                // 500 more for message_user, as above.
                8_100,
            ),
            (
                // 7b.40: a chat's session, the global proposals only.
                "hive-project, chat",
                &|m| reply(crate::project_tools::handle_chat(m, true)),
                CHAT_INSTRUCTIONS_MAX,
                CHAT_TOOLS_MAX,
            ),
        ];
        let mut over = vec![];
        for (name, handle, instructions_max, tools_max) in budgets {
            let (instructions, tools) = sizes(handle);
            println!("{name}: instructions {instructions} characters, tools {tools}");
            assert!(instructions > 0 && tools > 0, "{name} said nothing");
            if instructions > instructions_max {
                over.push(format!(
                    "{name}'s instructions: {instructions} > {instructions_max}"
                ));
            }
            if tools > tools_max {
                over.push(format!("{name}'s tools: {tools} > {tools_max}"));
            }
        }
        for (name, namespace, max) in [
            // 7b.37: viewport, as above.
            // 7b.47: read_page's format, outline and section, as above.
            ("hive-preview", crate::preview_tools::codex_tools(), 7_500),
            (
                "hive-project",
                crate::project_tools::codex_tools(crate::project_tools::Served::ALL),
                // 200 more for message_agent's answer (2026-12-16, the user's choice).
                // And 500 for message_user (2026-12-27).
                16_100,
            ),
            ("hive-agent", crate::agent_tools::codex_tools(), 700),
        ] {
            let size = namespace.to_string().chars().count();
            println!("{name} as Codex is given it: {size} characters");
            if size > max {
                over.push(format!("{name} for Codex: {size} > {max}"));
            }
        }
        assert!(over.is_empty(), "over budget: {over:?}");
    }
}
