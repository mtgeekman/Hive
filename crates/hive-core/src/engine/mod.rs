//! The session engine: Hive's own `claude` processes and everything live about them.
//!
//! One owner task holds the process driver and every live session's state (process, turn,
//! permission and question cards, the preview's site cards, proposals to change the project's
//! notes, prompts on their way, spend, context, effort level, Remote
//! Control, side jobs, the text streaming in), so nothing waits on a child while holding the
//! window's state. The
//! shell talks to it through an [`Engine`] handle and gets [`Update`]s back.
//!
//! The transcript stays the truth (decided at the Phase 5 open): chat rows come from the
//! transcript's growth, read by the window's state. The engine adds what the file cannot (text
//! while it streams, permission requests, status, cost) and says when to read the file
//! ([`Update::Grew`]): whenever a stream line ends a block, and for a while after, since the CLI
//! writes a line 28 to 165 ms after its stream line and can write the last one after the turn's
//! `result` (measured 2026-10-20).
//!
//! Processes start on composer focus (pre-warm) or on a send, under the id the UI chose: the
//! session's own for a resume, a new one for a new session or a fork. A session is resumed only
//! after a fresh `claude agents --json` shows it is not live elsewhere (spec D9), since two
//! processes on one session each miss the other's turns (probe p22). The warm pool's policy
//! ([`pool`]) stops idle processes.

mod agy;
mod codex;
mod codex_models;
pub use codex_models::CodexModels;
mod owner;
#[cfg(test)]
mod phase6_review_tests;
#[cfg(test)]
mod phase6_tests;
#[cfg(test)]
mod phase7b10_tests;
#[cfg(test)]
mod phase7b14_tests;
#[cfg(test)]
mod phase7b15_tests;
#[cfg(test)]
mod phase7b16_tests;
#[cfg(test)]
mod phase7b1_review_tests;
#[cfg(test)]
mod phase7b22_tests;
#[cfg(test)]
mod phase7b23_tests;
#[cfg(test)]
mod phase7b27_tests;
#[cfg(test)]
mod phase7b2_tests;
#[cfg(test)]
mod phase7b33_tests;
#[cfg(test)]
mod phase7b35_tests;
#[cfg(test)]
mod phase7b3_review_tests;
#[cfg(test)]
mod phase7b3_tests;
#[cfg(test)]
mod phase7b4_review_tests;
#[cfg(test)]
mod phase7b4_tests;
#[cfg(test)]
mod phase7b52_tests;
#[cfg(test)]
mod phase7b6_review_tests;
#[cfg(test)]
mod phase7b6_tests;
#[cfg(test)]
mod phase7b7_tests;
#[cfg(test)]
mod phase7b_tests;
pub mod pool;
#[cfg(test)]
mod review_tests;
mod session;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use hive_protocol::SpawnOptions;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};
use ts_rs::TS;

/// How long Hive waits for the CLI to answer one of its own control requests (deferred/phase-02).
/// The CLI's permission requests wait for the user for as long as it takes.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The largest image an attachment may be, decoded (the API's limit per image).
pub const IMAGE_MAX_BYTES: usize = 5 * 1024 * 1024;
/// The largest PDF an attachment may be, decoded (the API's limit per request).
pub const PDF_MAX_BYTES: usize = 32 * 1024 * 1024;
/// The largest text file an attachment may be.
pub const TEXT_MAX_BYTES: usize = 1024 * 1024;
/// The image types the API reads.
pub const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/// What the engine needs from its surroundings.
#[derive(Clone)]
pub struct EngineConfig {
    /// `claude` on PATH, or another (fake-claude in tests and development).
    pub program: OsString,
    /// Set in every child after the host's variables are removed.
    pub env: Vec<(OsString, OsString)>,
    pub pool: pool::Limits,
    pub request_timeout: Duration,
    /// Runs `claude agents --json` before resuming a session, and refuses to resume one that is
    /// live elsewhere.
    pub check_before_resume: bool,
    /// When that listing fails, the process list says what it can (`live::guess`). The shell turns
    /// it on; a test on fake-claude keeps to the listing, since what it finds is the machine's.
    pub guess_live: bool,
    /// Last say over a child's options, for tests (which fixture fake-claude replays).
    pub customize: Option<Customize>,
    /// Serves Hive's tool servers to each process: the preview tools (Phase 7b.6) and, for a
    /// process started with a project, the project's notes tools (Phase 7b.7). The shell, which
    /// runs the preview tools, says so; with it off, `initialize` names no server, as before.
    pub host_tools: bool,
    /// `codex` on PATH, or another (fake-codex in tests), for a Codex session (7b.28).
    pub codex_program: OsString,
    /// Codex's `models_cache.json`, the picker's Codex list until a session reads one (7b.31).
    pub codex_models_cache: Option<std::path::PathBuf>,
    /// Each Codex session's process asks `model/list` and `windowsSandbox/readiness` once
    /// initialized, refreshing the picker (7b.31, probe c14). The shell turns it on; a test on
    /// fake-codex replaying a probe recorded without them keeps it off, as fake-codex refuses a
    /// request its recording lacks.
    pub codex_refresh: bool,
    /// `agy` on PATH, or another (fake-agy in tests), for an Antigravity session (7b.38).
    pub agy_program: OsString,
    /// The open Antigravity sessions' logs, which the window state opens their rows from.
    pub agy_logs: crate::agy::Logs,
    /// How an Antigravity session reaches Hive's tools (7b.38): Hive's own program in bridge mode
    /// and the pipe it connects to. `None` serves it none (tests, development).
    pub bridge: Option<Bridge>,
}

/// Hive's own program and its bridge pipe (7b.38), which an Antigravity session's MCP servers name.
#[derive(Debug, Clone)]
pub struct Bridge {
    pub program: String,
    pub pipe: String,
}

/// The pids `claude agents --json` may list a process of Hive's under, for a check on `session`,
/// from `started` (each process Hive started, with its session): each started process and what it
/// started directly. The CLI the listing names may sit there, below what Hive started: npm's
/// `claude.cmd` runs `node` (7b.14 review 1), and a Bun or Volta shim runs the CLI under it (item
/// 213). No further: a `claude` a session's tool starts sits two levels below a native CLI (its shell
/// between), and it is another process, on another session or on this one (`claude -c`), whose
/// collision must show (7b.22 review finding 8, which took back a second level). The same set
/// serves every session, and the guess from the process list when the listing failed; `session` is
/// kept for the callers, which ask per session.
pub(crate) fn own_pids(started: &HashMap<u32, String>, session: &str) -> HashSet<u32> {
    own_pids_with(started, session, |roots| {
        hive_platform::processes_started_by(roots).unwrap_or_default()
    })
}

fn own_pids_with(
    started: &HashMap<u32, String>,
    _session: &str,
    children: impl Fn(&[u32]) -> Vec<u32>,
) -> HashSet<u32> {
    let all: Vec<u32> = started.keys().copied().collect();
    let mut own: HashSet<u32> = all.iter().copied().collect();
    own.extend(children(&all));
    own
}

/// Changes a child's options just before it starts.
pub type Customize = Arc<dyn Fn(&Target, &mut SpawnOptions) + Send + Sync>;

impl EngineConfig {
    pub fn new(program: OsString) -> Self {
        Self {
            program,
            env: Vec::new(),
            pool: pool::Limits::default(),
            request_timeout: REQUEST_TIMEOUT,
            check_before_resume: true,
            guess_live: false,
            customize: None,
            host_tools: false,
            codex_program: OsString::from("codex"),
            codex_models_cache: None,
            codex_refresh: false,
            agy_program: OsString::from("agy"),
            agy_logs: crate::agy::Logs::default(),
            bridge: None,
        }
    }
}

/// The session a command is for, and how to start its process if none runs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    /// The session's id: its own for a resume, the one the UI chose for a new session or a fork.
    pub session: String,
    /// The project's folder, where the process runs.
    pub cwd: String,
    pub start: Start,
    /// The model to start with (`--model`); `None` for the CLI's choice.
    pub model: Option<String>,
    /// The effort level to start with (`--effort`); `None` for the CLI's choice.
    #[serde(default)]
    pub effort: Option<String>,
    /// The permission mode to start with (`--permission-mode`).
    pub mode: Option<String>,
    /// The user agreed to resume although live status is unknown (spec Defaults, Collisions).
    #[serde(default)]
    pub resume_unknown: bool,
    /// The project's key, which its notes are kept by (Phase 7b.7): the shell fills it in
    /// (`State::project_key_at`), never the UI, and the project's tools read and propose that
    /// project's notes. With none, Hive does not serve those tools to the process.
    #[serde(skip_deserializing)]
    #[ts(skip)]
    pub project: Option<String>,
    /// The local model server the session runs on, by its id in Settings (item 260); `None` for a
    /// session on the user's own Claude login.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub local: Option<String>,
    /// That server's environment, its key included: the shell fills it from Settings and the
    /// Windows Credential Manager, never the UI.
    #[serde(skip_deserializing)]
    #[ts(skip)]
    pub local_env: crate::local::LocalEnv,
    /// The tools an agent starts with (`--tools`, and then `--strict-mcp-config`: no MCP server
    /// from the user's config; item 264); `None` for every tool. Only the engine sets it, never
    /// the UI.
    #[serde(skip_deserializing)]
    #[ts(skip)]
    pub tools: Option<String>,
    /// For an agent: the session that started it (item 264). Only the engine sets it.
    #[serde(skip_deserializing)]
    #[ts(skip)]
    pub agent_of: Option<String>,
    /// A chat's session (7b.40): it runs in a chat folder, and is served the preview tools and the
    /// global proposals only. The shell sets it from the folder (`State::chat_folders`), never the
    /// UI.
    #[serde(skip_deserializing)]
    #[ts(skip)]
    pub chat: bool,
    /// Set for a Codex session (7b.28): its process is `codex app-server`, its thread the
    /// session's. A Claude session leaves it out.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub engine: Option<crate::index::Engine>,
    /// The model the transcript last recorded: only what the user's usage limits are checked for
    /// before the session's process says its model. A resume is never started with it.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub recorded_model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Start {
    /// Continue the session (`--resume`).
    Resume,
    /// A session with no transcript yet (`--session-id`).
    New,
    /// A copy of session `from` (`--resume <from> --fork-session --session-id`).
    Fork { from: String },
}

