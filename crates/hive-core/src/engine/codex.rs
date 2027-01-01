//! A Codex session in the engine (7b.28): one `codex app-server` process holding one thread,
//! moved by its JSON-RPC lines and the user's commands. Like [`super::session::LiveSession`] it
//! does no I/O: each method returns what to send, and changes the session's [`LiveState`], which
//! the owner publishes as a Claude session's.
//!
//! The process starts with `initialize` and `initialized`, then `thread/resume`, or for a new
//! session `thread/start` once its first message waits (7b.29: a draft's process may be warm
//! before then, and a thread with no message is none to keep). Codex names a new thread's id,
//! which the owner keys the session by from then on, the draft's tab renamed to it. Each turn
//! runs on the session's [`TurnSettings`] as they are when it starts: a model, an effort and one
//! of Codex's presets, which the composer's pickers change between turns. A message sent before
//! the thread is ready, or while a turn runs, waits and goes as `turn/start` once it may. Stop is `turn/interrupt`, which Codex
//! refuses before `turn/started` (seen 2026-11-11), so a Stop pressed earlier is held until then.
//!
//! The chat's rows come from the rollout file, as a Claude session's come from its transcript:
//! each item completed and each turn's end asks the owner to read the file's growth. What
//! streams meanwhile is the reply being written, as overlay text under the item's id. Each of
//! Codex's requests to the user is a card: a command (Allow, Always allow for this session,
//! Deny), a file change, a permission, a question; any other request is refused, so a turn never
//! waits on a request no one sees.
//!
//! Hive's own tools (7b.30, probe c13) are named on `thread/start` as `dynamicTools`, one
//! namespace per tool server, and Codex keeps them with the thread. A call (`item/tool/call`) is
//! read as the server's `tools/call` and runs as a Claude session's does, cards and all; the
//! owner turns its answer into Codex's ([`CodexSession::tool_answer`]). A call Codex drops
//! (`serverRequest/resolved` before Hive answered, or the turn's end) is withdrawn as a Claude
//! session's cancelled one is.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use hive_protocol::codex::{
    CommandApproval, FileChange, Message, Notification, Outbound, Preset, ServerRequest,
    ThreadItem, TurnSettings,
};
use hive_protocol::control::{Answer, AnswerBody};
use serde_json::{Value, json};

use super::session::{LiveSession, now_ms};
use super::{
    Choice, Decision, PermissionCard, Process, Question, QuestionOption, SentPrompt, TextDelta,
    Turn,
};
use crate::render::PREVIEW_BYTES;

/// What "Always allow" on a Codex card does: Codex's own `acceptForSession`.
pub(super) const FOR_THIS_SESSION: &str = "for this session";

/// How the process takes its thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Begin {
    /// A new thread, in this folder.
    Start,
    /// The thread with this id.
    Resume(String),
}

/// What the owner should do after a change.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum CodexEffect {
    Send(Outbound),
    Text(TextDelta),
    /// The thread is ready: a new one's id, which the owner keys the session by.
    Thread(String),
    /// The process could not take its thread: why. The owner ends it.
    Failed(String),
    /// The rollout grew: the owner has its growth read.
    Grew,
    /// Codex reported the ChatGPT plan's limits (7b.30): the owner tells the shell.
    Usage(super::CodexUsage),
    /// A message for Hive's tool server `server` (7b.30): the owner hands it to the session's
    /// [`LiveSession::host_message`] under `request_id`.
    Tool {
        server: String,
        request_id: String,
        message: Value,
    },
    /// The process read Codex's models and its sandbox's readiness (7b.31): the owner refreshes
    /// the picker's list with them.
    Models(super::CodexModels),
    /// Codex said its sandbox is set up, so the thread about to start runs sandboxed with nothing
    /// asked (7b.50): the owner shows the session on that preset.
    Sandboxed,
    /// A message slipped into the running turn (`turn/steer`, c22): a wait on it takes that
    /// turn's reply, as a Claude message that joined one does. `ended`: answered after that turn
    /// ended, when the message behind it may already run as the next (7b.48 re-review finding 1).
    Joined {
        uuid: String,
        ended: bool,
    },
}

/// The most pages of `model/list` a refresh reads; a server that keeps naming another is cut
/// there.
const MODEL_PAGES: usize = 10;

/// How long a new thread waits for `windowsSandbox/readiness` before it starts on the preset that
/// asks (7b.50). c14 had the answer within a second of `initialize`.
const SANDBOX_WAIT: Duration = Duration::from_secs(10);

/// A new thread held back until Codex says whether its sandbox is set up (7b.50).
struct Hold {
    since: Instant,
    /// Whether an answer of "ready" makes it run sandboxed; not once the user picked a preset.
    sandboxed: bool,
}

/// A refresh of the picker's Codex list under way (7b.31, probe c14): what `model/list` and
/// `windowsSandbox/readiness` have answered so far.
#[derive(Default)]
struct Refresh {
    read: Option<hive_protocol::driver::CodexModels>,
    pages: usize,
    /// `model/list` has answered its last page, or failed (`read` then `None`).
    listed: bool,
    /// Readiness has answered: its status, or `None` when Codex gave none.
    ready: Option<Option<String>>,
}

/// A call on Hive's tools waiting for its answer (7b.30).
struct ToolCall {
    server: String,
    /// The JSON-RPC id of Codex's `item/tool/call`, which the answer goes under.
    id: Value,
}

enum Pending {
    Initialize,
    Thread,
    Turn,
    Interrupt,
    /// A page of `model/list`, for the picker (7b.31).
    Models,
    /// `windowsSandbox/readiness`, for the picker (7b.31).
    Readiness,
    /// `thread/compact/start`, Hive's own compaction (7b.47, t721).
    Compact,
    /// `turn/steer` (c22): a message slipped into the running turn, given back to the front of
    /// the queue if Codex refuses it.
    Steer {
        uuid: String,
        text: String,
    },
}

/// A card waiting on the user, by its request id.
struct Asked {
    /// The JSON-RPC id the answer goes under.
    id: Value,
    kind: AskedKind,
    since: Instant,
}

enum AskedKind {
    Command,
    FileChange,
    Permissions(Value),
    /// Codex's own approval asked as an MCP question (`_meta.codex_approval_kind`, c19 on 0.169.0:
    /// `mcp_tool_call` before an MCP tool runs in a turn), its form empty: accepted or declined.
    Approval,
    /// The questions' ids, which key the user's answers (7b.42: their text did, and two questions
    /// of the same words lost an answer).
    Question(Vec<String>),
}

