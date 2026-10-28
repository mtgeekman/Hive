//! The preview pane as tools for Hive's own `claude` processes (Phase 7b.6, item 34, decided
//! 2026-10-28): a tool server Hive serves over each process's control channel, named in
//! `initialize` (`sdkMcpServers`) and spoken to with `mcp_message` requests carrying JSON-RPC
//! (probe p36 on 2.1.311). This module is the server's words: the handshake, the tool list, each
//! call's arguments read into a [`PreviewTool`], and an [`Outcome`] made into the call's result.
//! The engine routes the calls ([`crate::engine`]); the shell runs them on the project's page.
//!
//! Where a session may go (decided 2026-10-28): any http or https address; a local one opens at
//! once, the first visit to any other host asks the user (the engine's site card), and Always
//! allow on a card lets the session go anywhere. Every tool acts only on a page on a host the
//! session may open ([`Hosts`], review finding 2). Hosts are read as a browser reads them
//! (WHATWG, the `url` crate), so an address cannot look local here and open elsewhere. A script of the session's own (`run_script`) runs on a local page only: on
//! another host it could send the page's data anywhere, past the host rule.

use std::collections::BTreeSet;

use serde_json::{Value, json};

/// The server's name: its tools are `mcp__hive-preview__<tool>`. Not `preview`, which a user's
/// own server could be called, and the CLI keeps servers by name.
pub const SERVER: &str = "hive-preview";

/// The most of a page's text `read_page` answers when the call says nothing.
pub const READ_CHARS: u32 = 20_000;
/// The most `read_page` answers whatever the call asks.
pub const READ_CHARS_MAX: u32 = 100_000;

/// What the server tells the model about itself (MCP's `instructions`).
const INSTRUCTIONS: &str = "These tools drive the preview pane beside this session in Hive, \
    which the user can see. Each project has its own page. Use read_page to see a page and get \
    refs for click and type; screenshot to see it drawn. They act on a page on this machine, or \
    on a host the user allowed this session: on any other host they are refused, and navigate \
    with the page's address asks the user.";

/// One tool call, its arguments read.
#[derive(Debug, Clone, PartialEq)]
pub enum PreviewTool {
    Navigate {
        url: String,
    },
    ReadPage {
        max_chars: u32,
    },
    Click {
        target: Target,
    },
    Type {
        target: Target,
        text: String,
        submit: bool,
    },
    Screenshot,
    Console {
        errors_only: bool,
    },
    RunScript {
        code: String,
    },
}

/// The element a click or a typing goes to.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// A ref `read_page` gave.
    Ref(u32),
    Selector(String),
    /// CSS pixels from the top left of what the page shows (as scrolled), as `elementFromPoint`
    /// reads them.
    Point {
        x: f64,
        y: f64,
    },
}

/// What the shell's run of a call came to.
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
}

/// What the server makes of one JSON-RPC message.
#[derive(Debug, Clone, PartialEq)]
pub enum Handled {
    /// The reply, ready to send.
    Reply(Value),
    /// A tool call to run: the reply waits for its [`Outcome`] (made with [`result`]).
    Call { id: Value, tool: PreviewTool },
    /// The CLI gave up on the request `id` (Stop, say): the reply to send now, and the call it
    /// drops.
    Cancelled { reply: Value, id: Value },
}

/// Reads one message from the CLI.
pub fn handle(message: &Value) -> Handled {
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
                    "serverInfo": {"name": SERVER, "version": env!("CARGO_PKG_VERSION")},
                    "instructions": INSTRUCTIONS,
                }),
            ))
        }
        "ping" => Handled::Reply(ok(&id, json!({}))),
        "tools/list" => Handled::Reply(ok(&id, json!({"tools": tools()}))),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match tool(name, &args) {
                Ok(tool) => Handled::Call { id, tool },
                Err(why) => Handled::Reply(result(&id, &Outcome::Error(why))),
            }
        }
        other => Handled::Reply(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": -32601, "message": format!("Hive's preview server has no method {other}")},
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
    };
    ok(id, body)
}

