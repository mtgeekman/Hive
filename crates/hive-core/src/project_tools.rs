//! The project's notes as tools for Hive's own `claude` processes (Phase 7b.7, item 43, decided
//! 2026-10-28): a second tool server beside the preview's, named `hive-project` so a user's own
//! server called `notes` or `project` cannot take its place (probe p37 on 2.1.311: the CLI takes
//! both in one `initialize`). Reading the notes and the wiki link needs nothing; a change to either
//! is a proposal, which the user accepts or declines on a card in the chat (the engine's
//! [`crate::engine::ProposalCard`]), and nothing is written before Accept. This module is the
//! server's words: its tools, each call's arguments read into a [`ProjectTool`], and what each
//! answer tells the model; the engine runs the calls on the notes store it shares with the window
//! state.

use serde_json::{Value, json};

use crate::engine::Proposed;
use crate::host_server::{self, Outcome, Server};
use crate::notes::{NOTE_MAX_CHARS, NotesStore, ProjectNotes, check_link};

/// The server's name: its tools are `mcp__hive-project__<tool>`.
pub const SERVER: &str = "hive-project";

/// What the server tells the model about itself (MCP's `instructions`).
const INSTRUCTIONS: &str = "These tools read and change the notes the user keeps on this \
    project in Hive: Markdown about where the project stands, and a link to the project's main \
    wiki page. Reading needs nothing. A change is a proposal: the user sees it beside what it \
    replaces on a card in Hive, and the call answers once they accept or decline it. Propose the \
    whole new text, built on what read_notes gave.";

/// One tool call, its arguments read.
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectTool {
    ReadNotes,
    /// The whole new text of the notes.
    ProposeNotes {
        text: String,
    },
    /// A new wiki link, or none to remove it.
    ProposeLink {
        link: Option<String>,
    },
}

/// What the server makes of one JSON-RPC message.
pub type Handled = host_server::Handled<ProjectTool>;

const PROJECT: Server<ProjectTool> = Server {
    name: SERVER,
    instructions: INSTRUCTIONS,
    tools,
    read: tool,
};

/// Reads one message from the CLI.
pub fn handle(message: &Value) -> Handled {
    host_server::handle(message, &PROJECT)
}

/// Reads a call's arguments, or says what is wrong with them. A proposal is checked as the notes
/// panel checks the user's own change, so one the store would refuse never reaches a card.
fn tool(name: &str, args: &Value) -> Result<ProjectTool, String> {
    let text = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{name} needs {key}, a string."))
    };
    Ok(match name {
        "read_notes" => ProjectTool::ReadNotes,
        "propose_notes" => {
            let text = text("text")?;
            let chars = text.chars().count();
            if chars > NOTE_MAX_CHARS {
                return Err(format!(
                    "A project's notes are at most {NOTE_MAX_CHARS} characters; this text has \
                     {chars}."
                ));
            }
            ProjectTool::ProposeNotes {
                text: text.to_owned(),
            }
        }
        "propose_wiki_link" => ProjectTool::ProposeLink {
            link: check_link(text("link")?)?,
        },
        other => return Err(format!("Hive's project server has no tool {other}")),
    })
}

/// What `read_notes` answers: the link first, as it is short, then the notes as kept.
pub fn notes_text(notes: &ProjectNotes) -> String {
    let link = notes.link.as_deref().unwrap_or("none");
    if notes.text.is_empty() {
        format!("Wiki link: {link}\n\nNotes: none yet.")
    } else {
        format!("Wiki link: {link}\n\nNotes (Markdown):\n{}", notes.text)
    }
}

/// What the model is told when a proposal changes nothing.
pub const UNCHANGED: &str = "The notes already read so: there is nothing to propose.";

/// The answer to a proposal accepted after the notes changed under it: nothing is written.
const STALE: &str = "The notes changed after this proposal (the user edited them), so nothing \
    was written. Read them again before proposing a change.";

/// How a proposal the user answered came out.
#[derive(Debug, Clone, PartialEq)]
pub struct Settled {
    /// The call's answer, which the model is told.
    pub outcome: Outcome,
    /// The project's notes as they now are, when the change was taken.
    pub saved: Option<ProjectNotes>,
    /// What the user is told: nothing was written because the notes changed meanwhile, or the
    /// change holds for this run but was not saved.
    pub problem: Option<String>,
}

