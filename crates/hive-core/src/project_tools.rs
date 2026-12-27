//! The project's notes as tools for Hive's own `claude` processes (Phase 7b.7, item 43, decided
//! 2026-10-28): a second tool server beside the preview's, named `hive-project` so a user's own
//! server called `notes` or `project` cannot take its place (probe p37 on 2.1.311: the CLI takes
//! both in one `initialize`). Reading the notes, the wiki link and the project's commands (item
//! 44) needs nothing; a change to any is a proposal, which the user accepts or declines on a card
//! in the chat (the engine's [`crate::engine::ProposalCard`]), and nothing is written before
//! Accept. The server also carries the CLAUDE.md editor's tools (item 161) and the skills editor's
//! (item 176), whose accepted changes go into an editor unsaved, and since item 264 the agent
//! tools of [`crate::agent_runs`], which start agents on another model. This module is the
//! server's words: its tools, each call's arguments read into a [`ProjectTool`], and what each
//! answer tells the model; the engine runs the calls on the notes store it shares with the window
//! state.

use serde_json::{Value, json};

use crate::agents::{AgentCall, AgentFile};
use crate::claude_md::{ClaudeMdCall, ClaudeMdKind};
use crate::engine::Proposed;
use crate::host_server::{self, Outcome, Server};
use crate::notes::NOTE_MAX_CHARS;
use crate::notes::{
    NotesStore, ProjectCommand, ProjectNotes, check_command, check_link, check_section,
};
use crate::skills::{SKILL_MD, SkillCall, SkillFile, SkillScope};

/// The server's name: its tools are `mcp__hive-project__<tool>`.
pub const SERVER: &str = "hive-project";

// What the server tells the model about itself, in parts (7b.35, sub-phase F: routing only, each
// tool's own rules in its description). Each part a session is not served is left out.

/// The notes and the editors, and the one rule over them: a change is a proposal on a card.
macro_rules! instructions_base {
    () => {
        "These tools work on what the user keeps on this project in Hive: its notes (where the \
    project stands, a wiki link, and the commands the user runs in its terminal), and, in Hive's \
    editor, this project's CLAUDE.md and the global one, the user's skills and agents. A change \
    to any of them is a proposal: the user accepts or declines it on a card, and the call answers \
    which. You hold both CLAUDE.md files from your start, possibly older: read a part where that \
    is enough."
    };
}

/// The agent tools, served while there is something to run an agent on (7b.35, sub-phase H).
macro_rules! agents_sentence {
    () => {
        " The agent tools start an agent on another model the user keeps, as a session of its \
    own the user sees in Hive."
    };
}

/// The task tools, served while the task lists are on (7b.33); the ids are kept from the user
/// (7b.34, the user's report).
macro_rules! tasks_sentence {
    () => {
        " The task tools keep the project's task list: a change there takes effect at once, \
    with no card, but making a phase active asks on one. To the user, name an item by its \
    title and its phase, never its id (t12, p3)."
    };
}

/// What Codex is told (7b.30), within its limit ([`host_server::CODEX_DESCRIPTION_MAX`]): as a
/// Claude session's, but a Codex session, reading AGENTS.md, does not hold the CLAUDE.md files
/// from its start.
#[cfg(test)]
macro_rules! codex_base {
    () => {
        "These tools work on what the user keeps on this project in Hive: its notes (where the \
    project stands, a wiki link, and the commands the user runs in its terminal), and, in Hive's \
    editor, this project's CLAUDE.md and the global one, the user's skills and agents. A change \
    to any of them is a proposal: the user accepts or declines it on a card, and the call answers \
    which."
    };
}

/// Which of the project server's optional tools a session is served, decided as it starts and
/// kept for its life, since a changed tool list breaks the prompt's cache (7b.35).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Served {
    /// The task tools: the task lists are on in Settings (7b.33).
    pub tasks: bool,
    /// The agent tools: the user keeps a model server, or Codex is set up (7b.35, sub-phase H).
    pub agents: bool,
    /// The notes and link tools: the notes are on in Settings (7b.45).
    pub notes: bool,
    /// The command tools: the commands are on in Settings (7b.45).
    pub commands: bool,
    /// The message for the user: on in Settings, and never an agent's (7b.52).
    pub inbox: bool,
}

impl Served {
    pub const ALL: Served = Served {
        tasks: true,
        agents: true,
        notes: true,
        commands: true,
        inbox: true,
    };
}

/// The tools on the project's notes and its links, served while the notes are on (7b.45).
pub const NOTES_TOOLS: [&str; 4] = [
    "read_notes",
    "propose_notes",
    "propose_wiki_link",
    "propose_repo_link",
];

/// The tools on the project's commands, served while the commands are on (7b.45).
pub const COMMAND_TOOLS: [&str; 3] = ["list_commands", "propose_command", "propose_remove_command"];

const INSTRUCTIONS: &str = concat!(instructions_base!(), agents_sentence!(), tasks_sentence!());

/// One tool call, its arguments read.
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectTool {
    /// A call on the skills (item 176).
    Skill(SkillCall),
    /// A call on the agents (item 206).
    Agent(AgentCall),
    /// A call on the agents this session starts on another model (item 264).
    Run(crate::agent_runs::AgentRunCall),
    /// `usage_limits` (7b.51), on the engine named or the session's own.
    Limits(Option<crate::usage_limits::LimitsOf>),
    /// `message_user` (7b.52): it runs at once, with no card.
    Inbox(crate::inbox::Post),
    /// A call on the project's task list (7b.33): it runs at once, with no card.
    Task(crate::tasks::TaskCall),
    ReadNotes,
    /// The whole new text of the notes.
    ProposeNotes {
        text: String,
    },
    /// A new wiki link, or none to remove it.
    ProposeLink {
        link: Option<String>,
    },
    /// A new repository link, or none to remove it (item 204).
    ProposeRepo {
        link: Option<String>,
    },
    ListCommands,
    /// A command to add, or to change the one of its name. With no section in the call, a change
    /// keeps the one the command has (item 145), which only the engine can read; and with no
    /// shell, its shell (item 243, review finding 3).
    ProposeCommand {
        command: ProjectCommand,
        keep_section: bool,
        keep_shell: bool,
    },
    /// The name of a command to remove.
    ProposeRemoveCommand {
        name: String,
    },
    /// A call on a CLAUDE.md (item 161).
    ClaudeMd(ClaudeMdCall),
    /// `read_highlighted` (no text) or `replace_highlighted` (7b.35, sub-phase G): on the
    /// highlight of whichever editor holds one, the CLAUDE.md editor's or the skills editor's.
    Highlighted {
        text: Option<String>,
    },
    /// A proposal to a CLAUDE.md or a skill's file with the summary its card shows (item 191):
    /// every tool in [`SUMMARIZED`] comes as one.
    Summarized {
        summary: String,
        tool: Box<ProjectTool>,
    },
}

impl ProjectTool {
    /// The summary a proposal came with, and the call itself.
    pub fn summarized(self) -> (Option<String>, ProjectTool) {
        match self {
            ProjectTool::Summarized { summary, tool } => (Some(summary), *tool),
            tool => (None, tool),
        }
    }
}

/// The tools that propose a change to a CLAUDE.md, a skill's file or an agent's file, each of
/// which must say what it changes in a summary (item 191; since 7b.35's merge, two tools in place
/// of seven).
pub const SUMMARIZED: [&str; 2] = ["propose_instructions", "replace_highlighted"];

/// The most a proposal's summary may hold, in characters (item 191, decided 2026-11-04): about one
/// sentence. A longer one is refused, not cut, so the model writes it again shorter.
pub const SUMMARY_MAX_CHARS: usize = 200;

/// The most a session's proposed notes may hold, in characters (item 202, decided 2026-11-05):
/// where the project stands and what is next, short and to the point. A longer text is refused,
/// not cut, so the model writes it again shorter. The user's own typing keeps the store's cap
/// ([`NOTE_MAX_CHARS`]).
pub const PROPOSED_NOTES_MAX_CHARS: usize = 1_500;
const _: () = assert!(PROPOSED_NOTES_MAX_CHARS < NOTE_MAX_CHARS);

/// What the summary argument says of itself.
const SUMMARY_WORDS: &str = "What the change does, in one sentence of at most 200 characters. \
    The user reads it on the card above the change.";

/// The most text a proposal to a CLAUDE.md may hold, in characters: well past any such file, and
/// short of filling a card.
const CLAUDE_MD_MAX_CHARS: usize = 500_000;

/// What the server makes of one JSON-RPC message.
pub type Handled = host_server::Handled<ProjectTool>;