pub(super) struct CodexSession {
    begin: Begin,
    cwd: String,
    /// What the next turn runs on (7b.29).
    settings: TurnSettings,
    thread: Option<String>,
    /// `initialize` was answered: a new thread may be asked for once a message waits.
    initialized: bool,
    ready: bool,
    /// A thread this process started that has run no turn yet: it has no rollout, so it lives
    /// only here (7b.28 re-review RR1: a resumed thread is not one, whatever its turn count).
    fresh: bool,
    next_id: u64,
    pending: HashMap<u64, Pending>,
    /// Messages waiting for the thread, or for the turn that runs: (uuid, text).
    queued: Vec<(String, String)>,
    /// The turn that runs, once `turn/started` named it.
    turn: Option<String>,
    /// Stop was pressed before the turn started.
    stop_held: bool,
    /// A turn that refused a steer: the messages after wait for the next turn.
    unsteerable: Option<String>,
    /// The notice of an error Codex is retrying: it goes once the turn goes on.
    retrying: Option<String>,
    /// The settings the running turn started on: a message after a change waits for the next
    /// turn, which takes the change (7b.48 review finding 1). Hive's own compaction's turn has
    /// none, so it takes no steer though Codex answers its request before it starts (c21; review
    /// finding 2).
    running: Option<TurnSettings>,
    /// The steers Codex took this turn: one whose item never came names no later message's
    /// (7b.48 review finding 4).
    taken: Vec<String>,
    /// The sent messages whose item Codex has not named yet, oldest first.
    unnamed: Vec<String>,
    /// File changes started this turn, by item id: their approval names only the item.
    changes: HashMap<String, Vec<FileChange>>,
    asked: HashMap<String, Asked>,
    /// An MCP server's questions on the elicitation card (7b.36, c19): the JSON-RPC id each
    /// answer goes under, and the turn that asked it (none outside a turn), by its card's request
    /// id.
    elicits: HashMap<String, (Value, Option<String>)>,
    cards_made: u64,
    seq: u64,
    /// Hive's tools, as `thread/start` names them (7b.30); none for an agent.
    tools: Vec<Value>,
    /// Calls on them waiting for an answer, by the request id the session knows them by.
    tool_calls: HashMap<String, ToolCall>,
    /// The request ids of withdrawals: their answers are the server's word, for no one.
    withdrawals: HashSet<String>,
    /// The turn's answer so far: its newest agent message that is not commentary (7b.30), the
    /// session's last reply once the turn ends, which an agent's caller reads.
    reply: Option<String>,
    /// Asks Codex's models and readiness once initialized (7b.31; `EngineConfig::codex_refresh`).
    refresh: bool,
    refreshing: Option<Refresh>,
    /// Set while the new thread waits for the sandbox's readiness (7b.50).
    hold: Option<Hold>,
}

impl CodexSession {
    pub(super) fn new(begin: Begin, cwd: &str, settings: TurnSettings) -> Self {
        Self {
            settings,
            initialized: false,
            thread: match &begin {
                Begin::Resume(id) => Some(id.clone()),
                Begin::Start => None,
            },
            begin,
            cwd: cwd.to_owned(),
            ready: false,
            fresh: false,
            next_id: 0,
            pending: HashMap::new(),
            queued: Vec::new(),
            turn: None,
            stop_held: false,
            unnamed: Vec::new(),
            unsteerable: None,
            retrying: None,
            running: None,
            taken: Vec::new(),
            changes: HashMap::new(),
            asked: HashMap::new(),
            elicits: HashMap::new(),
            cards_made: 0,
            seq: 0,
            tools: Vec::new(),
            tool_calls: HashMap::new(),
            withdrawals: HashSet::new(),
            reply: None,
            refresh: false,
            refreshing: None,
            hold: None,
        }
    }

    /// Whether the process asks Codex's models and readiness once initialized (7b.31).
    pub(super) fn set_refresh(&mut self, refresh: bool) {
        self.refresh = refresh;
    }

    /// Holds the new thread until this process says whether Codex's sandbox is set up, and runs it
    /// sandboxed with nothing asked if it is (7b.50); on the preset it has otherwise, or after
    /// [`SANDBOX_WAIT`]. Nothing where the process does not ask (`refresh` off).
    pub(super) fn sandboxed_if_ready(&mut self, now: Instant) {
        if self.refresh && !self.initialized {
            self.hold = Some(Hold {
                since: now,
                sandboxed: true,
            });
        }
    }

    /// The user's pick of a preset, which the sandbox's readiness no longer changes.
    pub(super) fn set_preset(&mut self, preset: Preset) {
        self.settings.preset = preset;
        if let Some(hold) = self.hold.as_mut() {
            hold.sandboxed = false;
        }
    }

    /// Readiness has answered, or will not: the held thread starts.
    fn release(&mut self, ready: bool) -> Vec<CodexEffect> {
        let Some(hold) = self.hold.take() else {
            return Vec::new();
        };
        let mut effects = Vec::new();
        if ready && hold.sandboxed {
            self.settings.preset = Preset::Sandboxed;
            effects.push(CodexEffect::Sandboxed);
        }
        effects.extend(self.start_thread());
        effects
    }

    /// Starts a held thread whose readiness never came (7b.50).
    pub(super) fn tick(&mut self, now: Instant) -> Vec<CodexEffect> {
        let late = self
            .hold
            .as_ref()
            .is_some_and(|h| now.saturating_duration_since(h.since) >= SANDBOX_WAIT);
        // Before `initialize` is answered there is nothing to start: the hold stays until then.
        if late && self.initialized {
            return self.release(false);
        }
        Vec::new()
    }

    /// The refresh's next step once `model/list` or readiness answered: another page, or the
    /// list for the owner once both have (7b.31). A list that did not read is said, and the
    /// picker keeps what it had.
    fn refreshed(&mut self) -> Vec<CodexEffect> {
        let Some(refresh) = self.refreshing.as_ref() else {
            return Vec::new();
        };
        let (true, Some(ready)) = (refresh.listed, refresh.ready.clone()) else {
            return Vec::new();
        };
        let Some(mut read) = self.refreshing.take().and_then(|r| r.read) else {
            return Vec::new();
        };
        read.sandbox = ready;
        match super::codex_models::choices(read) {
            Ok(models) => vec![CodexEffect::Models(models)],
            Err(why) => {
                eprintln!("hive: a Codex session's model list did not read: {why}");
                Vec::new()
            }
        }
    }

    /// The tools the session is served, for the owner's tests.
    #[cfg(test)]
    pub(super) fn tools(&self) -> &[Value] {
        &self.tools
    }

    /// The tools a new thread is started with (7b.30).
    pub(super) fn set_tools(&mut self, tools: Vec<Value>) {
        self.tools = tools;
    }

