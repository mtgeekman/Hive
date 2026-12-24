//! What an agent is served: `usage_limits` (7b.51, [`crate::usage_limits`]), and
//! `message_parent` (the user's request of 2026-12-16), which
//! leaves a message for the session that started it, in a mailbox the owner keeps. Nothing starts
//! on the parent's side: its `agent_status` reads the messages, and a wait on the agent returns
//! with them. Served to an agent whatever its mode, since it writes nothing but the mailbox: on
//! Codex as a dynamic tool, on Antigravity through the bridge, and on Claude (a local server's)
//! as an SDK server named in its initialize, which `--tools` leaves to the model (probe p56,
//! 2.1.353, 2026-12-20).

use serde_json::{Value, json};

use crate::host_server::{self, Handled, Server};

/// The server's name, a namespace of its own.
pub const SERVER: &str = "hive-agent";

/// The most of one message kept, in characters.
pub const MESSAGE_CHARS: usize = 4_000;

/// The most messages kept unread: past it, the oldest go, and the parent is told how many.
pub const KEEP: usize = 20;

/// One tool call, its arguments read.
#[derive(Debug, Clone, PartialEq)]
pub enum AgentTool {
    /// `message_parent`'s text.
    Message(String),
    /// `usage_limits`, on the engine named or the agent's own.
    Limits(Option<crate::usage_limits::LimitsOf>),
}

const INSTRUCTIONS: &str = "Another session in Hive started you as an agent. message_parent leaves it \
    a message, read when it next checks on you or your turn ends; expect no answer. Your final \
    reply reaches it anyway: write only what it should know before then.";

fn tools() -> Value {
    json!([{
        "name": "message_parent",
        "description": "Leave the session that started you a message: a question, or progress.",
        "inputSchema": {"type": "object", "properties": {
            "text": {"type": "string"},
        }, "required": ["text"]},
    }, crate::usage_limits::agent_tool()])
}

/// Reads a call: `message_parent`'s text is cut at [`MESSAGE_CHARS`].
fn read(name: &str, args: &Value) -> Result<AgentTool, String> {
    if name == crate::usage_limits::TOOL {
        return crate::usage_limits::read_call(args).map(AgentTool::Limits);
    }
    if name != "message_parent" {
        return Err(format!("{SERVER} has no tool named {name}."));
    }
    let text = args
        .get("text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or("message_parent's text is the message.")?;
    Ok(AgentTool::Message(
        text.chars().take(MESSAGE_CHARS).collect(),
    ))
}

const AGENT: Server<'static, AgentTool> = Server {
    name: SERVER,
    instructions: INSTRUCTIONS,
    tools: &tools,
    read: &read,
};

/// What the server makes of one JSON-RPC message.
pub fn handle(message: &Value) -> Handled<AgentTool> {
    host_server::handle(message, &AGENT)
}

/// The tools as Codex takes them, one namespace.
pub fn codex_tools() -> Value {
    host_server::codex_namespace(&AGENT, INSTRUCTIONS)
}

/// What the agent's call answers once its message is kept.
pub const SENT: &str = "Left for the session that started you; it reads it when it next checks on you, or as your turn ends.";

/// What a mailbox holds: the messages unread, oldest first, and how many went unread past
/// [`KEEP`].
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Inbox {
    pub unread: Vec<String>,
    pub dropped: usize,
}

impl Inbox {
    /// Keeps `text`, the oldest going past [`KEEP`].
    pub fn push(&mut self, text: String) {
        self.unread.push(text);
        if self.unread.len() > KEEP {
            let over = self.unread.len() - KEEP;
            self.unread.drain(..over);
            self.dropped += over;
        }
    }

    /// The messages as the parent reads them, the inbox emptied; `None` with none.
    pub fn take_text(&mut self) -> Option<String> {
        if self.unread.is_empty() {
            return None;
        }
        let mut out = String::from("\n\nIt wrote to you:");
        if self.dropped > 0 {
            out.push_str(&format!(
                " ({} earlier message{} went unread, past the {KEEP} kept)",
                self.dropped,
                if self.dropped == 1 { "" } else { "s" }
            ));
        }
        for text in self.unread.drain(..) {
            out.push_str(&format!("\n\n{text}"));
        }
        self.dropped = 0;
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_reads_its_text_cut_and_refuses_an_empty_one() {
        let call = |args: Value| {
            handle(&json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call",
                "params": {"name": "message_parent", "arguments": args}}))
        };
        assert_eq!(
            call(json!({"text": "  Which folder?  "})),
            Handled::Call {
                id: json!(4),
                tool: AgentTool::Message("Which folder?".into())
            }
        );
        let Handled::Call {
            tool: AgentTool::Message(tool),
            ..
        } = call(json!({"text": "x".repeat(MESSAGE_CHARS + 9)}))
        else {
            panic!("a call")
        };
        assert_eq!(tool.chars().count(), MESSAGE_CHARS);
        assert!(matches!(call(json!({"text": " "})), Handled::Reply(_)));
        let Handled::Reply(listed) =
            handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
        else {
            panic!("a list")
        };
        assert_eq!(listed["result"]["tools"][0]["name"], "message_parent");
        assert_eq!(codex_tools()["name"], SERVER);
    }

    #[test]
    fn an_inbox_keeps_the_newest_and_says_how_many_went() {
        let mut inbox = Inbox::default();
        assert_eq!(inbox.take_text(), None);
        for n in 0..KEEP + 2 {
            inbox.push(format!("m{n}"));
        }
        let text = inbox.take_text().unwrap();
        assert!(text.contains("2 earlier messages went unread"), "{text}");
        assert!(
            !text.contains("\n\nm1\n") && !text.ends_with("m1"),
            "{text}"
        );
        assert!(
            text.contains("m2") && text.ends_with(&format!("m{}", KEEP + 1)),
            "{text}"
        );
        assert_eq!(inbox, Inbox::default(), "read, it is empty");
        inbox.push("again".into());
        let text = inbox.take_text().unwrap();
        assert!(!text.contains("went unread"), "{text}");
    }
}