const PROJECT: Server<'static, ProjectTool> = Server {
    name: SERVER,
    instructions: INSTRUCTIONS,
    tools: &tools,
    read: &tool,
};

/// What the server works on, as its switches leave it (7b.45): with the notes and the commands on,
/// [`instructions_base`]'s first two sentences word for word.
fn about(served: Served) -> String {
    let kept = match (served.notes, served.commands) {
        (true, true) => {
            "its notes (where the project stands, a wiki link, and the commands the user runs in \
             its terminal), and, "
        }
        (true, false) => "its notes (where the project stands and a wiki link), and, ",
        (false, true) => "the commands the user runs in its terminal, and, ",
        (false, false) => "",
    };
    format!(
        "These tools work on what the user keeps on this project in Hive: {kept}in Hive's \
         editor, this project's CLAUDE.md and the global one, the user's skills and agents. A \
         change to any of them is a proposal: the user accepts or declines it on a card, and \
         the call answers which."
    )
}

/// The sentence a Claude session is told after [`about`]: it holds the CLAUDE.md files.
const HOLD_SENTENCE: &str = " You hold both CLAUDE.md files from your start, possibly older: read \
    a part where that is enough.";

/// What a chat's session is told (7b.40).
const CHAT_INSTRUCTIONS: &str = "These tools work on the user's global instructions in Hive's \
    editor: the global CLAUDE.md, and the user's global skills and agents. This session is a chat, \
    which belongs to no project, so no project's files are served. A change is a proposal: the \
    user accepts or declines it on a card, and the call answers which.";

/// The tools a chat's session is served (7b.40, the user's choice of 2026-11-27): the global
/// proposals, and what reading them needs. Each call is refused a project's file
/// ([`chat_target_problem`]). Notes, links, commands, tasks, agent runs and the highlight tools are
/// left out: a chat has no project, and the editor a highlight is in may be a project's.
pub const CHAT_TOOLS: [&str; 7] = [
    "list_skills",
    "list_agents",
    "outline_instructions",
    "read_instructions",
    "propose_instructions",
    crate::usage_limits::TOOL,
    crate::inbox::TOOL,
];

/// Why a session is served no [`crate::inbox::TOOL`].
pub const NO_INBOX: &str = "message_user is not served: the messages are off in Hive's Settings, or \
    this session is an agent, whose messages go to the session that started it.";

const CHAT: Server<'static, ProjectTool> = Server {
    name: SERVER,
    instructions: CHAT_INSTRUCTIONS,
    tools: &chat_tools,
    read: &chat_tool,
};

/// [`CHAT`] with the messages for the user off in Settings (7b.52).
const CHAT_NO_INBOX: Server<'static, ProjectTool> = Server {
    name: SERVER,
    instructions: CHAT_INSTRUCTIONS,
    tools: &|| {
        let mut all = chat_tools();
        if let Some(list) = all.as_array_mut() {
            list.retain(|t| t["name"] != crate::inbox::TOOL);
        }
        all
    },
    read: &|name, args| {
        if name == crate::inbox::TOOL {
            return Err(NO_INBOX.into());
        }
        chat_tool(name, args)
    },
};

fn chat_tools() -> Value {
    let mut all = tools();
    if let Some(list) = all.as_array_mut() {
        list.retain(|t| CHAT_TOOLS.contains(&t["name"].as_str().unwrap_or_default()));
    }
    all
}

fn chat_tool(name: &str, args: &Value) -> Result<ProjectTool, String> {
    if !CHAT_TOOLS.contains(&name) {
        return Err(format!(
            "{name} is not served in a chat: a chat belongs to no project."
        ));
    }
    if let Some(problem) = chat_target_problem(name, args) {
        return Err(problem);
    }
    tool(name, args)
}

/// Why a chat may not make this call, if it may not: it names a project's CLAUDE.md (a CLAUDE.md
/// with no file named is the project's), or a project's skill or agent.
fn chat_target_problem(name: &str, args: &Value) -> Option<String> {
    let given = match args.get("target")? {
        Value::String(text) => serde_json::from_str(text).ok()?,
        other => other.clone(),
    };
    let field = |key: &str| given.get(key).and_then(Value::as_str).map(str::trim);
    let project = match field("kind")? {
        "claude_md" => field("file") != Some("global"),
        "skill" | "agent" => field("scope") == Some("project"),
        _ => false,
    };
    project.then(|| {
        format!(
            "{name}: a chat belongs to no project, so only the global files are served: a \
             CLAUDE.md target needs file global, and a skill or agent scope global or plugin."
        )
    })
}

/// The project server's tools as a Codex session takes them: a chat's when it is one (7b.40
/// review finding 2), else those `served` names.
pub fn codex_tools_for(served: Served, chat: bool) -> Value {
    if chat {
        let server = if served.inbox { &CHAT } else { &CHAT_NO_INBOX };
        host_server::codex_namespace(server, CHAT_INSTRUCTIONS)
    } else {
        codex_tools(served)
    }
}

/// Reads one message from a chat's session (7b.40).
pub fn handle_chat(message: &Value, inbox: bool) -> Handled {
    if inbox {
        return host_server::handle(message, &CHAT);
    }
    host_server::handle(message, &CHAT_NO_INBOX)
}

/// Reads one message from the CLI, every tool served.
pub fn handle(message: &Value) -> Handled {
    host_server::handle(message, &PROJECT)
}

/// Reads one message from the CLI, the optional tools served as `served` says: one server, its
/// tools and words cut to the session's switches as it runs (7b.45, the user's choice A of
/// 2026-12-04), not a fixed variant for each set of switches.
pub fn handle_with(message: &Value, served: Served) -> Handled {
    let words = instructions(served);
    host_server::handle(
        message,
        &Server {
            name: SERVER,
            instructions: &words,
            tools: &|| tools_served(served),
            read: &|name, args| tool_served(served, name, args),
        },
    )
}

/// What the server tells a session of itself: the base, then a sentence for each optional set it
/// is served (in the order the fixed variants had them, so the words are the same).
fn instructions(served: Served) -> String {
    let mut words = about(served);
    words.push_str(HOLD_SENTENCE);
    if served.agents {
        words.push_str(agents_sentence!());
    }
    if served.tasks {
        words.push_str(tasks_sentence!());
    }
    words
}

/// The tools, those `served` leaves out taken away.
fn tools_served(served: Served) -> Value {
    let mut all = tools();
    if let Some(list) = all.as_array_mut() {
        list.retain(|t| {
            let name = t["name"].as_str().unwrap_or_default();
            (served.tasks || !crate::tasks::TOOLS.contains(&name))
                && (served.agents || !crate::agent_runs::TOOLS.contains(&name))
                && (served.notes || !NOTES_TOOLS.contains(&name))
                && (served.commands || !COMMAND_TOOLS.contains(&name))
                && (served.inbox || name != crate::inbox::TOOL)
        });
    }
    all
}

/// A tool `served` leaves out is no tool, and the answer says why.
fn tool_served(served: Served, name: &str, args: &Value) -> Result<ProjectTool, String> {
    if !served.tasks && crate::tasks::TOOLS.contains(&name) {
        return Err(format!(
            "{name} is not served: the task lists are off in Hive's Settings."
        ));
    }
    if !served.agents && crate::agent_runs::TOOLS.contains(&name) {
        return Err(format!(
            "{name} is not served: Hive keeps no model server for agents and Codex is not set \
             up here. Once the user adds a server in Hive's Settings, a new session has the \
             agent tools."
        ));
    }
    if !served.notes && NOTES_TOOLS.contains(&name) {
        return Err(format!(
            "{name} is not served: the notes are off in Hive's Settings."
        ));
    }
    if !served.commands && COMMAND_TOOLS.contains(&name) {
        return Err(format!(
            "{name} is not served: the commands are off in Hive's Settings."
        ));
    }
    if !served.inbox && name == crate::inbox::TOOL {
        return Err(NO_INBOX.into());
    }
    tool(name, args)
}

/// The server's tools as a Codex session takes them, one `dynamicTools` namespace (7b.30).
pub fn codex_tools(served: Served) -> Value {
    let mut description = about(served);
    if served.agents {
        description.push_str(agents_sentence!());
    }
    let description = description.as_str();
    host_server::codex_namespace(
        &Server {
            name: SERVER,
            instructions: description,
            tools: &|| tools_served(served),
            read: &|name, args| tool_served(served, name, args),
        },
        description,
    )
}