/// A message from the composer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Outgoing {
    /// The id the UI gave it; the transcript's line for it carries the same.
    pub uuid: String,
    pub text: String,
    pub attachments: Vec<OutgoingAttachment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum OutgoingAttachment {
    /// Base64 data of one of [`IMAGE_TYPES`].
    #[serde(rename_all = "camelCase")]
    Image { media_type: String, data: String },
    /// Base64 data of a PDF.
    Pdf { title: Option<String>, data: String },
    /// A text file's contents.
    Text { title: Option<String>, text: String },
}

impl Outgoing {
    /// Why the message cannot be sent as it is: an attachment of a type or size the API does
    /// not take.
    pub fn check(&self) -> Result<(), String> {
        for attachment in &self.attachments {
            let name = |title: &Option<String>| title.clone().unwrap_or_else(|| "a file".into());
            match attachment {
                OutgoingAttachment::Image { media_type, data } => {
                    if !IMAGE_TYPES.contains(&media_type.as_str()) {
                        return Err(format!(
                            "{media_type} images cannot be sent; PNG, JPEG, GIF and WebP can"
                        ));
                    }
                    if decoded_len(data) > IMAGE_MAX_BYTES {
                        return Err("An image can be at most 5 MB.".into());
                    }
                }
                OutgoingAttachment::Pdf { title, data } => {
                    if decoded_len(data) > PDF_MAX_BYTES {
                        return Err(format!(
                            "{} is over 32 MB, the most a PDF can be.",
                            name(title)
                        ));
                    }
                }
                OutgoingAttachment::Text { title, text } => {
                    if text.len() > TEXT_MAX_BYTES {
                        return Err(format!(
                            "{} is over 1 MB, the most a text file can be.",
                            name(title)
                        ));
                    }
                }
            }
        }
        if self.text.trim().is_empty() && self.attachments.is_empty() {
            return Err("There is nothing to send.".into());
        }
        Ok(())
    }

    fn input(&self) -> hive_protocol::UserInput {
        use hive_protocol::Attachment;
        hive_protocol::UserInput {
            text: self.text.clone(),
            attachments: self
                .attachments
                .iter()
                .map(|a| match a {
                    OutgoingAttachment::Image { media_type, data } => Attachment::Image {
                        media_type: media_type.clone(),
                        data_base64: data.clone(),
                    },
                    OutgoingAttachment::Pdf { title, data } => Attachment::PdfDocument {
                        title: title.clone(),
                        data_base64: data.clone(),
                    },
                    OutgoingAttachment::Text { title, text } => Attachment::TextDocument {
                        title: title.clone(),
                        text: text.clone(),
                    },
                })
                .collect(),
            uuid: Some(self.uuid.clone()),
        }
    }
}

/// The size of base64 `data` once decoded.
fn decoded_len(data: &str) -> usize {
    let padding = data.bytes().rev().take_while(|&b| b == b'=').count();
    (data.len() / 4 * 3).saturating_sub(padding)
}

/// The user's answer on a permission card.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Choice {
    /// Allow once.
    Allow,
    /// Allow, and have the CLI save the rule it suggested.
    Always,
    Deny {
        message: Option<String>,
    },
    /// The user's answers on a question card, keyed by each question's text: an option's label,
    /// several labels joined with ", " for a multiSelect question, or what the user typed.
    Answers {
        answers: BTreeMap<String, String>,
        /// The user's note on a question, keyed as `answers` (item 239); sent beside its answer.
        #[serde(default)]
        notes: BTreeMap<String, String>,
    },
}

/// Everything live about one session, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LiveState {
    pub session: String,
    /// Grows with every change, so the UI can drop a state older than one it has.
    pub revision: u64,
    pub process: Process,
    pub turn: Turn,
    pub model: Option<String>,
    /// The model a typed `/model` moved the process to, as `get_settings` reports it (probe p38),
    /// until a pick or the process's end: the UI keeps it for the next start.
    pub typed_model: Option<String>,
    pub mode: Option<String>,
    /// The effort level in force, when known: what Hive started the process with or set, as the
    /// CLI's `get_settings` confirms it, a typed `/effort` included (probe p30).
    pub effort: Option<String>,
    /// Permission requests waiting for the user, oldest first.
    pub cards: Vec<PermissionCard>,
    /// What the user answered this run, newest last (the 50 newest).
    pub decisions: Vec<Decision>,
    /// Messages sent whose transcript line may not have landed yet. The UI hides one once an
    /// item with its uuid is read.
    pub sent: Vec<SentPrompt>,
    /// The session's cost as the CLI reports it: the last `total_cost_usd`, a running total the
    /// CLI keeps for the session and carries into a process that resumes it after a clean exit
    /// (probe p21). Zero until a turn ends.
    pub spend_usd: f64,
    /// The local model server the process runs on, by its id in Settings (items 259 and 261): its
    /// spend is not counted, and its model picker shows only that server. `None` on the login.
    pub local: Option<String>,
    /// Turns this run has seen end.
    pub turns: u32,
    /// Side jobs started this run (subagents and background shells), from the task lines.
    pub jobs: Vec<LiveJob>,
    /// Foreground shell calls running now that the CLI has given a task, whose output grows in
    /// the task's file until the call ends (item 156). No side jobs: nothing lists them.
    pub foreground: Vec<ForegroundShell>,
    /// The reply being written.
    pub overlay: Option<Overlay>,
    /// The number of the last streamed delta this state holds ([`TextDelta::seq`]): a UI that
    /// takes this state drops a delta at or below it, which the state already has, so a delta in
    /// flight as a UI reloads shows once (item 222).
    pub text_seq: u64,
    /// What went wrong last: a request that got no answer, a process that ended, a resume
    /// refused.
    pub notice: Option<String>,
    /// Why the last start was refused or failed, while the session stays asleep for it; the UI
    /// acts on this (Resume anyway, giving the message back), never on the notice's words
    /// (review R7).
    pub refused: Option<Refusal>,
    /// From `initialize`: what the selects and the slash-command list offer.
    pub info: Option<SessionInfo>,
    /// Why the last context read came to nothing (Phase 7b.3 review RV3): the CLI refused it,
    /// its answer did not read, or it did not answer in time; cleared by the next read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub context_failed: Option<String>,
    /// Remote Control on the session's process (Phase 7b.4), while it is on or being turned on:
    /// the CLI connects the session to claude.ai, where the user can go on with it from the
    /// browser or the phone. It ends with the process.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub remote: Option<Remote>,
    /// The preview's site cards (Phase 7b.6, item 34): a page the session asked to open on a host
    /// that is not this machine's, waiting for the user's leave.
    pub sites: Vec<SiteCard>,
    /// Changes the session proposed to its project's notes (Phase 7b.7, item 43), waiting for the
    /// user's Accept or Decline.
    pub proposals: Vec<ProposalCard>,
    /// Questions the user's MCP servers asked through the CLI (MCP elicitation, 7b.35), waiting
    /// for the user's answer on a card.
    pub elicitations: Vec<crate::elicit::ElicitationCard>,
    /// Agents the session asked to start on another model, waiting on the user's card (item 264).
    pub agent_cards: Vec<crate::agent_runs::AgentCard>,
    /// The agents the session started this run, oldest first (item 264).
    pub agents: Vec<crate::agent_runs::AgentRun>,
    /// For an agent another session started: that session's id (item 264).
    pub agent_of: Option<String>,
    /// The CLI's suggested next prompt after the last turn (7b.47, t635; probe p55), for the
    /// composer's ghost text: until a message is sent, a turn starts or the process ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub suggestion: Option<String>,
    /// The compactions Hive made by itself this run (7b.47, t721), by their row's id, with the
    /// minutes the session sat idle first: the row's tag until Settings, which keeps them, is read
    /// again at the next start.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(as = "Option<BTreeMap<String, u32>>", optional)]
    pub auto_compacted: BTreeMap<String, u32>,
}

/// A session asked the preview pane to open a page on a host that is not this machine's: the
/// first visit to each host waits for the user (decided 2026-10-28), then the host is allowed for
/// the rest of the process's run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteCard {
    /// The `mcp_message` request the call came in, which the answer goes to.
    pub request_id: String,
    pub host: String,
    pub url: String,
    pub since_ms: u64,
    /// It asks about a page already open, which a page tool would read or act on, not one a
    /// navigate would open (item 150).
    pub on_page: bool,
}

/// A change a session proposed to its project's notes through the project's tools (Phase 7b.7,
/// item 43, decided 2026-10-28): nothing is written before the user accepts it, and Accept is
/// refused when what it replaces changed since (the user edited the notes meanwhile).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProposalCard {
    /// The `mcp_message` request the call came in, which the answer goes to.
    pub request_id: String,
    /// The project whose notes it changes, by key.
    pub project: String,
    pub change: Proposed,
    /// What the change does in a sentence, as the session put it: every proposal to a CLAUDE.md
    /// or a skill's file has one (item 191); the notes' changes have none.
    pub summary: Option<String>,
    pub since_ms: u64,
}