/// Reads a call's arguments, or says what is wrong with them.
fn tool(name: &str, args: &Value) -> Result<PreviewTool, String> {
    let text = |key: &str| args.get(key).and_then(Value::as_str);
    let flag = |key: &str| args.get(key).and_then(Value::as_bool).unwrap_or(false);
    Ok(match name {
        "navigate" => {
            let url = text("url").ok_or("navigate needs a url")?;
            web_address(url)?;
            PreviewTool::Navigate {
                url: url.trim().to_owned(),
            }
        }
        "read_page" => PreviewTool::ReadPage {
            max_chars: match args.get("max_chars") {
                None | Some(Value::Null) => READ_CHARS,
                Some(n) => n
                    .as_u64()
                    .filter(|&n| n > 0)
                    .ok_or("max_chars is a whole number above 0")?
                    .min(u64::from(READ_CHARS_MAX)) as u32,
            },
        },
        "click" => PreviewTool::Click {
            target: target(args)?,
        },
        "type" => PreviewTool::Type {
            target: target(args)?,
            text: text("text")
                .ok_or("type needs the text to type")?
                .to_owned(),
            submit: flag("submit"),
        },
        "screenshot" => PreviewTool::Screenshot,
        "console" => PreviewTool::Console {
            errors_only: flag("errors_only"),
        },
        "run_script" => PreviewTool::RunScript {
            code: text("code")
                .ok_or("run_script needs the code to run")?
                .to_owned(),
        },
        other => return Err(format!("Hive's preview server has no tool {other}")),
    })
}

/// The element a call names: one of a ref, a selector, or a point.
fn target(args: &Value) -> Result<Target, String> {
    let reference = args.get("ref").filter(|v| !v.is_null());
    let selector = args.get("selector").and_then(Value::as_str);
    let point = (args.get("x"), args.get("y"));
    let given = [
        reference.is_some(),
        selector.is_some(),
        point.0.is_some() || point.1.is_some(),
    ];
    if given.iter().filter(|g| **g).count() != 1 {
        return Err(
            "name the element one way: a ref from read_page, a CSS selector, or x and y".into(),
        );
    }
    if let Some(r) = reference {
        let r = r
            .as_u64()
            .and_then(|r| u32::try_from(r).ok())
            .ok_or("a ref is the number read_page gave")?;
        return Ok(Target::Ref(r));
    }
    if let Some(s) = selector {
        return Ok(Target::Selector(s.to_owned()));
    }
    match (
        point.0.and_then(Value::as_f64),
        point.1.and_then(Value::as_f64),
    ) {
        (Some(x), Some(y)) if x.is_finite() && y.is_finite() && x >= 0.0 && y >= 0.0 => {
            Ok(Target::Point { x, y })
        }
        _ => Err("x and y are both numbers, 0 or more".into()),
    }
}

/// The address read as the browser will read it, refused unless it is http or https with a
/// host. Answers the parsed address.
fn web_address(address: &str) -> Result<url::Url, String> {
    let parsed = url::Url::parse(address.trim()).map_err(|e| {
        format!(
            "{} is not an address the preview can open: {e}",
            address.trim()
        )
    })?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(format!(
            "{} is not an http or https address",
            address.trim()
        ));
    }
    Ok(parsed)
}

/// The host a web address opens, as the browser reads it (lowercase; an IPv6 address in
/// brackets), or `None` for one that is not http or https.
pub fn host(address: &str) -> Option<String> {
    web_address(address).ok()?.host_str().map(str::to_owned)
}

/// Whether an address is on this machine, where a session may go without asking: localhost, a
/// name under `.localhost`, 127.0.0.1 or `[::1]`.
pub fn is_local(address: &str) -> bool {
    host(address).is_some_and(|h| {
        let h = h.trim_end_matches('.');
        h == "localhost" || h.ends_with(".localhost") || h == "127.0.0.1" || h == "[::1]"
    })
}

