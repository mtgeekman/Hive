//! One session's live state, moved by the CLI's events and the user's commands. No I/O: each
//! method returns what to send and what changed, and the owner does the rest.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use hive_protocol::event::{StreamEvent, System, TaskNotification, TaskStarted, TaskUpdated};
use hive_protocol::message::ContentBlock;
use hive_protocol::{
    Annotation, Answer, AnswerBody, CliRequest, CliRequestKind, Event, Exit, Outbound,
    PermissionAnswer, PermissionRequest, Reply, Request, Requests,
};
use serde_json::Value;

use super::pool::Slot;
use super::{
    Choice, Decision, ForegroundShell, LiveJob, LiveState, Overlay, OverlayBlock, PermissionCard,
    Process, ProposalCard, Proposed, Question, Refusal, Remote, SentPrompt, SessionInfo,
    SiteAnswer, SiteCard, TextDelta, Turn,
};
use std::path::Path;

use crate::agent_runs::{self, AgentCard, AgentRunCall};
use crate::agent_tools::AgentTool;
use crate::claude_md::{self, Asked};
use crate::host_server;
use crate::notes;
use crate::preview_tools::{self, Aimed, Handled, Hosts, Outcome, PreviewTool};
use crate::project_tools::{self, ProjectTool};
use crate::render::PREVIEW_BYTES;

/// The most an Artifact card holds of its input, in bytes: over twice what the CLI's schema allows
/// at its maximums, about 400 KB (an estimate, 7b.10), so a card never carries what cannot be read.
pub(super) const ARTIFACT_CARD_MAX: usize = 1024 * 1024;

/// The bridge states that end Remote Control (the 2.1.305 CLI's): an organization's policy turning
/// it off. Any other word means it is on, `failed` included: the CLI keeps a failed bridge and may
/// connect it again (re-review RR1).
const ENDS_REMOTE: &[&str] = &["policy_disabled"];

/// How long a sent prompt is kept after the turn that took it ended; its line lands well before
/// (165 ms at most when measured).
const SENT_KEPT: Duration = Duration::from_secs(10);
/// How long the transcript is checked for growth after a line that writes to it.
const FOLLOW: Duration = Duration::from_secs(2);
/// The decisions kept.
const DECISIONS_KEPT: usize = 50;
/// What a deny says to the model when the user gave no reason.
pub(super) const DENIED: &str = "The user denied this in Hive.";

/// What the owner should do after a change.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Effect {
    Send(Outbound),
    Text(TextDelta),
    /// The plan's usage windows, from the CLI's rate limit line.
    Usage(hive_protocol::event::UsageWindows),
    /// What fills the context, as `get_context_usage` answered.
    Context(Box<hive_protocol::control::ContextUsage>),
    /// The CLI's word on withdrawing the waiting message `message` (item 256): whether it was
    /// withdrawn, or why it has no word.
    Withdrawn {
        message: String,
        cancelled: Result<bool, String>,
    },
    /// A session's tool changed a project's task list (7b.33): the list now, for an open pane.
    Tasks {
        project: String,
        list: crate::tasks::TaskList,
    },
    /// A session left the user a message, or changed one (7b.52): the open ones now.
    Inbox(Vec<crate::inbox::InboxMessage>),
    /// An agent tool call for the owner to run (item 264): allowed, or one that starts nothing.
    Run {
        request_id: String,
        id: Value,
        call: AgentRunCall,
    },
    /// An agent's `message_parent` (2026-12-16): its text, for the owner to leave in its
    /// mailbox and answer under `request_id`.
    ToParent {
        request_id: String,
        id: Value,
        text: String,
    },
    /// `usage_limits` (7b.51): the owner says whose the session's own are, and the shell, which
    /// holds the readings, answers.
    Limits {
        request_id: String,
        of: Option<crate::usage_limits::LimitsOf>,
    },
    /// The CLI cancelled the agent call it made under JSON-RPC id `id` (7b.27 review finding 4):
    /// a wait the owner holds for it goes.
    RunCancelled {
        id: Value,
    },
    /// A preview tool call for the shell to run (Phase 7b.6), on a page on one of `hosts` only.
    Preview {
        request_id: String,
        tool: PreviewTool,
        /// The tab the call names (Phase 7b.8); without, the one that shows.
        tab: Option<u32>,
        hosts: Hosts,
    },
}

pub(super) struct LiveSession {
    pub state: LiveState,
    requests: Requests,
    /// When each of Hive's requests in flight was sent.
    asked: HashMap<String, Instant>,
    /// The CLI's permission requests waiting, by request id.
    waiting: HashMap<String, CliRequest>,
    /// Subagents run in the background by this process, by task id: their permission requests
    /// outlive the turn that started them (review R4, probe p27). One that ended stays, so if it
    /// runs again (resumed) it is still known to run in the background (re-review RR1); its
    /// job's state says whether it runs.
    background: HashSet<String>,
    /// When each sent prompt may go: set once the turn that took it ends.
    sent_until: HashMap<String, Instant>,
    pub last_used: Instant,
    /// Check the transcript for growth until then.
    pub follow_until: Option<Instant>,
    /// Something in `state` changed since the owner last published it.
    pub changed: bool,
    /// A `get_settings` is on its way: another read waits for its answer.
    reading_effort: bool,
    /// A `get_context_usage` is on its way: another ask waits for its answer.
    reading_context: bool,
    /// `/effort` was typed: the level is read at this many more turn ends, the last being its own.
    effort_typed: u32,
    /// `/model` was typed: `get_settings` says what runs (probe p38), read at this many more turn
    /// ends, the last being its own, or until it is found (p40).
    model_typed: u32,
    /// The results still to come of messages sent: each has one of its own, sent before the first
    /// `init` or during a turn (p40, p43). From a send to its `init`, `working` says no.
    results_owed: u32,
    /// Messages sent while a turn ran, each counted in `results_owed` as a turn of its own: the
    /// CLI may take one into the running turn instead (p23), which [`Self::joined`] says.
    may_join: std::collections::HashSet<String>,
    /// A typed command's read found one on its way: another goes when that one is answered.
    read_again: bool,
    /// The `get_settings` on its way was asked for a typed `/model`.
    reading_typed_model: bool,
    /// Hive last asked for Remote Control off, the CLI refused to turn it on, or the bridge said it
    /// ended: a late word from the bridge is not a turn-on. Otherwise a word still counts, an
    /// unanswered turn-on's among them, since that may yet be one.
    remote_off: bool,
    /// Where the Remote Control request the notice says has no answer yet comes in the order asked,
    /// and what the notice says: an answer to it or to a newer one ends it, and one to an older one
    /// says nothing of it.
    remote_unanswered_notice: Option<(u64, String)>,
    /// The notice a failed bridge last set, which its return ends (7b.13, item 109).
    remote_lost_notice: Option<String>,
    /// Preview tool calls the shell is running, by request id: the JSON-RPC id their result
    /// goes back under.
    previewing: HashMap<String, Value>,
    /// `usage_limits` calls the shell is answering, by request id, as `previewing` holds a
    /// preview's.
    limits_asked: HashMap<String, Value>,
    /// The page tools among those calls, kept whole: one the shell finds on a page the session may
    /// not act on waits on a site card and runs again (item 150).
    page_calls: HashMap<String, Aimed>,
    /// Navigations waiting on a site card, by request id: the JSON-RPC id and the call.
    site_waiting: HashMap<String, (Value, Aimed)>,
    /// Navigations to a host not yet allowed, waiting on the shell's word that their tab may be left
    /// before a site card asks (item 130).
    leave_checks: HashMap<String, (Value, Aimed)>,
    /// Hosts the user allowed this process's preview calls to open (decided 2026-10-28: for the
    /// rest of the run).
    allowed_hosts: HashSet<String>,
    /// The session's own folder's files, as an allowed host (`files in <cwd>`; 7b.25 review,
    /// decided with the user 2026-11-11): set by the owner as the process starts.
    pub own_files: Option<String>,
    /// The user chose Always allow for this session (7b.6 review finding 2): its preview opens
    /// any host but a closed site. The session's, kept in Hive's settings and set by the owner, so a process's end
    /// leaves it.
    pub any_host: bool,
    /// The user chose Always allow on an agent card for this session (item 264): its agent starts
    /// go without asking. The session's, kept in Hive's settings and set by the owner.
    pub any_agent: bool,
    /// This session is an agent another started: it may start or drive none (item 264).
    pub is_agent: bool,
    /// A Claude agent is served its message for its parent (`agent_tools`, 2026-12-20: p56
    /// shows `--tools` leaves an SDK server's tools to the model).
    pub agent_server: bool,
    /// Agent starts waiting on a card, by request id: the JSON-RPC id and the call.
    agent_waiting: HashMap<String, (Value, AgentRunCall)>,
    /// The JSON-RPC ids of the agent calls handed to the owner, so a cancel of one is passed on.
    agent_calls: HashSet<String>,
    /// The last turn's reply as the CLI's result gave it, and whether the turn failed.
    pub last_reply: Option<(String, bool)>,
    /// The last compaction's context before and after, in tokens, as its `compact_boundary` said
    /// (7b.31, p52): what `compact_agent` answers with.
    pub compacted: Option<(Option<u64>, Option<u64>)>,
    /// The context the last reply's request sent, in tokens.
    pub context: Option<u64>,
    /// Auto compact while idle (7b.47, t721): the minutes idle of the compaction Hive sent by
    /// itself, until the compaction names its row or its turn ends without one.
    pub auto_pending: Option<u32>,
    /// When the user last used the session, kept while Hive's own compaction runs and given back
    /// when its turn ends: a compaction is not the user's use, which the pool goes by (7b.47
    /// close). A message of the user's meanwhile drops it.
    pub auto_kept: Option<Instant>,
    /// Hive compacted the session by itself since the user last sent it a message: not again until
    /// the user does.
    pub auto_done: bool,
    /// Automatic compactions named since the owner last took them, for the shell to record.
    pub auto_named: Vec<(String, u32)>,
    /// The project whose notes the project's tools read and propose, and the store they are kept
    /// in (Phase 7b.7): set by the owner before each start; with none, those tools are not served.
    pub notes_at: Option<(String, notes::Shared)>,
    /// The task lists, served with the project's tools on the project of `notes_at` (7b.33).
    pub tasks: Option<crate::tasks::Shared>,
    /// The messages sessions leave the user (7b.52), served with the project's tools.
    pub inbox: Option<crate::inbox::Shared>,
    /// Whether the agent tools are served (7b.35): set by the owner before each start, as there
    /// is something to run an agent on; served until it says otherwise.
    pub agent_tools: bool,
    /// The features' switches as the session started (7b.45): the notes and command tools, and
    /// the preview server. Set by the owner before each start; all on until it says otherwise.
    pub features: crate::settings::Features,
    /// A chat's session (7b.40): the project's tools are the chat's set
    /// (`project_tools::handle_chat`). Set by the owner before each start, from the target.
    pub chat: bool,
    /// The project's folder and the CLAUDE.md editors, for the project's tools (item 161).
    pub claude_md_at: Option<(String, crate::claude_md::Editors)>,
    /// The highlighted text the model last read; a replace must follow a read of what is there.
    highlight_read: claude_md::HighlightRead,
    /// The same for the skills editor: each editor's replace follows a read in that editor
    /// (7b.35 review finding 8).
    skill_highlight_read: Option<(crate::skills::SkillFile, String)>,
    /// Proposals waiting on their card, by request id: the JSON-RPC id their answer goes under.
    proposing: HashMap<String, Value>,
}

