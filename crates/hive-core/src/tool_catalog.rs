//! The tools Hive serves its sessions, as Settings lists them for the user (the user's request of
//! 2026-12-19), grouped by what they are for (7b.50): who is served a group and when, and each
//! tool's plain line of what it does, its server, the description the model reads (from the same
//! lists the sessions are served) and whether it asks the user. A test holds the plain lines to the tools served, so a tool added without one, or one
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
    /// Features' Messages from sessions.
    Inbox,
}

/// How often a tool asks the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Asks {
    Never,
    Sometimes,
    Always,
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
    /// The server it is on, as a log or a permission rule names it.
    pub server: String,
    /// Who is served it.
    pub holders: Vec<Holder>,
    pub asks: Asks,
    /// When it asks the user, in words.
    pub asks_when: String,
}

/// Hive's tools for one purpose, as Settings lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ToolGroup {
    pub name: String,
    /// Who is served its tools: every holder of any of them.
    pub holders: Vec<Holder>,
    /// The switch its tools are served under, if any.
    #[ts(optional = nullable)]
    pub switch: Option<ToolSwitch>,
    /// What else they are served only while, in words, if anything.
    #[ts(optional = nullable)]
    pub only_while: Option<String>,
    /// What else there is to say of them, if anything.
    #[ts(optional = nullable)]
    pub note: Option<String>,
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
const EVERYONE: &[Holder] = &[
    Holder::Claude,
    Holder::Codex,
    Holder::Antigravity,
    Holder::Chat,
    Holder::Agent,
];
/// `usage_limits`' plain line, on either server.
const LIMITS: (&str, &str, Ask) = (
    crate::usage_limits::TOOL,
    "Says how much of your plan's 5-hour and weekly limits is used, and when each resets.",
    NEVER,
);

/// How often a tool asks, and when, in words.
type Ask = (Asks, &'static str);

const NEVER: Ask = (Asks::Never, "Never.");
const CARD: Ask = (
    Asks::Always,
    "Always, on a card; nothing changes before you accept.",
);
const SITE: Ask = (
    Asks::Sometimes,
    "Only for a site off this machine, or a file outside the project, on a card.",
);

const AGENTS_WHILE: &str = "a model server is set up in Local models, or Codex or Antigravity is \
                            installed";

/// The preview's tools: (name, plain line, asks).
const PREVIEW: &[(&str, &str, Ask)] = &[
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
        (Asks::Never, "Never, on a page the session may open."),
    ),
    (
        "type",
        "Types into a field on the preview page.",
        (Asks::Never, "Never, on a page the session may open."),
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
        (
            Asks::Never,
            "Never; refused on any page not on this machine.",
        ),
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
const PROJECT: &[(&str, &str, Ask)] = &[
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
    LIMITS,
    (
        crate::inbox::TOOL,
        "Leaves you a message in the Messages pane, which stays until you reply or dismiss it.",
        NEVER,
    ),
    (
        "list_agent_models",
        "Lists what an agent can run on: your model servers, Codex's and Antigravity's models.",
        NEVER,
    ),
    (
        "start_agent",
        "Starts an agent on another model, in a session of its own you see in a tab.",
        (
            Asks::Sometimes,
            "The first start in a session, on a card; Always allow there lets the rest go.",
        ),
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
        (
            Asks::Sometimes,
            "Only to make a phase active, on a card, unless the project lets sessions skip it.",
        ),
    ),
    ("add_task", "Adds an item to the task list.", NEVER),
    (
        "update_task",
        "Changes an item: its title, status, note, phase or place. It deletes nothing.",
        NEVER,
    ),
];

/// The agent's tools: (name, plain line, asks).
const AGENT: &[(&str, &str, Ask)] = &[
    (
        "message_parent",
        "Leaves the session that started the agent a message, which it reads when it next checks, or as the agent's turn ends.",
        NEVER,
    ),
    LIMITS,
];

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

/// The tools of `server`, in its order, each served to whom `holders` says.
fn entries(
    server: &str,
    plain: &[(&str, &str, Ask)],
    listed: Vec<(String, String)>,
    holders: impl Fn(&str) -> &'static [Holder],
) -> Vec<ToolEntry> {
    plain
        .iter()
        .map(|&(name, line, (asks, asks_when))| ToolEntry {
            name: name.to_owned(),
            plain: line.to_owned(),
            model: listed
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, d)| d.clone())
                .unwrap_or_default(),
            server: server.to_owned(),
            holders: holders(name).to_vec(),
            asks,
            asks_when: asks_when.to_owned(),
        })
        .collect()
}

fn group(name: &str, switch: Option<ToolSwitch>, tools: Vec<ToolEntry>) -> ToolGroup {
    let mut holders: Vec<Holder> = Vec::new();
    for &holder in tools.iter().flat_map(|t| &t.holders) {
        if !holders.contains(&holder) {
            holders.push(holder);
        }
    }
    ToolGroup {
        name: name.to_owned(),
        holders,
        switch,
        only_while: None,
        note: None,
        tools,
    }
}

