//! The tools Hive serves its sessions, as Settings lists them for the user (the user's request of
//! 2026-12-19): each tool's server, a plain line of what it does, the description the model reads
//! (from the same lists the sessions are served), who is served it, when, and whether it asks the
//! user. A test holds the plain lines to the tools served, so a tool added without one, or one
//! gone, fails it.

use serde::Serialize;
use serde_json::{Value, json};
use ts_rs::TS;

use crate::host_server::Handled;

/// What kind of session a tool is served to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Holder {
    /// A Claude Code session in a project.
    Claude,
    /// A Codex session in a project.
    Codex,
    /// An Antigravity session in a project.
    Antigravity,
    /// A chat: a Claude session in no project.
    Chat,
    /// An agent a session started, on any engine.
    Agent,
}

/// The Settings switch a tool is served under; off, no session is served it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ToolSwitch {
    /// Features' Preview.
    Preview,
    /// Features' Notes.
    Notes,
    /// Features' Commands.
    Commands,
    /// Features' Task lists.
    Tasks,
}

/// One tool, as Settings lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ToolEntry {
    pub name: String,
    /// What it does, for the user.
    pub plain: String,
    /// The description the model reads.
    pub model: String,
    /// Who is served it.
    pub holders: Vec<Holder>,
    /// The switch it is served under, if any.
    #[ts(optional = nullable)]
    pub switch: Option<ToolSwitch>,
    /// What else it is served only while, in words, if anything.
    #[ts(optional = nullable)]
    pub only_while: Option<String>,
    /// Whether, and when, it asks the user.
    pub asks: String,
}

/// One of Hive's tool servers, as Settings lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ToolServer {
    pub name: String,
    pub about: String,
    pub tools: Vec<ToolEntry>,
}

const SESSIONS: &[Holder] = &[Holder::Claude, Holder::Codex, Holder::Antigravity];
const SESSIONS_AND_CHATS: &[Holder] = &[
    Holder::Claude,
    Holder::Codex,
    Holder::Antigravity,
    Holder::Chat,
];
const AGENTS: &[Holder] = &[Holder::Agent];

const NEVER: &str = "Never.";
const CARD: &str = "Always, on a card; nothing changes before you accept.";
const SITE: &str = "Only for a site off this machine, or a file outside the project, on a card.";

const AGENTS_WHILE: &str = "a model server is set up in Local models, or Codex or Antigravity is \
                            installed";

/// The preview's tools: (name, plain line, asks).
const PREVIEW: &[(&str, &str, &str)] = &[
    (
        "navigate",
        "Opens a web address or a file in the project's preview pane.",
        SITE,
    ),
    (
        "read_page",
        "Reads the preview page's text, links, buttons and fields.",
        NEVER,
    ),
    (
        "click",
        "Clicks something on the preview page.",
        "Never, on a page the session may open.",
    ),
    (
        "type",
        "Types into a field on the preview page.",
        "Never, on a page the session may open.",
    ),
    ("screenshot", "Takes a picture of the preview page.", NEVER),
    (
        "viewport",
        "Lays the preview page out at a size, a phone's say.",
        NEVER,
    ),
    (
        "console",
        "Reads what the preview page wrote to its console, errors included.",
        NEVER,
    ),
    (
        "run_script",
        "Runs JavaScript in the preview page.",
        "Never; refused on any page not on this machine.",
    ),
    ("list_tabs", "Lists the project's preview tabs.", NEVER),
    (
        "open_tab",
        "Opens a page in a new preview tab, behind the one you see.",
        SITE,
    ),
    (
        "close_tab",
        "Closes a preview tab, one of yours included.",
        NEVER,
    ),
    ("switch_tab", "Shows you another preview tab.", NEVER),
];