pub(super) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl LiveSession {
    pub fn new(session: &str, now: Instant) -> Self {
        Self {
            state: LiveState::new(session),
            requests: Requests::default(),
            asked: HashMap::new(),
            waiting: HashMap::new(),
            background: HashSet::new(),
            sent_until: HashMap::new(),
            last_used: now,
            follow_until: None,
            changed: true,
            reading_effort: false,
            reading_context: false,
            effort_typed: 0,
            model_typed: 0,
            results_owed: 0,
            may_join: std::collections::HashSet::new(),
            read_again: false,
            reading_typed_model: false,
            remote_off: false,
            remote_unanswered_notice: None,
            remote_lost_notice: None,
            previewing: HashMap::new(),
            limits_asked: HashMap::new(),
            page_calls: HashMap::new(),
            site_waiting: HashMap::new(),
            leave_checks: HashMap::new(),
            allowed_hosts: HashSet::new(),
            own_files: None,
            any_host: false,
            any_agent: false,
            agent_server: false,
            is_agent: false,
            agent_waiting: HashMap::new(),
            agent_calls: HashSet::new(),
            last_reply: None,
            compacted: None,
            context: None,
            auto_pending: None,
            auto_kept: None,
            auto_done: false,
            auto_named: Vec::new(),
            notes_at: None,
            inbox: None,
            tasks: None,
            agent_tools: true,
            features: crate::settings::Features::default(),
            chat: false,
            claude_md_at: None,
            highlight_read: None,
            skill_highlight_read: None,
            proposing: HashMap::new(),
        }
    }

    pub fn working(&self) -> bool {
        matches!(self.state.turn, Turn::Working { .. })
    }

    /// A turn runs, or a result is owed for a message sent: an agent's reply has not come yet.
    /// Unlike [`LiveSession::owes_a_turn`] it leaves out a prompt kept only until its line lands.
    pub fn turn_owed(&self) -> bool {
        self.working() || self.results_owed > 0
    }

    /// Whether a subagent run in the background still runs: a request of its own may come after
    /// the session's turn has ended.
    pub fn background_agents_run(&self) -> bool {
        self.state
            .jobs
            .iter()
            .any(|j| j.state == "started" && self.background.contains(&j.task_id))
    }

    /// The message `uuid` was taken into the turn that ran when it came (7b.30, p23): it owes no
    /// turn of its own. Counted once, and only for a message sent while a turn ran: whether this
    /// was that once.
    pub fn joined(&mut self, uuid: &str) -> bool {
        if self.may_join.remove(uuid) {
            self.results_owed = self.results_owed.saturating_sub(1);
            self.changed = true;
            return true;
        }
        false
    }

    /// The results still owed for messages sent.
    pub fn results_owed(&self) -> u32 {
        self.results_owed
    }

    /// A turn runs, or a message was sent whose turn has not ended (or begun) yet.
    pub fn owes_a_turn(&self) -> bool {
        self.working() || self.results_owed > 0 || !self.state.sent.is_empty()
    }

    /// The turn that just ended failed for `why` (a spent usage limit, say): an agent's caller
    /// reads it with whatever reply had come (7b.50).
    pub(super) fn failed_for(&mut self, why: &str) {
        let said = self.last_reply.take().map(|(r, _)| r).unwrap_or_default();
        let text = if said.trim().is_empty() {
            why.to_owned()
        } else {
            format!("{why}\n\nWhat it had said:\n\n{said}")
        };
        self.last_reply = Some((text, true));
    }

    /// The process as the warm pool sees it.
    pub fn slot(&self) -> Slot {
        Slot {
            session: self.state.session.clone(),
            last_used: self.last_used,
            // A message on its way counts, before its turn has begun: stopped then, it would be
            // lost (7b.31, found as a server's limit made room).
            working: self.turn_owed(),
            blocked: self.state.needs_you(),
            // A job run in the background runs on after its turn; one run in the foreground ends
            // with it, even when its end was never reported (review RV2).
            jobs: self.state.jobs.iter().any(|j| {
                j.state == "started" && (j.kind == "shell" || self.background.contains(&j.task_id))
            }),
            // Stopping it would end the remote session the user may be on (Phase 7b.4). A lost
            // bridge serves no device: it holds the process only as any idle one is held, from the
            // loss on (item 132), and its return holds it again.
            remote: self
                .state
                .remote
                .as_ref()
                .is_some_and(|r| r.state != "failed"),
        }
    }

    fn follow(&mut self, now: Instant) {
        self.follow_until = Some(now + FOLLOW);
    }

    /// The session's file is read for growth a while from now (a Codex session's rollout, 7b.28).
    pub(super) fn follow_now(&mut self, now: Instant) {
        self.follow(now);
    }

    /// The sent message `uuid` is kept as a Claude session's is once its turn ends: until its row
    /// is read, or [`SENT_KEPT`] has passed (a Codex session's, 7b.28).
    pub(super) fn keep_sent_until_landed(&mut self, uuid: &str, now: Instant) {
        self.sent_until
            .entry(uuid.to_owned())
            .or_insert(now + SENT_KEPT);
    }

    fn ask(&mut self, request: Request, now: Instant) -> Effect {
        let (id, message) = self.requests.send(request);
        self.asked.insert(id, now);
        Effect::Send(message)
    }

    /// Being checked or spawned.
    pub fn starting(&mut self) {
        self.state.process = Process::Starting;
        self.state.notice = None;
        self.state.refused = None;
        self.changed = true;
    }

    /// The process is up: initialize it, naming the tool servers Hive serves it: the preview's,
    /// and the project's when the session has a project's notes (p37: the CLI takes both).
    pub fn spawned(&mut self, pid: u32, hosted: bool, now: Instant) -> Vec<Effect> {
        self.state.process = Process::Live {
            pid,
            since_ms: now_ms(),
        };
        self.changed = true;
        let mut host_servers = Vec::new();
        if hosted {
            if self.features.preview {
                host_servers.push(preview_tools::SERVER.to_owned());
            }
            if self.notes_at.is_some() {
                host_servers.push(project_tools::SERVER.to_owned());
            }
        }
        if self.agent_server {
            host_servers.push(crate::agent_tools::SERVER.to_owned());
        }
        vec![self.ask(Request::Initialize { host_servers }, now)]
    }

    /// A resume was refused, or the process could not be started: `refusal` says which.
    pub fn refused(&mut self, why: String, refusal: Option<Refusal>) {
        self.state.process = Process::Asleep;
        self.state.notice = Some(why);
        self.state.refused = refusal;
        // Nothing sent to it will have a turn.
        self.results_owed = 0;
        self.may_join.clear();
        self.effort_typed = 0;
        self.model_typed = 0;
        self.changed = true;
    }

    pub fn prompt(&mut self, input: hive_protocol::UserInput, now: Instant) -> Vec<Effect> {
        let uuid = input.uuid.clone().unwrap_or_default();
        // A command typed while a turn runs runs after that turn's result, with a result of its
        // own (p40): what it changed reads only at that one, past any message sent before it (p43).
        // A turn Hive did not start, from the other device, owes one too.
        if self.working() {
            self.results_owed = self.results_owed.max(1);
            self.may_join.insert(uuid.clone());
        }
        self.results_owed += 1;
        let results = self.results_owed;
        if input.text.trim_start().starts_with("/effort") {
            self.effort_typed = results;
        }
        if input.text.split_whitespace().next() == Some("/model") {
            self.model_typed = results;
        }
        // The suggestion was for the message just sent, or one the user chose not to send.
        self.state.suggestion = None;
        // A message of the user's: Hive may compact the session by itself again (7b.47, t721). The
        // owner's own `/compact` sets it back once this returns.
        self.auto_done = false;
        self.auto_kept = None;
        self.state.sent.push(SentPrompt {
            uuid,
            told: crate::render::hive_line(&input.text),
            text: input.text.clone(),
            attachments: input.attachments.len() as u32,
            sent_ms: now_ms(),
            joined_turn: self.working(),
        });
        // What went wrong before (an API error's notice, say) was said; the session goes on, and
        // the reply's own row keeps its error (issue 2026-10-23: it stayed until a restart).
        self.state.notice = None;
        self.last_used = now;
        self.follow(now);
        self.changed = true;
        vec![Effect::Send(Outbound::User(input))]
    }

    pub fn answer(
        &mut self,
        request_id: &str,
        choice: Choice,
        now: Instant,
    ) -> Result<Vec<Effect>, String> {
        let request = self
            .waiting
            .get(request_id)
            .ok_or("That request was already answered or withdrawn.")?;
        let CliRequestKind::CanUseTool(permission) = &request.kind else {
            return Err("That request is not a permission request.".into());
        };
        if choice == Choice::Always && !permission.can_allow_always() {
            return Err("The CLI suggested no rule to save for this request.".into());
        }
        let questions = self
            .state
            .cards
            .iter()
            .find(|c| c.request_id == request_id)
            .map(|c| c.questions.as_slice())
            .unwrap_or_default();
        // A question allowed without its answers reaches the model unanswered (seen 2026-10-22).
        let answered = match (&choice, questions.is_empty()) {
            (Choice::Allow | Choice::Always, false) => {
                return Err("That request is a question: answer it or skip it.".into());
            }
            (Choice::Answers { .. }, true) => {
                return Err("That request is not a question.".into());
            }
            (Choice::Answers { answers, notes }, false) => {
                Some(answer_questions(permission, questions, answers, notes)?)
            }
            _ => None,
        };
        let request = self.waiting.remove(request_id).expect("found above");
        let CliRequestKind::CanUseTool(permission) = &request.kind else {
            unreachable!("checked above");
        };
        let (answer, choice_name, saved) = match choice {
            Choice::Allow => (PermissionAnswer::allow(permission), "allowed", None),
            Choice::Always => (
                PermissionAnswer::allow_always(permission),
                "always",
                rule_of(&permission.suggestions),
            ),
            Choice::Deny { message } => (
                PermissionAnswer::deny(message.unwrap_or_else(|| DENIED.to_owned())),
                "denied",
                None,
            ),
            Choice::Answers { .. } => (answered.expect("built above"), "answered", None),
        };
        let asked = self
            .state
            .cards
            .iter()
            .find(|c| c.request_id == request_id)
            .map(|c| c.since_ms);
        self.state.cards.retain(|c| c.request_id != request_id);
        self.state.decisions.push(Decision {
            tool_use_id: permission.tool_use_id.clone(),
            tool: permission.tool_name.clone(),
            choice: choice_name.to_owned(),
            rule: saved,
            waited_ms: asked.map_or(0, |since| now_ms().saturating_sub(since)),
        });
        if self.state.decisions.len() > DECISIONS_KEPT {
            self.state.decisions.remove(0);
        }
        self.last_used = now;
        self.changed = true;
        Ok(vec![Effect::Send(Outbound::Answer(Answer::permission(
            &request, answer,
        )))])
    }

    pub fn interrupt(&mut self, now: Instant) -> Result<Vec<Effect>, String> {
        if !self.working() {
            return Err("Nothing is running.".into());
        }
        self.last_used = now;
        // What runs ends; what was queued behind it may never have a result.
        self.results_owed = self.results_owed.min(1);
        self.may_join.clear();
        Ok(vec![self.ask(Request::Interrupt, now)])
    }

    /// Withdraws the message `message` while it waits behind a running turn (item 256, probe p49):
    /// the CLI answers whether it was still waiting ([`Effect::Withdrawn`]).
    pub fn cancel_queued(&mut self, message: &str, now: Instant) -> Result<Vec<Effect>, String> {
        if !self.state.sent.iter().any(|s| s.uuid == message) {
            return Err("That message is no longer waiting.".into());
        }
        self.last_used = now;
        Ok(vec![self.ask(
            Request::CancelQueued {
                message: message.to_owned(),
            },
            now,
        )])
    }

    /// Send now on the waiting message `message` (item 256, probe p50): the turn under way stops,
    /// a tool it runs included, and the message is answered at once in a turn of its own, whose
    /// result Hive still awaits (unlike Stop, which leaves what was queued owing none).
    pub fn send_now(&mut self, message: &str, now: Instant) -> Result<Vec<Effect>, String> {
        if !self.state.sent.iter().any(|s| s.uuid == message) {
            return Err("That message is no longer waiting.".into());
        }
        if !self.working() {
            return Err("Nothing is running: the message goes on its own.".into());
        }
        self.last_used = now;
        Ok(vec![self.ask(
            Request::SendNow {
                message: message.to_owned(),
            },
            now,
        )])
    }

    pub fn set_model(&mut self, model: &str, now: Instant) -> Vec<Effect> {
        self.last_used = now;
        vec![self.ask(
            Request::SetModel {
                model: model.to_owned(),
            },
            now,
        )]
    }

    /// Sets the effort level through the CLI's flag settings layer; once it is answered the level
    /// is read back, as p30 did.
    pub fn set_effort(&mut self, level: &str, now: Instant) -> Vec<Effect> {
        self.last_used = now;
        vec![self.ask(
            Request::SetEffort {
                level: level.to_owned(),
            },
            now,
        )]
    }

    /// Reads what the process runs at, the effort level in force and, for a typed `/model`, the
    /// model, unless a read is already on its way.
    pub fn read_effort(&mut self, now: Instant) -> Vec<Effect> {
        if self.reading_effort {
            return Vec::new();
        }
        self.reading_effort = true;
        vec![self.ask(Request::GetSettings, now)]
    }

    /// Whether `model`, an id `get_settings` reports, is the model the state names: after a pick
    /// the state holds the picker's alias until the next `init` (review finding 6).
    fn runs(&self, model: &str) -> bool {
        let Some(named) = self.state.model.as_deref() else {
            return false;
        };
        named == model
            || self.state.info.as_ref().is_some_and(|info| {
                info.models
                    .iter()
                    .any(|m| m.value == named && m.resolved.as_deref() == Some(model))
            })
    }

    /// Asks what fills the context, unless an ask is already on its way.
    pub fn read_context(&mut self, now: Instant) -> Vec<Effect> {
        if self.reading_context {
            return Vec::new();
        }
        self.reading_context = true;
        if self.state.context_failed.take().is_some() {
            self.changed = true;
        }
        vec![self.ask(Request::GetContextUsage, now)]
    }

    /// Turns Remote Control on or off. On, it shows as starting until the CLI says more; off, it
    /// stays as it is until the CLI agrees.
    pub fn set_remote(&mut self, enabled: bool, name: Option<String>, now: Instant) -> Vec<Effect> {
        self.last_used = now;
        self.remote_off = !enabled;
        if enabled && self.state.remote.is_none() {
            self.state.remote = Some(Remote {
                state: "starting".into(),
                url: None,
                detail: None,
            });
            self.changed = true;
        }
        vec![self.ask(Request::RemoteControl { enabled, name }, now)]
    }

    /// An answer to the Remote Control request the notice says has none, or to a newer one, ends
    /// that notice; a notice that has come since is another's.
    fn remote_heard(&mut self, id: &str, request: &Request) {
        if matches!(request, Request::RemoteControl { .. })
            && let Some((asked, said)) = &self.remote_unanswered_notice
            && Requests::order(id) >= *asked
        {
            if self.state.notice.as_ref() == Some(said) {
                self.state.notice = None;
            }
            self.remote_unanswered_notice = None;
        }
    }

    /// A request to turn Remote Control on that failed leaves it off.
    fn remote_failed(&mut self, request: &Request) {
        if matches!(request, Request::RemoteControl { enabled: true, .. }) {
            self.state.remote = None;
        }
    }

    /// A request to turn Remote Control on with no answer yet leaves it off, unless the bridge has
    /// spoken: then the CLI heard it, and only the link is still to come.
    fn remote_unanswered(&mut self, request: &Request) {
        if matches!(request, Request::RemoteControl { enabled: true, .. })
            && self
                .state
                .remote
                .as_ref()
                .is_some_and(|r| r.state == "starting")
        {
            self.state.remote = None;
        }
    }

    /// The CLI's yes to a Remote Control request, with the link when it gave one Hive can read.
    fn remote_answered(&mut self, request: &Request, url: Option<String>) {
        match request {
            // The bridge said it ended before this reply came: over is over.
            Request::RemoteControl { enabled: true, .. }
                if self.remote_off && self.state.remote.is_none() => {}
            Request::RemoteControl { enabled: true, .. } => {
                let remote = self.state.remote.get_or_insert_with(|| Remote {
                    state: "starting".into(),
                    url: None,
                    detail: None,
                });
                remote.url = url.filter(|url| !url.is_empty());
                // The bridge says ready before the reply comes (p35); without it, the link in hand
                // is ready. A yes Hive cannot read has no link to wait on: it is on, with none
                // (item 133), which the bridge's next word corrects.
                if remote.state == "starting" {
                    remote.state = if remote.url.is_some() {
                        "ready"
                    } else {
                        "connected"
                    }
                    .into();
                }
            }
            Request::RemoteControl { enabled: false, .. } => self.state.remote = None,
            _ => {}
        }
    }

    /// Says why a context read came to nothing, for the panel that asked (review RV3).
    fn context_failed(&mut self, request: &Request, why: &str) {
        if *request == Request::GetContextUsage {
            self.state.context_failed = Some(why.to_owned());
        }
    }

    pub fn set_mode(&mut self, mode: &str, now: Instant) -> Vec<Effect> {
        self.last_used = now;
        vec![self.ask(
            Request::SetPermissionMode {
                mode: mode.to_owned(),
            },
            now,
        )]
    }

    /// One line from the CLI.
    pub fn on_event(&mut self, event: Event, now: Instant) -> Vec<Effect> {
        let ends_turn = event.ends_turn();
        let mut effects = Vec::new();
        match event {
            Event::ControlResponse(response) => {
                self.asked.remove(&response.request_id);
                if let Some(resolved) = self.requests.resolve(response) {
                    self.remote_heard(&resolved.request_id, &resolved.request);
                    effects.extend(self.resolved(resolved.request, resolved.reply, now));
                }
            }
            Event::ControlRequest(request) => effects.extend(self.asked_by_cli(request)),
            // Answered on the other device (p44): nothing is left to answer here.
            Event::ControlCancel { request_id } => {
                // Kept as a decision, so the call's row and the inspector say how it went and
                // how long the card waited, as for one answered here (item 229).
                if let Some(card) = self.state.cards.iter().find(|c| c.request_id == request_id) {
                    self.state.decisions.push(Decision {
                        tool_use_id: card.tool_use_id.clone(),
                        tool: card.tool.clone(),
                        choice: "elsewhere".to_owned(),
                        rule: None,
                        waited_ms: now_ms().saturating_sub(card.since_ms),
                    });
                    if self.state.decisions.len() > DECISIONS_KEPT {
                        self.state.decisions.remove(0);
                    }
                }
                self.state.cards.retain(|c| c.request_id != request_id);
                self.waiting.remove(&request_id);
                // A cancel can name an `mcp_message` too, whose site or proposal card waits under
                // the same request id: it goes the same way, with nothing sent back (item 230,
                // modeled on p44's permission cancel; no recording holds one).
                self.state.sites.retain(|c| c.request_id != request_id);
                self.state.proposals.retain(|c| c.request_id != request_id);
                self.state
                    .elicitations
                    .retain(|c| c.request_id != request_id);
                self.site_waiting.remove(&request_id);
                self.leave_checks.remove(&request_id);
                self.proposing.remove(&request_id);
                self.previewing.remove(&request_id);
                self.page_calls.remove(&request_id);
                // An agent's start waiting on its card is called off the same way (7b.42): left
                // up, its Allow would start an agent for a call the CLI had withdrawn.
                self.state
                    .agent_cards
                    .retain(|c| c.request_id != request_id);
                self.agent_waiting.remove(&request_id);
                self.changed = true;
            }
            Event::System(system) => self.system(system, now),
            Event::Stream(line) if line.parent_tool_use_id.is_none() => {
                effects.extend(self.stream(line.event).map(Effect::Text));
            }
            Event::Assistant(line) => {
                if line.parent_tool_use_id.is_none()
                    && let Some(usage) = &line.message.usage
                {
                    self.context = Some(usage.context());
                }
                if let Some(error) = line.error {
                    self.state.notice = Some(format!("The model's reply failed: {error}"));
                    self.changed = true;
                }
                self.follow(now);
            }
            Event::User(_) => self.follow(now),
            Event::RateLimit(line) => {
                effects.extend(line.rate_limit_info.windows.map(Effect::Usage))
            }
            // After the turn's result (p55): kept for the composer until the next message, turn
            // or the process's end. A blank one is none.
            Event::PromptSuggestion(line) => {
                let text = line.suggestion.trim();
                self.state.suggestion = (!text.is_empty()).then(|| text.to_owned());
                self.changed = true;
            }
            Event::Result(result) => {
                // A compaction of Hive's names its row before its turn's result (p52): one that
                // has not by now failed, and tags no later one (7b.47, t721).
                self.auto_pending = None;
                // The CLI's total is the session's running total, carried into a process that
                // resumes it (review R1, third round T1): shown as it is, never summed.
                if let Some(total) = result.total_cost_usd {
                    self.state.spend_usd = total;
                }
                self.last_reply = Some((
                    result.result.unwrap_or_default(),
                    result.is_error == Some(true),
                ));
            }
            _ => {}
        }
        if ends_turn {
            self.turn_ended(now);
            effects.extend(self.read_typed(now));
        }
        effects
    }

    /// A typed `/effort` changed the level in force (p30), and a typed `/model` the model (p38; with
    /// no change it reads as before). A read already on its way may have been answered before the
    /// command ran, so it spends neither, and another goes when it is answered: by the next turn's
    /// end that turn's `init` has named the new model, and the read would find nothing typed.
    fn read_typed(&mut self, now: Instant) -> Vec<Effect> {
        if self.effort_typed == 0 && self.model_typed == 0 {
            return Vec::new();
        }
        if self.reading_effort {
            self.read_again = true;
            return Vec::new();
        }
        self.effort_typed = self.effort_typed.saturating_sub(1);
        if self.model_typed > 0 {
            self.model_typed -= 1;
            self.reading_typed_model = true;
        }
        self.read_effort(now)
    }

    fn turn_ended(&mut self, now: Instant) {
        self.state.turn = Turn::Idle;
        self.results_owed = self.results_owed.saturating_sub(1);
        self.state.turns += 1;
        // A request the CLI made in this turn is no longer waited on; one from a subagent still
        // running in the background is (review R4).
        let background = &self.background;
        self.state.cards.retain(|card| {
            card.agent_id
                .as_ref()
                .is_some_and(|agent| background.contains(agent))
        });
        let cards = &self.state.cards;
        self.waiting
            .retain(|id, _| cards.iter().any(|card| &card.request_id == id));
        // A site card names no agent: while a subagent runs on in the background it may be that
        // subagent's, still waited on; otherwise it was the turn's (Phase 7b.6 review finding 1).
        if !self.background_agents_run() {
            self.state.sites.clear();
            self.state.agent_cards.clear();
            self.agent_waiting.clear();
            self.agent_calls.clear();
            self.site_waiting.clear();
            self.leave_checks.clear();
            self.state.proposals.clear();
            self.proposing.clear();
            // An MCP server's question names no agent either (7b.35).
            self.state.elicitations.clear();
        }
        for sent in &self.state.sent {
            self.sent_until
                .entry(sent.uuid.clone())
                .or_insert(now + SENT_KEPT);
        }
        self.last_used = now;
        // Hive's own compaction's turn: the user's last use stands (7b.47 close).
        if let Some(kept) = self.auto_kept.take() {
            self.last_used = kept;
        }
        self.follow(now);
        self.changed = true;
    }

    fn resolved(
        &mut self,
        request: Request,
        reply: Result<Reply, hive_protocol::control::ControlError>,
        now: Instant,
    ) -> Vec<Effect> {
        self.changed = true;
        let is_settings = matches!(request, Request::GetSettings);
        let for_typed_model = is_settings && self.reading_typed_model;
        let read_again = is_settings && self.read_again;
        self.settled(&request);
        let reply = match reply {
            Ok(reply) => reply,
            Err(e) => {
                let why = format!("{} failed: {}", request.subtype(), e.message);
                if let Request::CancelQueued { message } = &request {
                    return vec![Effect::Withdrawn {
                        message: message.clone(),
                        cancelled: Err(why),
                    }];
                }
                self.context_failed(&request, &why);
                self.remote_failed(&request);
                self.remote_off |= matches!(request, Request::RemoteControl { enabled: true, .. });
                self.state.notice = Some(why);
                return if read_again {
                    self.read_typed(now)
                } else {
                    Vec::new()
                };
            }
        };
        match reply {
            Reply::Initialize(info) => {
                self.state.mode = info
                    .current_permission_mode
                    .clone()
                    .or(self.state.mode.take());
                self.state.info = Some(SessionInfo {
                    version: info.claude_code_version.clone(),
                    models: info
                        .models
                        .iter()
                        .map(|m| super::ModelChoice {
                            value: m.value.clone(),
                            label: m.display_name.clone().unwrap_or_else(|| m.value.clone()),
                            description: m.description.clone(),
                            resolved: m.resolved_model.clone(),
                            efforts: m.supported_effort_levels.clone(),
                        })
                        .collect(),
                    commands: info
                        .commands
                        .iter()
                        .map(|c| super::CommandChoice {
                            name: c.name.clone(),
                            description: c.description.clone(),
                            hint: c.argument_hint.clone().filter(|h| !h.is_empty()),
                            aliases: c.aliases.clone(),
                        })
                        .collect(),
                });
            }
            // The model its own request asked for: two picks before the first is answered each
            // apply their own (re-review RR4).
            Reply::Model => {
                if let Request::SetModel { model } = request {
                    self.state.model = Some(model);
                    self.state.typed_model = None;
                }
            }
            Reply::Effort => {
                if let Request::SetEffort { level } = request {
                    self.state.effort = Some(level);
                }
                // The CLI may take a level other than the one asked; read what it runs at.
                return self.read_effort(now);
            }
            Reply::Settings(settings) => {
                if settings.applied.effort.is_some() {
                    self.state.effort = settings.applied.effort;
                }
                if for_typed_model
                    && let Some(model) = settings.applied.model
                    && !self.runs(&model)
                {
                    self.state.model = Some(model.clone());
                    self.state.typed_model = Some(model);
                    // Found: the turns after it need no read.
                    self.model_typed = 0;
                }
                if read_again {
                    return self.read_typed(now);
                }
            }
            Reply::PermissionMode { mode } => {
                let asked = match request {
                    Request::SetPermissionMode { mode } => Some(mode),
                    _ => None,
                };
                self.state.mode = mode.or(asked);
            }
            Reply::BadShape { error, .. } => {
                let why = format!(
                    "Hive could not read the CLI's answer to {}: {error}",
                    request.subtype()
                );
                // A withdrawal's caller hears so at once, not at its timeout (finding 4).
                if let Request::CancelQueued { message } = &request {
                    return vec![Effect::Withdrawn {
                        message: message.clone(),
                        cancelled: Err(why),
                    }];
                }
                self.context_failed(&request, &why);
                // A yes all the same, though what came with it cannot be read (item 91).
                self.remote_answered(&request, None);
                self.state.notice = Some(why);
                if read_again {
                    return self.read_typed(now);
                }
            }
            Reply::RemoteControl(info) => self.remote_answered(&request, info.session_url),
            Reply::ContextUsage(usage) => return vec![Effect::Context(Box::new(usage))],
            // Withdrawn, the message never runs: it leaves the waiting rows, and owes no result.
            Reply::CancelQueued { cancelled } => {
                let Request::CancelQueued { message } = request else {
                    return Vec::new();
                };
                if cancelled {
                    self.state.sent.retain(|s| s.uuid != message);
                    self.sent_until.remove(&message);
                    self.results_owed = self.results_owed.saturating_sub(1);
                }
                return vec![Effect::Withdrawn {
                    message,
                    cancelled: Ok(cancelled),
                }];
            }
            Reply::Interrupt { .. } | Reply::McpStatus(_) | Reply::SendNow { .. } => {}
        }
        Vec::new()
    }

    fn asked_by_cli(&mut self, request: CliRequest) -> Vec<Effect> {
        match &request.kind {
            // Hive's own tools ask no card (decided 2026-10-28): the CLI asks for them whatever
            // their permission policy says (p36, p37), and the site card and the proposal card
            // are their questions.
            CliRequestKind::CanUseTool(permission)
                if permission.from_host_server(preview_tools::SERVER)
                    || permission.from_host_server(project_tools::SERVER)
                    || (self.is_agent
                        && permission.from_host_server(crate::agent_tools::SERVER)) =>
            {
                let answer = Answer::permission(&request, PermissionAnswer::allow(permission));
                return vec![Effect::Send(Outbound::Answer(answer))];
            }
            CliRequestKind::McpMessage { server, message } => {
                return self.host_message(server, &request.request_id, message);
            }
            CliRequestKind::CanUseTool(permission) => {
                let questions = self.questions(permission);
                let mut input = serde_json::to_string(&permission.input).unwrap_or_default();
                // A publish's card shows all it sends, so past what a card can hold no card can ask
                // (item 140). The session is told, and the user hears why nothing was asked.
                if permission.tool_name == "Artifact" && input.len() > ARTIFACT_CARD_MAX {
                    let why = format!(
                        "Hive did not ask the user: this call's input is {} bytes, more than its card can show ({ARTIFACT_CARD_MAX}).",
                        input.len()
                    );
                    self.state.notice = Some(why.clone());
                    self.changed = true;
                    let answer = Answer::permission(&request, PermissionAnswer::deny(why));
                    return vec![Effect::Send(Outbound::Answer(answer))];
                }
                // A publish's card shows all it sends (7b.10 review finding 2): a cut one could not
                // say so, and its input names files, not their contents.
                if permission.tool_name != "Artifact" && input.len() > PREVIEW_BYTES {
                    let mut cut = PREVIEW_BYTES;
                    while !input.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    input.truncate(cut);
                }
                self.state.cards.push(PermissionCard {
                    request_id: request.request_id.clone(),
                    tool_use_id: permission.tool_use_id.clone(),
                    tool: permission.tool_name.clone(),
                    title: permission.display_name.clone(),
                    description: permission.description.clone(),
                    input,
                    rule: permission
                        .can_allow_always()
                        .then(|| rule_of(&permission.suggestions))
                        .flatten(),
                    blocked_path: permission.blocked_path.clone(),
                    since_ms: now_ms(),
                    agent_id: permission.agent_id.clone(),
                    questions,
                });
                self.waiting.insert(request.request_id.clone(), request);
            }
            // An MCP server's question to the user (7b.35, probe p54): a card with its form; a
            // mode Hive shows no card for is declined at once, and said.
            CliRequestKind::Elicitation(asked) => {
                match crate::elicit::card(&request.request_id, asked, now_ms()) {
                    Some(card) => self.state.elicitations.push(card),
                    None => {
                        self.state.notice = Some(format!(
                            "The MCP server {} asked something Hive shows no card for ({} \
                             mode); Hive declined it.",
                            asked.server,
                            asked.mode.as_deref().unwrap_or("no")
                        ));
                        self.changed = true;
                        return vec![Effect::Send(Outbound::Answer(
                            hive_protocol::Answer::elicitation(
                                &request.request_id,
                                hive_protocol::ElicitAnswer::Decline,
                            ),
                        ))];
                    }
                }
            }
            // The driver already answered these with an error; say so, never silently.
            CliRequestKind::Unsupported { subtype, .. }
            | CliRequestKind::Malformed { subtype, .. } => {
                self.state.notice = Some(format!(
                    "The CLI asked Hive something it does not handle ({subtype}); Hive said no."
                ));
            }
        }
        self.changed = true;
        Vec::new()
    }

    /// A message for one of Hive's tool servers, under `request_id`, which its answer names: a
    /// Claude session's `mcp_message`, or a Codex session's `item/tool/call` read as a
    /// `tools/call` (7b.30), whose answer the owner turns into Codex's.
    pub(super) fn host_message(
        &mut self,
        server: &str,
        request_id: &str,
        message: &Value,
    ) -> Vec<Effect> {
        match server {
            preview_tools::SERVER => self.preview_message(request_id, message),
            project_tools::SERVER if self.notes_at.is_some() => {
                self.project_message(request_id, message)
            }
            // An agent's tools: its message for the session that started it, and its limits (7b.51).
            crate::agent_tools::SERVER if self.is_agent => {
                match crate::agent_tools::handle(message) {
                    host_server::Handled::Reply(value) => vec![Effect::Send(Outbound::Answer(
                        Answer::mcp(request_id, value),
                    ))],
                    host_server::Handled::Cancelled { reply, id } => {
                        self.limits_asked.retain(|_, waiting| *waiting != id);
                        vec![Effect::Send(Outbound::Answer(Answer::mcp(
                            request_id, reply,
                        )))]
                    }
                    host_server::Handled::Call {
                        id,
                        tool: AgentTool::Message(text),
                    } => vec![Effect::ToParent {
                        request_id: request_id.to_owned(),
                        id,
                        text,
                    }],
                    host_server::Handled::Call {
                        id,
                        tool: AgentTool::Limits(of),
                    } => self.limits(request_id, id, of),
                }
            }
            _ => {
                let error = Answer {
                    request_id: request_id.to_owned(),
                    body: AnswerBody::Error(format!("Hive serves no tool server named {server}")),
                };
                vec![Effect::Send(Outbound::Answer(error))]
            }
        }
    }

    /// A message for the preview's tool server (Phase 7b.6): the handshake and the tool list are
    /// answered here; a call goes to the shell, or, to open a host that is not this machine's and
    /// not yet allowed, waits on a site card first.
    fn preview_message(&mut self, request_id: &str, message: &Value) -> Vec<Effect> {
        let reply = |value: Value| Effect::Send(Outbound::Answer(Answer::mcp(request_id, value)));
        match preview_tools::handle(message) {
            Handled::Reply(value) => vec![reply(value)],
            Handled::Cancelled { reply: value, id } => {
                let dropped: Vec<String> = self
                    .previewing
                    .iter()
                    .filter(|(_, waiting)| **waiting == id)
                    .map(|(request, _)| request.clone())
                    .collect();
                for request in dropped {
                    self.page_calls.remove(&request);
                }
                self.previewing.retain(|_, waiting| *waiting != id);
                self.leave_checks.retain(|_, (waiting, _)| *waiting != id);
                let before = self.site_waiting.len();
                self.site_waiting.retain(|_, (waiting, _)| *waiting != id);
                if self.site_waiting.len() != before {
                    let waiting = &self.site_waiting;
                    self.state
                        .sites
                        .retain(|card| waiting.contains_key(&card.request_id));
                    self.changed = true;
                }
                vec![reply(value)]
            }
            Handled::Call { id, tool } => {
                // A closed site is refused here: no card could allow it (decided 2026-10-30).
                if let PreviewTool::Navigate { url } | PreviewTool::OpenTab { url } = &tool.tool
                    && preview_tools::is_closed(url)
                    && let Some(host) = preview_tools::host(url)
                {
                    let refused = Outcome::Error(preview_tools::closed_said(url, &host));
                    return vec![reply(preview_tools::result(&id, &refused))];
                }
                // A navigate the shell would refuse asks no card: the user would answer for a
                // page that never opens, and the grant would stay (item 130).
                if let PreviewTool::Navigate { url } | PreviewTool::OpenTab { url } = &tool.tool
                    && !self.hosts().allows(url)
                    && preview_tools::host(url).is_some()
                {
                    let tab = tool.tab;
                    let check = if matches!(tool.tool, PreviewTool::OpenTab { .. }) {
                        PreviewTool::MayOpen
                    } else {
                        PreviewTool::MayLeave
                    };
                    self.leave_checks.insert(request_id.to_owned(), (id, tool));
                    return vec![Effect::Preview {
                        request_id: request_id.to_owned(),
                        tool: check,
                        tab,
                        hosts: self.hosts(),
                    }];
                }
                self.card_or_call(request_id, id, tool)
            }
        }
    }

    /// A call whose host is not yet allowed waits on a site card; any other goes to the shell.
    fn card_or_call(&mut self, request_id: &str, id: Value, tool: Aimed) -> Vec<Effect> {
        if let PreviewTool::Navigate { url } | PreviewTool::OpenTab { url } = &tool.tool
            && !self.hosts().allows(url)
            && let Some(host) = preview_tools::host(url)
        {
            self.state.sites.push(SiteCard {
                request_id: request_id.to_owned(),
                host,
                url: url.clone(),
                since_ms: now_ms(),
                on_page: false,
            });
            self.site_waiting.insert(request_id.to_owned(), (id, tool));
            self.changed = true;
            return Vec::new();
        }
        self.previewing.insert(request_id.to_owned(), id);
        if tool.tool.acts_on_a_page() {
            self.page_calls.insert(request_id.to_owned(), tool.clone());
        }
        vec![Effect::Preview {
            request_id: request_id.to_owned(),
            tool: tool.tool,
            tab: tool.tab,
            hosts: self.hosts(),
        }]
    }

    /// Whether the session may leave the user a message (7b.52): an agent's go to its parent.
    fn leaves_messages(&self) -> bool {
        self.features.inbox && self.inbox.is_some() && !self.is_agent
    }

    /// The project server's optional tools this session is served (7b.33, 7b.35).
    pub fn served(&self) -> project_tools::Served {
        project_tools::Served {
            tasks: self.tasks.is_some(),
            agents: self.agent_tools,
            notes: self.features.notes,
            commands: self.features.commands,
            inbox: self.leaves_messages(),
        }
    }

    /// A message for the project's tool server (Phase 7b.7): the notes are read at once; a
    /// proposal that changes something waits on a proposal card, and one that changes nothing is
    /// told so.
    fn project_message(&mut self, request_id: &str, message: &Value) -> Vec<Effect> {
        let reply = |value: Value| Effect::Send(Outbound::Answer(Answer::mcp(request_id, value)));
        let handled = if self.chat {
            project_tools::handle_chat(message, self.leaves_messages())
        } else {
            project_tools::handle_with(message, self.served())
        };
        let (id, tool) = match handled {
            project_tools::Handled::Reply(value) => return vec![reply(value)],
            project_tools::Handled::Cancelled { reply: value, id } => {
                // A wait the owner holds for an agent call goes too (review finding 4).
                let owner_waits = self
                    .agent_calls
                    .remove(&id.to_string())
                    .then(|| Effect::RunCancelled { id: id.clone() });
                let starts = self.agent_waiting.len();
                self.agent_waiting.retain(|_, (waiting, _)| *waiting != id);
                if self.agent_waiting.len() != starts {
                    let waiting = &self.agent_waiting;
                    self.state
                        .agent_cards
                        .retain(|card| waiting.contains_key(&card.request_id));
                    self.changed = true;
                }
                self.limits_asked.retain(|_, waiting| *waiting != id);
                let before = self.proposing.len();
                self.proposing.retain(|_, waiting| *waiting != id);
                if self.proposing.len() != before {
                    let waiting = &self.proposing;
                    self.state
                        .proposals
                        .retain(|card| waiting.contains_key(&card.request_id));
                    self.changed = true;
                }
                return std::iter::once(reply(value)).chain(owner_waits).collect();
            }
            project_tools::Handled::Call { id, tool } => (id, tool),
        };
        let tool = match tool {
            ProjectTool::Run(call) => return self.agent_run(request_id, id, call),
            ProjectTool::Limits(of) => return self.limits(request_id, id, of),
            other => other,
        };
        let Some((project, store)) = &self.notes_at else {
            let none = Outcome::Error("Hive serves no notes to this session.".into());
            return vec![reply(host_server::result(&id, &none))];
        };
        // A message for the user is left at once, with no card (7b.52).
        if let ProjectTool::Inbox(post) = tool {
            let Some(inbox) = self.inbox.as_ref().filter(|_| self.leaves_messages()) else {
                let none = Outcome::Error(project_tools::NO_INBOX.into());
                return vec![reply(host_server::result(&id, &none))];
            };
            let mut inbox = inbox.lock();
            return match inbox.post(project, &self.state.session, post, now_ms()) {
                Ok(posted) => {
                    let mut out =
                        vec![reply(host_server::result(&id, &Outcome::Text(posted.text)))];
                    if posted.changed {
                        out.push(Effect::Inbox(inbox.open()));
                    }
                    out
                }
                Err(why) => vec![reply(host_server::result(&id, &Outcome::Error(why)))],
            };
        }
        // A change to the task list runs at once, with no card (7b.33, decided 2026-11-15).
        if let ProjectTool::Task(call) = tool {
            let Some(tasks) = &self.tasks else {
                let none = Outcome::Error("Hive serves no task list to this session.".into());
                return vec![reply(host_server::result(&id, &none))];
            };
            let stamp = crate::tasks::Stamp {
                by: crate::tasks::Author::Session {
                    id: self.state.session.clone(),
                },
                at_ms: now_ms(),
            };
            // Active is the user's word: the ask goes on a card (7b.35).
            if let crate::tasks::TaskCall::UpdatePhase { phase, change } = &call
                && change.status == Some(crate::tasks::Status::Active)
            {
                let asked = crate::tasks::ask_active(&tasks.lock(), project, phase, change);
                let (phase, name, open, active) = match asked {
                    crate::tasks::AskActive::Card {
                        phase,
                        name,
                        open,
                        active,
                    } => (phase, name, open, active),
                    crate::tasks::AskActive::Answer(text) => {
                        return vec![reply(host_server::result(&id, &Outcome::Text(text)))];
                    }
                    // The user's switch lets this project's sessions do it with no card (7b.46).
                    crate::tasks::AskActive::Unasked => {
                        let made = crate::tasks::activate_unasked(
                            &mut tasks.lock(),
                            project,
                            phase,
                            stamp,
                        );
                        return match made {
                            Ok((text, list)) => vec![
                                reply(host_server::result(&id, &Outcome::Text(text))),
                                Effect::Tasks {
                                    project: project.clone(),
                                    list,
                                },
                            ],
                            Err(why) => {
                                vec![reply(host_server::result(&id, &Outcome::Error(why)))]
                            }
                        };
                    }
                    crate::tasks::AskActive::Refused(why) => {
                        return vec![reply(host_server::result(&id, &Outcome::Error(why)))];
                    }
                };
                // One card a phase (7b.35 review finding 4).
                let asked =
                    self.state.proposals.iter().any(
                        |c| matches!(&c.change, Proposed::Phase { phase: p, .. } if *p == phase),
                    );
                if asked {
                    let why = format!("Phase {phase} is already asked about on a card.");
                    return vec![reply(host_server::result(&id, &Outcome::Error(why)))];
                }
                self.state.proposals.push(ProposalCard {
                    request_id: request_id.to_owned(),
                    project: project.clone(),
                    change: Proposed::Phase {
                        phase,
                        name,
                        open,
                        active,
                    },
                    summary: None,
                    since_ms: now_ms(),
                });
                self.proposing.insert(request_id.to_owned(), id);
                self.changed = true;
                return Vec::new();
            }
            let ran = crate::tasks::run(&mut tasks.lock(), project, call, stamp);
            return match ran {
                Ok((text, list)) => {
                    let mut out = vec![reply(host_server::result(&id, &Outcome::Text(text)))];
                    if let Some(list) = list {
                        out.push(Effect::Tasks {
                            project: project.clone(),
                            list,
                        });
                    }
                    out
                }
                Err(why) => vec![reply(host_server::result(&id, &Outcome::Error(why)))],
            };
        }
        let now = store.lock().get(project);
        let project = project.clone();
        let (summary, tool) = tool.summarized();
        let change = match tool {
            ProjectTool::Task(_) => {
                let misplaced = Outcome::Error("A task call reached the notes.".into());
                return vec![reply(host_server::result(&id, &misplaced))];
            }
            ProjectTool::Inbox(_) => {
                let misplaced = Outcome::Error("A message reached the notes.".into());
                return vec![reply(host_server::result(&id, &misplaced))];
            }
            ProjectTool::Limits(_) => {
                let misplaced = Outcome::Error("A usage call reached the notes.".into());
                return vec![reply(host_server::result(&id, &misplaced))];
            }
            ProjectTool::Run(_) => {
                let misplaced = Outcome::Error("An agent call reached the notes.".into());
                return vec![reply(host_server::result(&id, &misplaced))];
            }
            ProjectTool::Summarized { .. } => {
                let nested = Outcome::Error("A summary came inside a summary.".into());
                return vec![reply(host_server::result(&id, &nested))];
            }
            ProjectTool::ClaudeMd(call) => match self.claude_md_call(&project, call) {
                Asked::Answer(text) => {
                    return vec![reply(host_server::result(&id, &Outcome::Text(text)))];
                }
                Asked::Refused(why) => {
                    return vec![reply(host_server::result(&id, &Outcome::Error(why)))];
                }
                Asked::Propose(change) => change,
            },
            ProjectTool::Highlighted { text } => match self.highlighted_call(&project, text) {
                Asked::Answer(text) => {
                    return vec![reply(host_server::result(&id, &Outcome::Text(text)))];
                }
                Asked::Refused(why) => {
                    return vec![reply(host_server::result(&id, &Outcome::Error(why)))];
                }
                Asked::Propose(change) => change,
            },
            ProjectTool::Skill(call) => match self.skill_call(&project, call) {
                Asked::Answer(text) => {
                    return vec![reply(host_server::result(&id, &Outcome::Text(text)))];
                }
                Asked::Refused(why) => {
                    return vec![reply(host_server::result(&id, &Outcome::Error(why)))];
                }
                Asked::Propose(change) => change,
            },
            ProjectTool::Agent(call) => match self.agent_call(&project, call) {
                Asked::Answer(text) => {
                    return vec![reply(host_server::result(&id, &Outcome::Text(text)))];
                }
                Asked::Refused(why) => {
                    return vec![reply(host_server::result(&id, &Outcome::Error(why)))];
                }
                Asked::Propose(change) => change,
            },
            ProjectTool::ReadNotes => {
                let text = project_tools::notes_text(&now);
                return vec![reply(host_server::result(&id, &Outcome::Text(text)))];
            }
            ProjectTool::ProposeNotes { text } => Proposed::Notes {
                before: now.text,
                after: text,
            },
            ProjectTool::ProposeLink { link } => Proposed::Link {
                before: now.link,
                after: link,
            },
            ProjectTool::ProposeRepo { link } => Proposed::Repo {
                before: now.repo,
                after: link,
            },
            ProjectTool::ListCommands => {
                let text = project_tools::commands_text(&now);
                return vec![reply(host_server::result(&id, &Outcome::Text(text)))];
            }
            ProjectTool::ProposeCommand {
                mut command,
                keep_section,
                keep_shell,
            } => {
                let before = now
                    .commands
                    .iter()
                    .find(|c| c.name == command.name)
                    .cloned();
                if keep_section && let Some(before) = &before {
                    command.section = before.section.clone();
                }
                if keep_shell && let Some(before) = &before {
                    command.shell = before.shell.clone();
                }
                Proposed::Command {
                    name: command.name.clone(),
                    before: before.map(Box::new),
                    after: Some(Box::new(command)),
                }
            }
            ProjectTool::ProposeRemoveCommand { name } => {
                let Some(before) = now.commands.iter().find(|c| c.name == name).cloned() else {
                    let none = Outcome::Error(format!("There is no command named {name}."));
                    return vec![reply(host_server::result(&id, &none))];
                };
                Proposed::Command {
                    name,
                    before: Some(Box::new(before)),
                    after: None,
                }
            }
        };
        if change.changes_nothing() {
            let unchanged = Outcome::Text(project_tools::UNCHANGED.to_owned());
            return vec![reply(host_server::result(&id, &unchanged))];
        }
        self.state.proposals.push(ProposalCard {
            request_id: request_id.to_owned(),
            project,
            change,
            summary,
            since_ms: now_ms(),
        });
        self.proposing.insert(request_id.to_owned(), id);
        self.changed = true;
        Vec::new()
    }

    /// Runs a call on a CLAUDE.md (item 161).
    fn claude_md_call(&mut self, project: &str, call: claude_md::ClaudeMdCall) -> Asked {
        let Some((root, editors)) = &self.claude_md_at else {
            return Asked::Refused("Hive serves no CLAUDE.md editor to this session.".into());
        };
        let data = match claude_md::data_folder() {
            Ok(data) => data,
            Err(why) => return Asked::Refused(why),
        };
        let scope = claude_md::Scope {
            editors,
            project,
            root: Path::new(root),
            data: &data,
        };
        claude_md::run(&scope, call, &mut self.highlight_read)
    }

    /// `read_highlighted` or `replace_highlighted` (7b.35, sub-phase G): on the CLAUDE.md
    /// editor's highlight or the skills editor's, whichever holds one. Only one can: the Agent
    /// Instructions pane shows one editor at a time, and a closing editor tells core it holds
    /// nothing.
    fn highlighted_call(&mut self, project: &str, text: Option<String>) -> Asked {
        let held = self.claude_md_at.as_ref().and_then(|(_, editors)| {
            let editors = editors.lock();
            let state = editors.get(project)?;
            Some((state.highlight.is_some(), state.skills.highlight.is_some()))
        });
        match held {
            Some((true, _)) => self.claude_md_call(
                project,
                text.map_or(claude_md::ClaudeMdCall::ReadHighlighted, |text| {
                    claude_md::ClaudeMdCall::ReplaceHighlighted { text }
                }),
            ),
            Some((false, true)) => self.skill_call(
                project,
                text.map_or(crate::skills::SkillCall::ReadHighlighted, |text| {
                    crate::skills::SkillCall::ReplaceHighlighted { text }
                }),
            ),
            _ => Asked::Refused(
                "The user has nothing highlighted in Hive's CLAUDE.md or skills editor. Ask them \
                 to highlight the text."
                    .into(),
            ),
        }
    }

    /// Runs a call on the skills (item 176), where the CLAUDE.md tools' editors are served.
    fn skill_call(&mut self, project: &str, call: crate::skills::SkillCall) -> Asked {
        let Some((root, editors)) = &self.claude_md_at else {
            return Asked::Refused("Hive serves no skills editor to this session.".into());
        };
        let data = match claude_md::data_folder() {
            Ok(data) => data,
            Err(why) => return Asked::Refused(why),
        };
        let scope = claude_md::Scope {
            editors,
            project,
            root: Path::new(root),
            data: &data,
        };
        crate::skills::run(&scope, call, &mut self.skill_highlight_read)
    }

    fn agent_call(&mut self, project: &str, call: crate::agents::AgentCall) -> Asked {
        let Some((root, editors)) = &self.claude_md_at else {
            return Asked::Refused("Hive serves no agents editor to this session.".into());
        };
        let data = match claude_md::data_folder() {
            Ok(data) => data,
            Err(why) => return Asked::Refused(why),
        };
        let scope = claude_md::Scope {
            editors,
            project,
            root: Path::new(root),
            data: &data,
        };
        crate::agents::run(&scope, call)
    }

    /// The user's answer to an MCP server's question (7b.35): an accepted form is checked against
    /// the card first, and a refused one leaves the card for the user to put right.
    pub fn answer_elicitation(
        &mut self,
        request_id: &str,
        reply: crate::elicit::ElicitReply,
    ) -> Result<Vec<Effect>, String> {
        let card = self
            .state
            .elicitations
            .iter()
            .find(|c| c.request_id == request_id)
            .ok_or("That question is no longer asked.")?;
        let answer = match reply {
            crate::elicit::ElicitReply::Accept { values } => {
                hive_protocol::ElicitAnswer::Accept(crate::elicit::content(card, &values)?)
            }
            crate::elicit::ElicitReply::Decline => hive_protocol::ElicitAnswer::Decline,
            crate::elicit::ElicitReply::Cancel => hive_protocol::ElicitAnswer::Cancel,
        };
        self.state
            .elicitations
            .retain(|c| c.request_id != request_id);
        self.changed = true;
        Ok(vec![Effect::Send(Outbound::Answer(
            hive_protocol::Answer::elicitation(request_id, answer),
        ))])
    }

    /// Settles a session's ask to make a phase active (7b.35): accepted, the user's own act on the
    /// task list. The answer for the model, and the list after a change.
    pub fn settle_phase(
        &self,
        card: &ProposalCard,
        accept: bool,
    ) -> (Outcome, Option<crate::tasks::TaskList>) {
        let Proposed::Phase { phase, .. } = &card.change else {
            return (Outcome::Error("Not a phase's card.".into()), None);
        };
        let Some(tasks) = &self.tasks else {
            return (
                Outcome::Error("Hive serves no task list to this session.".into()),
                None,
            );
        };
        let (said, list) =
            crate::tasks::settle_active(&mut tasks.lock(), &card.project, phase, accept, now_ms());
        let outcome = match said {
            Ok(text) => Outcome::Text(text),
            Err(why) => Outcome::Error(why),
        };
        (outcome, list)
    }

    /// Settles a proposal on an agent the user answered: nothing is written (item 206).
    pub fn settle_agent(
        &self,
        card: &ProposalCard,
        answer: claude_md::Answer,
    ) -> crate::agents::Settled {
        let refused = |why: String| crate::agents::Settled {
            outcome: Outcome::Error(why.clone()),
            edit: None,
            saved: None,
            problem: Some(why),
        };
        let Some((root, editors)) = &self.claude_md_at else {
            return refused("Hive serves no agents editor to this session.".into());
        };
        let data = match claude_md::data_folder() {
            Ok(data) => data,
            Err(why) => return refused(why),
        };
        let scope = claude_md::Scope {
            editors,
            project: &card.project,
            root: Path::new(root),
            data: &data,
        };
        crate::agents::settle(&scope, &card.change, answer)
    }

    /// Settles a proposal on a skill's file the user answered: nothing is written but on Accept &
    /// Save.
    pub fn settle_skill(
        &self,
        card: &ProposalCard,
        answer: claude_md::Answer,
    ) -> crate::skills::Settled {
        let refused = |why: String| crate::skills::Settled {
            outcome: Outcome::Error(why.clone()),
            edit: None,
            saved: None,
            problem: Some(why),
        };
        let Some((root, editors)) = &self.claude_md_at else {
            return refused("Hive serves no skills editor to this session.".into());
        };
        let data = match claude_md::data_folder() {
            Ok(data) => data,
            Err(why) => return refused(why),
        };
        let scope = claude_md::Scope {
            editors,
            project: &card.project,
            root: Path::new(root),
            data: &data,
        };
        crate::skills::settle(&scope, &card.change, answer)
    }

    /// Settles a CLAUDE.md proposal the user answered: nothing is written but on Accept & Save.
    pub fn settle_claude_md(
        &self,
        card: &ProposalCard,
        answer: claude_md::Answer,
    ) -> claude_md::Settled {
        let refused = |why: String| claude_md::Settled {
            outcome: Outcome::Error(why.clone()),
            edit: None,
            saved: None,
            problem: Some(why),
        };
        let Some((root, editors)) = &self.claude_md_at else {
            return refused("Hive serves no CLAUDE.md editor to this session.".into());
        };
        let data = match claude_md::data_folder() {
            Ok(data) => data,
            Err(why) => return refused(why),
        };
        let scope = claude_md::Scope {
            editors,
            project: &card.project,
            root: Path::new(root),
            data: &data,
        };
        claude_md::settle(&scope, &card.change, answer)
    }

    /// Takes a proposal card the user answered: the JSON-RPC id its answer goes under, and the
    /// card. The owner settles it on the notes store and answers with [`Self::project_answer`].
    pub fn take_proposal(&mut self, request_id: &str) -> Result<(Value, ProposalCard), String> {
        let id = self
            .proposing
            .remove(request_id)
            .ok_or("That proposal was already answered or withdrawn.")?;
        let at = self
            .state
            .proposals
            .iter()
            .position(|c| c.request_id == request_id)
            .ok_or("That proposal was already answered or withdrawn.")?;
        self.changed = true;
        Ok((id, self.state.proposals.remove(at)))
    }

    /// The answer to a project tool's call, from what it came to.
    pub fn project_answer(request_id: &str, id: &Value, outcome: &Outcome) -> Effect {
        let result = host_server::result(id, outcome);
        Effect::Send(Outbound::Answer(Answer::mcp(request_id, result)))
    }

    /// The hosts this session's preview calls may act on (review finding 2).
    fn hosts(&self) -> Hosts {
        if self.any_host {
            Hosts::Any
        } else {
            // The session's own project folder's files are allowed from its start (7b.25 review).
            Hosts::Only(
                self.allowed_hosts
                    .iter()
                    .cloned()
                    .chain(self.own_files.clone())
                    .collect(),
            )
        }
    }

    /// Always allow turned on or off for this session, as Hive's settings hold it (review
    /// finding 2): from the owner at a start, and when the user changes it.
    pub fn set_any_host(&mut self, on: bool) {
        self.any_host = on;
    }

    fn limits(
        &mut self,
        request_id: &str,
        id: Value,
        of: Option<crate::usage_limits::LimitsOf>,
    ) -> Vec<Effect> {
        self.limits_asked.insert(request_id.to_owned(), id);
        vec![Effect::Limits {
            request_id: request_id.to_owned(),
            of,
        }]
    }

    /// What a `usage_limits` call came to; one the CLI cancelled meanwhile is answered nothing.
    pub fn limits_told(&mut self, request_id: &str, text: String) -> Vec<Effect> {
        match self.limits_asked.remove(request_id) {
            Some(id) => vec![Self::project_answer(request_id, &id, &Outcome::Text(text))],
            None => Vec::new(),
        }
    }

    /// What a preview call the shell ran came to: the call's result, to the process.
    pub fn preview_done(
        &mut self,
        request_id: &str,
        outcome: &Outcome,
    ) -> Result<Vec<Effect>, String> {
        if let Some((id, tool)) = self.leave_checks.remove(request_id) {
            if matches!(outcome, Outcome::Error(_)) {
                let answer = Answer::mcp(request_id, preview_tools::result(&id, outcome));
                return Ok(vec![Effect::Send(Outbound::Answer(answer))]);
            }
            return Ok(self.card_or_call(request_id, id, tool));
        }
        let id = self
            .previewing
            .remove(request_id)
            .ok_or("That preview call is no longer waited on.")?;
        let page_call = self.page_calls.remove(request_id);
        let outcome = match outcome {
            Outcome::Refused { address } => {
                let host = preview_tools::host(address);
                if let (Some(tool), Some(host), false) =
                    (page_call, host.clone(), preview_tools::is_closed(address))
                {
                    self.state.sites.push(SiteCard {
                        request_id: request_id.to_owned(),
                        host,
                        url: address.clone(),
                        since_ms: now_ms(),
                        on_page: true,
                    });
                    self.site_waiting.insert(request_id.to_owned(), (id, tool));
                    self.changed = true;
                    return Ok(Vec::new());
                }
                // What no card can allow: a closed site, or no host to name.
                let why = host.map_or_else(
                    || format!("The preview cannot act on the page at {address}."),
                    // From the address: a closed file is said to be closed (7b.43).
                    |host| preview_tools::closed_said(preview_tools::page_address(address), &host),
                );
                &Outcome::Error(why)
            }
            other => other,
        };
        let answer = Answer::mcp(request_id, preview_tools::result(&id, outcome));
        Ok(vec![Effect::Send(Outbound::Answer(answer))])
    }

    /// The user's word on a site card. Allowed, the host is allowed for the rest of this run;
    /// always allowed, any host but a closed site is, for the session (review finding 2). Either
    /// way the card's page opens, with every other page waiting on a host now allowed (review
    /// finding 7). Refused, the session is told so, and only that card is answered.
    pub fn answer_site(
        &mut self,
        request_id: &str,
        answer: SiteAnswer,
    ) -> Result<Vec<Effect>, String> {
        let (id, tool) = self
            .site_waiting
            .remove(request_id)
            .ok_or("That site card was already answered or withdrawn.")?;
        let card = self
            .state
            .sites
            .iter()
            .position(|c| c.request_id == request_id)
            .map(|i| self.state.sites.remove(i));
        self.changed = true;
        let on_page = card.as_ref().is_some_and(|c| c.on_page);
        let host = card.map(|c| c.host).unwrap_or_default();
        match answer {
            SiteAnswer::Deny => {
                let why = if on_page {
                    format!("The user did not allow this session on {host}.")
                } else {
                    format!("The user did not allow the preview to open {host}.")
                };
                let answer =
                    Answer::mcp(request_id, preview_tools::result(&id, &Outcome::Error(why)));
                return Ok(vec![Effect::Send(Outbound::Answer(answer))]);
            }
            SiteAnswer::Allow => {
                self.allowed_hosts.insert(host);
            }
            SiteAnswer::Always => self.any_host = true,
        }
        let hosts = self.hosts();
        let mut opened = vec![(request_id.to_owned(), id, tool)];
        let now_allowed: Vec<String> = self
            .state
            .sites
            .iter()
            .filter(|c| hosts.allows(&c.url))
            .map(|c| c.request_id.clone())
            .collect();
        self.state.sites.retain(|c| !hosts.allows(&c.url));
        for other in now_allowed {
            if let Some((id, tool)) = self.site_waiting.remove(&other) {
                opened.push((other, id, tool));
            }
        }
        Ok(opened
            .into_iter()
            .map(|(request_id, id, tool)| {
                self.previewing.insert(request_id.clone(), id);
                if tool.tool.acts_on_a_page() {
                    self.page_calls.insert(request_id.clone(), tool.clone());
                }
                Effect::Preview {
                    request_id,
                    tab: tool.tab,
                    tool: tool.tool,
                    hosts: hosts.clone(),
                }
            })
            .collect())
    }

    /// An agent tool call (item 264): an agent may make none; a start waits on the session's card
    /// unless the user allowed the session always; the rest go to the owner.
    fn agent_run(&mut self, request_id: &str, id: Value, call: AgentRunCall) -> Vec<Effect> {
        if self.is_agent {
            let none = Outcome::Error("An agent cannot start or drive agents of its own.".into());
            return vec![Self::project_answer(request_id, &id, &none)];
        }
        if call.starts() && !self.any_agent {
            if let AgentRunCall::Start {
                model, task, mode, ..
            } = &call
            {
                self.state.agent_cards.push(AgentCard {
                    request_id: request_id.to_owned(),
                    model: model.clone(),
                    mode: *mode,
                    task: agent_runs::cut(task, agent_runs::TASK_PREVIEW_CHARS),
                });
            }
            self.agent_waiting.insert(request_id.to_owned(), (id, call));
            self.changed = true;
            return Vec::new();
        }
        self.agent_calls.insert(id.to_string());
        vec![Effect::Run {
            request_id: request_id.to_owned(),
            id,
            call,
        }]
    }

    /// The user's word on an agent card (item 264): Deny refuses that start; Allow lets it go;
    /// Always allow lets it and every start waiting or to come in this session go.
    pub fn answer_agent(
        &mut self,
        request_id: &str,
        answer: SiteAnswer,
    ) -> Result<Vec<Effect>, String> {
        let (id, call) = self
            .agent_waiting
            .remove(request_id)
            .ok_or("No agent card waits under that id: the call may have ended.")?;
        self.state
            .agent_cards
            .retain(|c| c.request_id != request_id);
        self.changed = true;
        let mut run = |request_id: String, id: Value, call: AgentRunCall| {
            self.agent_calls.insert(id.to_string());
            Effect::Run {
                request_id,
                id,
                call,
            }
        };
        match answer {
            SiteAnswer::Deny => {
                let why =
                    Outcome::Error("The user did not allow this session to start an agent.".into());
                Ok(vec![Self::project_answer(request_id, &id, &why)])
            }
            SiteAnswer::Allow => Ok(vec![run(request_id.to_owned(), id, call)]),
            SiteAnswer::Always => {
                self.any_agent = true;
                let mut out = vec![run(request_id.to_owned(), id, call)];
                for (other, (id, call)) in std::mem::take(&mut self.agent_waiting) {
                    out.push(run(other, id, call));
                }
                self.state.agent_cards.clear();
                Ok(out)
            }
        }
    }

    /// What a request asks the user, when it is AskUserQuestion's (or carries questions and
    /// needs the user): its questions, or none when they cannot be read, and then the request
    /// shows as a permission card with a notice. Another tool that needs the user (a plan to
    /// approve) asks no questions and is a permission card (review RV4).
    fn questions(&mut self, permission: &PermissionRequest) -> Vec<Question> {
        let field = permission.input.get("questions");
        let asks = permission.tool_name == "AskUserQuestion"
            || (permission.requires_user_interaction && field.is_some());
        if !asks {
            return Vec::new();
        }
        let read = field.cloned().map(|mut questions| {
            drop_odd_texts(&mut questions);
            serde_json::from_value::<Vec<Question>>(questions)
        });
        match read {
            Some(Ok(questions)) if !questions.is_empty() => questions,
            _ => {
                self.state.notice = Some(format!(
                    "Hive could not read the questions {} asks; it shows the request as a \
                     permission.",
                    permission.tool_name
                ));
                Vec::new()
            }
        }
    }

    fn system(&mut self, system: System, now: Instant) {
        match system {
            System::Init(init) => {
                self.state.turn = Turn::Working { since_ms: now_ms() };
                // A turn Hive did not send (the other device's, a task's wake) outdates it too.
                self.state.suggestion = None;
                if init.model.is_some() {
                    self.state.model = init.model;
                }
                if init.permission_mode.is_some() {
                    self.state.mode = init.permission_mode;
                }
                self.state.overlay = None;
                self.last_used = now;
            }
            System::Status(status) => {
                let Some(mode) = status.permission_mode else {
                    return;
                };
                self.state.mode = Some(mode);
            }
            System::TaskStarted(task) => self.task_started(task),
            System::TaskUpdated(TaskUpdated { task_id, patch }) => {
                let Some(state) = patch.status.as_deref().map(job_state) else {
                    return;
                };
                self.set_job(&task_id, state);
            }
            System::TaskNotification(TaskNotification {
                task_id, status, ..
            }) => {
                self.set_job(&task_id, job_state(status.as_deref().unwrap_or("")));
                self.state.foreground.retain(|f| f.task_id != task_id);
                self.follow(now);
            }
            System::BridgeState(bridge) if ENDS_REMOTE.contains(&bridge.state.as_str()) => {
                // Remote Control is over: the process need not be kept for it (review RV2). A user
                // who turned it off, or was told it failed or ended, hears no more of it.
                self.state.remote = None;
                if !std::mem::replace(&mut self.remote_off, true) {
                    let why = bridge
                        .detail
                        .filter(|d| !d.is_empty())
                        .unwrap_or(bridge.state);
                    self.state.notice = Some(format!("Remote Control stopped: {why}"));
                }
            }
            System::BridgeState(_) if self.remote_off && self.state.remote.is_none() => return,
            System::BridgeState(bridge) => {
                // The CLI's word for where the connection stands; it may come before the reply to
                // Hive's request does (p35). Lost, it says why, and the link stays for when it
                // connects again (re-review RR1).
                let remote = self.state.remote.get_or_insert_with(|| Remote {
                    state: String::new(),
                    url: None,
                    detail: None,
                });
                remote.detail = bridge.detail.filter(|d| !d.is_empty());
                if bridge.state == "failed" {
                    let why = remote
                        .detail
                        .clone()
                        .unwrap_or_else(|| bridge.state.clone());
                    let said = format!("Remote Control lost its connection: {why}");
                    self.state.notice = Some(said.clone());
                    self.remote_lost_notice = Some(said);
                    self.last_used = now;
                } else if matches!(bridge.state.as_str(), "ready" | "connected")
                    && let Some(said) = self.remote_lost_notice.take()
                    && self.state.notice.as_ref() == Some(&said)
                {
                    // Back, so the word of its loss goes; a notice that has come since is another's.
                    self.state.notice = None;
                }
                remote.state = bridge.state;
            }
            System::BackgroundTasksChanged(_)
            | System::ThinkingTokens(_)
            | System::TaskProgress(_)
            | System::PostTurnSummary(_)
            | System::TaskSummary(_) => return,
            // The tokens before and after, which `compact_agent`'s answer gives (7b.31).
            System::CompactBoundary(boundary) => {
                // Hive's own compaction (7b.47, t721): its row, by the line's uuid, is tagged.
                if let Some(uuid) = boundary.uuid.as_deref()
                    && let Some(minutes) = self.auto_pending.take()
                {
                    let row = format!("compaction:{uuid}");
                    self.state.auto_compacted.insert(row.clone(), minutes);
                    self.auto_named.push((row, minutes));
                    self.changed = true;
                }
                self.compacted = Some(
                    boundary
                        .compact_metadata
                        .map_or((None, None), |m| (m.pre_tokens, m.post_tokens)),
                );
                return;
            }
        }
        self.changed = true;
    }

    fn task_started(&mut self, task: TaskStarted) {
        // A foreground shell past a few seconds also reports a task, whose id names the file its
        // output grows in (item 156, seen on 2.1.316, 2026-11-02). It is no side job: only
        // background shells and subagents are (the render model's rule). A subagent's own is left
        // out, as its side jobs are below.
        if task.task_type.as_deref() == Some("local_bash")
            && task.is_backgrounded == Some(false)
            && task.owned_by_subagent != Some(true)
            && let Some(tool_use_id) = task.tool_use_id.clone()
            && !self
                .state
                .foreground
                .iter()
                .any(|f| f.task_id == task.task_id)
        {
            self.state.foreground.push(ForegroundShell {
                tool_use_id,
                task_id: task.task_id,
            });
            return;
        }
        let kind = match task.task_type.as_deref() {
            Some("local_agent") => "agent",
            Some("local_bash") if task.is_backgrounded == Some(true) => "shell",
            _ => return,
        };
        if kind == "agent" && task.is_backgrounded == Some(true) {
            self.background.insert(task.task_id.clone());
        }
        // A task a subagent started is the subagent's side job, not the session's; 2.1.305 marks
        // them, and the session's transcript does not hold them either.
        if task.owned_by_subagent == Some(true) {
            return;
        }
        // A known task started again is a subagent a SendMessage resumed (probe p48, 2.1.318: the
        // same task id, the SendMessage call's id). It stays the job of the call that launched
        // it, which the history's row names, and runs again (item 245).
        if let Some(job) = self
            .state
            .jobs
            .iter_mut()
            .find(|j| j.task_id == task.task_id)
        {
            job.started_ms = now_ms();
            self.set_job(&task.task_id, "started");
            return;
        }
        self.state.jobs.push(LiveJob {
            task_id: task.task_id,
            tool_use_id: task.tool_use_id,
            kind: kind.to_owned(),
            description: task.description,
            state: "started".to_owned(),
            started_ms: now_ms(),
            ended_ms: None,
            prompt: None,
        });
    }

    fn set_job(&mut self, task_id: &str, state: &str) {
        let ended = (state != "started").then(now_ms);
        if let Some(job) = self.state.jobs.iter_mut().find(|j| j.task_id == task_id) {
            job.state = state.to_owned();
            // Running again (a resumed agent) means no end yet (review RV7).
            job.ended_ms = if state == "started" {
                None
            } else {
                job.ended_ms.or(ended)
            };
        }
        if state == "started" {
            return;
        }
        // The agent has ended, so the CLI waits on none of its requests (review R4).
        let gone: Vec<String> = self
            .state
            .cards
            .iter()
            .filter(|card| card.agent_id.as_deref() == Some(task_id))
            .map(|card| card.request_id.clone())
            .collect();
        for id in &gone {
            self.waiting.remove(id);
        }
        self.state
            .cards
            .retain(|card| !gone.contains(&card.request_id));
    }

    /// The reply being written; returns the text to stream to the UI.
    fn stream(&mut self, event: StreamEvent) -> Option<TextDelta> {
        let session = self.state.session.clone();
        match event {
            StreamEvent::MessageStart { id } => {
                self.state.overlay = Some(Overlay {
                    message_id: id,
                    blocks: Vec::new(),
                });
                None
            }
            StreamEvent::ContentBlockStart { index, block } => {
                let (kind, tool, text) = match block {
                    ContentBlock::Text(t) => ("text", None, t.text),
                    ContentBlock::Thinking(t) => ("thinking", None, t.thinking),
                    ContentBlock::ToolUse(t) => ("tool", Some(t.name), String::new()),
                    _ => return None,
                };
                let overlay = self.state.overlay.get_or_insert(Overlay {
                    message_id: None,
                    blocks: Vec::new(),
                });
                overlay.blocks.retain(|b| b.index != index);
                overlay.blocks.push(OverlayBlock {
                    index,
                    kind: kind.to_owned(),
                    text: text.clone(),
                    tool: tool.clone(),
                });
                self.state.text_seq += 1;
                Some(TextDelta {
                    session,
                    message_id: overlay.message_id.clone(),
                    index,
                    kind: kind.to_owned(),
                    tool,
                    text,
                    seq: self.state.text_seq,
                })
            }
            StreamEvent::ContentBlockDelta { index, delta } => {
                let text = match delta {
                    hive_protocol::event::Delta::Text(t)
                    | hive_protocol::event::Delta::Thinking(t) => t,
                    _ => return None,
                };
                let overlay = self.state.overlay.as_mut()?;
                let block = overlay.blocks.iter_mut().find(|b| b.index == index)?;
                block.text.push_str(&text);
                self.state.text_seq += 1;
                Some(TextDelta {
                    session,
                    message_id: overlay.message_id.clone(),
                    index,
                    kind: block.kind.clone(),
                    tool: block.tool.clone(),
                    text,
                    seq: self.state.text_seq,
                })
            }
            _ => None,
        }
    }

    /// One of Hive's requests is done with, answered or timed out: a read of the effort level
    /// waiting on it goes again.
    fn settled(&mut self, request: &Request) {
        match request {
            Request::GetSettings => {
                self.reading_effort = false;
                // What it was asked for goes with it, answered or not. One that timed out has no
                // way to send the read waiting on it, and leaves that to the next turn's end.
                self.reading_typed_model = false;
                self.read_again = false;
            }
            Request::GetContextUsage => self.reading_context = false,
            _ => {}
        }
    }

    /// Fails Hive's requests that got no answer in `timeout`, in the order asked, and lets go of
    /// sent prompts whose turn ended a while ago. A Remote Control request is only said to have no
    /// answer: it is waited on until the process ends (item 90).
    pub fn tick(&mut self, now: Instant, timeout: Duration) {
        let mut late: Vec<String> = self
            .asked
            .iter()
            .filter(|(_, at)| now.saturating_duration_since(**at) >= timeout)
            .map(|(id, _)| id.clone())
            .collect();
        // In the order asked: the notice left is the newest's.
        late.sort_by_key(|id| Requests::order(id));
        for id in late {
            self.asked.remove(&id);
            // A late answer to Remote Control still says where it stands, and brings the link
            // (item 90): the request is waited on until the process ends. Any other is forgotten.
            let request = match self.requests.get(&id) {
                Some(request @ Request::RemoteControl { .. }) => Some(request.clone()),
                _ => self.requests.forget(&id),
            };
            if let Some(request) = request {
                // Timed out, it no longer holds what waited on it (review RV1).
                self.settled(&request);
                self.remote_unanswered(&request);
                let why = format!(
                    "The CLI did not answer Hive's {} request within {} s.",
                    request.subtype(),
                    timeout.as_secs()
                );
                self.context_failed(&request, &why);
                if matches!(request, Request::RemoteControl { .. }) {
                    self.remote_unanswered_notice = Some((Requests::order(&id), why.clone()));
                }
                self.state.notice = Some(why);
                self.changed = true;
            }
        }
        let before = self.state.sent.len();
        let until = &self.sent_until;
        self.state
            .sent
            .retain(|s| until.get(&s.uuid).is_none_or(|&t| t > now));
        if self.state.sent.len() != before {
            self.sent_until
                .retain(|uuid, _| self.state.sent.iter().any(|s| &s.uuid == uuid));
            self.changed = true;
        }
    }

    /// The process ended: `exit` says how, or is `None` when Hive ended it (the pool, or Stop).
    pub fn exited(&mut self, exit: Option<&Exit>, now: Instant) {
        self.state.process = Process::Asleep;
        self.state.turn = Turn::Idle;
        self.state.cards.clear();
        self.state.overlay = None;
        self.state.suggestion = None;
        // A compaction of Hive's that the process never named is no compaction (7b.47, t721).
        self.auto_pending = None;
        self.auto_kept = None;
        self.waiting.clear();
        // The preview calls, site cards and proposals were the process's; the hosts allowed were
        // for its run.
        self.state.sites.clear();
        self.state.agent_cards.clear();
        self.agent_waiting.clear();
        self.agent_calls.clear();
        self.previewing.clear();
        self.limits_asked.clear();
        self.page_calls.clear();
        self.leave_checks.clear();
        self.site_waiting.clear();
        self.allowed_hosts.clear();
        self.state.proposals.clear();
        self.proposing.clear();
        self.state.elicitations.clear();
        self.background.clear();
        self.requests.drain();
        self.asked.clear();
        // The next process starts at the level it is given, or one unknown until read.
        self.state.effort = None;
        self.reading_effort = false;
        self.reading_context = false;
        self.effort_typed = 0;
        self.model_typed = 0;
        self.results_owed = 0;
        self.may_join.clear();
        self.read_again = false;
        self.reading_typed_model = false;
        self.state.typed_model = None;
        // Remote Control ran in the process: its remote session ended with it.
        self.state.remote = None;
        self.remote_off = false;
        self.remote_unanswered_notice = None;
        self.remote_lost_notice = None;
        // Its side jobs ran in its process tree, which is gone now (review R3).
        self.state.foreground.clear();
        for job in &mut self.state.jobs {
            if job.state == "started" {
                job.state = "stopped".to_owned();
                job.ended_ms = Some(now_ms());
            }
        }
        if let Some(exit) = exit {
            let last = exit
                .stderr_tail
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .map(|l| format!(": {}", l.trim()))
                .unwrap_or_default();
            let code = exit
                .code
                .map(|c| format!(" (exit code {c})"))
                .unwrap_or_default();
            self.state.notice = Some(format!("The claude process ended{code}{last}"));
        }
        for sent in &self.state.sent {
            self.sent_until
                .entry(sent.uuid.clone())
                .or_insert(now + SENT_KEPT);
        }
        self.follow(now);
        self.changed = true;
    }
}