/// The hosts a session's preview tools may act on (7b.6 review finding 2, decided 2026-10-28):
/// a page on this machine always; elsewhere a host the user allowed on a site card, or any host
/// once the user chose Always allow for the session. Each call carries them, and the shell checks
/// the page against them in the page itself, so a click, a form or a script that took the page
/// elsewhere gives the session nothing there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hosts {
    Any,
    Only(BTreeSet<String>),
}

impl Hosts {
    /// Whether the session may open or act on a page at `address`.
    pub fn allows(&self, address: &str) -> bool {
        is_local(address)
            || match self {
                Self::Any => true,
                Self::Only(hosts) => host(address).is_some_and(|h| hosts.contains(&h)),
            }
    }

    /// The host of a page at `address` the session may not act on, or `None` when it may, or when
    /// the address is not http or https: the shell's check of the page's address as WebView2
    /// holds it, before and after each call, which no script of the page can reach (7b.6
    /// re-review RR1). WebView2 says a failed load's own address for its error page, so an error
    /// page for a host the session may not open is refused too.
    pub fn refuses(&self, address: &str) -> Option<String> {
        let host = host(address)?;
        (!self.allows(address)).then_some(host)
    }

    /// The hosts as the page script takes them: `None` for any.
    pub fn listed(&self) -> Option<Vec<&str>> {
        match self {
            Self::Any => None,
            Self::Only(hosts) => Some(hosts.iter().map(String::as_str).collect()),
        }
    }
}