/// The project's tools: (name, plain line, asks).
const PROJECT: &[(&str, &str, &str)] = &[
    (
        "read_notes",
        "Reads the project's notes and its wiki link.",
        NEVER,
    ),
    (
        "propose_notes",
        "Proposes new text for the project's notes.",
        CARD,
    ),
    (
        "propose_wiki_link",
        "Proposes a new link to the project's wiki page.",
        CARD,
    ),
    (
        "propose_repo_link",
        "Proposes a new link to the project's repository page.",
        CARD,
    ),
    (
        "list_commands",
        "Lists the project's commands, the ones Run in terminal types.",
        NEVER,
    ),
    (
        "propose_command",
        "Proposes a new command for the project, or a change to one.",
        CARD,
    ),
    (
        "propose_remove_command",
        "Proposes removing one of the project's commands.",
        CARD,
    ),
    (
        "list_skills",
        "Lists your skills: global, the project's and plugins'.",
        NEVER,
    ),
    (
        "list_agents",
        "Lists your subagent definitions: the project's, global and plugins'.",
        NEVER,
    ),
    (
        "outline_instructions",
        "Outlines a CLAUDE.md or skill file by its headings, with each section's size.",
        NEVER,
    ),
    (
        "read_instructions",
        "Reads a CLAUDE.md, a skill's file or an agent's file as Hive's editor holds it.",
        NEVER,
    ),
    (
        "propose_instructions",
        "Proposes new text for a CLAUDE.md, a skill's file or an agent's file, or a new agent.",
        CARD,
    ),
    (
        "read_highlighted",
        "Reads the text you highlighted in Hive's CLAUDE.md or skills editor.",
        NEVER,
    ),
    (
        "replace_highlighted",
        "Proposes new text for what you highlighted.",
        CARD,
    ),
    (
        "list_agent_models",
        "Lists what an agent can run on: your model servers, Codex's and Antigravity's models.",
        NEVER,
    ),
    (
        "start_agent",
        "Starts an agent on another model, in a session of its own you see in a tab.",
        "The first start in a session, on a card; Always allow there lets the rest go.",
    ),
    (
        "agent_status",
        "Says how an agent it started stands, its last reply, what it asks and what it wrote.",
        NEVER,
    ),
    (
        "message_agent",
        "Sends an agent it started a message, or answers its request where the project lets it.",
        NEVER,
    ),
    (
        "stop_agent",
        "Stops an agent it started; the agent's tab stays.",
        NEVER,
    ),
    (
        "compact_agent",
        "Compacts the conversation of an agent it started on one of your model servers.",
        NEVER,
    ),
    ("read_tasks", "Reads the project's task list.", NEVER),
    (
        "add_phase",
        "Adds a phase to the project's task list, as planned.",
        NEVER,
    ),
    (
        "update_phase",
        "Renames, moves or changes a phase.",
        "Only to make a phase active, on a card, unless the project lets sessions skip it.",
    ),
    ("add_task", "Adds an item to the task list.", NEVER),
    (
        "update_task",
        "Changes an item: its title, status, note, phase or place. It deletes nothing.",
        NEVER,
    ),
];

/// The agent's tool: (name, plain line, asks).
const AGENT: &[(&str, &str, &str)] = &[(
    "message_parent",
    "Leaves the session that started the agent a message, which it reads when it next checks.",
    NEVER,
)];

/// The tools a server lists, by name, with the description the model reads.
fn listed<T>(handled: Handled<T>) -> Vec<(String, String)> {
    let Handled::Reply(reply) = handled else {
        return Vec::new();
    };
    reply["result"]["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| {
            (
                t["name"].as_str().unwrap_or_default().to_owned(),
                t["description"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

fn list_message() -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})
}

/// Who a project tool is served to, under which switch, and only while what.
fn project_access(name: &str) -> (Vec<Holder>, Option<ToolSwitch>, Option<String>) {
    use crate::project_tools::{CHAT_TOOLS, COMMAND_TOOLS, NOTES_TOOLS};
    if NOTES_TOOLS.contains(&name) {
        (SESSIONS.to_vec(), Some(ToolSwitch::Notes), None)
    } else if COMMAND_TOOLS.contains(&name) {
        (SESSIONS.to_vec(), Some(ToolSwitch::Commands), None)
    } else if crate::tasks::TOOLS.contains(&name) {
        (SESSIONS.to_vec(), Some(ToolSwitch::Tasks), None)
    } else if crate::agent_runs::TOOLS.contains(&name) {
        (SESSIONS.to_vec(), None, Some(AGENTS_WHILE.to_owned()))
    } else if CHAT_TOOLS.contains(&name) {
        (SESSIONS_AND_CHATS.to_vec(), None, None)
    } else {
        (SESSIONS.to_vec(), None, None)
    }
}

fn entries(
    plain: &[(&str, &str, &str)],
    listed: Vec<(String, String)>,
    access: impl Fn(&str) -> (Vec<Holder>, Option<ToolSwitch>, Option<String>),
) -> Vec<ToolEntry> {
    plain
        .iter()
        .map(|(name, line, asks)| {
            let model = listed
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, d)| d.clone())
                .unwrap_or_default();
            let (holders, switch, only_while) = access(name);
            ToolEntry {
                name: (*name).to_owned(),
                plain: (*line).to_owned(),
                model,
                holders,
                switch,
                only_while,
                asks: (*asks).to_owned(),
            }
        })
        .collect()
}