/// Settles a proposal on the store (Phase 7b.7). Declined, nothing changes. Accepted, the change
/// is written through [`NotesStore::keep`], as the notes panel writes, unless what it replaces
/// changed since it was proposed: then nothing is, and both the model and the user are told.
pub fn settle(store: &mut NotesStore, project: &str, change: &Proposed, accept: bool) -> Settled {
    let what = match change {
        Proposed::Notes { .. } => "notes are",
        Proposed::Link { .. } => "wiki link is",
    };
    let told = |text: String| Settled {
        outcome: Outcome::Text(text),
        saved: None,
        problem: None,
    };
    if !accept {
        return told(format!(
            "The user declined the change. The {what} unchanged."
        ));
    }
    let now = store.get(project);
    let (text, link) = match change {
        Proposed::Notes { before, after } if *before == now.text => {
            (after.clone(), now.link.clone())
        }
        Proposed::Link { before, after } if *before == now.link => {
            (now.text.clone(), after.clone())
        }
        _ => {
            return Settled {
                problem: Some(
                    "The notes changed after the session proposed this, so nothing was written; \
                     the session was told."
                        .into(),
                ),
                ..told(STALE.into())
            };
        }
    };
    match store.keep(project, text, link.as_deref().unwrap_or("")) {
        Ok(kept) => Settled {
            saved: Some(kept),
            ..told(format!("The user accepted: the {what} saved."))
        },
        // The store holds a change it could not save for the rest of the run; one it refused,
        // it does not hold (the proposal was checked as the store checks, so this is unlikely).
        Err(why) => {
            let held = store.get(project);
            if held == now {
                Settled {
                    outcome: Outcome::Error(format!("Hive could not take the change: {why}")),
                    saved: None,
                    problem: Some(why),
                }
            } else {
                Settled {
                    outcome: Outcome::Text(format!(
                        "The user accepted. The change holds until Hive closes, but Hive could \
                         not save it: {why}"
                    )),
                    saved: Some(held),
                    problem: Some(why),
                }
            }
        }
    }
}