/// Reads a call's arguments, or says what is wrong with them. A proposal is checked as the notes
/// panel checks the user's own change, so one the store would refuse never reaches a card.
fn tool(name: &str, args: &Value) -> Result<ProjectTool, String> {
    if let Some(call) = crate::agent_runs::read(name, args) {
        return call.map(ProjectTool::Run);
    }
    if let Some(call) = crate::tasks::read_call(name, args) {
        return call.map(ProjectTool::Task);
    }
    if name == crate::usage_limits::TOOL {
        return crate::usage_limits::read_call(args).map(ProjectTool::Limits);
    }
    if name == crate::inbox::TOOL {
        return crate::inbox::read_call(args).map(ProjectTool::Inbox);
    }
    let text = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{name} needs {key}, a string."))
    };
    let new_text = || {
        let new = text("text")?;
        let chars = new.chars().count();
        if chars > CLAUDE_MD_MAX_CHARS {
            return Err(format!(
                "A proposal is at most {CLAUDE_MD_MAX_CHARS} characters; this text has {chars}."
            ));
        }
        Ok::<_, String>(new.to_owned())
    };
    let heading = || {
        args.get("heading")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|h| !h.is_empty())
            .map(str::to_owned)
    };
    let summary = || {
        let given = args.get("summary").and_then(Value::as_str).map(str::trim);
        let given = given.unwrap_or_default();
        if given.is_empty() {
            return Err(format!(
                "{name} needs summary: what the change does, in one sentence of at most \
                 {SUMMARY_MAX_CHARS} characters, for the user's card."
            ));
        }
        let chars = given.chars().count();
        if chars > SUMMARY_MAX_CHARS {
            return Err(format!(
                "A summary is at most {SUMMARY_MAX_CHARS} characters, about one sentence; this \
                 one has {chars}. Say less: the card shows the change itself."
            ));
        }
        Ok(given.to_owned())
    };
    let whole_only =
        || format!("{name}: an agent's file is read and proposed whole; leave out heading.");
    let tool = match name {
        "list_agents" => ProjectTool::Agent(AgentCall::List),
        "list_skills" => ProjectTool::Skill(SkillCall::List {
            skill: args
                .get("skill")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned),
        }),
        "outline_instructions" => match target(name, args)? {
            Instructions::ClaudeMd(file) => ProjectTool::ClaudeMd(ClaudeMdCall::Outline { file }),
            Instructions::Skill(file) => ProjectTool::Skill(SkillCall::Outline { file }),
            Instructions::Agent(_) => {
                return Err(format!(
                    "{name}: an agent's file has no outline; read_instructions reads it whole."
                ));
            }
        },
        "read_instructions" => match (target(name, args)?, heading()) {
            (Instructions::ClaudeMd(file), None) => {
                ProjectTool::ClaudeMd(ClaudeMdCall::Read { file })
            }
            (Instructions::ClaudeMd(file), Some(heading)) => {
                ProjectTool::ClaudeMd(ClaudeMdCall::ReadSection { file, heading })
            }
            (Instructions::Skill(file), None) => ProjectTool::Skill(SkillCall::Read { file }),
            (Instructions::Skill(file), Some(heading)) => {
                ProjectTool::Skill(SkillCall::ReadSection { file, heading })
            }
            (Instructions::Agent(file), None) => ProjectTool::Agent(AgentCall::Read { file }),
            (Instructions::Agent(_), Some(_)) => return Err(whole_only()),
        },
        "propose_instructions" => match (target(name, args)?, heading()) {
            (Instructions::ClaudeMd(file), None) => ProjectTool::ClaudeMd(ClaudeMdCall::Propose {
                file,
                text: new_text()?,
            }),
            (Instructions::ClaudeMd(file), Some(heading)) => {
                ProjectTool::ClaudeMd(ClaudeMdCall::ReplaceSection {
                    file,
                    heading,
                    text: new_text()?,
                })
            }
            (Instructions::Skill(file), None) => ProjectTool::Skill(SkillCall::Propose {
                file,
                text: new_text()?,
            }),
            (Instructions::Skill(file), Some(heading)) => {
                ProjectTool::Skill(SkillCall::ReplaceSection {
                    file,
                    heading,
                    text: new_text()?,
                })
            }
            (Instructions::Agent(file), None) => ProjectTool::Agent(AgentCall::Propose {
                file,
                text: new_text()?,
            }),
            (Instructions::Agent(_), Some(_)) => return Err(whole_only()),
        },
        "read_highlighted" => ProjectTool::Highlighted { text: None },
        "replace_highlighted" => ProjectTool::Highlighted {
            text: Some(new_text()?),
        },
        "read_notes" => ProjectTool::ReadNotes,
        "propose_notes" => {
            let text = text("text")?;
            let chars = text.chars().count();
            if chars > PROPOSED_NOTES_MAX_CHARS {
                let over = chars - PROPOSED_NOTES_MAX_CHARS;
                return Err(format!(
                    "Proposed notes are at most {PROPOSED_NOTES_MAX_CHARS} characters; this text \
                     has {chars}, {over} over. Keep where the project stands and what is next, \
                     short and to the point: the wiki and the repository hold the detail."
                ));
            }
            ProjectTool::ProposeNotes {
                text: text.to_owned(),
            }
        }
        "propose_wiki_link" => ProjectTool::ProposeLink {
            link: check_link(text("link")?)?,
        },
        "propose_repo_link" => ProjectTool::ProposeRepo {
            link: check_link(text("link")?)?,
        },
        "list_commands" => ProjectTool::ListCommands,
        "propose_command" => {
            let description = args.get("description").and_then(Value::as_str);
            let section = args.get("section").and_then(Value::as_str);
            let mut command =
                check_command(text("name")?, text("command")?, description.unwrap_or(""))?;
            command.section = check_section(section.unwrap_or(""))?;
            let shell = args.get("shell").and_then(Value::as_str);
            // `any` clears the command's shell, as an empty one still does.
            let named = shell.map(|s| if s.trim() == ANY_SHELL { "" } else { s });
            command.shell = crate::notes::check_shell(named)?;
            ProjectTool::ProposeCommand {
                command,
                keep_section: section.is_none(),
                keep_shell: shell.is_none(),
            }
        }
        "propose_remove_command" => ProjectTool::ProposeRemoveCommand {
            name: text("name")?.trim().to_owned(),
        },
        other => return Err(format!("Hive's project server has no tool {other}")),
    };
    if SUMMARIZED.contains(&name) {
        return Ok(ProjectTool::Summarized {
            summary: summary()?,
            tool: Box::new(tool),
        });
    }
    Ok(tool)
}

/// The file an editor tool names (7b.35, sub-phase G): a CLAUDE.md, a skill's file or an agent's.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Instructions {
    ClaudeMd(ClaudeMdKind),
    Skill(SkillFile),
    Agent(AgentFile),
}

/// Reads a call's `target`: `kind` and that kind's own fields. A target sent as JSON text, as a
/// model sometimes sends an object, is read as the object it holds.
fn target(name: &str, args: &Value) -> Result<Instructions, String> {
    let given = args.get("target").cloned().unwrap_or(Value::Null);
    let given = match given {
        Value::String(text) => serde_json::from_str(&text).unwrap_or(Value::Null),
        other => other,
    };
    if !given.is_object() {
        return Err(format!(
            "{name} needs target: an object with kind claude_md, skill or agent."
        ));
    }
    let field = |key: &str| given.get(key).and_then(Value::as_str).map(str::trim);
    let needs = |key: &str, of: &str| {
        field(key)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| format!("{name}: a {of} target needs {key}, a string."))
    };
    let scope = |of: &str| match field("scope") {
        Some("global") => Ok(SkillScope::Global),
        Some("project") => Ok(SkillScope::Project),
        Some("plugin") => Ok(SkillScope::Plugin),
        Some(other) => Err(format!(
            "{name}: a {of}'s scope is global, project or plugin, not {other}."
        )),
        None => Err(format!(
            "{name}: a {of} target needs scope: global, project or plugin."
        )),
    };
    match field("kind") {
        Some("claude_md") => match field("file") {
            None | Some("") | Some("project") => Ok(Instructions::ClaudeMd(ClaudeMdKind::Project)),
            Some("global") => Ok(Instructions::ClaudeMd(ClaudeMdKind::Global)),
            Some(other) => Err(format!(
                "{name}: a CLAUDE.md's file is project or global, not {other}."
            )),
        },
        Some("skill") => Ok(Instructions::Skill(SkillFile {
            scope: scope("skill")?,
            skill: needs("skill", "skill")?,
            path: field("path")
                .filter(|p| !p.is_empty())
                .unwrap_or(SKILL_MD)
                .to_owned(),
        })),
        Some("agent") => Ok(Instructions::Agent(AgentFile {
            scope: scope("agent")?,
            name: needs("name", "agent")?,
        })),
        Some(other) => Err(format!(
            "{name}'s target kind is claude_md, skill or agent, not {other}."
        )),
        None => Err(format!(
            "{name}'s target needs kind: claude_md, skill or agent."
        )),
    }
}