    /// An answer the session gave under `answer.request_id`, in Codex's terms (7b.30): `Ok(None)`
    /// for a withdrawal's, which goes nowhere; `Err` when it answers nothing this session asked.
    pub(super) fn tool_answer(&mut self, answer: &Answer) -> Result<Option<Outbound>, String> {
        if self.withdrawals.remove(&answer.request_id) {
            return Ok(None);
        }
        let Some(call) = self.tool_calls.remove(&answer.request_id) else {
            return Err(format!(
                "Hive answered a tool call Codex is not waiting on ({}).",
                answer.request_id
            ));
        };
        let result = match &answer.body {
            AnswerBody::Mcp(reply) => crate::host_server::codex_answer(reply),
            AnswerBody::Error(why) => {
                json!({"contentItems": [{"type": "inputText", "text": why}], "success": false})
            }
            AnswerBody::Permission(_) => {
                return Err("A permission answer reached a Codex tool call.".into());
            }
            AnswerBody::Elicitation(_) => {
                return Err("An elicitation answer reached a Codex tool call.".into());
            }
        };
        Ok(Some(Outbound::Answer {
            id: call.id,
            result,
        }))
    }

    /// Withdraws the waiting calls `which` picks: each is cancelled on its server.
    fn withdraw(&mut self, which: impl Fn(&Value) -> bool) -> Vec<CodexEffect> {
        let gone: Vec<String> = self
            .tool_calls
            .iter()
            .filter(|(_, call)| which(&call.id))
            .map(|(request_id, _)| request_id.clone())
            .collect();
        let mut effects = Vec::new();
        for request_id in gone {
            let Some(call) = self.tool_calls.remove(&request_id) else {
                continue;
            };
            self.cards_made += 1;
            let withdrawal = format!("codex-withdraw-{}", self.cards_made);
            self.withdrawals.insert(withdrawal.clone());
            effects.push(CodexEffect::Tool {
                server: call.server,
                request_id: withdrawal,
                message: json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                    "params": {"requestId": call.id}}),
            });
        }
        effects
    }

    fn request(&mut self, pending: Pending, make: impl FnOnce(u64) -> Outbound) -> CodexEffect {
        self.next_id += 1;
        self.pending.insert(self.next_id, pending);
        CodexEffect::Send(make(self.next_id))
    }

    /// The process is up: initialize it.
    pub(super) fn spawned(&mut self, live: &mut LiveSession, pid: u32) -> Vec<CodexEffect> {
        live.state.process = Process::Live {
            pid,
            since_ms: now_ms(),
        };
        live.changed = true;
        let version = env!("CARGO_PKG_VERSION");
        vec![self.request(Pending::Initialize, |id| Outbound::initialize(id, version))]
    }

    /// A message from the user: sent as a turn once the thread is ready and no turn runs, or
    /// slipped into the turn that runs (`turn/steer`, c22).
    pub(super) fn prompt(
        &mut self,
        live: &mut LiveSession,
        uuid: &str,
        text: &str,
        now: Instant,
    ) -> Vec<CodexEffect> {
        live.last_used = now;
        // A message of the user's: Hive may compact the thread by itself again (7b.47, t721).
        live.auto_done = false;
        live.auto_kept = None;
        live.state.sent.push(SentPrompt {
            uuid: uuid.to_owned(),
            told: crate::render::hive_line(text),
            text: text.to_owned(),
            attachments: 0,
            sent_ms: now_ms(),
            joined_turn: false,
        });
        // What went wrong before was said; the session goes on. A message Hive itself sends is no
        // sign the user read it, and a retry's notice waits for the turn to go on.
        if !text.starts_with(crate::agent_runs::FROM_HIVE) && self.retrying != live.state.notice {
            live.state.notice = None;
        }
        live.changed = true;
        self.queued.push((uuid.to_owned(), text.to_owned()));
        self.flush(live)
    }

    /// Compacts the thread (7b.47, t721; probe c21 on 0.177.3): Codex runs it as a turn of its own,
    /// whose `contextCompaction` item is the compaction. Refused while the thread is not ready, a
    /// turn runs or a message waits for one, a steer not yet answered included (7b.48 re-review
    /// finding 4).
    pub(super) fn compact(
        &mut self,
        live: &mut LiveSession,
        now: Instant,
    ) -> Result<Vec<CodexEffect>, String> {
        let busy = live.working()
            || !self.queued.is_empty()
            || self
                .pending
                .values()
                .any(|p| matches!(p, Pending::Turn | Pending::Compact | Pending::Steer { .. }));
        let (true, false, Some(thread)) = (self.ready, busy, self.thread.clone()) else {
            return Err("The thread is not ready, or a turn runs.".into());
        };
        live.last_used = now;
        live.state.turn = Turn::Working { since_ms: now_ms() };
        live.changed = true;
        Ok(vec![self.request(Pending::Compact, |id| {
            Outbound::thread_compact(id, &thread)
        })])
    }

    /// The model, effort and preset the next turn runs on (7b.29). A running turn keeps its own.
    pub(super) fn settings_mut(&mut self) -> &mut TurnSettings {
        &mut self.settings
    }

    /// A new thread, once the process is initialized, a message waits for it (7b.29) and nothing
    /// holds it (7b.50).
    fn start_thread(&mut self) -> Vec<CodexEffect> {
        let asked = self.pending.values().any(|p| matches!(p, Pending::Thread));
        let held = self.hold.is_some();
        if !self.initialized || self.ready || asked || held || self.queued.is_empty() {
            return Vec::new();
        }
        let (cwd, settings, tools) = (self.cwd.clone(), self.settings.clone(), self.tools.clone());
        vec![self.request(Pending::Thread, |id| {
            Outbound::thread_start(id, &cwd, &settings, &tools)
        })]
    }

    /// The next waiting message as a turn when none runs, or slipped into the one that runs.
    fn flush(&mut self, live: &mut LiveSession) -> Vec<CodexEffect> {
        if self.begin == Begin::Start && !self.ready {
            return self.start_thread();
        }
        // A steer Codex has not answered holds the messages after it, which keep their order.
        if self.steering() || !self.ready || self.queued.is_empty() {
            return Vec::new();
        }
        let Some(thread) = self.thread.clone() else {
            return Vec::new();
        };
        let busy = live.working() || self.pending.values().any(|p| matches!(p, Pending::Turn));
        if busy {
            return self.steer(live, &thread);
        }
        let (uuid, text) = self.queued.remove(0);
        self.unnamed.push(uuid);
        live.state.turn = Turn::Working { since_ms: now_ms() };
        live.changed = true;
        let settings = self.settings.clone();
        self.running = Some(settings.clone());
        vec![self.request(Pending::Turn, |id| {
            Outbound::turn_start(id, &thread, &text, &settings)
        })]
    }

    /// The next waiting message slipped into the turn that runs (c22): only one Codex has named,
    /// that is no compaction (which takes none), that no Stop is ending, that has not refused a
    /// steer and that runs on the settings as they are. Otherwise it waits for the next turn.
    fn steer(&mut self, live: &mut LiveSession, thread: &str) -> Vec<CodexEffect> {
        let held = self.stop_held
            || self.running.as_ref() != Some(&self.settings)
            || self
                .pending
                .values()
                .any(|p| matches!(p, Pending::Compact | Pending::Interrupt));
        let Some(turn) = self.turn.clone() else {
            return Vec::new();
        };
        if held || self.unsteerable.as_ref() == Some(&turn) {
            return Vec::new();
        }
        let (uuid, text) = self.queued.remove(0);
        self.unnamed.push(uuid.clone());
        live.changed = true;
        let said = text.clone();
        vec![self.request(Pending::Steer { uuid, text }, |id| {
            Outbound::turn_steer(id, thread, &turn, &said)
        })]
    }

    /// A steer Codex has not answered yet.
    fn steering(&self) -> bool {
        self.pending
            .values()
            .any(|p| matches!(p, Pending::Steer { .. }))
    }

    /// Stop: the turn that runs ends; one not started yet ends as it starts.
    pub(super) fn interrupt(
        &mut self,
        live: &mut LiveSession,
        now: Instant,
    ) -> Result<Vec<CodexEffect>, String> {
        if !live.working() {
            return Err("Nothing is running.".into());
        }
        live.last_used = now;
        match (self.turn.clone(), self.thread.clone()) {
            (Some(turn), Some(thread)) => Ok(vec![self.request(Pending::Interrupt, |id| {
                Outbound::turn_interrupt(id, &thread, &turn)
            })]),
            _ => {
                self.stop_held = true;
                Ok(Vec::new())
            }
        }
    }

    /// The user's answer on one of this session's cards.
    pub(super) fn answer(
        &mut self,
        live: &mut LiveSession,
        request_id: &str,
        choice: Choice,
        now: Instant,
    ) -> Result<Vec<CodexEffect>, String> {
        let Some(asked) = self.asked.remove(request_id) else {
            return Err("That card is no longer waiting.".into());
        };
        let card = live
            .state
            .cards
            .iter()
            .position(|c| c.request_id == request_id)
            .map(|i| live.state.cards.remove(i));
        live.last_used = now;
        live.changed = true;
        let word = match &choice {
            Choice::Allow => "allowed",
            Choice::Always => "always",
            Choice::Deny { .. } => "denied",
            Choice::Answers { .. } => "answered",
        };
        if let Some(card) = card {
            live.state.decisions.push(Decision {
                tool_use_id: card.tool_use_id,
                tool: card.tool,
                choice: word.to_owned(),
                rule: matches!(choice, Choice::Always).then(|| FOR_THIS_SESSION.to_owned()),
                waited_ms: now.saturating_duration_since(asked.since).as_millis() as u64,
            });
            let over = live.state.decisions.len().saturating_sub(50);
            live.state.decisions.drain(..over);
        }
        let result = match (asked.kind, choice) {
            (AskedKind::Question(ids), Choice::Answers { answers, .. }) => {
                let by_id: serde_json::Map<String, Value> = ids
                    .iter()
                    .filter_map(|id| {
                        // Codex's questions take one answer, commas and all (review finding 4).
                        let answer = answers.get(id)?;
                        Some((id.clone(), json!({"answers": [answer]})))
                    })
                    .collect();
                json!({"answers": by_id})
            }
            // A question skipped is answered with nothing.
            (AskedKind::Question(_), _) => json!({"answers": {}}),
            // Granted as asked, for the turn (the schema's default scope); denied, none of it.
            (AskedKind::Permissions(asked), Choice::Allow | Choice::Always) => {
                json!({"permissions": asked})
            }
            (AskedKind::Permissions(_), _) => json!({"permissions": {}}),
            (AskedKind::Command | AskedKind::FileChange, Choice::Allow) => {
                json!({"decision": "accept"})
            }
            (AskedKind::Command | AskedKind::FileChange, Choice::Always) => {
                json!({"decision": "acceptForSession"})
            }
            (AskedKind::Command | AskedKind::FileChange, _) => json!({"decision": "decline"}),
            (AskedKind::Approval, Choice::Allow) => {
                json!({"action": "accept", "content": {}, "_meta": null})
            }
            // Remembered for the session, as Codex's own "Allow for this session" (c20).
            (AskedKind::Approval, Choice::Always) => {
                json!({"action": "accept", "content": {}, "_meta": {"persist": "session"}})
            }
            (AskedKind::Approval, _) => {
                json!({"action": "decline", "content": null, "_meta": null})
            }
        };
        Ok(vec![CodexEffect::Send(Outbound::Answer {
            id: asked.id,
            result,
        })])
    }

    /// The user's answer on an MCP server's question (7b.36, c19): an accepted form checked as a
    /// Claude session's is ([`crate::elicit::content`]), sent in Codex's terms.
    pub(super) fn answer_elicitation(
        &mut self,
        live: &mut LiveSession,
        request_id: &str,
        reply: crate::elicit::ElicitReply,
        now: Instant,
    ) -> Result<Vec<CodexEffect>, String> {
        let card = live
            .state
            .elicitations
            .iter()
            .find(|c| c.request_id == request_id)
            .ok_or("That question is no longer asked.")?;
        let result = match reply {
            crate::elicit::ElicitReply::Accept { values } => {
                let content = crate::elicit::content(card, &values)?;
                json!({"action": "accept", "content": content, "_meta": null})
            }
            crate::elicit::ElicitReply::Decline => {
                json!({"action": "decline", "content": null, "_meta": null})
            }
            crate::elicit::ElicitReply::Cancel => {
                json!({"action": "cancel", "content": null, "_meta": null})
            }
        };
        let (id, _) = self
            .elicits
            .remove(request_id)
            .ok_or("That question is no longer asked.")?;
        live.state
            .elicitations
            .retain(|c| c.request_id != request_id);
        live.last_used = now;
        live.changed = true;
        Ok(vec![CodexEffect::Send(Outbound::Answer { id, result })])
    }

    /// Codex retries no more: its notice goes, unless another has come since.
    fn retry_over(&mut self, live: &mut LiveSession) {
        if let Some(said) = self.retrying.take()
            && live.state.notice.as_ref() == Some(&said)
        {
            live.state.notice = None;
            live.changed = true;
        }
    }

    /// Whether `n` is about another thread than the session's, once it has one.
    fn foreign(&self, n: &Notification) -> bool {
        let thread_id: &str = match n {
            Notification::TurnStarted { thread_id, .. }
            | Notification::TurnCompleted { thread_id, .. }
            | Notification::ItemStarted { thread_id, .. }
            | Notification::ItemCompleted { thread_id, .. }
            | Notification::AgentMessageDelta { thread_id, .. }
            | Notification::CommandOutputDelta { thread_id, .. }
            | Notification::TokenUsage { thread_id, .. } => thread_id,
            Notification::Other { method, params, .. } if method == "error" => {
                match params.get("threadId").and_then(Value::as_str) {
                    Some(thread_id) => thread_id,
                    None => return false,
                }
            }
            Notification::ThreadStarted { .. }
            | Notification::RateLimits { .. }
            | Notification::Other { .. } => return false,
        };
        self.thread.as_deref().is_some_and(|own| own != thread_id)
    }

    /// One line from the process.
    pub(super) fn on_message(
        &mut self,
        live: &mut LiveSession,
        message: Message,
        now: Instant,
    ) -> Vec<CodexEffect> {
        match message {
            Message::Response { id, result, error } => {
                let pending = id.as_u64().and_then(|n| self.pending.remove(&n));
                self.answered(live, pending, result, error.map(|e| e.message), now)
            }
            // A subagent's thread runs on its parent's process (c07): its turns, items and usage
            // are not the session's (7b.47 review). Its requests still reach the session's cards.
            Message::Notification(n) if self.foreign(&n) => Vec::new(),
            Message::Notification(n) => self.notified(live, n, now),
            Message::Request { id, request } => self.asked_of(live, id, request, now),
            Message::Unreadable { why, .. } => {
                live.state.notice = Some(format!("A line from Codex did not read: {why}"));
                live.changed = true;
                Vec::new()
            }
        }
    }

    fn answered(
        &mut self,
        live: &mut LiveSession,
        pending: Option<Pending>,
        result: Option<Value>,
        error: Option<String>,
        now: Instant,
    ) -> Vec<CodexEffect> {
        match pending {
            Some(Pending::Initialize) => {
                if let Some(why) = error {
                    return vec![CodexEffect::Failed(format!(
                        "Codex refused to start: {why}"
                    ))];
                }
                self.initialized = true;
                let mut effects = vec![CodexEffect::Send(Outbound::initialized())];
                // Before the thread, as c14 recorded it: the picker's list and the sandbox's
                // readiness, refreshed by every session's process (7b.31).
                if self.refresh {
                    self.refreshing = Some(Refresh {
                        read: Some(hive_protocol::driver::CodexModels {
                            models: Vec::new(),
                            unread: 0,
                            sandbox: None,
                        }),
                        ..Refresh::default()
                    });
                    effects
                        .push(self.request(Pending::Models, |id| Outbound::model_list(id, None)));
                    effects.push(self.request(Pending::Readiness, Outbound::sandbox_readiness));
                }
                match self.begin.clone() {
                    // A new thread waits for its first message (7b.29).
                    Begin::Start => effects.extend(self.start_thread()),
                    Begin::Resume(thread) => {
                        let (cwd, settings) = (self.cwd.clone(), self.settings.clone());
                        effects.push(self.request(Pending::Thread, |id| {
                            Outbound::thread_resume(id, &thread, &cwd, &settings)
                        }));
                    }
                }
                effects
            }
            Some(Pending::Thread) => {
                let thread = result
                    .as_ref()
                    .and_then(|r| r.pointer("/thread/id"))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let (Some(thread), None) = (thread, &error) else {
                    let why = error.unwrap_or_else(|| "its answer named no thread".into());
                    // A thread that ran no turn has no rollout, so Codex has nothing to resume
                    // (seen 2026-11-12 on 0.167.2; review finding 2), nor one whose rollout was
                    // removed (re-review B).
                    if why.contains("no rollout found") {
                        return vec![CodexEffect::Failed(
                            "Codex has no record of this thread to resume: it ended before its \
                             first message, or its file was removed. Start a new Codex session."
                                .into(),
                        )];
                    }
                    return vec![CodexEffect::Failed(format!(
                        "Codex could not {} the thread: {why}",
                        if self.begin == Begin::Start {
                            "start"
                        } else {
                            "resume"
                        }
                    ))];
                };
                let model = result.as_ref().and_then(|r| {
                    r.get("model")
                        .or_else(|| r.pointer("/thread/model"))
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                });
                if model.is_some() {
                    live.state.model = model;
                }
                // What runs from now is the session's choice where it made one.
                if let Some(chosen) = &self.settings.model {
                    live.state.model = Some(chosen.clone());
                }
                self.thread = Some(thread.clone());
                self.ready = true;
                self.fresh = self.begin == Begin::Start;
                live.changed = true;
                let mut effects = vec![CodexEffect::Thread(thread)];
                effects.extend(self.flush(live));
                effects
            }
            Some(Pending::Turn) => {
                if let Some(why) = error {
                    self.running = None;
                    live.state.notice = Some(format!("Codex refused the message: {why}"));
                    // Its caller reads why, not the reply before it (7b.50 review finding 4).
                    live.last_reply = None;
                    live.failed_for(&why);
                    live.state.turn = Turn::Idle;
                    live.changed = true;
                    // A Stop held for it goes with it, and its copy goes as a Claude session's
                    // does (review finding 1).
                    self.stop_held = false;
                    if let Some(uuid) = self.unnamed.pop() {
                        live.keep_sent_until_landed(&uuid, now);
                    }
                    return self.flush(live);
                }
                Vec::new()
            }
            Some(Pending::Steer { uuid, text }) => {
                if error.is_some() {
                    // The turn ended first ("no active turn to steer", c22) or takes no steer: the
                    // message goes back to the front, to go as the next turn, and no later one is
                    // slipped into this turn ahead of it.
                    self.unsteerable = self.turn.clone();
                    self.unnamed.retain(|u| *u != uuid);
                    self.queued.insert(0, (uuid, text));
                    return self.flush(live);
                }
                if let Some(sent) = live.state.sent.iter_mut().find(|s| s.uuid == uuid) {
                    sent.joined_turn = true;
                }
                // Answered after the turn's end, which took it: its copy goes once its row is
                // read, as the turn's others did (7b.48 review finding 3).
                let ended = self.turn.is_none();
                if ended {
                    self.unnamed.retain(|u| *u != uuid);
                    live.keep_sent_until_landed(&uuid, now);
                } else {
                    self.taken.push(uuid.clone());
                }
                live.changed = true;
                let mut effects = vec![CodexEffect::Joined { uuid, ended }];
                effects.extend(self.flush(live));
                effects
            }
            Some(Pending::Interrupt) => {
                if let Some(why) = error {
                    live.state.notice = Some(format!("Codex did not stop the turn: {why}"));
                    live.changed = true;
                }
                Vec::new()
            }
            Some(Pending::Compact) => {
                if let Some(why) = error {
                    live.state.notice = Some(format!("Codex did not compact the thread: {why}"));
                    if let Some(kept) = live.auto_kept.take() {
                        live.last_used = kept;
                    }
                    live.state.turn = Turn::Idle;
                    live.auto_pending = None;
                    live.changed = true;
                    return self.flush(live);
                }
                Vec::new()
            }
            Some(Pending::Models) => {
                let Some(refresh) = self.refreshing.as_mut() else {
                    return Vec::new();
                };
                refresh.pages += 1;
                let next = match (result, error) {
                    (Some(result), None) => {
                        let (models, unread, next) = hive_protocol::codex::models_page(&result);
                        if let Some(read) = refresh.read.as_mut() {
                            read.models.extend(models);
                            read.unread += unread;
                        }
                        next.filter(|_| refresh.pages < MODEL_PAGES)
                    }
                    (_, why) => {
                        eprintln!(
                            "hive: a Codex session's process did not list its models: {}",
                            why.unwrap_or_else(|| "it answered with nothing".into())
                        );
                        refresh.read = None;
                        None
                    }
                };
                match next {
                    Some(cursor) => vec![self.request(Pending::Models, |id| {
                        Outbound::model_list(id, Some(&cursor))
                    })],
                    None => {
                        if let Some(refresh) = self.refreshing.as_mut() {
                            refresh.listed = true;
                        }
                        self.refreshed()
                    }
                }
            }
            Some(Pending::Readiness) => {
                // A Codex that does not answer it (another platform, an older version) says
                // nothing of its sandbox: the list stands without it.
                let status = result
                    .as_ref()
                    .and_then(|r| r.get("status"))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let ready = status.as_deref() == Some("ready");
                if let Some(refresh) = self.refreshing.as_mut() {
                    refresh.ready = Some(status);
                }
                let mut effects = self.refreshed();
                effects.extend(self.release(ready));
                effects
            }
            None => Vec::new(),
        }
    }

    fn notified(
        &mut self,
        live: &mut LiveSession,
        notification: Notification,
        now: Instant,
    ) -> Vec<CodexEffect> {
        // Codex says it is reconnecting, never that it has: the turn going on is the sign.
        if matches!(
            notification,
            Notification::ItemStarted { .. }
                | Notification::AgentMessageDelta { .. }
                | Notification::TurnCompleted { .. }
        ) {
            self.retry_over(live);
        }
        match notification {
            Notification::TurnStarted { turn, .. } => {
                self.turn = Some(turn.id.clone());
                if !live.working() {
                    live.state.turn = Turn::Working { since_ms: now_ms() };
                    live.changed = true;
                }
                if std::mem::take(&mut self.stop_held)
                    && let Some(thread) = self.thread.clone()
                {
                    return vec![self.request(Pending::Interrupt, |id| {
                        Outbound::turn_interrupt(id, &thread, &turn.id)
                    })];
                }
                // A message sent before Codex named the turn is slipped in now.
                self.flush(live)
            }
            Notification::TurnCompleted { turn, .. } => {
                // Its rollout is written now: it can be resumed (re-review RR1).
                self.fresh = false;
                self.turn = None;
                self.stop_held = false;
                self.running = None;
                // A steer taken whose item never came (a Stop first) names no later message's.
                let taken = std::mem::take(&mut self.taken);
                self.unnamed.retain(|u| !taken.contains(u));
                // The turn ended, so its turn/start was taken, answered or not yet; so was a
                // compaction's, whose item came first or not at all (7b.47, t721).
                self.pending
                    .retain(|_, p| !matches!(p, Pending::Turn | Pending::Compact));
                live.auto_pending = None;
                // Hive's own compaction's turn: the user's last use stands (7b.47 close).
                if let Some(kept) = live.auto_kept.take() {
                    live.last_used = kept;
                }
                self.changes.clear();
                live.state.turn = Turn::Idle;
                live.state.turns += 1;
                live.state.overlay = None;
                // The turn's answer is the session's last reply (7b.30), as a Claude result is.
                let failed = turn.status.as_deref() == Some("failed");
                live.last_reply = Some((self.reply.take().unwrap_or_default(), failed));
                if failed {
                    let why = turn
                        .error
                        .as_ref()
                        .and_then(|e| e.get("message"))
                        .and_then(Value::as_str)
                        .unwrap_or("no reason given");
                    live.state.notice = Some(format!("The turn failed: {why}"));
                    live.failed_for(why);
                }
                // The cards were the turn's. So are the MCP questions it asked, each answered
                // cancelled so its server is not left waiting; one asked outside a turn waits on
                // (review finding 3).
                self.asked.clear();
                live.state.cards.clear();
                let theirs: Vec<String> = self
                    .elicits
                    .iter()
                    .filter(|(_, (_, asked_in))| asked_in.as_deref() == Some(turn.id.as_str()))
                    .map(|(request_id, _)| request_id.clone())
                    .collect();
                let mut cancelled = Vec::new();
                for request_id in theirs {
                    if let Some((id, _)) = self.elicits.remove(&request_id) {
                        cancelled.push(CodexEffect::Send(Outbound::Answer {
                            id,
                            result: json!({"action": "cancel", "content": null, "_meta": null}),
                        }));
                    }
                    live.state
                        .elicitations
                        .retain(|c| c.request_id != request_id);
                }
                // A message the turn took is kept until its row is read, as a Claude session's; one
                // still waiting for its turn is kept as it is (review finding 3), and so is one
                // whose steer Codex has not answered (c22: it answers after turn/completed).
                let steered: Vec<&str> = self
                    .pending
                    .values()
                    .filter_map(|p| match p {
                        Pending::Steer { uuid, .. } => Some(uuid.as_str()),
                        _ => None,
                    })
                    .collect();
                let sent: Vec<String> = live
                    .state
                    .sent
                    .iter()
                    .map(|s| s.uuid.clone())
                    .filter(|uuid| !self.queued.iter().any(|(q, _)| q == uuid))
                    .filter(|uuid| !steered.contains(&uuid.as_str()))
                    .collect();
                for uuid in sent {
                    live.keep_sent_until_landed(&uuid, now);
                }
                live.changed = true;
                // A call the turn left unanswered is no one's now.
                let mut effects = cancelled;
                effects.extend(self.withdraw(|_| true));
                effects.push(CodexEffect::Grew);
                effects.extend(self.flush(live));
                effects
            }
            Notification::ItemStarted { item, .. } => {
                match item {
                    // The message's row is the item's: the sent copy shows until it is read.
                    ThreadItem::UserMessage { id, .. } if !self.unnamed.is_empty() => {
                        let uuid = self.unnamed.remove(0);
                        if let Some(sent) = live.state.sent.iter_mut().find(|s| s.uuid == uuid) {
                            sent.uuid = id;
                            live.changed = true;
                        }
                    }
                    ThreadItem::FileChange { id, changes, .. } => {
                        self.changes.insert(id, changes);
                    }
                    _ => {}
                }
                Vec::new()
            }
            Notification::ItemCompleted { item, .. } => {
                match &item {
                    ThreadItem::FileChange { id, .. } => {
                        self.changes.remove(id);
                    }
                    ThreadItem::AgentMessage { text, phase, .. }
                        if phase.as_deref() != Some("commentary") =>
                    {
                        self.reply = Some(text.clone());
                    }
                    // Hive's own compaction (7b.47, t721; c21): its row, by the item's id, is
                    // tagged.
                    ThreadItem::ContextCompaction { id } => {
                        if let Some(minutes) = live.auto_pending.take() {
                            let row = format!("codex:{id}");
                            live.state.auto_compacted.insert(row.clone(), minutes);
                            live.auto_named.push((row, minutes));
                            live.changed = true;
                        }
                    }
                    _ => {}
                }
                vec![CodexEffect::Grew]
            }
            Notification::AgentMessageDelta { item_id, delta, .. } => {
                self.seq += 1;
                let text = TextDelta {
                    session: live.state.session.clone(),
                    message_id: Some(format!("codex:{item_id}")),
                    index: 0,
                    kind: "text".into(),
                    tool: None,
                    text: delta,
                    seq: self.seq,
                };
                vec![CodexEffect::Text(text)]
            }
            Notification::RateLimits { rate_limits } => {
                super::CodexUsage::read(&rate_limits, now_ms())
                    .map(CodexEffect::Usage)
                    .into_iter()
                    .collect()
            }
            // The context the last request sent, as the chat's Codex rows count it (`last`'s
            // total), for auto compact while idle (7b.47, t721).
            Notification::TokenUsage { usage, .. } => {
                live.context = Some(usage.last.total_tokens);
                Vec::new()
            }
            // Codex settled a request of its own: a tool call Hive has not answered is withdrawn.
            Notification::Other { method, params, .. } if method == "serverRequest/resolved" => {
                let Some(resolved) = params.get("requestId").cloned() else {
                    return Vec::new();
                };
                // An MCP server's question settled elsewhere goes from the chat.
                let settled: Vec<String> = self
                    .elicits
                    .iter()
                    .filter(|(_, (id, _))| *id == resolved)
                    .map(|(request_id, _)| request_id.clone())
                    .collect();
                for request_id in &settled {
                    self.elicits.remove(request_id);
                    live.state
                        .elicitations
                        .retain(|c| &c.request_id != request_id);
                    live.changed = true;
                }
                // So does a card that asked for its leave (7b.42): nobody waits on its answer.
                let asked: Vec<String> = self
                    .asked
                    .iter()
                    .filter(|(_, asked)| asked.id == resolved)
                    .map(|(request_id, _)| request_id.clone())
                    .collect();
                for request_id in &asked {
                    let Some(was) = self.asked.remove(request_id) else {
                        continue;
                    };
                    // Kept as a decision, as a Claude card answered elsewhere is, so the call's
                    // row and the inspector say how it went and how long it waited (7b.42
                    // review finding 10).
                    if let Some(card) = live
                        .state
                        .cards
                        .iter()
                        .find(|c| &c.request_id == request_id)
                    {
                        live.state.decisions.push(Decision {
                            tool_use_id: card.tool_use_id.clone(),
                            tool: card.tool.clone(),
                            choice: "elsewhere".to_owned(),
                            rule: None,
                            waited_ms: now.saturating_duration_since(was.since).as_millis() as u64,
                        });
                        let over = live.state.decisions.len().saturating_sub(50);
                        live.state.decisions.drain(..over);
                    }
                    live.state.cards.retain(|c| &c.request_id != request_id);
                    live.changed = true;
                }
                self.withdraw(|id| *id == resolved)
            }
            Notification::Other { method, params, .. } if method == "error" => {
                let why = params
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("no reason given");
                let notice = format!("Codex: {why}");
                let retries = params.get("willRetry").and_then(Value::as_bool) == Some(true);
                self.retrying = retries.then(|| notice.clone());
                live.state.notice = Some(notice);
                live.changed = true;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn asked_of(
        &mut self,
        live: &mut LiveSession,
        id: Value,
        request: ServerRequest,
        now: Instant,
    ) -> Vec<CodexEffect> {
        self.cards_made += 1;
        let request_id = format!("codex-{}", self.cards_made);
        let card =
            |tool: &str, title: &str, description: Option<String>, input: String| PermissionCard {
                request_id: request_id.clone(),
                tool_use_id: None,
                tool: tool.to_owned(),
                title: Some(title.to_owned()),
                description,
                input: cut(input),
                rule: Some(FOR_THIS_SESSION.to_owned()),
                blocked_path: None,
                since_ms: now_ms(),
                agent_id: None,
                questions: Vec::new(),
            };
        let (made, kind) = match request {
            ServerRequest::CommandApproval(CommandApproval {
                item_id,
                command,
                cwd,
                reason,
                ..
            }) => {
                let mut c = card(
                    "Bash",
                    "Codex asks to run a command",
                    reason,
                    json!({"command": command, "cwd": cwd}).to_string(),
                );
                c.tool_use_id = Some(item_id);
                (c, AskedKind::Command)
            }
            ServerRequest::Other { method, params }
                if method == "item/fileChange/requestApproval" =>
            {
                let item = params
                    .get("itemId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let changes: Vec<Value> = self
                    .changes
                    .get(&item)
                    .map(|cs| {
                        cs.iter()
                            .map(|c| json!({"path": c.path, "kind": c.kind, "diff": c.diff}))
                            .collect()
                    })
                    .unwrap_or_default();
                let reason = params
                    .get("reason")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let mut c = card(
                    "Edit",
                    "Codex asks to change files",
                    reason,
                    json!({"changes": changes, "grantRoot": params.get("grantRoot")}).to_string(),
                );
                c.tool_use_id = Some(item);
                (c, AskedKind::FileChange)
            }
            ServerRequest::Other { method, params }
                if method == "item/permissions/requestApproval" =>
            {
                let asked = params.get("permissions").cloned().unwrap_or(Value::Null);
                let reason = params
                    .get("reason")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let mut c = card(
                    "Permissions",
                    "Codex asks for more access",
                    reason,
                    json!({"permissions": asked, "cwd": params.get("cwd")}).to_string(),
                );
                // A grant is for this turn: Codex's session-wide one is not offered yet.
                c.rule = None;
                (c, AskedKind::Permissions(asked))
            }
            ServerRequest::Other { method, params } if method == "item/tool/requestUserInput" => {
                let mut ids = Vec::new();
                let questions: Vec<Question> = params
                    .get("questions")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|q| {
                        let text = q.get("question")?.as_str()?.to_owned();
                        let id = q.get("id")?.as_str()?.to_owned();
                        ids.push(id.clone());
                        Some(Question {
                            question: text,
                            id: Some(id),
                            header: q.get("header").and_then(Value::as_str).map(str::to_owned),
                            options: q
                                .get("options")
                                .and_then(Value::as_array)
                                .into_iter()
                                .flatten()
                                .filter_map(|o| {
                                    Some(QuestionOption {
                                        label: o.get("label")?.as_str()?.to_owned(),
                                        description: o
                                            .get("description")
                                            .and_then(Value::as_str)
                                            .map(str::to_owned),
                                        preview: None,
                                    })
                                })
                                .collect(),
                            multi_select: false,
                        })
                    })
                    .collect();
                let mut c = card(
                    "AskUserQuestion",
                    "Codex asks you",
                    None,
                    params.to_string(),
                );
                c.rule = None;
                c.questions = questions;
                (c, AskedKind::Question(ids))
            }
            // An MCP server asks the user (7b.36, c19 on 0.169.0). Codex asks its own approval of an
            // MCP tool the same way, marked in `_meta`: that goes on a permission card.
            ServerRequest::Other { method, params }
                if method == "mcpServer/elicitation/request"
                    && params.pointer("/_meta/codex_approval_kind").is_some() =>
            {
                let text = |pointer: &str| params.pointer(pointer).and_then(Value::as_str);
                let server = text("/serverName").unwrap_or("an MCP server");
                let tool = text("/_meta/tool_name").unwrap_or("a tool");
                let mut c = card(
                    &format!("mcp__{server}__{tool}"),
                    "Codex asks to run an MCP tool",
                    text("/message").map(str::to_owned),
                    json!({"server": server, "tool": tool,
                        "arguments": params.pointer("/_meta/tool_params")})
                    .to_string(),
                );
                // Always, when Codex offers to remember the choice for the session (`persist`, c20:
                // a remembered approval is not asked again); else Allow for this call alone.
                let remembers = params
                    .pointer("/_meta/persist")
                    .and_then(Value::as_array)
                    .is_some_and(|p| p.iter().any(|v| v == "session"));
                if !remembers {
                    c.rule = None;
                }
                (c, AskedKind::Approval)
            }
            ServerRequest::Other { method, params }
                if method == "mcpServer/elicitation/request" =>
            {
                let text = |key: &str| params.get(key).and_then(Value::as_str).map(str::to_owned);
                let asked = hive_protocol::control::ElicitationRequest {
                    server: text("serverName").unwrap_or_default(),
                    message: text("message").unwrap_or_default(),
                    mode: text("mode"),
                    requested_schema: params
                        .get("requestedSchema")
                        .cloned()
                        .unwrap_or(Value::Null),
                    // Codex lists the properties in its own order already.
                    property_order: Vec::new(),
                };
                live.last_used = now;
                live.changed = true;
                let Some(made) = crate::elicit::card(&request_id, &asked, now_ms()) else {
                    // A mode Hive shows no card for (`url`) is declined at once, and said, as a
                    // Claude session's is.
                    live.state.notice = Some(format!(
                        "The MCP server {} asked something Hive shows no card for ({} mode); Hive \
                         declined it.",
                        asked.server,
                        asked.mode.as_deref().unwrap_or("no")
                    ));
                    return vec![CodexEffect::Send(Outbound::Answer {
                        id,
                        result: json!({"action": "decline", "content": null, "_meta": null}),
                    })];
                };
                let asked_in = params
                    .get("turnId")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                self.elicits.insert(request_id, (id, asked_in));
                live.state.elicitations.push(made);
                return Vec::new();
            }
            ServerRequest::Other { method, params } if method == "item/tool/call" => {
                let server = params
                    .get("namespace")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let tool = params.get("tool").cloned().unwrap_or(Value::Null);
                // A thread keeps the tools it started with (c13), so a resumed one may call a
                // server this run serves none of: refused here, in Codex's terms.
                let served = self
                    .tools
                    .iter()
                    .any(|t| t.get("name").and_then(Value::as_str) == Some(server.as_str()));
                if !served {
                    let why = format!("Hive serves no tools named {server} to this session now.");
                    return vec![CodexEffect::Send(Outbound::Answer {
                        id,
                        result: json!({"contentItems": [{"type": "inputText", "text": why}],
                            "success": false}),
                    })];
                }
                let arguments = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let request_id = format!("codex-tool-{}", self.cards_made);
                let message = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
                    "params": {"name": tool, "arguments": arguments}});
                self.tool_calls.insert(
                    request_id.clone(),
                    ToolCall {
                        server: server.clone(),
                        id,
                    },
                );
                live.last_used = now;
                return vec![CodexEffect::Tool {
                    server,
                    request_id,
                    message,
                }];
            }
            ServerRequest::Other { method, .. } => {
                return vec![CodexEffect::Send(Outbound::Refuse {
                    id,
                    message: format!("Hive does not serve {method}."),
                })];
            }
        };
        self.asked.insert(
            request_id,
            Asked {
                id,
                kind,
                since: now,
            },
        );
        live.state.cards.push(made);
        live.changed = true;
        Vec::new()
    }

    /// Whether a message waits for the thread or for its turn: the process is about to work,
    /// though no turn runs yet (7b.29: a draft's first message waits for its thread to start).
    pub(super) fn waiting(&self) -> bool {
        !self.queued.is_empty() || self.steering()
    }

    /// How many messages wait for a turn of their own (7b.30 review finding 2), a steer not yet
    /// answered counted among them: refused, it gets one; taken, its wait is moved to the turn
    /// it joined (`CodexEffect::Joined`).
    pub(super) fn queued(&self) -> u32 {
        let steering = self
            .pending
            .values()
            .filter(|p| matches!(p, Pending::Steer { .. }))
            .count();
        u32::try_from(self.queued.len() + steering).unwrap_or(u32::MAX)
    }

    /// Whether the process holds a thread it started that has run no turn: one with no rollout,
    /// which ended could never be resumed (seen on 0.167.2).
    pub(super) fn fresh(&self) -> bool {
        self.fresh
    }

    /// The process ended: its turn, cards and waiting messages with it.
    pub(super) fn exited(&mut self, live: &mut LiveSession) {
        self.ready = false;
        self.initialized = false;
        self.fresh = false;
        self.turn = None;
        self.stop_held = false;
        self.unsteerable = None;
        self.retry_over(live);
        self.running = None;
        self.taken.clear();
        self.pending.clear();
        self.queued.clear();
        self.unnamed.clear();
        self.changes.clear();
        self.asked.clear();
        self.elicits.clear();
        self.tool_calls.clear();
        self.withdrawals.clear();
        self.reply = None;
        if let Some(notice) = &live.state.notice
            && let Some(rest) = notice.strip_prefix("The claude process ended")
        {
            live.state.notice = Some(format!("The codex process ended{rest}"));
        }
    }
}

/// A card's input, at most [`PREVIEW_BYTES`].
fn cut(mut text: String) -> String {
    if text.len() > PREVIEW_BYTES {
        let mut end = PREVIEW_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

#[cfg(test)]
mod tests;