/// What a proposal changes: what it replaces, as it read when proposed, and what it would be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Proposed {
    /// The notes' whole text.
    Notes { before: String, after: String },
    /// The wiki link; none is no link.
    Link {
        before: Option<String>,
        after: Option<String>,
    },
    /// The repository link (item 204); none is no link.
    Repo {
        before: Option<String>,
        after: Option<String>,
    },
    /// The command of this name (item 44): none before is a new one, none after removes it.
    Command {
        name: String,
        before: Option<Box<crate::notes::ProjectCommand>>,
        after: Option<Box<crate::notes::ProjectCommand>>,
    },
    /// Text of a CLAUDE.md (item 161): `what` of `file`, which reads `before` at byte `start`, or
    /// all of it when `whole`. Accepted, it goes to the editor unsaved; only the user's Save writes
    /// the file, or Accept & Save (7b.36) while the editor holds no unsaved text of it.
    ClaudeMd {
        file: crate::claude_md::ClaudeMdKind,
        whole: bool,
        what: String,
        before: String,
        after: String,
        #[ts(type = "number")]
        start: u64,
    },
    /// Text of a skill's file (item 176), as [`Proposed::ClaudeMd`] is.
    Skill {
        file: crate::skills::SkillFile,
        whole: bool,
        what: String,
        before: String,
        after: String,
        #[ts(type = "number")]
        start: u64,
    },
    /// The whole text of an agent's file (item 206); `new` when there is no such file yet, whose
    /// `before` is then empty. Accepted, it goes to the editor unsaved; only the user's Save writes, or Accept & Save (7b.36).
    Agent {
        file: crate::agents::AgentFile,
        new: bool,
        before: String,
        after: String,
    },
    /// A phase of the project's task list made active (7b.35, the user's decision of 2026-11-19:
    /// a session asks through update_phase, and only the user's Accept makes it active). `open`
    /// is its open items; `active` names the phases active now, which stay active.
    Phase {
        phase: String,
        name: String,
        #[ts(type = "number")]
        open: u64,
        active: Vec<String>,
    },
}

impl Proposed {
    /// The change would leave things as they are.
    pub fn changes_nothing(&self) -> bool {
        match self {
            Proposed::Notes { before, after } => before == after,
            Proposed::Link { before, after } => before == after,
            Proposed::Repo { before, after } => before == after,
            Proposed::Command { before, after, .. } => before == after,
            Proposed::ClaudeMd { before, after, .. } => before == after,
            Proposed::Skill { before, after, .. } => before == after,
            Proposed::Agent { before, after, .. } => before == after,
            // An active phase is answered before a card is raised.
            Proposed::Phase { .. } => false,
        }
    }
}

/// The user's word on a site card (Phase 7b.6; Always allow from the 7b.6 review, decided
/// 2026-10-28).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SiteAnswer {
    Deny,
    /// The card's host, for the rest of the process's run.
    Allow,
    /// Any host but a closed site (claude.ai, claude.com, anthropic.com), for the session, kept
    /// across restarts in Hive's settings.
    Always,
}

/// A preview tool call for the shell to run on a page of the session's project's preview (Phase
/// 7b.6), and answer with [`Engine::preview_done`].
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewCall {
    pub session: String,
    /// The project's folder, as the session's process runs in it.
    pub cwd: String,
    pub request_id: String,
    pub tool: crate::preview_tools::PreviewTool,
    /// The tab the call names (Phase 7b.8); without, the one that shows.
    pub tab: Option<u32>,
    /// The hosts the call may act on: the shell refuses a page elsewhere (review finding 2).
    pub hosts: crate::preview_tools::Hosts,
}

/// Where Remote Control stands for a session (probe p35, 2.1.305).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Remote {
    /// `starting` (asked, no word yet), then the CLI's bridge state: `ready`, then `connected`
    /// (p35 had it about 0.4 s later, before any device sent a message), `failed` (lost; the CLI
    /// may connect again; not in a recording), or another word a later CLI uses.
    pub state: String,
    /// The session's link on claude.ai, once the CLI gives it.
    pub url: Option<String>,
    /// Why, when the CLI says (a failed bridge's reason).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub detail: Option<String>,
}

impl LiveState {
    /// A session no process has run for yet.
    pub fn new(session: &str) -> Self {
        Self {
            session: session.to_owned(),
            revision: 0,
            process: Process::Asleep,
            turn: Turn::Idle,
            model: None,
            typed_model: None,
            mode: None,
            effort: None,
            cards: Vec::new(),
            decisions: Vec::new(),
            sent: Vec::new(),
            spend_usd: 0.0,
            local: None,
            turns: 0,
            jobs: Vec::new(),
            foreground: Vec::new(),
            overlay: None,
            text_seq: 0,
            notice: None,
            refused: None,
            info: None,
            context_failed: None,
            remote: None,
            sites: Vec::new(),
            proposals: Vec::new(),
            elicitations: Vec::new(),
            agent_cards: Vec::new(),
            agents: Vec::new(),
            agent_of: None,
            suggestion: None,
            auto_compacted: BTreeMap::new(),
        }
    }

    /// Waiting on the user: a permission card, a site card or a proposal is open.
    pub fn needs_you(&self) -> bool {
        !self.cards.is_empty()
            || !self.sites.is_empty()
            || !self.proposals.is_empty()
            || !self.elicitations.is_empty()
            || !self.agent_cards.is_empty()
    }
}