/// Every tool Hive serves, by server.
pub fn catalog() -> Vec<ToolServer> {
    vec![
        ToolServer {
            name: crate::preview_tools::SERVER.to_owned(),
            about: "The preview pane beside a session: opening, reading and using its pages."
                .to_owned(),
            tools: entries(
                PREVIEW,
                listed(crate::preview_tools::handle(&list_message())),
                |_| (SESSIONS_AND_CHATS.to_vec(), Some(ToolSwitch::Preview), None),
            ),
        },
        ToolServer {
            name: crate::project_tools::SERVER.to_owned(),
            about: "What you keep on a project in Hive: its notes and commands, its task list, \
                    the CLAUDE.md, skills and agents editors, and agents on other models. A chat \
                    is served only the editors' tools, on the global files."
                .to_owned(),
            tools: entries(
                PROJECT,
                listed(crate::project_tools::handle(&list_message())),
                project_access,
            ),
        },
        ToolServer {
            name: crate::agent_tools::SERVER.to_owned(),
            about: "An agent's own tool: a message for the session that started it. A Codex or \
                    Antigravity agent is served no other of Hive's; a Claude agent on your model \
                    server started with everything has the preview's and the project's too."
                .to_owned(),
            tools: entries(
                AGENT,
                listed(crate::agent_tools::handle(&list_message())),
                |_| (AGENTS.to_vec(), None, None),
            ),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[(String, String)]) -> Vec<&str> {
        list.iter().map(|(n, _)| n.as_str()).collect()
    }

    fn plain_names<'a>(plain: &[(&'a str, &str, &str)]) -> Vec<&'a str> {
        plain.iter().map(|(n, _, _)| *n).collect()
    }

    /// Every tool a server lists has a plain line, in its order, and no line names a tool no
    /// longer served; each carries the description the model reads.
    #[test]
    fn every_tool_served_has_a_plain_line_and_its_description() {
        let served = [
            listed(crate::preview_tools::handle(&list_message())),
            listed(crate::project_tools::handle(&list_message())),
            listed(crate::agent_tools::handle(&list_message())),
        ];
        let plain = [PREVIEW, PROJECT, AGENT];
        for (served, plain) in served.iter().zip(plain) {
            assert_eq!(names(served), plain_names(plain));
        }
        let all: Vec<ToolEntry> = catalog().into_iter().flat_map(|s| s.tools).collect();
        assert_eq!(all.len(), 38);
        for tool in &all {
            assert!(!tool.model.is_empty(), "{} has its description", tool.name);
            assert!(
                !tool.plain.is_empty() && !tool.asks.is_empty(),
                "{}",
                tool.name
            );
        }
    }

    /// Who is served each tool follows the rules that serve it: a chat only the editors' few
    /// and the preview's, the switches over their tools, the agent tools while there is
    /// something to run them on, and an agent only its message.
    #[test]
    fn each_tools_holders_follow_the_rules_that_serve_it() {
        let all: Vec<ToolEntry> = catalog().into_iter().flat_map(|s| s.tools).collect();
        let find = |name: &str| all.iter().find(|t| t.name == name).unwrap().clone();
        let chat: Vec<&str> = all
            .iter()
            .filter(|t| t.holders.contains(&Holder::Chat))
            .map(|t| t.name.as_str())
            .collect();
        for name in crate::project_tools::CHAT_TOOLS {
            assert!(chat.contains(&name), "{name}");
        }
        assert!(!chat.contains(&"read_highlighted") && !chat.contains(&"read_notes"));
        assert_eq!(find("navigate").switch, Some(ToolSwitch::Preview));
        assert_eq!(find("read_notes").switch, Some(ToolSwitch::Notes));
        assert_eq!(find("propose_command").switch, Some(ToolSwitch::Commands));
        assert_eq!(find("add_task").switch, Some(ToolSwitch::Tasks));
        assert_eq!(find("list_skills").switch, None);
        assert!(find("start_agent").only_while.is_some());
        assert!(!find("start_agent").holders.contains(&Holder::Agent));
        assert_eq!(find("message_parent").holders, vec![Holder::Agent]);
        assert_eq!(
            all.iter()
                .filter(|t| t.holders.contains(&Holder::Agent))
                .count(),
            1,
            "an agent is served only its message"
        );
    }
}