/// What `read_notes` answers: the link first, as it is short, then the notes as kept.
pub fn notes_text(notes: &ProjectNotes) -> String {
    let link = notes.link.as_deref().unwrap_or("none");
    // Named only once one is kept (item 204).
    let repo = notes
        .repo
        .as_deref()
        .map(|r| format!("\nRepository: {r}"))
        .unwrap_or_default();
    if notes.text.is_empty() {
        format!("Wiki link: {link}{repo}\n\nNotes: none yet.")
    } else {
        format!(
            "Wiki link: {link}{repo}\n\nNotes (Markdown):\n{}",
            notes.text
        )
    }
}

/// What `list_commands` answers: whether Run in terminal presses Enter, then each command.
pub fn commands_text(notes: &ProjectNotes) -> String {
    let run = if notes.press_enter {
        "Run in terminal types a command and presses Enter."
    } else {
        "Run in terminal types a command and leaves it for the user to run."
    };
    let mut out = match notes.commands.len() {
        0 => return format!("No commands yet. {run}"),
        1 => format!("1 command. {run}"),
        n => format!("{n} commands. {run}"),
    };
    for c in &notes.commands {
        out.push_str(&format!("\n\n{}\n  {}", c.name, c.command));
        if let Some(section) = &c.section {
            out.push_str(&format!("\n  Section: {section}"));
        }
        if let Some(shell) = &c.shell {
            out.push_str(&format!("\n  Shell: {shell}"));
        }
        if !c.description.is_empty() {
            out.push_str(&format!("\n  {}", c.description));
        }
    }
    out
}

/// What the model is told when a proposal changes nothing.
pub const UNCHANGED: &str = "The notes already read so: there is nothing to propose.";