/// The side-job state a task status names.
fn job_state(status: &str) -> &'static str {
    match status {
        "completed" => "done",
        "failed" => "failed",
        "running" | "pending" | "" => "started",
        _ => "stopped",
    }
}

/// Takes out a question's `header` and an option's `description` or `preview` when it is not
/// text, so the rest of the card still reads; the CLI's own request is answered unchanged.
fn drop_odd_texts(questions: &mut Value) {
    fn drop_unless_text(item: &mut Value, key: &str) {
        if let Some(fields) = item.as_object_mut()
            && fields.get(key).is_some_and(|v| !v.is_string())
        {
            fields.remove(key);
        }
    }
    for question in questions.as_array_mut().into_iter().flatten() {
        // An `id` is Codex's, set by core: whatever Claude's input carries under that name, a
        // number included, is no part of the card (7b.42 review finding 3).
        if let Some(fields) = question.as_object_mut() {
            fields.remove("id");
        }
        drop_unless_text(question, "header");
        let options = question.get_mut("options").and_then(Value::as_array_mut);
        for option in options.into_iter().flatten() {
            drop_unless_text(option, "description");
            drop_unless_text(option, "preview");
        }
    }
}

/// The answer a question card's answers make: each must be to one of its questions, and say
/// something. An answer that is one option of a single-choice question tells the CLI the preview
/// that option showed, if it had one, as the CLI's own picker does (p33). A note goes beside its
/// question's answer (p29, item 239); a blank one is no note, and one on a question not answered
/// is refused, since the CLI takes a note only beside an answer.
fn answer_questions(
    permission: &PermissionRequest,
    questions: &[Question],
    answers: &BTreeMap<String, String>,
    notes: &BTreeMap<String, String>,
) -> Result<PermissionAnswer, String> {
    if answers.is_empty() {
        return Err("No question was answered.".into());
    }
    let unanswered = notes
        .iter()
        .find(|(q, n)| !n.trim().is_empty() && !answers.contains_key(*q));
    if let Some((question, _)) = unanswered {
        return Err(format!(
            "The note on \"{question}\" has no answer beside it."
        ));
    }
    let mut annotations = BTreeMap::new();
    for (question, answer) in answers {
        let Some(asked) = questions.iter().find(|q| &q.question == question) else {
            return Err(format!("\"{question}\" is not one of the questions asked."));
        };
        if answer.trim().is_empty() {
            return Err(format!("The answer to \"{question}\" is empty."));
        }
        let shown = asked
            .options
            .iter()
            .find(|o| !asked.multi_select && &o.label == answer)
            .and_then(|o| o.preview.clone());
        let note = notes
            .get(question)
            .filter(|n| !n.trim().is_empty())
            .cloned();
        if shown.is_some() || note.is_some() {
            let annotation = Annotation {
                notes: note,
                preview: shown,
            };
            annotations.insert(question.clone(), annotation);
        }
    }
    PermissionAnswer::answers(permission, answers, &annotations)
        .ok_or_else(|| "The question's request carries no input to answer.".into())
}