/// The tools, as `tools/list` answers them.
fn tools() -> Value {
    let element = json!({
        "ref": {"type": "integer", "description": "The element's ref, from read_page."},
        "selector": {"type": "string", "description": "A CSS selector; its first match."},
        "x": {"type": "number", "description": "CSS pixels from the left edge of what the page shows (as scrolled); the screenshot says how its picture's pixels meet them."},
        "y": {"type": "number", "description": "CSS pixels from the top edge of what the page shows (as scrolled)."},
    });
    let with = |extra: Value| {
        let mut props = element.clone();
        props
            .as_object_mut()
            .expect("an object")
            .extend(extra.as_object().expect("an object").clone());
        props
    };
    json!([
        {
            "name": "navigate",
            "description": "Open an http or https address in this project's preview page, beside \
                the session in Hive, and wait for it to load (up to 30 s). Answers the address it \
                ended at and the page's title. A local address (localhost, 127.0.0.1, [::1], \
                *.localhost) opens at once; the first visit to any other host asks the user.",
            "inputSchema": {
                "type": "object",
                "properties": {"url": {"type": "string", "description": "The address to open."}},
                "required": ["url"],
            },
        },
        {
            "name": "read_page",
            "description": "The preview page's address, title and visible text, then its links, \
                buttons and fields, each with a ref that click and type take. Text past \
                max_chars is cut.",
            "inputSchema": {
                "type": "object",
                "properties": {"max_chars": {
                    "type": "integer",
                    "description": format!("The most text to answer (default {READ_CHARS}, at most {READ_CHARS_MAX})."),
                }},
            },
        },
        {
            "name": "click",
            "description": "Click an element of the preview page: by its ref from read_page, by \
                CSS selector, or at a point. The click comes from a script (an untrusted event), \
                which most pages take.",
            "inputSchema": {"type": "object", "properties": element},
        },
        {
            "name": "type",
            "description": "Put text into a field of the preview page, replacing what it holds, \
                as typing would; with submit, then submit the field's form.",
            "inputSchema": {
                "type": "object",
                "properties": with(json!({
                    "text": {"type": "string", "description": "The text to put in."},
                    "submit": {"type": "boolean", "description": "Submit the field's form after."},
                })),
                "required": ["text"],
            },
        },
        {
            "name": "screenshot",
            "description": "A picture of the preview page as it is drawn, as a PNG.",
            "inputSchema": {"type": "object", "properties": {}},
        },
        {
            "name": "console",
            "description": "What the preview page wrote to its console, and its uncaught errors, \
                since it loaded (the last 200).",
            "inputSchema": {
                "type": "object",
                "properties": {"errors_only": {"type": "boolean", "description": "Only errors."}},
            },
        },
        {
            "name": "run_script",
            "description": "Run JavaScript in the preview page and answer its value as JSON; a \
                promise is waited for (up to 10 s). Only on a local page (localhost and the like).",
            "inputSchema": {
                "type": "object",
                "properties": {"code": {"type": "string", "description": "The script: its last expression is the answer."}},
                "required": ["code"],
            },
        },
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, arguments: Value) -> Handled {
        handle(&json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call",
                       "params": {"name": name, "arguments": arguments}}))
    }

    fn refused(handled: Handled) -> String {
        let Handled::Reply(reply) = handled else {
            panic!("a reply: {handled:?}")
        };
        assert_eq!(reply["result"]["isError"], true, "{reply}");
        reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn the_handshake_answers_as_p36_recorded_and_lists_seven_tools() {
        let Handled::Reply(init) =
            handle(&json!({"method": "initialize", "jsonrpc": "2.0", "id": 0,
            "params": {"protocolVersion": "2025-11-25", "capabilities": {}}}))
        else {
            panic!("a reply")
        };
        assert_eq!(init["id"], 0);
        assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
        assert_eq!(init["result"]["serverInfo"]["name"], SERVER);
        assert_eq!(init["result"]["capabilities"], json!({"tools": {}}));
        assert_eq!(
            handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})),
            Handled::Reply(json!({"jsonrpc": "2.0", "result": {}}))
        );
        let Handled::Reply(list) =
            handle(&json!({"method": "tools/list", "jsonrpc": "2.0", "id": 1}))
        else {
            panic!("a reply")
        };
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "navigate",
                "read_page",
                "click",
                "type",
                "screenshot",
                "console",
                "run_script"
            ]
        );
        for tool in list["result"]["tools"].as_array().unwrap() {
            assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
        }
    }

    #[test]
    fn a_method_the_server_lacks_is_a_json_rpc_error_and_a_cancel_names_its_call() {
        let Handled::Reply(reply) =
            handle(&json!({"jsonrpc": "2.0", "id": 3, "method": "resources/list"}))
        else {
            panic!("a reply")
        };
        assert_eq!(reply["error"]["code"], -32601);
        assert_eq!(
            handle(
                &json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                           "params": {"requestId": 4, "reason": "aborted"}})
            ),
            Handled::Cancelled {
                reply: json!({"jsonrpc": "2.0", "result": {}}),
                id: json!(4)
            }
        );
    }

    #[test]
    fn calls_read_their_arguments() {
        assert_eq!(
            call("navigate", json!({"url": " http://localhost:5173/ "})),
            Handled::Call {
                id: json!(7),
                tool: PreviewTool::Navigate {
                    url: "http://localhost:5173/".into()
                }
            }
        );
        let tool = |name, args| match call(name, args) {
            Handled::Call { tool, .. } => tool,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            tool("read_page", json!({})),
            PreviewTool::ReadPage {
                max_chars: READ_CHARS
            }
        );
        assert_eq!(
            tool("read_page", json!({"max_chars": 10_000_000})),
            PreviewTool::ReadPage {
                max_chars: READ_CHARS_MAX
            }
        );
        assert_eq!(
            tool("click", json!({"ref": 12})),
            PreviewTool::Click {
                target: Target::Ref(12)
            }
        );
        assert_eq!(
            tool("click", json!({"x": 10.5, "y": 0})),
            PreviewTool::Click {
                target: Target::Point { x: 10.5, y: 0.0 }
            }
        );
        assert_eq!(
            tool(
                "type",
                json!({"selector": "#q", "text": "hives", "submit": true})
            ),
            PreviewTool::Type {
                target: Target::Selector("#q".into()),
                text: "hives".into(),
                submit: true
            }
        );
        assert_eq!(tool("screenshot", json!({})), PreviewTool::Screenshot);
        assert_eq!(
            tool("console", json!({"errors_only": true})),
            PreviewTool::Console { errors_only: true }
        );
        assert_eq!(
            tool("run_script", json!({"code": "1 + 1"})),
            PreviewTool::RunScript {
                code: "1 + 1".into()
            }
        );
    }

    #[test]
    fn calls_with_arguments_that_do_not_read_say_why_to_the_model() {
        for (name, args, why) in [
            ("navigate", json!({}), "needs a url"),
            (
                "navigate",
                json!({"url": "file:///c:/x"}),
                "not an http or https",
            ),
            (
                "navigate",
                json!({"url": "javascript:alert(1)"}),
                "not an http or https",
            ),
            (
                "navigate",
                json!({"url": "localhost:5173"}),
                "not an http or https",
            ),
            ("navigate", json!({"url": "http://"}), "not an address"),
            ("read_page", json!({"max_chars": 0}), "above 0"),
            ("read_page", json!({"max_chars": "lots"}), "above 0"),
            ("click", json!({}), "one way"),
            ("click", json!({"ref": 1, "selector": "a"}), "one way"),
            ("click", json!({"ref": -1}), "the number read_page gave"),
            ("click", json!({"x": 3}), "both numbers"),
            ("click", json!({"x": -1, "y": 2}), "both numbers"),
            ("type", json!({"ref": 2}), "the text to type"),
            ("run_script", json!({}), "the code to run"),
            ("teleport", json!({}), "no tool teleport"),
        ] {
            let text = refused(call(name, args.clone()));
            assert!(text.contains(why), "{name} {args}: {text}");
        }
    }

    #[test]
    fn an_outcome_is_the_calls_result() {
        assert_eq!(
            result(&json!(2), &Outcome::Text("Loaded".into())),
            json!({"jsonrpc": "2.0", "id": 2, "result": {"content": [{"type": "text", "text": "Loaded"}]}})
        );
        let image = result(
            &json!(3),
            &Outcome::Image {
                png_base64: "iVBO".into(),
                text: "16 x 16".into(),
            },
        );
        assert_eq!(
            image["result"]["content"][0],
            json!({"type": "image", "data": "iVBO", "mimeType": "image/png"})
        );
        assert_eq!(image["result"]["content"][1]["text"], "16 x 16");
        let error = result(&json!(4), &Outcome::Error("no page".into()));
        assert_eq!(error["result"]["isError"], true);
    }

    #[test]
    fn local_means_this_machine_as_the_browser_reads_the_address() {
        for local in [
            "http://localhost:5173/",
            "https://LOCALHOST/x",
            "http://localhost./",
            "http://app.localhost:3000/",
            "http://127.0.0.1:8080/",
            "http://[::1]:3000/",
            "http://user:pw@localhost/",
            // The browser reads a backslash as a slash: the host is localhost.
            "http://localhost\\@evil.example/",
        ] {
            assert!(is_local(local), "{local}");
        }
        for elsewhere in [
            "https://example.com/",
            // The part before @ is a user name; the host is after it.
            "http://localhost@evil.example/",
            "http://localhost:80@evil.example/",
            "http://localhost.evil.example/",
            "http://evil.example/localhost",
            "http://127.0.0.1.evil.example/",
            "http://evil.example?localhost",
            "http://evil.example#@localhost",
            "file:///c:/localhost",
            "not an address",
        ] {
            assert!(!is_local(elsewhere), "{elsewhere}");
        }
        assert_eq!(
            host("https://Example.COM:8443/a"),
            Some("example.com".into())
        );
        assert_eq!(
            host("http://localhost@evil.example/"),
            Some("evil.example".into())
        );
        assert_eq!(host("mailto:dev@hive.localhost"), None);
    }
}