/// Why Hive did not resume a session (spec D9 and Defaults, Collisions).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Refusal {
    /// It is live in another window; forking goes on in Hive.
    Elsewhere,
    /// Live status is unknown; the user may resume anyway.
    Unknown,
    /// The process could not be started (the folder moved, `claude` missing); the message was
    /// not sent (third round T3).
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Process {
    /// No process: the next message resumes the session.
    Asleep,
    /// Being checked or started; messages sent now go once it is up.
    Starting,
    #[serde(rename_all = "camelCase")]
    Live {
        pid: u32,
        /// When it came up, in milliseconds since the Unix epoch: a side job begun before it ended
        /// with an earlier process, whether or not the transcript says so (7b.50).
        since_ms: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Turn {
    Idle,
    #[serde(rename_all = "camelCase")]
    Working {
        since_ms: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PermissionCard {
    pub request_id: String,
    /// The `tool_use` the request is for.
    pub tool_use_id: Option<String>,
    pub tool: String,
    pub title: Option<String>,
    pub description: Option<String>,
    /// The tool's input as JSON text, at most [`crate::render::PREVIEW_BYTES`], or whole for the
    /// Artifact tool, whose card shows all it sends (Phase 7b.10).
    pub input: String,
    /// The rule "Always allow" would save, as the CLI suggested it (`Bash(git commit *)`);
    /// `None` when the CLI suggested none, and then "Always allow" is not offered.
    pub rule: Option<String>,
    pub blocked_path: Option<String>,
    pub since_ms: u64,
    /// The subagent asking, as its task id; `None` when the session itself asks.
    pub agent_id: Option<String>,
    /// What AskUserQuestion asks: a card with questions is a question card, answered with
    /// [`Choice::Answers`] or skipped with a deny; empty on a permission card.
    pub questions: Vec<Question>,
}

/// One question AskUserQuestion asks, as its request carries it (probe p29, 2.1.305).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    /// The question's text, which keys its answer when it has no `id`.
    pub question: String,
    /// What keys its answer in place of its text: Codex names each question so, and may ask two
    /// of the same words (7b.42). Core's own to set: Claude's questions carry none, whatever
    /// their input says (`drop_odd_texts`).
    #[serde(default)]
    pub id: Option<String>,
    /// A short label for it, such as `Color`.
    #[serde(default)]
    pub header: Option<String>,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    /// More than one option may be chosen.
    #[serde(default)]
    pub multi_select: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct QuestionOption {
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
    /// Markdown to show while the option is in focus (p33; 89 of 4,567 options in the user's
    /// transcripts, 2026-10-23).
    #[serde(default)]
    pub preview: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub tool_use_id: Option<String>,
    pub tool: String,
    /// `allowed`, `always`, `denied` or `answered`, or `elsewhere` for a card the CLI withdrew
    /// once it was answered on another device (p44, item 229).
    pub choice: String,
    /// The rule saved by `always`.
    pub rule: Option<String>,
    /// How long the card waited on the user, in milliseconds (item 124). History does not record it.
    pub waited_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SentPrompt {
    pub uuid: String,
    pub text: String,
    pub attachments: u32,
    pub sent_ms: u64,
    /// Sent while a turn ran: it joins that turn (probe p23).
    pub joined_turn: bool,
    /// What it tells, when Hive sent it and not the user (`messages::hive_line`): the chat shows
    /// such a message as this one line until it is opened (7b.51).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub told: Option<String>,
}

/// A foreground shell call and the task naming its output file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ForegroundShell {
    pub tool_use_id: String,
    pub task_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LiveJob {
    pub task_id: String,
    pub tool_use_id: Option<String>,
    /// `agent` or `shell`, as the render model names side jobs.
    pub kind: String,
    pub description: Option<String>,
    /// `started`, `done`, `failed` or `stopped`.
    pub state: String,
    /// When Hive read its start, in milliseconds since the Unix epoch.
    pub started_ms: u64,
    /// When Hive read its end; `None` while it runs.
    pub ended_ms: Option<u64>,
    /// An Antigravity helper's task (7b.39, task t518), which its tab shows, since agy keeps no
    /// transcript of it Hive reads; `None` for the others.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub prompt: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Overlay {
    pub message_id: Option<String>,
    pub blocks: Vec<OverlayBlock>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OverlayBlock {
    /// The block's place in the reply: a reply's transcript lines are its blocks in this order,
    /// so the UI hides the blocks whose line has landed.
    pub index: u32,
    /// `text`, `thinking` or `tool`.
    pub kind: String,
    pub text: String,
    /// A tool block's tool.
    pub tool: Option<String>,
}

/// Text streamed into the reply being written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TextDelta {
    pub session: String,
    pub message_id: Option<String>,
    pub index: u32,
    pub kind: String,
    pub tool: Option<String>,
    /// Appended to the block's text; empty when the block starts.
    pub text: String,
    /// The session's deltas counted from 1 for the run, never reset ([`LiveState::text_seq`]).
    pub seq: u64,
}

impl TextDelta {
    /// `state` with this delta in it, as the UI's `applyDeltas` has it: another reply's starts afresh.
    fn apply_to(&self, state: &mut LiveState) {
        self.apply(&mut state.overlay);
        state.text_seq = state.text_seq.max(self.seq);
    }

    fn apply(&self, overlay: &mut Option<Overlay>) {
        let current = overlay.get_or_insert_with(|| Overlay {
            message_id: self.message_id.clone(),
            blocks: Vec::new(),
        });
        if current.message_id != self.message_id {
            current.message_id = self.message_id.clone();
            current.blocks.clear();
        }
        match current.blocks.iter_mut().find(|b| b.index == self.index) {
            Some(block) => block.text.push_str(&self.text),
            None => {
                current.blocks.push(OverlayBlock {
                    index: self.index,
                    kind: self.kind.clone(),
                    text: self.text.clone(),
                    tool: self.tool.clone(),
                });
                current.blocks.sort_by_key(|b| b.index);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub version: Option<String>,
    pub models: Vec<ModelChoice>,
    pub commands: Vec<CommandChoice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ModelChoice {
    /// What `--model` and `set_model` take.
    pub value: String,
    pub label: String,
    pub description: Option<String>,
    /// The model id it runs as (`claude-opus-5-5`), as the session's model reads.
    pub resolved: Option<String>,
    /// The effort levels it takes; empty when it takes none.
    pub efforts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CommandChoice {
    pub name: String,
    pub description: Option<String>,
    pub hint: Option<String>,
    /// The other names it answers to, which the composer's list matches too.
    pub aliases: Vec<String>,
}

/// What the engine tells the shell.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// A session's live state changed.
    State(Box<LiveState>),
    /// An Antigravity session's rows have settled (7b.38): the shell has the window state keep
    /// Hive's copy of them, which the session opens to after a restart.
    AgyLog { session: String },
    /// Antigravity's model, thinking and mode lists as a session read them (7b.38): the shell
    /// keeps them for the pickers.
    AgyChoices(crate::agy_sessions::AgyChoices),
    /// A line for bridge `conn` (7b.38): an answer of Hive's tool server to an Antigravity session.
    BridgeReply {
        conn: u64,
        message: serde_json::Value,
    },
    /// An Antigravity session opened or named (7b.38): the shell records it, so its project lists
    /// it across restarts.
    AgySession {
        session: String,
        cwd: String,
        title: Option<String>,
    },
    /// A new Codex session's draft became the thread Codex named (7b.29): what was under `from`
    /// is under `to` from now, and `from` is no session. Sent before `to`'s first state.
    Renamed { from: String, to: String },
    /// An agent started on a local server (item 264): the shell records it, as a local session
    /// started from the picker is.
    LocalSession { session: String, server: String },
    /// A session an agent tool started, with the session that started it (7b.32): the shell
    /// records it, and the session tabs leave it out. A Codex agent's, once Codex named its thread.
    AgentStarted { agent: String, parent: String },
    /// Hive compacted a session by itself (7b.47, t721): the shell records the compaction's row
    /// id with the minutes it sat idle, which tag the row across restarts.
    AutoCompacted {
        session: String,
        row: String,
        minutes: u32,
    },
    /// Text streamed in.
    Text(TextDelta),
    /// The session's transcript has probably grown: read it.
    Grew { session: String },
    /// A process Hive runs reported the plan's usage limits.
    Usage(PlanUsage),
    /// A Codex process reported the ChatGPT plan's limits (7b.30).
    CodexUsage(CodexUsage),
    /// A Codex session's process listed Codex's models and its sandbox's readiness (7b.31): the
    /// picker's Codex list from now on.
    CodexModels(CodexModels),
    /// An agent started in `folder`, a folder inside its parent's, whose project is `project`
    /// (7b.30, the user's report): the folder's project shows inside that one, as a sub-project,
    /// unless the layout already puts it somewhere.
    AgentFolder { folder: String, project: String },
    /// A session's process said what fills its context, as the UI asked.
    Context(Box<ContextBreakdown>),
    /// A session or an agent called `usage_limits` (7b.51): the shell reads `of`'s and answers
    /// with [`Engine::limits_told`].
    LimitsAsked {
        session: String,
        request_id: String,
        of: crate::usage_limits::LimitsOf,
    },
    /// A session works on an engine the user set a limit on, and its usage was read a while ago
    /// (7b.51): the shell reads it again and gives it with [`Engine::usage_readings`].
    LimitsDue(crate::usage_limits::LimitsOf),
    /// A session called a preview tool: the shell runs it and answers.
    Preview(Box<PreviewCall>),
    /// A session left the user a message, or changed one (7b.52): the open ones now.
    Inbox(Vec<crate::inbox::InboxMessage>),
    /// A session's tool changed a project's task list (7b.33): the list now, for an open pane.
    Tasks {
        project: String,
        list: crate::tasks::TaskList,
    },
    /// A project's notes changed as the user accepted a session's proposal (Phase 7b.7): what
    /// they read now, for an open notes panel.
    Notes {
        project: String,
        notes: crate::notes::ProjectNotes,
    },
    /// The user accepted a session's change to a CLAUDE.md: the text the editor is to hold, unsaved.
    ClaudeMdEdit {
        project: String,
        file: crate::claude_md::ClaudeMdKind,
        text: String,
    },
    /// The user accepted a session's change to a skill's file, as with a CLAUDE.md.
    SkillEdit {
        project: String,
        file: crate::skills::SkillFile,
        text: String,
    },
    /// The user accepted a session's change to an agent, or a new one (item 206).
    AgentEdit {
        project: String,
        file: crate::agents::AgentFile,
        text: String,
    },
    /// The user's Accept & Save wrote a session's change to a file (7b.36): an editor holding the
    /// file, unchanged, reads it again.
    InstructionsSaved { project: String, file: SavedFile },
}

/// A file Accept & Save wrote (7b.36), as the editor that shows it names it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "kind", content = "file", rename_all = "camelCase")]
pub enum SavedFile {
    ClaudeMd(crate::claude_md::ClaudeMdKind),
    Skill(crate::skills::SkillFile),
    Agent(crate::agents::AgentFile),
}

/// What fills a session's context, as its process reported it (Phase 7b.3): the CLI's
/// `get_context_usage`, asked when the right panel's breakdown opens and again as each turn ends
/// while it is open, never by itself (p34 on 2.1.305).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ContextBreakdown {
    pub session: String,
    /// Tokens in the context, and the most it holds.
    pub total: u64,
    pub max: u64,
    /// Where the CLI compacts the conversation by itself.
    pub auto_compact_at: Option<u64>,
    /// The CLI's own parts, in its order: the system prompt, its tools, skills, messages, the
    /// autocompact buffer and the space left.
    pub parts: Vec<ContextPart>,
    /// The messages part by kind of message, the largest first; kinds with none left out.
    pub messages: Vec<ContextPart>,
    /// The skills listed to the model, the largest first.
    pub skills: Vec<ContextPart>,
    /// The memory files in the context, the largest first; each named by its path.
    pub memory_files: Vec<ContextPart>,
    /// The MCP tools, the largest first; one not loaded is `deferred`, and costs nothing yet.
    pub mcp_tools: Vec<ContextPart>,
    /// The custom agents listed, the largest first.
    pub agents: Vec<ContextPart>,
    /// When Hive read it, in milliseconds since the Unix epoch.
    pub read_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ContextPart {
    pub name: String,
    pub tokens: u64,
    /// `used`, `deferred` (tools loaded only when asked for), `buffer` or `free`, as the CLI
    /// says; `used` when it says nothing.
    pub kind: String,
    /// What the CLI says it belongs to, where it does (item 184): an MCP tool's server, a skill's
    /// or an agent's source, a memory file's type.
    pub group: Option<String>,
    /// A skill's file, where the CLI gives one.
    pub path: Option<String>,
}

impl ContextBreakdown {
    /// Session `session`'s context as its process answered, read at `read_ms`.
    pub fn read(session: &str, usage: &hive_protocol::control::ContextUsage, read_ms: u64) -> Self {
        let part = |name: &str, tokens: u64| ContextPart {
            name: name.to_owned(),
            tokens,
            kind: "used".to_owned(),
            group: None,
            path: None,
        };
        let largest_first = |mut parts: Vec<ContextPart>| {
            parts.sort_by_key(|p| std::cmp::Reverse(p.tokens));
            parts
        };
        let m = &usage.message_breakdown;
        let messages = [
            ("Tool calls", m.tool_call_tokens),
            ("Tool results", m.tool_result_tokens),
            ("Attachments", m.attachment_tokens),
            ("Your messages", m.user_message_tokens),
            ("Claude's replies", m.assistant_message_tokens),
        ]
        .into_iter()
        .filter(|&(_, tokens)| tokens > 0)
        .map(|(name, tokens)| part(name, tokens))
        .collect();
        Self {
            session: session.to_owned(),
            total: usage.total_tokens,
            max: usage.max_tokens,
            auto_compact_at: usage.auto_compact_threshold,
            parts: usage
                .categories
                .iter()
                .map(|c| ContextPart {
                    kind: c.kind.clone().unwrap_or_else(|| "used".to_owned()),
                    ..part(&c.name, c.tokens)
                })
                .collect(),
            messages: largest_first(messages),
            skills: largest_first(
                usage
                    .skills
                    .listed
                    .iter()
                    .map(|s| ContextPart {
                        group: s.source.clone(),
                        path: s.path.clone(),
                        ..part(&s.name, s.tokens)
                    })
                    .collect(),
            ),
            memory_files: largest_first(
                usage
                    .memory_files
                    .iter()
                    .map(|f| ContextPart {
                        group: f.kind.clone(),
                        ..part(&f.path, f.tokens)
                    })
                    .collect(),
            ),
            mcp_tools: largest_first(
                usage
                    .mcp_tools
                    .iter()
                    .map(|t| ContextPart {
                        // Loaded only when asked for, as the CLI's deferred tools are.
                        kind: if t.is_loaded == Some(false) {
                            "deferred".to_owned()
                        } else {
                            "used".to_owned()
                        },
                        group: t.server_name.clone(),
                        ..part(&t.name, t.tokens)
                    })
                    .collect(),
            ),
            agents: largest_first(
                usage
                    .agents
                    .iter()
                    .map(|a| ContextPart {
                        group: a.source.clone(),
                        ..part(&a.agent_type, a.tokens)
                    })
                    .collect(),
            ),
            read_ms,
        }
    }
}

/// Codex's limits on the user's ChatGPT plan as a Codex process last reported them (7b.30):
/// `account/rateLimits/updated`, which comes after each turn (every 0.167.2 recording), names a
/// primary and a secondary window, each with its share used, its length and when it starts
/// again (a free plan's one 30-day window on the user's machine). Account-wide, as Claude's plan
/// usage is: the shell keeps the newest in Hive's settings for the top bar.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CodexUsage {
    #[serde(default)]
    pub primary: Option<CodexWindow>,
    #[serde(default)]
    pub secondary: Option<CodexWindow>,
    /// The plan, in Codex's word (`free`, `plus`...).
    #[serde(default)]
    pub plan: Option<String>,
    /// When Hive read it, in milliseconds since the Unix epoch.
    #[serde(default)]
    pub seen_ms: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CodexWindow {
    /// The share used, 0 to 1.
    #[serde(default)]
    pub used: f64,
    /// The window's length in minutes.
    #[serde(default)]
    pub minutes: Option<u64>,
    /// When the window starts again, in seconds since the Unix epoch.
    #[serde(default)]
    pub resets_at: Option<u64>,
}

impl CodexUsage {
    /// The windows a `rateLimits` object names, read at `seen_ms`; `None` when it names neither.
    /// A share outside 0 to 100 percent is held to it, and a negative time is no time.
    pub fn read(limits: &serde_json::Value, seen_ms: u64) -> Option<Self> {
        let window = |key: &str| {
            let w = limits.get(key)?;
            let used = w.get("usedPercent")?.as_f64()?;
            Some(CodexWindow {
                used: (used / 100.0).clamp(0.0, 1.0),
                minutes: w
                    .get("windowDurationMins")
                    .and_then(serde_json::Value::as_u64),
                resets_at: w.get("resetsAt").and_then(serde_json::Value::as_u64),
            })
        };
        let (primary, secondary) = (window("primary"), window("secondary"));
        if primary.is_none() && secondary.is_none() {
            return None;
        }
        Some(Self {
            primary,
            secondary,
            plan: limits
                .get("planType")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
            seen_ms,
        })
    }
}

/// Whether `program` is one Hive could start (7b.30): a path that is a file, or a bare name found
/// as a file in a folder on `PATH`, as the platform's process start looks for it (with
/// [`std::env::consts::EXE_SUFFIX`]). Nothing is started.
pub fn installed(program: &std::ffi::OsStr, path: Option<&std::ffi::OsStr>) -> bool {
    let named = std::path::Path::new(program);
    if named.components().count() > 1 {
        return named.is_file();
    }
    let mut file = program.to_owned();
    if !std::env::consts::EXE_SUFFIX.is_empty()
        && named
            .extension()
            .is_none_or(|e| !e.eq_ignore_ascii_case(std::env::consts::EXE_EXTENSION))
    {
        file.push(std::env::consts::EXE_SUFFIX);
    }
    path.into_iter()
        .flat_map(std::env::split_paths)
        .any(|dir| dir.join(&file).is_file())
}

/// The plan's usage limits as a process Hive runs last reported them (Phase 7b.3): the CLI's
/// rate limit line carries how much of each usage window is used and when it starts again
/// (`unifiedWindows`, p10 on every tested version). A process writes it about once, after a reply
/// has streamed (29 lines in 28 processes over 52 turns in the 2.1.305 recordings), not at every
/// turn. The shell keeps the newest in Hive's settings, so the top bar shows it, "as of" its
/// time, after a restart.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PlanUsage {
    #[serde(default)]
    pub five_hour: Option<UsageWindow>,
    #[serde(default)]
    pub seven_day: Option<UsageWindow>,
    /// The week's Fable limit (7b.32; `seven_day_overage_included` in the CLI's line). Only a
    /// process on Fable reports it, so a report without it keeps the last one while that window
    /// lasts ([`PlanUsage::keeping_fable`]).
    #[serde(default)]
    #[ts(optional = nullable)]
    pub fable: Option<UsageWindow>,
    /// When the Fable window was read, which a later report keeping it does not change, so the
    /// bar says how old it is (7b.32 review finding 1).
    #[serde(default)]
    #[ts(optional = nullable)]
    pub fable_seen_ms: Option<u64>,
    /// When Hive read it, in milliseconds since the Unix epoch.
    #[serde(default)]
    pub seen_ms: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UsageWindow {
    /// The share used, 0 to 1.
    #[serde(default)]
    pub used: f64,
    /// When the window starts again, in seconds since the Unix epoch.
    #[serde(default)]
    pub resets_at: Option<u64>,
}

impl PlanUsage {
    /// The windows a rate limit line carried, read at `seen_ms`. A share outside 0 to 1 is held
    /// to it, and a time before the epoch is no time.
    pub fn read(windows: &hive_protocol::event::UsageWindows, seen_ms: u64) -> Self {
        let window = |w: &Option<hive_protocol::event::UsageWindow>| {
            w.map(|w| UsageWindow {
                used: w.utilization.clamp(0.0, 1.0),
                resets_at: w.resets_at.and_then(|at| u64::try_from(at).ok()),
            })
        };
        Self {
            five_hour: window(&windows.five_hour),
            seven_day: window(&windows.seven_day),
            fable: window(&windows.seven_day_overage_included),
            fable_seen_ms: windows.seven_day_overage_included.map(|_| seen_ms),
            seen_ms,
        }
    }

    /// This report, with `before`'s Fable window (and when it was seen) when this one has none
    /// and that window has not started again by `now_s` (seconds since the epoch): a session on
    /// another model reports no Fable window, which says nothing of the week's Fable use (7b.32).
    /// A window that names no reset time is kept a week from when it was seen (review finding 8).
    pub fn keeping_fable(mut self, before: Option<&PlanUsage>, now_s: u64) -> Self {
        const WEEK_MS: u64 = 7 * 86_400 * 1000;
        if self.fable.is_some() {
            return self;
        }
        let Some(before) = before else {
            return self;
        };
        let lasts = before.fable.is_some_and(|w| match w.resets_at {
            Some(at) => at > now_s,
            None => before
                .fable_seen_ms
                .is_some_and(|seen| self.seen_ms < seen.saturating_add(WEEK_MS)),
        });
        if lasts {
            self.fable = before.fable;
            self.fable_seen_ms = before.fable_seen_ms;
        }
        self
    }
}

/// A command and where its answer goes.
struct Call {
    command: Command,
    reply: oneshot::Sender<Result<(), String>>,
}

enum Command {
    /// A bridge's line for an Antigravity session's tool server (7b.38).
    Bridge {
        token: String,
        server: String,
        conn: u64,
        message: serde_json::Value,
    },
    Warm(Target),
    Send(Target, Outgoing),
    Answer {
        session: String,
        request_id: String,
        choice: Choice,
    },
    Interrupt(String),
    SetModel(String, String),
    SetEffort(String, String),
    ReadEffort(String),
    ReadContext(String),
    /// Turns Remote Control on (with the name claude.ai lists the session as) or off.
    SetRemote(String, bool, Option<String>),
    SetMode(String, String),
    Stop(String),
    /// Ends the session's process and starts it again once the old one has exited (7b.47,
    /// t659), so it reads its MCP servers and environment anew.
    Restart(Target),
    /// Ends every process, as Hive closes.
    EndAll,
    /// Why a message to a session would not go: a hard stop of the user's is reached (7b.51).
    PastLimit(Target, oneshot::Sender<Option<String>>),
    /// The user sends to a session past a hard stop all the same.
    AllowPastLimit(Target),
    /// Withdraws a waiting message; `answer` hears the CLI's word (item 256).
    CancelQueued {
        session: String,
        message: String,
        answer: oneshot::Sender<Result<bool, String>>,
    },
    /// Send now on a waiting message (item 256).
    SendNow(String, String),
    /// Messages a session's transcript shows taken into a running turn (7b.30).
    Joined(String, Vec<String>),
    /// What a preview tool call came to, from the shell.
    PreviewDone {
        session: String,
        request_id: String,
        outcome: crate::preview_tools::Outcome,
    },
    /// What a `usage_limits` call came to, from the shell (7b.51).
    LimitsTold {
        session: String,
        request_id: String,
        text: String,
    },
    /// The user's word on a site card.
    AnswerSite {
        session: String,
        request_id: String,
        answer: SiteAnswer,
    },
    /// The sessions whose preview may open any host but a closed site, as Hive's settings hold
    /// them.
    OpenSites(BTreeSet<String>),
    /// The user's word on an agent card (item 264).
    AnswerAgent {
        session: String,
        request_id: String,
        answer: SiteAnswer,
    },
    /// The sessions whose agent starts go without a card, as Hive's settings hold them.
    AgentSessions(BTreeSet<String>),
    AgentsUnasked(std::collections::BTreeMap<String, crate::settings::Unasked>),
    /// The local servers Settings keeps, which agents run on (item 264).
    LocalServers(Vec<crate::local::LocalServer>),
    /// Whether a process started from now on may publish artifacts, as Hive's settings hold it.
    Artifacts(bool),
    /// Whether a process started from now on is asked for prompt suggestions (7b.47, t635).
    PromptSuggestions(bool),
    /// Auto compact while idle as Hive's settings hold it (7b.47, t721).
    AutoCompact(crate::settings::AutoCompact),
    /// The user's usage limits as Hive's settings hold them (7b.51).
    UsageLimits(crate::wind_down::UsageLimits),
    /// Each engine's usage as last read (7b.51).
    UsageReadings(Box<crate::usage_limits::Readings>),
    /// Whether the CLI's sessions run on the claude.ai login, as the shell last read it.
    Subscription(bool),
    /// The notes store the window state holds, for the project's tools.
    ServeNotes(crate::notes::Shared),
    /// The task lists the window state holds, for the project's task tools (7b.33).
    ServeTasks(crate::tasks::Shared),
    /// The messages sessions leave the user, which the window state holds (7b.52).
    ServeInbox(crate::inbox::Shared),
    /// The Settings switch for the task lists (7b.33): a process started from then on is served
    /// the task tools or not; one running keeps what it started with.
    TaskLists(bool),
    /// The features' switches (7b.45), for the sessions that start from now on.
    Features(crate::settings::Features),
    ServeEditors(crate::claude_md::Editors),
    /// The user's Accept or Decline on a proposal card.
    AnswerProposal {
        session: String,
        request_id: String,
        accept: bool,
        /// Accept & Save (7b.36).
        save: bool,
    },
    /// The user's answer on an MCP server's question (7b.35).
    AnswerElicitation {
        session: String,
        request_id: String,
        reply: crate::elicit::ElicitReply,
    },
}

/// The handle the shell holds. Cloning it is cheap; the engine runs until every handle is gone.
#[derive(Clone)]
pub struct Engine {
    calls: mpsc::UnboundedSender<Call>,
    shared: Arc<Shared>,
    codex: Arc<codex_models::Catalog>,
    /// `agy`, and the `PATH` its process would get, for whether it is installed (7b.38).
    agy: Arc<(std::ffi::OsString, Option<std::ffi::OsString>)>,
}

/// What the handle reads without a round trip to the owner.
#[derive(Default)]
struct Shared {
    states: Mutex<HashMap<String, LiveState>>,
    /// Each process Hive started, with the session it runs (item 213).
    pids: Mutex<HashMap<u32, String>>,
    /// How many times the owner has said an Antigravity session's rows settled
    /// ([`Update::AgyLog`]), for a quitting shell to wait on its saves (7b.39, task t514).
    agy_settled: std::sync::atomic::AtomicU64,
    /// Antigravity's models as the newest session read them, which the shell gives the engine
    /// for `list_agent_models` (7b.39).
    agy_models: Mutex<Vec<crate::agy_sessions::AgyChoice>>,
}

impl Engine {
    /// Starts the owner task on the current tokio runtime.
    pub fn start(config: EngineConfig) -> (Self, mpsc::UnboundedReceiver<Update>) {
        let (calls, received) = mpsc::unbounded_channel();
        let (updates, updates_rx) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared::default());
        let codex = Arc::new(codex_models::Catalog::new(
            config.codex_program.clone(),
            config.env.clone(),
            config.codex_models_cache.clone(),
        ));
        let agy = Arc::new((
            config.agy_program.clone(),
            config
                .env
                .iter()
                .rev()
                .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
                .map(|(_, v)| v.clone())
                .or_else(|| std::env::var_os("PATH")),
        ));
        tokio::spawn(owner::run(
            config,
            received,
            updates,
            shared.clone(),
            codex.clone(),
        ));
        (
            Self {
                calls,
                shared,
                codex,
                agy,
            },
            updates_rx,
        )
    }

    async fn call(&self, command: Command) -> Result<(), String> {
        let (reply, answer) = oneshot::channel();
        self.calls
            .send(Call { command, reply })
            .map_err(|_| "Hive's session engine has stopped".to_owned())?;
        answer
            .await
            .map_err(|_| "Hive's session engine has stopped".to_owned())?
    }

    /// A line from bridge `conn` for tool server `server`, its session named by `token` (7b.38):
    /// answered as the session's tool servers answer, through [`Update::BridgeReply`]. Refused for
    /// a token Hive did not give.
    pub async fn bridge(
        &self,
        token: String,
        server: String,
        conn: u64,
        message: serde_json::Value,
    ) -> Result<(), String> {
        self.call(Command::Bridge {
            token,
            server,
            conn,
            message,
        })
        .await
    }

    /// Starts the session's process if none runs (the composer got focus).
    pub async fn warm(&self, target: Target) -> Result<(), String> {
        self.call(Command::Warm(target)).await
    }

    /// Why a message to `target`'s session waits for the user's Send anyway: a hard stop of the
    /// user's on its engine is reached (7b.51); `None` when it goes.
    pub async fn past_limit(&self, target: Target) -> Result<Option<String>, String> {
        let (answer, word) = oneshot::channel();
        self.call(Command::PastLimit(target, answer)).await?;
        word.await
            .map_err(|_| "Hive's session engine has stopped".to_owned())
    }

    /// The user's Send anyway: `target`'s session works past the hard stops reached now, until
    /// their windows start again.
    pub async fn allow_past_limit(&self, target: Target) -> Result<(), String> {
        self.call(Command::AllowPastLimit(target)).await
    }

    /// Sends a message, starting the process first if none runs. Refused past a hard stop of the
    /// user's that [`Engine::allow_past_limit`] has not lifted for the session.
    pub async fn send(&self, target: Target, message: Outgoing) -> Result<(), String> {
        message.check()?;
        self.call(Command::Send(target, message)).await
    }

    pub async fn answer(
        &self,
        session: &str,
        request_id: &str,
        choice: Choice,
    ) -> Result<(), String> {
        self.call(Command::Answer {
            session: session.to_owned(),
            request_id: request_id.to_owned(),
            choice,
        })
        .await
    }

    /// Stops the running turn.
    pub async fn interrupt(&self, session: &str) -> Result<(), String> {
        self.call(Command::Interrupt(session.to_owned())).await
    }

    /// Sets the effort level: on the running process at once, or for the next start.
    pub async fn set_effort(&self, session: &str, level: &str) -> Result<(), String> {
        self.call(Command::SetEffort(session.to_owned(), level.to_owned()))
            .await
    }

    /// Asks the running process which effort level is in force; nothing when none runs. The UI
    /// does not ask just to show the level (decided 2026-10-23); the engine reads it itself after
    /// setting one and after a typed /effort.
    pub async fn read_effort(&self, session: &str) -> Result<(), String> {
        self.call(Command::ReadEffort(session.to_owned())).await
    }

    /// Asks the running process what fills its context; the answer comes as
    /// [`Update::Context`]. A session with no process running is refused: reading never starts
    /// one (pillar 2).
    pub async fn read_context(&self, session: &str) -> Result<(), String> {
        self.call(Command::ReadContext(session.to_owned())).await
    }

    /// Turns Remote Control on or off for the session's running process; `name` is what claude.ai
    /// lists it as. A session with no process running is refused: Remote Control runs in the
    /// process, and never starts one.
    pub async fn set_remote_control(
        &self,
        session: &str,
        enabled: bool,
        name: Option<String>,
    ) -> Result<(), String> {
        self.call(Command::SetRemote(session.to_owned(), enabled, name))
            .await
    }

    /// What a preview tool call came to: the session's process gets it as the call's result.
    /// Refused when the call is no longer waited on (the process ended, or Stop dropped it).
    pub async fn preview_done(
        &self,
        session: &str,
        request_id: &str,
        outcome: crate::preview_tools::Outcome,
    ) -> Result<(), String> {
        self.call(Command::PreviewDone {
            session: session.to_owned(),
            request_id: request_id.to_owned(),
            outcome,
        })
        .await
    }

    /// The answer to a session's [`Update::LimitsAsked`]. Refused when its process has ended.
    pub async fn limits_told(
        &self,
        session: &str,
        request_id: &str,
        text: String,
    ) -> Result<(), String> {
        self.call(Command::LimitsTold {
            session: session.to_owned(),
            request_id: request_id.to_owned(),
            text,
        })
        .await
    }

    /// The user's word on a site card: allowed, the page opens and the host is allowed for the
    /// rest of the process's run; always allowed, any host but a closed site is, for the session
    /// (the shell keeps it in Hive's settings); refused, the session is told so.
    pub async fn answer_site(
        &self,
        session: &str,
        request_id: &str,
        answer: SiteAnswer,
    ) -> Result<(), String> {
        self.call(Command::AnswerSite {
            session: session.to_owned(),
            request_id: request_id.to_owned(),
            answer,
        })
        .await
    }

    /// The sessions whose preview may open any host but a closed site (their site card's Always
    /// allow), as Hive's settings hold them: given at the start and whenever the user changes one.
    pub async fn open_sites(&self, sessions: BTreeSet<String>) -> Result<(), String> {
        self.call(Command::OpenSites(sessions)).await
    }

    /// The user's word on an agent card (item 264): Allow, Always allow or Deny.
    pub async fn answer_agent(
        &self,
        session: &str,
        request_id: &str,
        answer: SiteAnswer,
    ) -> Result<(), String> {
        self.call(Command::AnswerAgent {
            session: session.to_owned(),
            request_id: request_id.to_owned(),
            answer,
        })
        .await
    }

    /// The sessions whose agent starts go without a card (an agent card's Always allow), as Hive's
    /// settings hold them: given at the start and whenever one is added.
    pub async fn agent_sessions(&self, sessions: BTreeSet<String>) -> Result<(), String> {
        self.call(Command::AgentSessions(sessions)).await
    }

    /// The projects whose agents started with `everything` run without asking, as Hive's settings
    /// hold them: given at the start and whenever the user changes one.
    pub async fn agents_unasked(
        &self,
        projects: std::collections::BTreeMap<String, crate::settings::Unasked>,
    ) -> Result<(), String> {
        self.call(Command::AgentsUnasked(projects)).await
    }

    /// The local servers agents may run on, as Settings keeps them: given at the start and
    /// whenever the user saves or removes one.
    pub async fn local_servers(
        &self,
        servers: Vec<crate::local::LocalServer>,
    ) -> Result<(), String> {
        self.call(Command::LocalServers(servers)).await
    }

    /// Whether a process started from now on may publish artifacts (Phase 7b.10, item 62), as
    /// Hive's settings hold it: given at the start and whenever the user changes it. A process
    /// already running keeps what it started with.
    pub async fn artifacts(&self, on: bool) -> Result<(), String> {
        self.call(Command::Artifacts(on)).await
    }

    /// Whether a Claude process started from now on is asked for a suggested next prompt after
    /// each turn (7b.47, t635), as Hive's settings hold it. A process already running keeps what
    /// it started with.
    pub async fn prompt_suggestions(&self, on: bool) -> Result<(), String> {
        self.call(Command::PromptSuggestions(on)).await
    }

    /// Auto compact while idle (7b.47, t721), as Hive's settings hold it: from the owner's next
    /// look at the running sessions.
    pub async fn auto_compact(&self, auto: crate::settings::AutoCompact) -> Result<(), String> {
        self.call(Command::AutoCompact(auto)).await
    }

    /// The user's usage limits (7b.51), as Hive's settings hold them: from the owner's next look
    /// at the working sessions.
    pub async fn usage_limits(&self, limits: crate::wind_down::UsageLimits) -> Result<(), String> {
        self.call(Command::UsageLimits(limits)).await
    }

    /// Each engine's usage as Hive holds it (7b.51): given at the start and after every read or
    /// report. One older than the owner's is left out.
    pub async fn usage_readings(
        &self,
        readings: crate::usage_limits::Readings,
    ) -> Result<(), String> {
        self.call(Command::UsageReadings(Box::new(readings))).await
    }

    /// Whether the CLI's sessions run on the claude.ai login (item 164), which says what a process
    /// started from now on is called (`child_env::session_vars`). A process already running keeps
    /// what it started with, and one started before the login is read has the CLI's default.
    pub async fn subscription(&self, yes: bool) -> Result<(), String> {
        self.call(Command::Subscription(yes)).await
    }

    /// The CLAUDE.md editors the window state holds (item 161), which a session's tools read.
    pub async fn serve_editors(&self, editors: crate::claude_md::Editors) -> Result<(), String> {
        self.call(Command::ServeEditors(editors)).await
    }

    /// The notes store the window state holds (Phase 7b.7): from then on, a process started with
    /// a project (`Target::project`) is served the project's tools, which read and propose that
    /// project's notes.
    pub async fn serve_notes(&self, notes: crate::notes::Shared) -> Result<(), String> {
        self.call(Command::ServeNotes(notes)).await
    }

    /// The task lists the window state holds (7b.33): a process served the project's tools gets
    /// the task tools on its project's list.
    pub async fn serve_tasks(&self, tasks: crate::tasks::Shared) -> Result<(), String> {
        self.call(Command::ServeTasks(tasks)).await
    }

    /// The messages sessions leave the user (7b.52), for the tool that leaves them.
    pub async fn serve_inbox(&self, inbox: crate::inbox::Shared) -> Result<(), String> {
        self.call(Command::ServeInbox(inbox)).await
    }

    /// The Settings switch for the task lists (7b.33).
    pub async fn task_lists(&self, on: bool) -> Result<(), String> {
        self.call(Command::TaskLists(on)).await
    }

    /// The features' switches (7b.45, t552): each session starting from now on is served the
    /// tools they leave, and the preview server while the preview is on.
    pub async fn features(&self, features: crate::settings::Features) -> Result<(), String> {
        self.call(Command::Features(features)).await
    }

    /// The user's answer to an MCP server's question (7b.35): checked against the card's form,
    /// then sent to the CLI, which hands it to the server.
    pub async fn answer_elicitation(
        &self,
        session: &str,
        request_id: &str,
        reply: crate::elicit::ElicitReply,
    ) -> Result<(), String> {
        self.call(Command::AnswerElicitation {
            session: session.to_owned(),
            request_id: request_id.to_owned(),
            reply,
        })
        .await
    }

    /// The user's word on a proposal card. Accepted, the change is written, unless what it
    /// replaces changed since it was proposed: then nothing is, and the refusal says so. Either
    /// way the session is told the outcome. A CLAUDE.md's, a skill's or an agent's change goes to
    /// its editor, unsaved; with `save` (Accept & Save, 7b.36) it is written to the file at once
    /// while the editor holds no unsaved text of it.
    pub async fn answer_proposal(
        &self,
        session: &str,
        request_id: &str,
        accept: bool,
        save: bool,
    ) -> Result<(), String> {
        self.call(Command::AnswerProposal {
            session: session.to_owned(),
            request_id: request_id.to_owned(),
            accept,
            save,
        })
        .await
    }

    pub async fn set_model(&self, session: &str, model: &str) -> Result<(), String> {
        self.call(Command::SetModel(session.to_owned(), model.to_owned()))
            .await
    }

    pub async fn set_mode(&self, session: &str, mode: &str) -> Result<(), String> {
        self.call(Command::SetMode(session.to_owned(), mode.to_owned()))
            .await
    }

    /// Ends the session's process: stdin closes, and the process is killed if it has not ended
    /// 5 s later.
    pub async fn stop(&self, session: &str) -> Result<(), String> {
        self.call(Command::Stop(session.to_owned())).await
    }

    /// Restarts the session's process (7b.47, t659, the user's item of 2026-12-05): it ends,
    /// and once it has exited a new one starts on `target`, resuming the session, so the CLI
    /// reads its MCP servers and environment again. A session with no process just starts one
    /// (the user's choice, 2026-12-08). Refused while a turn runs or a card waits; a message
    /// sent before the new process starts is refused too, since it would reach neither.
    pub async fn restart(&self, target: Target) -> Result<(), String> {
        self.call(Command::Restart(target)).await
    }

    /// Withdraws the session's waiting message `message` (item 256, probe p49): `Ok(true)` once
    /// the CLI took it off its queue, so it never runs; `Ok(false)` when the turn had already taken
    /// it in. An error when the session runs no process, the message is not waiting, or no word
    /// came.
    pub async fn cancel_queued(&self, session: &str, message: &str) -> Result<bool, String> {
        let (answer, word) = oneshot::channel();
        self.call(Command::CancelQueued {
            session: session.to_owned(),
            message: message.to_owned(),
            answer,
        })
        .await?;
        match tokio::time::timeout(REQUEST_TIMEOUT, word).await {
            Ok(Ok(cancelled)) => cancelled,
            Ok(Err(_)) => Err("The session's process ended before the CLI answered.".into()),
            Err(_) => Err("The CLI did not say whether the message was withdrawn.".into()),
        }
    }

    /// The models a new session may start on in Codex (7b.29): since 7b.31 the newest list a
    /// Codex session's process read this run, else Codex's own cache (`codex_models`). No process
    /// starts for them.
    pub async fn codex_models(&self) -> Result<CodexModels, String> {
        self.codex.models().await
    }

    /// Whether the `codex` Hive runs is on this machine (7b.30): found as Hive would start it,
    /// nothing started.
    pub fn codex_installed(&self) -> bool {
        self.codex.installed()
    }

    /// Whether the `agy` Hive runs is on this machine (7b.38): the picker offers Antigravity only
    /// then. Found on the `PATH` as a start would find it; nothing is started.
    pub fn agy_installed(&self) -> bool {
        installed(&self.agy.0, self.agy.1.as_deref())
    }

    /// The `agy` Hive runs and the `PATH` its process gets, for a one-off run of it (7b.39:
    /// `agy usage --json`).
    pub fn agy_command(&self) -> (std::ffi::OsString, Option<std::ffi::OsString>) {
        (self.agy.0.clone(), self.agy.1.clone())
    }

    /// Messages of `session`'s that its transcript shows taken into a turn already running (a
    /// `queued_command` line, 7b.30): they owe no turn of their own, which a wait on one and the
    /// session's own count of results owed must know, or they wait for a turn that never comes.
    pub async fn joined(&self, session: &str, messages: Vec<String>) -> Result<(), String> {
        self.call(Command::Joined(session.to_owned(), messages))
            .await
    }

    /// Send now on the session's waiting message `message` (item 256, probe p50): the turn under
    /// way stops, a tool it runs included, and the message is answered at once.
    pub async fn send_now(&self, session: &str, message: &str) -> Result<(), String> {
        self.call(Command::SendNow(session.to_owned(), message.to_owned()))
            .await
    }

    /// Ends every process the engine runs, as Hive closes (item 252), and returns once each has
    /// exited, or once the stop's grace has passed and the stragglers are killed. A turn under
    /// way is stopped first; then each process's stdin closes, as Stop does, so the CLI writes the
    /// session's `cost-state` line as it exits, where Hive's own exit would have its Job Object
    /// kill the process first and the session's spend since its last line would be lost.
    pub async fn end_all(&self) {
        let _ = self.call(Command::EndAll).await;
        let deadline = std::time::Instant::now() + owner::STOP_GRACE + Duration::from_secs(1);
        while !self.shared.pids.lock().is_empty() && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// The session's live state; `None` for a session the engine has never run.
    pub fn state(&self, session: &str) -> Option<LiveState> {
        self.shared.states.lock().get(session).cloned()
    }

    /// Every session's live state.
    pub fn states(&self) -> Vec<LiveState> {
        self.shared.states.lock().values().cloned().collect()
    }

    /// Antigravity's models, as the shell keeps them, for the models an agent can run on (7b.39).
    pub fn set_agy_models(&self, models: Vec<crate::agy_sessions::AgyChoice>) {
        *self.shared.agy_models.lock() = models;
    }

    /// How many [`Update::AgyLog`]s the owner has sent: a shell that has saved as many has saved
    /// every Antigravity session's rows as they stood (7b.39, task t514).
    pub fn agy_settled(&self) -> u64 {
        self.shared
            .agy_settled
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The pids that are Hive's for a check on `session`: the process it runs that session in, the
    /// CLI below it, and what a guess from the process list may take as Hive's ([`own_pids`]).
    pub fn pids_for(&self, session: &str) -> HashSet<u32> {
        own_pids(&self.shared.pids.lock().clone(), session)
    }

    /// The processes Hive started that have not exited yet.
    pub fn started_pids(&self) -> HashSet<u32> {
        self.shared.pids.lock().keys().copied().collect()
    }

    /// How many sessions wait on the user (a permission card), counted without copying their
    /// states (review R12).
    pub fn needing_you(&self) -> u32 {
        self.shared
            .states
            .lock()
            .values()
            .filter(|s| s.needs_you())
            .count() as u32
    }

    /// Whether Remote Control is on for any session: closing Hive ends its remote session.
    pub fn remote(&self) -> bool {
        self.shared
            .states
            .lock()
            .values()
            .any(|s| s.remote.is_some())
    }

    /// Whether a turn is running or a card waits in any session: closing Hive would stop it.
    pub fn busy(&self) -> bool {
        self.shared
            .states
            .lock()
            .values()
            .any(|s| matches!(s.turn, Turn::Working { .. }) || s.needs_you())
    }
}

/// Where a session's process runs, from its target.
fn session_start(target: &Target) -> hive_protocol::SessionStart {
    use hive_protocol::SessionStart;
    match &target.start {
        Start::Resume => SessionStart::Resume(target.session.clone()),
        Start::New => SessionStart::New(target.session.clone()),
        Start::Fork { from } => SessionStart::ForkAs {
            from: from.clone(),
            id: target.session.clone(),
        },
    }
}

/// A child's options for `target`.
fn spawn_options(
    config: &EngineConfig,
    target: &Target,
    subscription: bool,
    artifacts: bool,
    suggestions: bool,
) -> SpawnOptions {
    let mut options = SpawnOptions::new(PathBuf::from(&target.cwd), Some(session_start(target)));
    options.program = config.program.clone();
    options.model = target.model.clone();
    options.effort = target.effort.clone();
    // A new chat starts in plan mode unless the UI named one (7b.40, the user's choice).
    options.permission_mode = target
        .mode
        .clone()
        .or_else(|| (target.chat && target.start == Start::New).then(|| "plan".to_owned()));
    options.env = config.env.clone();
    // A local session runs on its server's key, not the user's claude.ai login (item 260).
    let local = !target.local_env.is_empty();
    options.env.extend(hive_protocol::child_env::session_vars(
        subscription && !local,
        artifacts,
    ));
    options.env.extend(
        target
            .local_env
            .vars()
            .iter()
            .map(|(name, value)| (name.into(), value.into())),
    );
    if let Some(tools) = &target.tools {
        // `--tools` limits the built-in tools only: an agent held to a list (read only, edits)
        // gets no MCP server from the user's config either, whose tools may write (decided with
        // the user 2026-11-11). The owner serves such an agent none of Hive's own servers either
        // (`hosted`; 7b.27 review finding 6).
        options.extra_args.extend([
            "--tools".to_owned(),
            tools.clone(),
            "--strict-mcp-config".to_owned(),
        ]);
    }
    // Asked for a suggested next prompt after each turn (7b.47, t635; probe p55's flags); not an
    // agent's, whose composer no one sees, and whose server a request more would hold.
    if suggestions && target.agent_of.is_none() {
        options
            .extra_args
            .extend(["--prompt-suggestions".to_owned(), "true".to_owned()]);
    }
    if let Some(customize) = &config.customize {
        customize(target, &mut options);
    }
    options
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(attachments: Vec<OutgoingAttachment>) -> Outgoing {
        Outgoing {
            uuid: "u".into(),
            text: "look".into(),
            attachments,
        }
    }

    #[test]
    fn attachments_are_checked_against_the_api_limits() {
        let image = |media_type: &str, bytes: usize| OutgoingAttachment::Image {
            media_type: media_type.into(),
            data: "A".repeat(bytes / 3 * 4),
        };
        assert!(message(vec![image("image/png", 3000)]).check().is_ok());
        let err = message(vec![image("image/bmp", 3000)]).check().unwrap_err();
        assert!(err.contains("image/bmp"), "{err}");
        let err = message(vec![image("image/png", IMAGE_MAX_BYTES + 3)])
            .check()
            .unwrap_err();
        assert!(err.contains("5 MB"), "{err}");
        let text = OutgoingAttachment::Text {
            title: Some("big.log".into()),
            text: "x".repeat(TEXT_MAX_BYTES + 1),
        };
        let err = message(vec![text]).check().unwrap_err();
        assert!(err.contains("big.log"), "{err}");
        let empty = Outgoing {
            uuid: "u".into(),
            text: "  ".into(),
            attachments: Vec::new(),
        };
        assert!(empty.check().is_err());
    }

    #[test]
    fn base64_sizes_count_padding() {
        assert_eq!(decoded_len("QUJD"), 3);
        assert_eq!(decoded_len("QUI="), 2);
        assert_eq!(decoded_len("QQ=="), 1);
        assert_eq!(decoded_len(""), 0);
    }

    #[test]
    fn each_start_spawns_with_its_session_flags() {
        let target = |start| Target {
            session: "s-new".into(),
            cwd: ".".into(),
            start,
            model: Some("haiku".into()),
            effort: None,
            mode: Some("plan".into()),
            resume_unknown: false,
            project: None,
            local: None,
            local_env: Default::default(),
            tools: None,
            agent_of: None,
            chat: false,
            recorded_model: None,
            engine: None,
        };
        let config = EngineConfig::new("claude".into());
        let tail = |t: &Target| {
            let args = spawn_options(&config, t, false, false, false).args();
            args[args.len() - 5..].join(" ")
        };
        assert_eq!(
            tail(&target(Start::Resume)),
            "haiku --permission-mode plan --resume s-new"
        );
        assert_eq!(
            tail(&target(Start::New)),
            "haiku --permission-mode plan --session-id s-new"
        );
        let fork = target(Start::Fork { from: "old".into() });
        let args = spawn_options(&config, &fork, false, false, false).args();
        assert!(
            args.ends_with(&[
                "--resume".into(),
                "old".into(),
                "--fork-session".into(),
                "--session-id".into(),
                "s-new".into()
            ]),
            "{args:?}"
        );
        // 7b.47 (t635): the prompt suggestions switch adds p55's flag, before the session flags;
        // off, nothing.
        let asked = spawn_options(&config, &target(Start::New), false, false, true).args();
        assert_eq!(
            asked[asked.len() - 5..].join(" "),
            "plan --prompt-suggestions true --session-id s-new"
        );
        assert!(
            !tail(&target(Start::New)).contains("--prompt-suggestions"),
            "off, no flag"
        );
        // An agent's process is asked for none: no one sees its composer (7b.47 review).
        let agent = Target {
            agent_of: Some("parent".into()),
            ..target(Start::New)
        };
        assert!(
            !spawn_options(&config, &agent, false, false, true)
                .args()
                .contains(&"--prompt-suggestions".to_owned()),
            "an agent"
        );
        // An effort chosen while the session slept goes with its start (probe p30's order).
        let mut chosen = target(Start::Resume);
        chosen.effort = Some("low".into());
        let args = spawn_options(&config, &chosen, false, false, false).args();
        assert_eq!(
            args[args.len() - 7..].join(" "),
            "haiku --effort low --permission-mode plan --resume s-new"
        );
        // 7b.40: a new chat with no mode named starts in plan mode; a mode named, a resume, or a
        // session that is no chat keeps what it had.
        let mode = |chat: bool, start: Start, mode: Option<&str>| {
            let mut t = target(start);
            t.chat = chat;
            t.mode = mode.map(str::to_owned);
            spawn_options(&config, &t, false, false, false).permission_mode
        };
        assert_eq!(mode(true, Start::New, None).as_deref(), Some("plan"));
        assert_eq!(
            mode(true, Start::New, Some("default")).as_deref(),
            Some("default")
        );
        assert_eq!(mode(true, Start::Resume, None), None);
        assert_eq!(mode(false, Start::New, None), None);
    }

    /// A local session (item 260) gets its server's environment and never the claude.ai login's
    /// entrypoint; a session on the login keeps it.
    #[test]
    fn a_local_session_spawns_with_its_servers_env_and_not_the_logins() {
        let server = crate::local::LocalServer {
            id: "qwen".into(),
            name: "Qwen".into(),
            url: "https://llama.example".into(),
            model: "qwen3-coder".into(),
            context: 262_144,
            sessions: None,
        };
        let mut target = Target {
            session: "s-local".into(),
            cwd: ".".into(),
            start: Start::New,
            model: Some("qwen3-coder".into()),
            effort: None,
            mode: None,
            resume_unknown: false,
            project: None,
            local: Some("qwen".into()),
            local_env: crate::local::LocalEnv::for_server(&server, Some("k".into())),
            tools: None,
            agent_of: None,
            chat: false,
            recorded_model: None,
            engine: None,
        };
        let config = EngineConfig::new("claude".into());
        let env = |t: &Target| {
            spawn_options(&config, t, true, false, false)
                .env
                .into_iter()
                .map(|(n, v)| {
                    (
                        n.to_string_lossy().into_owned(),
                        v.to_string_lossy().into_owned(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let local = env(&target);
        let has = |env: &[(String, String)], name: &str, value: &str| {
            env.iter().any(|(n, v)| n == name && v == value)
        };
        assert!(
            has(&local, "ANTHROPIC_BASE_URL", "https://llama.example"),
            "{local:?}"
        );
        assert!(has(&local, "ANTHROPIC_API_KEY", "k"));
        assert!(has(&local, "ANTHROPIC_DEFAULT_SONNET_MODEL", "qwen3-coder"));
        assert!(
            !local
                .iter()
                .any(|(n, _)| n == hive_protocol::child_env::ENTRYPOINT),
            "{local:?}"
        );
        target.local = None;
        target.local_env = Default::default();
        let login = env(&target);
        assert!(
            has(&login, hive_protocol::child_env::ENTRYPOINT, "hive"),
            "{login:?}"
        );
        assert!(
            !login.iter().any(|(n, _)| n.starts_with("ANTHROPIC_")),
            "{login:?}"
        );
    }
}