/// The rule an `addRules` suggestion saves, as the CLI writes rules: `Tool(content)`, or `Tool`.
fn rule_of(suggestions: &[Value]) -> Option<String> {
    let rule = suggestions
        .iter()
        .find(|s| s["type"] == "addRules")?
        .get("rules")?
        .as_array()?
        .first()?;
    let tool = rule["toolName"].as_str()?;
    Some(match rule["ruleContent"].as_str() {
        Some(content) if !content.is_empty() => format!("{tool}({content})"),
        _ => tool.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_saved_rule_reads_as_the_cli_writes_it() {
        let suggestions = [
            json!({"type": "addDirectories", "directories": ["E:/x"]}),
            json!({"type": "addRules", "behavior": "allow", "destination": "localSettings",
                   "rules": [{"toolName": "Bash", "ruleContent": "git commit:*"}]}),
        ];
        assert_eq!(rule_of(&suggestions).as_deref(), Some("Bash(git commit:*)"));
        let bare = [json!({"type": "addRules", "rules": [{"toolName": "WebFetch"}]})];
        assert_eq!(rule_of(&bare).as_deref(), Some("WebFetch"));
        assert_eq!(rule_of(&[json!({"type": "setMode"})]), None);
    }

    /// Item 245, on probe p48's stream (2.1.318): a SendMessage resumes an ended background
    /// agent, and the CLI starts its task again under the same id, naming the SendMessage call.
    #[test]
    fn a_resumed_agents_task_runs_again_under_its_first_call() {
        let stream = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/cli-2.1.318/stream/p48-agent-resume.jsonl"),
        )
        .unwrap();
        let start = Instant::now();
        let mut s = LiveSession::new("s", start);
        let mut starts = 0;
        let mut mid = None;
        let mut first_end = None;
        for line in stream.lines() {
            let rec: serde_json::Value = serde_json::from_str(line).unwrap();
            if rec["dir"] != "out" {
                continue;
            }
            let msg = &rec["msg"];
            if msg["subtype"] == "task_started" && starts == 1 {
                first_end = s.state.jobs[0].ended_ms;
                // The resume comes later than the first run's end, on any clock.
                std::thread::sleep(Duration::from_millis(5));
            }
            s.on_event(hive_protocol::parse(&msg.to_string()), start);
            if msg["subtype"] == "task_started" {
                starts += 1;
                if starts == 2 {
                    mid = Some(s.state.jobs.clone());
                }
            }
        }
        let mid = mid.expect("the recording holds a second task_started");
        assert_eq!(mid.len(), 1, "{mid:?}");
        assert_eq!(
            (mid[0].state.as_str(), mid[0].ended_ms),
            ("started", None),
            "{mid:?}"
        );
        assert!(
            mid[0].started_ms > first_end.unwrap(),
            "the run's start is the resume's: {mid:?}"
        );
        // Still the Agent call's job, which the history's row names.
        assert_eq!(
            mid[0].tool_use_id.as_deref(),
            Some("toolu_01VL6VpiPph1p1SeuUHVoMrB")
        );
        let end = &s.state.jobs;
        assert_eq!(end.len(), 1, "{end:?}");
        assert_eq!(end[0].state, "done");
        assert!(end[0].ended_ms.is_some());
    }

    #[test]
    fn task_statuses_map_to_side_job_states() {
        assert_eq!(job_state("completed"), "done");
        assert_eq!(job_state("failed"), "failed");
        assert_eq!(job_state("killed"), "stopped");
        assert_eq!(job_state("stopped"), "stopped");
        assert_eq!(job_state("running"), "started");
    }

    #[test]
    fn a_late_request_fails_with_a_notice_and_its_reply_is_then_ignored() {
        let start = Instant::now();
        let mut s = LiveSession::new("s", start);
        let before = now_ms();
        let effects = s.spawned(7, false, start);
        // When it came up, which tells the side jobs an earlier process left (7b.50).
        assert!(
            matches!(s.state.process, Process::Live { pid: 7, since_ms } if since_ms >= before && since_ms <= now_ms())
        );
        let Effect::Send(Outbound::Request { request_id, .. }) = &effects[0] else {
            panic!("{effects:?}")
        };
        let request_id = request_id.clone();
        s.tick(start + Duration::from_secs(29), Duration::from_secs(30));
        assert_eq!(s.state.notice, None);
        s.tick(start + Duration::from_secs(30), Duration::from_secs(30));
        let notice = s.state.notice.clone().unwrap();
        assert!(
            notice.contains("initialize") && notice.contains("30 s"),
            "{notice}"
        );
        // The answer that comes after is not matched to anything.
        let late = hive_protocol::parse(
            &json!({"type": "control_response", "response": {"subtype": "success",
                "request_id": request_id, "response": {"models": []}}})
            .to_string(),
        );
        s.on_event(late, start + Duration::from_secs(31));
        assert_eq!(s.state.info, None);
    }

    #[test]
    fn sent_prompts_go_a_while_after_their_turn_ends() {
        let start = Instant::now();
        let mut s = LiveSession::new("s", start);
        let mut input = hive_protocol::UserInput::text("hi");
        input.uuid = Some("u1".into());
        s.prompt(input, start);
        assert_eq!(s.state.sent.len(), 1);
        s.tick(start + Duration::from_secs(60), Duration::from_secs(30));
        assert_eq!(s.state.sent.len(), 1, "kept while its turn has not ended");
        let result = hive_protocol::parse(r#"{"type":"result","subtype":"success"}"#);
        let ended = start + Duration::from_secs(61);
        s.on_event(result, ended);
        s.tick(ended + Duration::from_secs(9), Duration::from_secs(30));
        assert_eq!(s.state.sent.len(), 1);
        s.tick(ended + SENT_KEPT, Duration::from_secs(30));
        assert!(s.state.sent.is_empty());
    }

    /// The 7b.25 review (decided with the user 2026-11-11): a session's preview tools open files
    /// in its own project folder from its start, and no other's until the user allows that folder.
    #[test]
    fn a_session_opens_files_in_its_own_folder_only() {
        let mut s = LiveSession::new("s", Instant::now());
        assert!(!s.hosts().allows("file:///E:/dev/cinder/docs/a.html"));
        s.own_files = Some(crate::preview_tools::files_host(std::path::Path::new(
            "E:/dev/cinder",
        )));
        assert!(s.hosts().allows("file:///E:/dev/cinder/docs/a.html"));
        assert!(!s.hosts().allows("file:///E:/dev/other/a.html"));
        s.set_any_host(true);
        assert!(s.hosts().allows("file:///E:/dev/other/a.html"));
    }

    /// Item 256 (p49): a waiting message the CLI withdrew leaves the waiting rows and owes no
    /// result, so a typed /effort or /model sent after it is read at its own turn's end; one the
    /// turn had already taken in stays, owing its result.
    #[test]
    fn a_withdrawn_message_leaves_and_owes_no_result_one_taken_in_stays() {
        for (cancelled, owed, waiting) in [(true, 1, 0), (false, 2, 1)] {
            let start = Instant::now();
            let mut s = LiveSession::new("s", start);
            let mut first = hive_protocol::UserInput::text("first");
            first.uuid = Some("u1".into());
            s.prompt(first, start);
            s.on_event(
                hive_protocol::parse(r#"{"type":"system","subtype":"init"}"#),
                start,
            );
            let mut second = hive_protocol::UserInput::text("second");
            second.uuid = Some("u2".into());
            s.prompt(second, start);
            assert_eq!(s.results_owed, 2);
            let effects = s.cancel_queued("u2", start).unwrap();
            let [Effect::Send(Outbound::Request { request_id, .. })] = effects.as_slice() else {
                panic!("{effects:?}")
            };
            let reply = json!({"type": "control_response", "response": {"subtype": "success",
                "request_id": request_id, "response": {"cancelled": cancelled}}});
            let effects = s.on_event(hive_protocol::parse(&reply.to_string()), start);
            assert_eq!(
                effects,
                [Effect::Withdrawn {
                    message: "u2".into(),
                    cancelled: Ok(cancelled)
                }],
                "{cancelled}"
            );
            assert_eq!(s.results_owed, owed, "{cancelled}");
            assert_eq!(
                s.state.sent.iter().filter(|m| m.uuid == "u2").count(),
                waiting,
                "{cancelled}"
            );
        }
        // A message not waiting is not withdrawn.
        let mut s = LiveSession::new("s", Instant::now());
        assert!(s.cancel_queued("nothing", Instant::now()).is_err());
        // 7b.25 review finding 4: a reply of another shape still answers, with why, so Edit and
        // Cancel do not wait out the request's timeout.
        let start = Instant::now();
        let mut s = LiveSession::new("s", start);
        let mut waiting = hive_protocol::UserInput::text("second");
        waiting.uuid = Some("u2".into());
        s.prompt(waiting, start);
        let effects = s.cancel_queued("u2", start).unwrap();
        let [Effect::Send(Outbound::Request { request_id, .. })] = effects.as_slice() else {
            panic!("{effects:?}")
        };
        let reply = json!({"type": "control_response", "response": {"subtype": "success",
            "request_id": request_id, "response": {"withdrawn": true}}});
        let effects = s.on_event(hive_protocol::parse(&reply.to_string()), start);
        assert!(
            matches!(effects.as_slice(), [Effect::Withdrawn { message, cancelled: Err(_) }] if message == "u2"),
            "{effects:?}"
        );
    }
}