/// Every tool Hive serves, by what it is for. The project's tools are told apart by the lists that
/// serve them; one in none of those is an editor's.
pub fn catalog() -> Vec<ToolGroup> {
    use crate::project_tools::{CHAT_TOOLS, COMMAND_TOOLS, NOTES_TOOLS};
    let mut project = entries(
        crate::project_tools::SERVER,
        PROJECT,
        listed(crate::project_tools::handle(&list_message())),
        |name| {
            // An agent is served it too, on its own server.
            if name == crate::usage_limits::TOOL {
                EVERYONE
            } else if CHAT_TOOLS.contains(&name) {
                SESSIONS_AND_CHATS
            } else {
                SESSIONS
            }
        },
    );
    let mut take = |names: &[&str]| -> Vec<ToolEntry> {
        let (taken, left) = std::mem::take(&mut project)
            .into_iter()
            .partition(|t| names.contains(&t.name.as_str()));
        project = left;
        taken
    };
    let notes = take(&NOTES_TOOLS);
    let commands = take(&COMMAND_TOOLS);
    let agents = take(&crate::agent_runs::TOOLS);
    let tasks = take(&crate::tasks::TOOLS);
    let limits = take(&[crate::usage_limits::TOOL]);
    let inbox = take(&[crate::inbox::TOOL]);
    let mut messages = entries(
        crate::agent_tools::SERVER,
        AGENT,
        listed(crate::agent_tools::handle(&list_message())),
        |_| AGENTS,
    );
    messages.retain(|t| t.name != crate::usage_limits::TOOL);
    vec![
        group(
            "Preview pane",
            Some(ToolSwitch::Preview),
            entries(
                crate::preview_tools::SERVER,
                PREVIEW,
                listed(crate::preview_tools::handle(&list_message())),
                |_| SESSIONS_AND_CHATS,
            ),
        ),
        group("Notes and links", Some(ToolSwitch::Notes), notes),
        group("Commands", Some(ToolSwitch::Commands), commands),
        ToolGroup {
            note: Some("A chat is served these on the global files only.".to_owned()),
            ..group("CLAUDE.md, skills and agent files", None, project)
        },
        ToolGroup {
            only_while: Some(AGENTS_WHILE.to_owned()),
            ..group("Agents on other models", None, agents)
        },
        group("Task list", Some(ToolSwitch::Tasks), tasks),
        group("Messages to you", Some(ToolSwitch::Inbox), inbox),
        group("Usage limits", None, limits),
        ToolGroup {
            note: Some(
                "Beside this and the usage limits, a Codex or Antigravity agent is served none of \
                 Hive's tools; a Claude agent on your model server started with everything has \
                 the preview's and the project's too."
                    .to_owned(),
            ),
            ..group("An agent's message to its parent", None, messages)
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[(String, String)]) -> Vec<&str> {
        list.iter().map(|(n, _)| n.as_str()).collect()
    }

    fn plain_names<'a>(plain: &[(&'a str, &str, Ask)]) -> Vec<&'a str> {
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
        assert_eq!(
            all.len(),
            40,
            "usage_limits, on two servers, is listed once"
        );
        for tool in &all {
            assert!(!tool.model.is_empty(), "{} has its description", tool.name);
            assert!(
                !tool.plain.is_empty() && !tool.asks_when.is_empty(),
                "{}",
                tool.name
            );
        }
    }

    /// Who is served each tool follows the rules that serve it: a chat only the editors' few
    /// and the preview's, the switches over their tools, the agent tools while there is
    /// something to run them on, and an agent only its message and the usage limits.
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
        let of = |name: &str| {
            catalog()
                .into_iter()
                .find(|g| g.tools.iter().any(|t| t.name == name))
                .unwrap()
        };
        assert_eq!(of("navigate").switch, Some(ToolSwitch::Preview));
        assert_eq!(of("read_notes").switch, Some(ToolSwitch::Notes));
        assert_eq!(of("propose_command").switch, Some(ToolSwitch::Commands));
        assert_eq!(of("add_task").switch, Some(ToolSwitch::Tasks));
        assert_eq!(of("list_skills").switch, None);
        assert_eq!(of("list_skills").holders, SESSIONS_AND_CHATS);
        assert!(of("start_agent").only_while.is_some());
        assert!(!find("start_agent").holders.contains(&Holder::Agent));
        assert_eq!(find("message_parent").holders, vec![Holder::Agent]);
        assert_eq!(
            all.iter()
                .filter(|t| t.holders.contains(&Holder::Agent))
                .count(),
            2,
            "an agent is served only its message and the usage limits"
        );
    }

    /// Each tool is in the group it is for, and says how often it asks (7b.50).
    #[test]
    fn the_groups_hold_every_tool_and_what_asks() {
        let count = |g: &ToolGroup, asks: Asks| g.tools.iter().filter(|t| t.asks == asks).count();
        let groups: Vec<(String, usize, usize, usize)> = catalog()
            .iter()
            .map(|g| {
                let (sometimes, always) = (count(g, Asks::Sometimes), count(g, Asks::Always));
                (g.name.clone(), g.tools.len(), sometimes, always)
            })
            .collect();
        let expected = [
            ("Preview pane", 12, 2, 0),
            ("Notes and links", 4, 0, 3),
            ("Commands", 3, 0, 2),
            ("CLAUDE.md, skills and agent files", 7, 0, 2),
            ("Agents on other models", 6, 1, 0),
            ("Task list", 5, 1, 0),
            ("Messages to you", 1, 0, 0),
            ("Usage limits", 1, 0, 0),
            ("An agent's message to its parent", 1, 0, 0),
        ]
        .map(|(name, all, sometimes, always)| (name.to_owned(), all, sometimes, always));
        assert_eq!(groups, expected);
    }
}