/// The answer to a proposal accepted after what it changes was edited: nothing is written.
const STALE: &str = "The project's notes changed after this proposal (the user edited them), so \
    nothing was written. Read them again (read_notes, list_commands) before proposing a change.";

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
/// is written through [`NotesStore::keep`] or [`NotesStore::keep_commands`], as the notes panel
/// writes, unless what it replaces changed since it was proposed: then nothing is, and both the
/// model and the user are told.
pub fn settle(store: &mut NotesStore, project: &str, change: &Proposed, accept: bool) -> Settled {
    let what = match change {
        Proposed::Notes { .. } => "notes are",
        Proposed::Link { .. } => "wiki link is",
        Proposed::Repo { .. } => "repository link is",
        Proposed::Command { .. } => "commands are",
        // The owner settles these through `claude_md::settle`, which writes nothing.
        Proposed::ClaudeMd { .. } => "CLAUDE.md is",
        // Likewise, through `skills::settle`.
        Proposed::Skill { .. } => "skill is",
        // Likewise, through `agents::settle`.
        Proposed::Agent { .. } => "agent is",
        // The owner settles it through `LiveSession::settle_phase`, on the task list.
        Proposed::Phase { .. } => "task list is",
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
    let link = |link: &Option<String>| link.as_deref().unwrap_or("").to_owned();
    let written = match change {
        Proposed::Notes { before, after } if *before == now.text => {
            store.keep(project, after.clone(), &link(&now.link))
        }
        Proposed::Link { before, after } if *before == now.link => {
            store.keep(project, now.text.clone(), &link(after))
        }
        Proposed::Repo { before, after } if *before == now.repo => {
            store.keep_repo(project, &link(after))
        }
        Proposed::Command {
            name,
            before,
            after,
        } if now.commands.iter().find(|c| &c.name == name) == before.as_deref() => {
            let mut commands = now.commands.clone();
            match (commands.iter().position(|c| &c.name == name), after) {
                (Some(at), Some(changed)) => commands[at] = (**changed).clone(),
                (Some(at), None) => {
                    commands.remove(at);
                }
                (None, Some(added)) => commands.push((**added).clone()),
                (None, None) => {}
            }
            store.keep_commands(project, commands, now.press_enter)
        }
        _ => {
            return Settled {
                problem: Some(
                    "The project's notes changed after the session proposed this, so nothing was \
                     written; the session was told."
                        .into(),
                ),
                ..told(STALE.into())
            };
        }
    };
    match written {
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
/// propose_command's word for a command any shell runs, which clears one set: Gemini takes no
/// empty enum value (the user's report, 2026-12-01), which the schema offered before.
const ANY_SHELL: &str = "any";

fn tools() -> Value {
    // 7b.35, sub-phase G: one target for the three kinds of file the editors hold.
    let target = json!({
        "type": "object",
        "description": "The file: kind claude_md (file project, the default, or global), skill (scope, skill, and path in its folder, SKILL.md by default) or agent (scope, name), as list_skills and list_agents give them.",
        "properties": {
            "kind": {"type": "string", "enum": ["claude_md", "skill", "agent"]},
            "file": {"type": "string", "enum": ["project", "global"]},
            "scope": {"type": "string", "enum": ["global", "project", "plugin"]},
            "skill": {"type": "string"},
            "path": {"type": "string"},
            "name": {"type": "string"},
        },
        "required": ["kind"],
    });
    let mut all = json!([
        {
            "name": "read_notes",
            "description": "The user's notes on this project (Markdown) and the link to its main \
                wiki page.",
            "inputSchema": {"type": "object", "properties": {}},
        },
        {
            "name": "propose_notes",
            "description": format!(
                "Propose new text for the project's notes: the whole text, Markdown, built on \
                 what read_notes gave, at most {PROPOSED_NOTES_MAX_CHARS} characters. Keep it \
                 short and to the point: where the project stands and what is next, not a \
                 history. The user accepts or declines it on a card in \
                 Hive; the call answers which, and nothing changes until they accept."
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
        {
            "name": "propose_repo_link",
            "description": "Propose a new link to the project's repository page (GitLab, GitHub \
                and the like): an http or https address, not a clone address, or an empty string \
                to remove the link. The user accepts or declines it on a card in Hive; the call \
                answers which.",
            "inputSchema": {
                "type": "object",
                "properties": {"link": {"type": "string", "description": "The page's address, or empty to remove the link."}},
                "required": ["link"],
            },
        },
        {
            "name": "list_commands",
            "description": "The commands that matter for this project, each with its name, its \
                command line, its section if it has one and what it is for, and whether Run in terminal presses Enter after \
                typing one.",
            "inputSchema": {"type": "object", "properties": {}},
        },
        {
            "name": "propose_command",
            "description": "Propose a command for the project's list: a new one, or a change to \
                the one of the same name. The command line is one line, as it would be typed in \
                the project's terminal (PowerShell by default; name a shell when the line needs another), run from the project's folder. It may name a \
                section, such as Build or Test, to group it with others; use a name list_commands \
                shows where one fits. A change that names none keeps the section it has. The user \
                answers on a card.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": {"type": "string", "description": "A short name for the command."},
                    "command": {"type": "string", "description": "The command line, one line."},
                    "description": {"type": "string", "description": "What it is for, and when to run it."},
                    "section": {"type": "string", "description": "The section it shows under; empty for none."},
                    "shell": {"type": "string", "enum": [ANY_SHELL, "pwsh", "powershell", "bash", "cmd"], "description": "The shell the command line is written for, when it needs one (pwsh PowerShell 7, powershell Windows PowerShell, bash Git Bash, cmd Command Prompt); any for any shell; left out, a change keeps the command's own."},
                },
                "required": ["name", "command"],
            },
        },
        {
            "name": "propose_remove_command",
            "description": "Propose removing a command from the project's list, by name. The \
                user answers on a card.",
            "inputSchema": {
                "type": "object",
                "properties": {"name": {"type": "string", "description": "The command's name."}},
                "required": ["name"],
            },
        },
        {
            "name": "list_skills",
            "description": "The user's skills, each marked global, project or plugin, with its \
                file count; name one for its description and files.",
            "inputSchema": {"type": "object", "properties": {
                "skill": {"type": "string", "description": "A skill's name."},
            }},
        },
        {
            "name": "list_agents",
            "description": "The user's subagent definitions, project, global and plugins', \
                each with its description.",
            "inputSchema": {"type": "object", "properties": {}},
        },
        {
            "name": "outline_instructions",
            "description": "A CLAUDE.md's or a skill file's headings, each with about how many \
                tokens its section costs.",
            "inputSchema": {"type": "object", "properties": {"target": target.clone()}, "required": ["target"]},
        },
        {
            "name": "read_instructions",
            "description": "A CLAUDE.md, a skill's file or an agent's file as the user sees it in \
                Hive's editor, unsaved text included; with heading, one section of it, down to \
                the next heading of the same or a higher level.",
            "inputSchema": {
                "type": "object",
                "properties": {"target": target.clone(), "heading": {"type": "string"}},
                "required": ["target"],
            },
        },
        {
            "name": "propose_instructions",
            "description": "Propose new text for a CLAUDE.md, a skill's file or an agent's file: \
                the whole text, or with heading that section, sections under it included, its \
                heading in the text too. A skill's file must exist; an agent is made new when \
                there is none of that name (lowercase letters, digits and hyphens). A plugin's \
                are read-only. Accepted on the user's card, it goes into the editor unsaved, or \
                is saved: the answer says which.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": target,
                    "heading": {"type": "string"},
                    "text": {"type": "string", "description": "The new text."},
                },
                "required": ["target", "text"],
            },
        },
        {
            "name": "read_highlighted",
            "description": "The text the user has highlighted in Hive's CLAUDE.md or skills \
                editor, and which file it is in. Refused when nothing is highlighted.",
            "inputSchema": {"type": "object", "properties": {}},
        },
        {
            "name": "replace_highlighted",
            "description": "Propose new text for what the user has highlighted, which you must \
                have read with read_highlighted first. Answered as propose_instructions is.",
            "inputSchema": {
                "type": "object",
                "properties": {"text": {"type": "string", "description": "The text to put in its place."}},
                "required": ["text"],
            },
        },
    ]);
    // Each proposal to a CLAUDE.md, a skill's file or an agent says what it changes (item 191).
    for tool in all.as_array_mut().into_iter().flatten() {
        if !SUMMARIZED.contains(&tool["name"].as_str().unwrap_or_default()) {
            continue;
        }
        let schema = &mut tool["inputSchema"];
        schema["properties"]["summary"] = json!({"type": "string", "description": SUMMARY_WORDS});
        if let Some(required) = schema["required"].as_array_mut() {
            required.push(json!("summary"));
        }
    }
    if let Some(list) = all.as_array_mut() {
        list.push(crate::usage_limits::tool());
        list.push(crate::inbox::tool());
        list.extend(crate::agent_runs::tools());
        list.extend(crate::tasks::tools());
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::NOTE_MAX_CHARS;

    fn call(name: &str, arguments: Value) -> Handled {
        handle(&json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call",
                       "params": {"name": name, "arguments": arguments}}))
    }

    /// Every empty string an `enum` in `schema` holds, by its path.
    fn empty_enum_values(schema: &Value, path: &str, found: &mut Vec<String>) {
        match schema {
            Value::Object(map) => {
                if let Some(Value::Array(values)) = map.get("enum")
                    && values.iter().any(|v| v.as_str() == Some(""))
                {
                    found.push(path.to_owned());
                }
                for (key, value) in map {
                    empty_enum_values(value, &format!("{path}.{key}"), found);
                }
            }
            Value::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    empty_enum_values(item, &format!("{path}[{i}]"), found);
                }
            }
            _ => {}
        }
    }

    /// The user's report, 2026-12-01: once Hive's tools reached an Antigravity session, Gemini
    /// refused every turn ("enum[0]: cannot be empty" for propose_command's shell). Gemini takes
    /// no empty enum value, so no schema of either of Hive's tool servers holds one.
    #[test]
    fn no_tool_schema_holds_an_empty_enum_value() {
        let mut found = Vec::new();
        for (server, all) in [
            ("project", tools()),
            ("preview", crate::preview_tools::tools()),
        ] {
            for tool in all.as_array().unwrap() {
                let name = tool["name"].as_str().unwrap_or_default();
                empty_enum_values(
                    &tool["inputSchema"],
                    &format!("{server}/{name}"),
                    &mut found,
                );
            }
        }
        assert!(found.is_empty(), "{found:?}");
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
    fn the_handshake_names_the_project_server_and_lists_its_tools() {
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
        assert_eq!(
            names,
            [
                "read_notes",
                "propose_notes",
                "propose_wiki_link",
                "propose_repo_link",
                "list_commands",
                "propose_command",
                "propose_remove_command",
                // The editor tools, seven in place of eighteen (7b.35).
                "list_skills",
                "list_agents",
                "outline_instructions",
                "read_instructions",
                "propose_instructions",
                "read_highlighted",
                "replace_highlighted",
                // 7b.51.
                "usage_limits",
                // 7b.52.
                "message_user",
                // The agent tools (item 264).
                "list_agent_models",
                "start_agent",
                "agent_status",
                "message_agent",
                "stop_agent",
                "compact_agent",
                // The task tools (7b.33).
                "read_tasks",
                "add_phase",
                "update_phase",
                "add_task",
                "update_task",
            ]
        );
    }

    /// 7b.45 (t552, the user's choices of 2026-12-04): with the notes switched off a session is
    /// served no notes or link tool and is told of no notes; with the commands off, no command
    /// tool and no commands; each leaves the other's tools (commands live in the notes' file but
    /// are a switch of their own).
    #[test]
    fn the_notes_and_commands_switches_each_take_their_own_tools() {
        let listed = |served: Served| -> Vec<String> {
            let Handled::Reply(reply) = handle_with(
                &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
                served,
            ) else {
                panic!("a reply")
            };
            reply["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_owned())
                .collect()
        };
        let no_notes = Served {
            notes: false,
            ..Served::ALL
        };
        let no_commands = Served {
            commands: false,
            ..Served::ALL
        };
        let tools = listed(no_notes);
        for name in NOTES_TOOLS {
            assert!(!tools.iter().any(|t| t == name), "{name}");
        }
        for name in COMMAND_TOOLS {
            assert!(tools.iter().any(|t| t == name), "{name}");
        }
        let tools = listed(no_commands);
        for name in COMMAND_TOOLS {
            assert!(!tools.iter().any(|t| t == name), "{name}");
        }
        for name in NOTES_TOOLS {
            assert!(tools.iter().any(|t| t == name), "{name}");
        }
        let Handled::Reply(refused) = handle_with(
            &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                    "params": {"name": "read_notes", "arguments": {}}}),
            no_notes,
        ) else {
            panic!("a refusal")
        };
        assert!(
            refused["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("notes are off"),
            "{refused}"
        );
        assert!(!instructions(no_notes).contains("its notes"));
        assert!(instructions(no_notes).contains("commands"));
        assert!(!instructions(no_commands).contains("commands"));
        assert!(instructions(no_commands).contains("its notes"));
        let neither = Served {
            notes: false,
            commands: false,
            ..Served::ALL
        };
        assert!(!instructions(neither).contains("notes"));
        assert!(!instructions(neither).contains("commands"));
        assert!(instructions(neither).contains("CLAUDE.md"));
    }

    /// 7b.45: the server made as it runs says, for each set of switches, the words its fixed
    /// variant said (a changed word would break each session's prompt cache).
    #[test]
    fn each_set_of_switches_has_its_variants_words() {
        let with = |tasks, agents| {
            instructions(Served {
                tasks,
                agents,
                ..Served::ALL
            })
        };
        assert_eq!(with(true, true), INSTRUCTIONS);
        assert_eq!(
            with(false, true),
            concat!(instructions_base!(), agents_sentence!())
        );
        assert_eq!(
            with(true, false),
            concat!(instructions_base!(), tasks_sentence!())
        );
        assert_eq!(with(false, false), instructions_base!());
        // Codex's description too, with the notes and commands on.
        assert_eq!(
            format!("{}{}", about(Served::ALL), agents_sentence!()),
            concat!(codex_base!(), agents_sentence!())
        );
    }

    /// 7b.34 (the user's report): an agent asked the user to "look at t72", an id the pane never
    /// shows; the server's instructions and read_tasks both say to name an item by its title.
    #[test]
    fn the_task_tools_say_ids_are_not_for_the_user() {
        assert!(
            INSTRUCTIONS.contains("name an item by its title"),
            "{INSTRUCTIONS}"
        );
        assert!(
            !instructions(Served {
                tasks: false,
                ..Served::ALL
            })
            .contains("t12")
        );
        let read = crate::tasks::tools()
            .into_iter()
            .find(|t| t["name"] == "read_tasks")
            .unwrap();
        assert!(
            read["description"]
                .as_str()
                .unwrap()
                .contains("name an item by its title"),
            "{read}"
        );
    }

    /// 7b.35 sub-phase G: every act of the eighteen editor tools, through the seven.
    #[test]
    fn claude_md_calls_read_their_arguments() {
        let tool = |name, arguments| match call(name, arguments) {
            Handled::Call { tool, .. } => tool,
            other => panic!("{other:?}"),
        };
        let md = json!({"kind": "claude_md"});
        let global = json!({"kind": "claude_md", "file": "global"});
        let skill = json!({"kind": "skill", "scope": "global", "skill": "style"});
        let agent = json!({"kind": "agent", "scope": "project", "name": "helper"});
        let style = |path: &str| SkillFile {
            scope: SkillScope::Global,
            skill: "style".into(),
            path: path.into(),
        };
        let helper = AgentFile {
            scope: SkillScope::Project,
            name: "helper".into(),
        };
        let summarized = |tool: ProjectTool| ProjectTool::Summarized {
            summary: "Says T.".into(),
            tool: Box::new(tool),
        };
        // Reads: whole, one section, an outline.
        assert_eq!(
            tool("read_instructions", json!({"target": md})),
            ProjectTool::ClaudeMd(ClaudeMdCall::Read {
                file: ClaudeMdKind::Project
            })
        );
        assert_eq!(
            tool("outline_instructions", json!({"target": global})),
            ProjectTool::ClaudeMd(ClaudeMdCall::Outline {
                file: ClaudeMdKind::Global
            })
        );
        assert_eq!(
            tool("read_instructions", json!({"target": md, "heading": "H"})),
            ProjectTool::ClaudeMd(ClaudeMdCall::ReadSection {
                file: ClaudeMdKind::Project,
                heading: "H".into()
            })
        );
        assert_eq!(
            tool("read_instructions", json!({"target": skill})),
            ProjectTool::Skill(SkillCall::Read {
                file: style(SKILL_MD)
            })
        );
        assert_eq!(
            tool(
                "outline_instructions",
                json!({"target": {"kind": "skill", "scope": "global", "skill": "style", "path": "ref/a.md"}})
            ),
            ProjectTool::Skill(SkillCall::Outline {
                file: style("ref/a.md")
            })
        );
        assert_eq!(
            tool(
                "read_instructions",
                json!({"target": skill, "heading": "H"})
            ),
            ProjectTool::Skill(SkillCall::ReadSection {
                file: style(SKILL_MD),
                heading: "H".into()
            })
        );
        assert_eq!(
            tool("read_instructions", json!({"target": agent})),
            ProjectTool::Agent(AgentCall::Read {
                file: helper.clone()
            })
        );
        // Proposals: whole, one section, each with its summary.
        let propose = |target: &Value, heading: Option<&str>| {
            let mut args = json!({"target": target, "text": "T", "summary": " Says T. "});
            if let Some(h) = heading {
                args["heading"] = json!(h);
            }
            tool("propose_instructions", args)
        };
        assert_eq!(
            propose(&md, Some("H")),
            summarized(ProjectTool::ClaudeMd(ClaudeMdCall::ReplaceSection {
                file: ClaudeMdKind::Project,
                heading: "H".into(),
                text: "T".into()
            }))
        );
        assert_eq!(
            propose(&global, None),
            summarized(ProjectTool::ClaudeMd(ClaudeMdCall::Propose {
                file: ClaudeMdKind::Global,
                text: "T".into()
            }))
        );
        assert_eq!(
            propose(&skill, None),
            summarized(ProjectTool::Skill(SkillCall::Propose {
                file: style(SKILL_MD),
                text: "T".into()
            }))
        );
        assert_eq!(
            propose(&skill, Some("H")),
            summarized(ProjectTool::Skill(SkillCall::ReplaceSection {
                file: style(SKILL_MD),
                heading: "H".into(),
                text: "T".into()
            }))
        );
        assert_eq!(
            propose(&agent, None),
            summarized(ProjectTool::Agent(AgentCall::Propose {
                file: helper,
                text: "T".into()
            }))
        );
        // The highlight, in whichever editor holds it.
        assert_eq!(
            tool("read_highlighted", json!({})),
            ProjectTool::Highlighted { text: None }
        );
        assert_eq!(
            tool(
                "replace_highlighted",
                json!({"text": "T", "summary": "Says T."})
            ),
            summarized(ProjectTool::Highlighted {
                text: Some("T".into())
            })
        );
        // A target sent as JSON text is read as the object it holds.
        assert_eq!(
            tool("read_instructions", json!({"target": md.to_string()})),
            ProjectTool::ClaudeMd(ClaudeMdCall::Read {
                file: ClaudeMdKind::Project
            })
        );
        // What is wrong is said.
        for (name, args, why) in [
            ("read_instructions", json!({}), "needs target"),
            (
                "read_instructions",
                json!({"target": {"kind": "readme"}}),
                "not readme",
            ),
            (
                "read_instructions",
                json!({"target": {"kind": "claude_md", "file": "other"}}),
                "project or global",
            ),
            (
                "read_instructions",
                json!({"target": {"kind": "skill", "skill": "style"}}),
                "needs scope",
            ),
            (
                "read_instructions",
                json!({"target": {"kind": "skill", "scope": "global"}}),
                "needs skill",
            ),
            (
                "read_instructions",
                json!({"target": {"kind": "agent", "scope": "global"}}),
                "needs name",
            ),
            (
                "read_instructions",
                json!({"target": agent, "heading": "H"}),
                "read and proposed whole",
            ),
            (
                "outline_instructions",
                json!({"target": agent}),
                "no outline",
            ),
            (
                "propose_instructions",
                json!({"target": md, "summary": "S."}),
                "needs text",
            ),
            (
                "replace_highlighted",
                json!({"summary": "S."}),
                "needs text",
            ),
            ("save_claude_md", json!({"text": "x"}), "no tool"),
        ] {
            let said = refused(call(name, args.clone()));
            assert!(said.contains(why), "{name} {args}: {said}");
        }
        let long = "x".repeat(CLAUDE_MD_MAX_CHARS + 1);
        assert!(
            refused(call(
                "propose_instructions",
                json!({"target": md, "text": long, "summary": "S."})
            ))
            .contains("at most")
        );
        // The old names are gone (a clean break, the user's decision of 2026-11-19).
        for old in [
            "read_claude_md",
            "propose_claude_md",
            "read_skill_file",
            "propose_agent",
        ] {
            assert!(refused(call(old, json!({}))).contains("no tool"), "{old}");
        }
    }

    /// Item 191: the tools a proposal to a CLAUDE.md or a skill's file comes through, each asking
    /// for a summary.
    #[test]
    fn each_proposing_tool_asks_for_a_summary_and_no_other_does() {
        let Handled::Reply(list) =
            handle(&json!({"method": "tools/list", "jsonrpc": "2.0", "id": 1}))
        else {
            panic!("a reply")
        };
        let tools = list["result"]["tools"].as_array().unwrap();
        for tool in tools {
            let name = tool["name"].as_str().unwrap();
            let schema = &tool["inputSchema"];
            let asks = schema["properties"].get("summary").is_some();
            let required = schema["required"]
                .as_array()
                .is_some_and(|r| r.contains(&json!("summary")));
            assert_eq!(asks, SUMMARIZED.contains(&name), "{name}");
            assert_eq!(required, SUMMARIZED.contains(&name), "{name}");
        }
        assert!(SUMMARY_WORDS.contains(&SUMMARY_MAX_CHARS.to_string()));
    }

    /// Item 191.
    #[test]
    fn a_summary_is_required_and_refused_past_its_cap_not_cut() {
        let args = |summary: Option<&str>| {
            let mut args = json!({"target": {"kind": "skill", "scope": "global", "skill": "style"}, "heading": "H", "text": "T"});
            if let Some(summary) = summary {
                args["summary"] = json!(summary);
            }
            args
        };
        for name in SUMMARIZED {
            assert!(
                refused(call(name, args(None))).contains("needs summary"),
                "{name}"
            );
            assert!(
                refused(call(name, args(Some("  ")))).contains("needs summary"),
                "{name}"
            );
        }
        let most = "é".repeat(SUMMARY_MAX_CHARS);
        let Handled::Call { tool, .. } = call("propose_instructions", args(Some(&most))) else {
            panic!("the cap itself is taken")
        };
        assert_eq!(tool.summarized().0.as_deref(), Some(most.as_str()));
        let past = "x".repeat(SUMMARY_MAX_CHARS + 1);
        let why = refused(call("propose_instructions", args(Some(&past))));
        assert!(
            why.contains("at most 200") && why.contains("has 201"),
            "{why}"
        );
        // A call that reads or proposes notes takes none.
        let Handled::Call { tool, .. } = call("propose_notes", json!({"text": "x"})) else {
            panic!("a call")
        };
        assert_eq!(tool.summarized().0, None);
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
        assert!(told(&stale).starts_with("The project's notes changed after this proposal"));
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

    fn cmd(name: &str, line: &str, description: &str) -> ProjectCommand {
        ProjectCommand {
            name: name.into(),
            command: line.into(),
            description: description.into(),
            section: None,
            shell: None,
        }
    }

    #[test]
    fn command_calls_read_their_arguments_as_the_store_checks_them() {
        assert_eq!(
            call(
                "propose_command",
                json!({"name": " test ", "command": " cargo test --workspace ", "description": "All but the UI."})
            ),
            Handled::Call {
                id: json!(9),
                tool: ProjectTool::ProposeCommand {
                    command: cmd("test", "cargo test --workspace", "All but the UI."),
                    keep_section: true,
                    keep_shell: true,
                }
            }
        );
        assert_eq!(
            call("propose_command", json!({"name": "t", "command": "x"})),
            Handled::Call {
                id: json!(9),
                tool: ProjectTool::ProposeCommand {
                    command: cmd("t", "x", ""),
                    keep_section: true,
                    keep_shell: true,
                }
            }
        );
        // Re-review RR1: the schema offers a shell that clears one, as its text names; since
        // 7b.38 the word any, Gemini taking no empty enum value. Both clear it.
        let all = tools();
        let shell = &all
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "propose_command")
            .unwrap()["inputSchema"]["properties"]["shell"]["enum"];
        assert!(shell.as_array().unwrap().contains(&json!("any")), "{shell}");
        for cleared in ["any", ""] {
            let Handled::Call {
                tool:
                    ProjectTool::ProposeCommand {
                        command,
                        keep_shell,
                        ..
                    },
                ..
            } = call(
                "propose_command",
                json!({"name": "t", "command": "x", "shell": cleared}),
            )
            else {
                panic!("not a proposal");
            };
            assert_eq!(command.shell, None, "{cleared:?}");
            assert!(!keep_shell, "{cleared:?} clears, it does not keep");
        }
        // A shell named is kept (item 243); one Hive does not run is refused.
        let Handled::Call {
            tool: ProjectTool::ProposeCommand { command, .. },
            ..
        } = call(
            "propose_command",
            json!({"name": "t", "command": "x", "shell": "bash"}),
        )
        else {
            panic!("not a proposal");
        };
        assert_eq!(command.shell.as_deref(), Some("bash"));
        assert!(!matches!(
            call(
                "propose_command",
                json!({"name": "t", "command": "x", "shell": "fish"})
            ),
            Handled::Call { .. }
        ));
        // A section named is kept trimmed; an empty one takes the command out of any.
        let Handled::Call { tool, .. } = call(
            "propose_command",
            json!({"name": "t", "command": "x", "section": " Test "}),
        ) else {
            panic!("not a call");
        };
        let ProjectTool::ProposeCommand {
            command,
            keep_section,
            ..
        } = tool
        else {
            panic!("not a proposal");
        };
        assert_eq!(command.section.as_deref(), Some("Test"));
        assert!(!keep_section);
        let Handled::Call { tool, .. } = call(
            "propose_command",
            json!({"name": "t", "command": "x", "section": ""}),
        ) else {
            panic!("not a call");
        };
        assert_eq!(
            tool,
            ProjectTool::ProposeCommand {
                command: cmd("t", "x", ""),
                keep_section: false,
                keep_shell: true,
            }
        );
        assert!(
            refused(call(
                "propose_command",
                json!({"name": "t", "command": "x", "section": "a\nb"})
            ))
            .contains("one line")
        );
        assert!(
            refused(call(
                "propose_command",
                json!({"name": "t", "command": "a\nb"})
            ))
            .contains("one line")
        );
        assert!(refused(call("propose_command", json!({"name": "t"}))).contains("needs command"));
        assert_eq!(
            call("propose_remove_command", json!({"name": " t "})),
            Handled::Call {
                id: json!(9),
                tool: ProjectTool::ProposeRemoveCommand { name: "t".into() }
            }
        );
        assert_eq!(
            call("list_commands", json!({})),
            Handled::Call {
                id: json!(9),
                tool: ProjectTool::ListCommands
            }
        );
    }

    #[test]
    fn list_commands_says_whether_enter_is_pressed_then_each_command() {
        let mut notes = ProjectNotes::default();
        assert_eq!(
            commands_text(&notes),
            "No commands yet. Run in terminal types a command and presses Enter."
        );
        notes.commands = vec![
            cmd("build", "cargo build", ""),
            cmd("test", "cargo test", "All but the UI."),
        ];
        notes.press_enter = false;
        assert_eq!(
            commands_text(&notes),
            "2 commands. Run in terminal types a command and leaves it for the user to run.\n\n\
             build\n  cargo build\n\ntest\n  cargo test\n  All but the UI."
        );
    }

    #[test]
    fn an_accepted_command_is_added_changed_or_removed_and_nothing_when_it_changed_since() {
        let (dir, mut store) = store_with("# Notes", None);
        store
            .keep_commands("E:\\m", vec![cmd("build", "cargo build", "")], false)
            .unwrap();
        let add = Proposed::Command {
            name: "test".into(),
            before: None,
            after: Some(Box::new(cmd("test", "cargo test", ""))),
        };
        let added = settle(&mut store, "E:\\m", &add, true);
        assert_eq!(told(&added), "The user accepted: the commands are saved.");
        let change = Proposed::Command {
            name: "build".into(),
            before: Some(Box::new(cmd("build", "cargo build", ""))),
            after: Some(Box::new(cmd("build", "cargo build --release", ""))),
        };
        settle(&mut store, "E:\\m", &change, true);
        assert_eq!(
            store.get("E:\\m").commands,
            [
                cmd("build", "cargo build --release", ""),
                cmd("test", "cargo test", "")
            ],
            "changed in place, added at the end"
        );
        let saved = NotesStore::load(dir.path()).0.get("E:\\m");
        assert_eq!((saved.text.as_str(), saved.press_enter), ("# Notes", false));

        // The proposal saw the old build; the user has changed it since.
        let stale = settle(&mut store, "E:\\m", &change, true);
        assert!(stale.problem.is_some() && stale.saved.is_none());
        let remove = Proposed::Command {
            name: "test".into(),
            before: Some(Box::new(cmd("test", "cargo test", ""))),
            after: None,
        };
        assert!(!told(&settle(&mut store, "E:\\m", &remove, false)).contains("accepted"));
        assert_eq!(store.get("E:\\m").commands.len(), 2, "declined");
        settle(&mut store, "E:\\m", &remove, true);
        assert_eq!(
            store.get("E:\\m").commands,
            [cmd("build", "cargo build --release", "")]
        );
    }

    #[test]
    fn read_notes_answers_the_link_then_the_notes() {
        let none = notes_text(&ProjectNotes::default());
        assert_eq!(none, "Wiki link: none\n\nNotes: none yet.");
        let some = notes_text(&ProjectNotes {
            text: "# Marigold".into(),
            link: Some("https://wiki.example/m".into()),
            ..ProjectNotes::default()
        });
        assert_eq!(
            some,
            "Wiki link: https://wiki.example/m\n\nNotes (Markdown):\n# Marigold"
        );
    }

    /// Item 202: a session's proposed notes are at most 1,500 characters, refused past that with
    /// how far over, never cut; the user's own typing keeps the store's larger cap.
    #[test]
    fn proposed_notes_are_short() {
        let most = "é".repeat(PROPOSED_NOTES_MAX_CHARS);
        let Handled::Call { tool, .. } = call("propose_notes", json!({"text": most})) else {
            panic!("the cap itself is taken")
        };
        assert_eq!(tool, ProjectTool::ProposeNotes { text: most });
        let past = "x".repeat(PROPOSED_NOTES_MAX_CHARS + 25);
        let why = refused(call("propose_notes", json!({"text": past})));
        assert!(
            why.contains("at most 1500") && why.contains("has 1525") && why.contains("25 over"),
            "{why}"
        );
        let Handled::Reply(list) =
            handle(&json!({"method": "tools/list", "jsonrpc": "2.0", "id": 1}))
        else {
            panic!("a reply")
        };
        let tools = list["result"]["tools"].as_array().unwrap();
        let notes = tools.iter().find(|t| t["name"] == "propose_notes").unwrap();
        let words = notes["description"].as_str().unwrap();
        assert!(
            words.contains("at most 1500 characters") && words.contains("short"),
            "{words}"
        );
        // 7b.35, sub-phase F: the rule is said in the tool's description, not the instructions.
        assert!(words.contains("short and to the point"), "{words}");
        assert!(words.contains("built on what read_notes gave"), "{words}");
    }

    /// Item 204: a session proposes the repository link as it does the wiki link; accepted, it is
    /// kept beside the notes and the wiki link, which stay; read_notes names it once one is kept.
    #[test]
    fn a_repository_link_is_proposed_settled_and_read() {
        assert_eq!(
            call(
                "propose_repo_link",
                json!({"link": " https://gitlab.example/g/m "})
            ),
            Handled::Call {
                id: json!(9),
                tool: ProjectTool::ProposeRepo {
                    link: Some("https://gitlab.example/g/m".into())
                }
            }
        );
        assert!(
            refused(call(
                "propose_repo_link",
                json!({"link": "git@gitlab.example:g/m.git"})
            ))
            .contains("not an http or https address")
        );
        let (_dir, mut store) = store_with("# Marigold", Some("https://wiki.example/m"));
        let repo = Proposed::Repo {
            before: None,
            after: Some("https://gitlab.example/g/m".into()),
        };
        let accepted = settle(&mut store, "E:\\m", &repo, true);
        assert_eq!(
            told(&accepted),
            "The user accepted: the repository link is saved."
        );
        let saved = store.get("E:\\m");
        assert_eq!(saved.repo.as_deref(), Some("https://gitlab.example/g/m"));
        assert_eq!(saved.link.as_deref(), Some("https://wiki.example/m"));
        assert_eq!(saved.text, "# Marigold");
        assert_eq!(
            notes_text(&saved),
            "Wiki link: https://wiki.example/m\nRepository: https://gitlab.example/g/m\n\n\
             Notes (Markdown):\n# Marigold"
        );
        let stale = Proposed::Repo {
            before: None,
            after: Some("https://gitlab.example/other".into()),
        };
        assert_eq!(settle(&mut store, "E:\\m", &stale, true).saved, None);
        assert_eq!(
            saved.repo,
            store.get("E:\\m").repo,
            "a stale proposal writes nothing"
        );
    }

    /// 7b.35 sub-phase C: list_skills takes a skill's name; an empty one is the plain list.
    #[test]
    fn list_skills_takes_a_skills_name() {
        let listed = |args: Value| match call("list_skills", args) {
            Handled::Call { tool, .. } => tool,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            listed(json!({})),
            ProjectTool::Skill(SkillCall::List { skill: None })
        );
        assert_eq!(
            listed(json!({"skill": " "})),
            ProjectTool::Skill(SkillCall::List { skill: None })
        );
        assert_eq!(
            listed(json!({"skill": "wiki-docs"})),
            ProjectTool::Skill(SkillCall::List {
                skill: Some("wiki-docs".into())
            })
        );
    }

    /// 7b.40: a chat is served the global proposals and what reading them needs, and every call
    /// that names a project's file, or a tool left out, is refused with the reason.
    #[test]
    fn a_chat_is_served_the_global_proposals_only() {
        let list = json!({"method": "tools/list", "jsonrpc": "2.0", "id": 1});
        let init = json!({"method": "initialize", "jsonrpc": "2.0", "id": 0, "params": {}});
        let Handled::Reply(listed) = handle_chat(&list, true) else {
            panic!("a list is a reply")
        };
        let names: Vec<&str> = listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, CHAT_TOOLS);
        let Handled::Reply(told) = handle_chat(&init, true) else {
            panic!("initialize is a reply")
        };
        let told = told["result"]["instructions"].as_str().unwrap();
        assert!(told.contains("belongs to no project"), "{told}");
        let call = |name: &str, args: Value| {
            let message = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": {"name": name, "arguments": args}});
            handle_chat(&message, true)
        };
        let refused = |handled: Handled| match handled {
            Handled::Reply(v) => v["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .to_owned(),
            other => panic!("not refused: {other:?}"),
        };
        let propose = |target: Value| json!({"target": target, "text": "# Rules\n", "summary": "Adds a rule."});
        // Each project's file, and a CLAUDE.md with no file named, which is the project's.
        for target in [
            json!({"kind": "claude_md"}),
            json!({"kind": "claude_md", "file": "project"}),
            json!({"kind": "skill", "scope": "project", "skill": "s"}),
            json!({"kind": "agent", "scope": "project", "name": "a"}),
            // As a model sometimes sends it, an object written out as text.
            json!(r#"{"kind": "claude_md", "file": "project"}"#),
        ] {
            let why = refused(call("propose_instructions", propose(target.clone())));
            assert!(
                why.contains("only the global files are served"),
                "{target}: {why}"
            );
        }
        let why = refused(call(
            "read_instructions",
            json!({"target": {"kind": "claude_md"}}),
        ));
        assert!(why.contains("only the global files"), "{why}");
        for left_out in [
            "read_notes",
            "propose_notes",
            "list_commands",
            "start_agent",
            "read_highlighted",
            "add_task",
        ] {
            let why = refused(call(left_out, json!({})));
            assert!(why.contains("is not served in a chat"), "{left_out}: {why}");
        }
        // The global ones go through as any session's.
        let Handled::Call { tool, .. } = call(
            "propose_instructions",
            propose(json!({"kind": "claude_md", "file": "global"})),
        ) else {
            panic!("a global proposal is a call")
        };
        assert!(matches!(
            tool.summarized().1,
            ProjectTool::ClaudeMd(ClaudeMdCall::Propose {
                file: ClaudeMdKind::Global,
                ..
            })
        ));
        for target in [
            json!({"kind": "skill", "scope": "global", "skill": "s"}),
            json!({"kind": "agent", "scope": "plugin", "name": "a"}),
        ] {
            let read = call("read_instructions", json!({"target": target}));
            assert!(matches!(read, Handled::Call { .. }), "{read:?}");
        }
    }

    /// 7b.40 review finding 2: a chat on Codex is offered the chat's tools, as on Claude.
    #[test]
    fn a_chat_on_codex_is_offered_the_chats_tools() {
        let names = |namespace: Value| -> Vec<String> {
            namespace["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(names(codex_tools_for(Served::ALL, true)), CHAT_TOOLS);
        let project = names(codex_tools_for(Served::ALL, false));
        assert!(project.contains(&"read_notes".to_owned()), "{project:?}");
    }

    /// 7b.35 sub-phase H: with nothing to run an agent on, the project server lists none of the agent
    /// tools, its instructions say nothing of them, Codex is told the same, and a call to one says
    /// plainly why it is not served.
    #[test]
    fn with_nothing_to_run_an_agent_on_no_agent_tool_is_served() {
        let init = json!({"method": "initialize", "jsonrpc": "2.0", "id": 0, "params": {}});
        let list = json!({"method": "tools/list", "jsonrpc": "2.0", "id": 1});
        let reply = |h: Handled| match h {
            Handled::Reply(v) => v,
            other => panic!("{other:?}"),
        };
        for tasks in [true, false] {
            let none = Served {
                tasks,
                agents: false,
                ..Served::ALL
            };
            let names: Vec<String> = reply(handle_with(&list, none))["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_owned())
                .collect();
            assert!(names.contains(&"read_notes".to_owned()), "{names:?}");
            for agent_tool in crate::agent_runs::TOOLS {
                assert!(
                    !names.contains(&agent_tool.to_owned()),
                    "{agent_tool} listed"
                );
            }
            assert_eq!(
                crate::tasks::TOOLS
                    .iter()
                    .all(|t| names.contains(&(*t).to_owned())),
                tasks
            );
            let said = reply(handle_with(&init, none))["result"]["instructions"]
                .as_str()
                .unwrap()
                .to_owned();
            assert!(
                !said.contains("agent tools") && !said.contains("list_agent_models"),
                "{said}"
            );
            let codex = codex_tools(none).to_string();
            assert!(
                !codex.contains("start_agent") && !codex.contains("list_agent_models"),
                "{codex}"
            );
            let call = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": {"name": "start_agent", "arguments": {"model": "q", "task": "t"}}});
            let refused = reply(handle_with(&call, none));
            let why = refused["result"]["content"][0]["text"].as_str().unwrap();
            assert!(
                why.contains("not served") && why.contains("a new session has the agent tools"),
                "{why}"
            );
        }
        // With something to run on, they are all there, and said.
        let names = reply(handle_with(&list, Served::ALL)).to_string();
        assert!(crate::agent_runs::TOOLS.iter().all(|t| names.contains(t)));
        let said = reply(handle_with(&init, Served::ALL)).to_string();
        assert!(said.contains("The agent tools"), "{said}");
        assert!(codex_tools(Served::ALL).to_string().contains("start_agent"));
    }

    /// 7b.35 review finding 4: the task sentence says a phase made active asks on a card.
    #[test]
    fn rv4_the_task_sentence_says_active_asks_on_a_card() {
        assert!(
            INSTRUCTIONS.contains("making a phase active asks"),
            "{INSTRUCTIONS}"
        );
    }
}