/// The tools, as `tools/list` answers them.
fn tools() -> Value {
    json!([
        {
            "name": "read_notes",
            "description": "The user's notes on this project (Markdown) and the link to its main \
                wiki page.",
            "inputSchema": {"type": "object", "properties": {}},
        },
        {
            "name": "propose_notes",
            "description": format!(
                "Propose new text for the project's notes: the whole text, Markdown, at most \
                 {NOTE_MAX_CHARS} characters. The user accepts or declines it on a card in Hive; \
                 the call answers which, and nothing changes until they accept."
            ),
            "inputSchema": {
                "type": "object",
                "properties": {"text": {"type": "string", "description": "The whole new text of the notes."}},
                "required": ["text"],
            },
        },
        {
            "name": "propose_wiki_link",
            "description": "Propose a new link to the project's main wiki page: an http or https \
                address, or an empty string to remove the link. The user accepts or declines it \
                on a card in Hive; the call answers which.",
            "inputSchema": {
                "type": "object",
                "properties": {"link": {"type": "string", "description": "The address, or empty to remove the link."}},
                "required": ["link"],
            },
        },
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, arguments: Value) -> Handled {
        handle(&json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call",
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
    fn the_handshake_names_the_project_server_and_lists_three_tools() {
        let Handled::Reply(init) =
            handle(&json!({"method": "initialize", "jsonrpc": "2.0", "id": 0,
            "params": {"protocolVersion": "2025-11-25", "capabilities": {}}}))
        else {
            panic!("a reply")
        };
        assert_eq!(init["result"]["serverInfo"]["name"], "hive-project");
        assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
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
        assert_eq!(names, ["read_notes", "propose_notes", "propose_wiki_link"]);
    }

    #[test]
    fn calls_read_their_arguments() {
        assert_eq!(
            call("read_notes", json!({})),
            Handled::Call {
                id: json!(9),
                tool: ProjectTool::ReadNotes
            }
        );
        assert_eq!(
            call("propose_notes", json!({"text": "# Now\n- probe done"})),
            Handled::Call {
                id: json!(9),
                tool: ProjectTool::ProposeNotes {
                    text: "# Now\n- probe done".into()
                }
            }
        );
        assert_eq!(
            call(
                "propose_wiki_link",
                json!({"link": " https://wiki.example/p "})
            ),
            Handled::Call {
                id: json!(9),
                tool: ProjectTool::ProposeLink {
                    link: Some("https://wiki.example/p".into())
                }
            }
        );
        assert_eq!(
            call("propose_wiki_link", json!({"link": ""})),
            Handled::Call {
                id: json!(9),
                tool: ProjectTool::ProposeLink { link: None }
            }
        );
    }

    #[test]
    fn a_proposal_the_store_would_refuse_never_reaches_a_card() {
        assert!(refused(call("propose_notes", json!({}))).contains("needs text"));
        let long = "n".repeat(NOTE_MAX_CHARS + 1);
        assert!(refused(call("propose_notes", json!({"text": long}))).contains("at most"));
        assert!(
            refused(call("propose_wiki_link", json!({"link": "file:///C:/x"})))
                .contains("not an http or https address")
        );
        assert!(refused(call("delete_notes", json!({}))).contains("no tool delete_notes"));
    }

    fn store_with(text: &str, link: Option<&str>) -> (tempfile::TempDir, NotesStore) {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = NotesStore::load(dir.path());
        store
            .keep("E:\\m", text.into(), link.unwrap_or(""))
            .unwrap();
        (dir, store)
    }

    fn told(settled: &Settled) -> &str {
        match &settled.outcome {
            Outcome::Text(text) | Outcome::Error(text) => text,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_accepted_proposal_is_written_and_a_declined_one_is_not() {
        let (dir, mut store) = store_with("# Old", Some("https://wiki.example/m"));
        let notes = Proposed::Notes {
            before: "# Old".into(),
            after: "# New".into(),
        };
        let declined = settle(&mut store, "E:\\m", &notes, false);
        assert_eq!(
            told(&declined),
            "The user declined the change. The notes are unchanged."
        );
        assert_eq!((declined.saved, declined.problem), (None, None));
        assert_eq!(store.get("E:\\m").text, "# Old");

        let accepted = settle(&mut store, "E:\\m", &notes, true);
        assert_eq!(told(&accepted), "The user accepted: the notes are saved.");
        let saved = accepted.saved.unwrap();
        assert_eq!(saved.text, "# New");
        assert_eq!(
            saved.link.as_deref(),
            Some("https://wiki.example/m"),
            "the link stays"
        );
        assert_eq!(
            NotesStore::load(dir.path()).0.get("E:\\m"),
            saved,
            "written to the file"
        );

        let link = Proposed::Link {
            before: Some("https://wiki.example/m".into()),
            after: None,
        };
        let removed = settle(&mut store, "E:\\m", &link, true);
        assert_eq!(told(&removed), "The user accepted: the wiki link is saved.");
        assert_eq!(store.get("E:\\m").link, None);
        assert_eq!(store.get("E:\\m").text, "# New", "the text stays");
    }

    #[test]
    fn accept_writes_nothing_when_the_notes_changed_since_the_proposal() {
        let (_dir, mut store) = store_with("# Edited by the user", None);
        let notes = Proposed::Notes {
            before: "# Old".into(),
            after: "# New".into(),
        };
        let stale = settle(&mut store, "E:\\m", &notes, true);
        assert!(told(&stale).starts_with("The notes changed after this proposal"));
        assert_eq!(stale.saved, None);
        assert!(stale.problem.unwrap().contains("nothing was written"));
        assert_eq!(store.get("E:\\m").text, "# Edited by the user");

        let link = Proposed::Link {
            before: Some("https://wiki.example/old".into()),
            after: Some("https://wiki.example/new".into()),
        };
        assert_eq!(settle(&mut store, "E:\\m", &link, true).saved, None);
        assert_eq!(store.get("E:\\m").link, None);
    }

    #[test]
    fn read_notes_answers_the_link_then_the_notes() {
        let none = notes_text(&ProjectNotes::default());
        assert_eq!(none, "Wiki link: none\n\nNotes: none yet.");
        let some = notes_text(&ProjectNotes {
            text: "# Marigold".into(),
            link: Some("https://wiki.example/m".into()),
        });
        assert_eq!(
            some,
            "Wiki link: https://wiki.example/m\n\nNotes (Markdown):\n# Marigold"
        );
    }
}
