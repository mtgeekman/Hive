//! The owner task: the process driver, every child, the check before a resume, and the timers
//! (Hive's request timeouts, transcript follow-ups, the warm pool).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hive_protocol::codex::{Preset, TurnSettings};
use hive_protocol::driver::{AgySpawn, CodexSpawn};
use hive_protocol::{Child, ChildEvent, ChildEventKind, ChildId, Driver, Outbound};
use tokio::sync::{mpsc, oneshot};
use tokio::time::MissedTickBehavior;

use super::agy::{AgyEffect, AgySession, AgySettings, Begin as AgyBegin};
use super::codex::{Begin, CodexEffect, CodexSession};
use super::pool::{self, Slot};
use super::session::{Effect, LiveSession, now_ms};
use super::{
    Call, Command, ContextBreakdown, EngineConfig, PlanUsage, PreviewCall, Process, Proposed,
    Refusal, SavedFile, Shared, SiteAnswer, Start, Target, Turn, Update, spawn_options,
};
use crate::agent_runs::{self, AgentMode, AgentRunCall, AgentState};
use crate::claude_md;
use crate::host_server::Outcome;
use crate::index::Engine;
use crate::live::{self, Live, Whereabouts};
use crate::notes;
use crate::project_tools;
use crate::usage_limits::LimitsOf;
use crate::wind_down::{Line, Reached};

const TICK: Duration = Duration::from_millis(100);

/// How often the warm pool's policy runs (and after every start).
const POOL_EVERY: Duration = Duration::from_secs(5);
/// How long a process Hive ends has to exit before it is killed.
pub(super) const STOP_GRACE: Duration = Duration::from_secs(5);

struct Entry {
    live: LiveSession,
    /// Set for a Codex session (7b.28): its process speaks Codex's protocol, and `live` holds
    /// only what is published.
    codex: Option<CodexSession>,
    /// Set for an Antigravity session (7b.38): its process speaks ACP, and `live` holds only
    /// what is published.
    agy: Option<AgySession>,
    child: Option<Child>,
    target: Target,
    /// Lines for the process that were ready before it was.
    held: Vec<Outbound>,
    /// The user's usage limits it was told are reached (7b.51).
    limits_told: crate::wind_down::Told,
    /// A hard stop of the user's holds it (7b.51): as the owner's last look found.
    past_stop: bool,
    /// When Hive last stopped its turn for that, and its turns ended by then.
    stopped_at: Option<(Instant, u32)>,
}

/// How long a turn stopped for a hard stop has to end before Hive asks again.
const STOP_AGAIN: Duration = Duration::from_secs(30);

impl Entry {
    /// Whose limits it draws on; none on the user's own model server.
    fn limits_of(&self) -> Option<LimitsOf> {
        if self.codex.is_some() {
            Some(LimitsOf::Codex)
        } else if self.agy.is_some() {
            Some(LimitsOf::Antigravity)
        } else if self.target.local.is_some() {
            None
        } else {
            Some(LimitsOf::Claude)
        }
    }

    /// The model it runs on, as far as Hive knows.
    fn model(&self) -> Option<&str> {
        let live = self.live.state.model.as_deref();
        live.or(self.target.model.as_deref())
    }
}

enum Internal {
    /// The listing taken before resuming `session`.
    Checked { session: String, live: Live },
    /// A local server's key, read off the owner for an agent `parent`'s call started (7b.27
    /// review finding 8, deferred to 7b.28): a slow or locked Credential Manager stalls no session.
    Key {
        parent: String,
        request_id: String,
        id: serde_json::Value,
        start: Box<AgentStart>,
        key: Result<Option<String>, String>,
    },
    /// Codex's models, read off the owner for an agent `parent`'s `list_agent_models` (7b.30).
    CodexModels {
        parent: String,
        request_id: String,
        id: serde_json::Value,
        models: Result<super::CodexModels, String>,
    },
}

/// A Codex agent's start, answered once Codex names its thread, the id the caller drives it by
/// from then (7b.30): a draft's id is gone by its first reply.
struct CodexStart {
    parent: String,
    request_id: String,
    id: serde_json::Value,
    model: String,
    mode: AgentMode,
    /// The most of the reply a waiting call answers; `None` for one that does not wait.
    wait: Option<usize>,
    /// An Antigravity agent's start (7b.39), which waits on agy naming its session as a Codex one
    /// waits on its thread.
    agy: bool,
}

/// An agent start checked and waiting for its server's key.
struct AgentStart {
    server: crate::local::LocalServer,
    cwd: String,
    project: Option<String>,
    task: String,
    mode: AgentMode,
    /// As [`CodexStart`]'s.
    wait: Option<usize>,
}

/// An agent a session started (item 264).
struct Run {
    /// The session that started it.
    parent: String,
    /// The parent's calls waiting on the agent's reply, each answered (review finding 5). The
    /// message a wait is for was sent first, so a result is owed for it.
    waiting: Vec<Wait>,
    /// The parent's `stop_agent` ended it.
    stopped: bool,
    /// What it left its parent with `message_parent`, unread (2026-12-16).
    inbox: crate::agent_tools::Inbox,
    /// The requests its parent was shown, by request id (phase-close review finding 3): a wait
    /// returns early only for one it was not.
    shown: BTreeSet<String>,
    /// What its parent last gave it to do has no end the parent was told of (7b.50): Hive tells it
    /// once, by a message, unless a wait's answer does. A turn the user started is not one. The
    /// agent's turns as it was given: with none ended since, it did not reply (review finding 1).
    owed: Option<u32>,
    /// Since when it waits on the user, and whether its parent was told so (7b.50).
    asking: Option<(Instant, bool)>,
    /// Its news waits until its parent can be told (review finding 2).
    held: bool,
    /// How it ended, as it did, while that waits: its process may go meanwhile (re-review 4).
    end: Option<String>,
}

/// Whether an agent has work it has not ended: a turn, or a message sent and not yet run. A Codex
/// agent's task waits for its thread before any turn runs (7b.30), an Antigravity one's for its
/// session (7b.39 review finding 2).
fn busy(entry: &Entry) -> bool {
    entry.live.turn_owed()
        || entry.codex.as_ref().is_some_and(CodexSession::waiting)
        || entry.agy.as_ref().is_some_and(AgySession::waiting)
}

/// Whether a session can be sent a message about its agents (7b.50).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    Now,
    /// It is starting, which may yet be refused (re-review 5), or restarting.
    Later,
    /// It has no process, and is not started to be told: `agent_status` has the same.
    No,
}

/// A parent's agent call that waits on the agent's reply.
struct Wait {
    request_id: String,
    id: serde_json::Value,
    since: Instant,
    /// The count of the agent's turns once its message's turn has ended: those ended when the
    /// wait began and those owed, the message's own last (re-review RR1). Short of it the reply
    /// has not come, and an agent that ends first is said so (review finding 2).
    reply_turn: u32,
    /// The message the wait is for, by the id it was sent with; `None` for a start's task.
    message: Option<String>,
    /// What it is answered with.
    awaited: Awaited,
    /// Said before its answer: an answer's word on the request it took (re-review 4).
    said: String,
}

/// What a wait on an agent is answered with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Awaited {
    /// The agent's reply, cut at `chars` (7b.35).
    Reply { chars: usize },
    /// A `compact_agent`'s (7b.31): the compaction's tokens, not a reply.
    Compaction,
}

struct Owner {
    config: EngineConfig,
    driver: Driver,
    entries: HashMap<String, Entry>,
    /// Which session each running child belongs to.
    children: HashMap<ChildId, String>,
    /// Children Hive is ending, kept until they exit.
    retiring: HashMap<ChildId, Child>,
    /// Restarts waiting for their session's old process to exit (7b.47, t659), by that child:
    /// two processes on one session would write one transcript at once.
    restarts: HashMap<ChildId, Target>,
    /// Who waits for the CLI's word on withdrawing a message (item 256), by session and message.
    withdrawals: HashMap<(String, String), oneshot::Sender<Result<bool, String>>>,
    updates: mpsc::UnboundedSender<Update>,
    shared: Arc<Shared>,
    internal: mpsc::UnboundedSender<Internal>,
    revision: u64,
    last_pool: Instant,
    /// The sessions whose preview may open any host but a closed site (a site card's Always
    /// allow), as Hive's settings hold them (7b.6 review finding 2): set on each session's state
    /// as it is made.
    open_sites: BTreeSet<String>,
    /// Whether a process started now may publish artifacts, as Hive's settings hold it (Phase
    /// 7b.10, item 62).
    artifacts: bool,
    /// Whether a process started now is asked for prompt suggestions (7b.47, t635).
    suggestions: bool,
    /// Auto compact while idle, as Hive's settings hold it (7b.47, t721).
    auto: crate::settings::AutoCompact,
    /// The user's usage limits, as Hive's settings hold them (7b.51).
    limits: crate::wind_down::UsageLimits,
    /// Each engine's usage as last read, which they are held against.
    readings: crate::usage_limits::Readings,
    /// When the shell was last asked to read an engine's usage again.
    limits_asked: HashMap<LimitsOf, Instant>,
    /// The hard stops the user sent a session past (Send anyway), by session, until each window
    /// starts again.
    past_limits: HashMap<String, crate::wind_down::Told>,
    /// Whether the CLI's sessions run on the claude.ai login (Phase 7b.17, item 164).
    subscription: bool,
    /// The notes store the window state holds, once the shell gives it (Phase 7b.7): a process
    /// started with a project is served the project's tools on it.
    notes: Option<notes::Shared>,
    /// The task lists the window state holds, served with the project's tools (7b.33).
    tasks: Option<crate::tasks::Shared>,
    /// The messages sessions leave the user (7b.52).
    inbox: Option<crate::inbox::Shared>,
    /// The Settings switch for the task lists (7b.33): off, a process starts with no task tools.
    task_lists: bool,
    /// The features' switches (7b.45), copied onto each session as it starts.
    features: crate::settings::Features,
    editors: Option<crate::claude_md::Editors>,
    /// The local servers agents run on, as Settings keeps them (item 264).
    local_servers: Vec<crate::local::LocalServer>,
    /// The sessions whose agent starts go without a card (an agent card's Always allow).
    agent_sessions: BTreeSet<String>,
    /// The projects whose agents started with `everything` run without asking (the user's
    /// request of 2026-12-15), as Hive's settings hold them.
    agents_unasked: std::collections::BTreeMap<String, crate::settings::Unasked>,
    /// The agents sessions started this run, by the agent's session id.
    runs: HashMap<String, Run>,
    /// Agent starts whose key is being read, by parent and call id: a call the CLI cancels, or a
    /// parent that ends, meanwhile starts nothing.
    key_reads: BTreeSet<(String, String)>,
    /// Each Antigravity session's bridge token (7b.38), to the session it serves.
    bridge_tokens: HashMap<String, String>,
    /// The servers each bridge token opens, as Hive named them when it gave it (phase-close
    /// review finding 1, 2026-12-20): a bridge naming another is refused.
    bridge_servers: HashMap<String, Vec<&'static str>>,
    /// The bridge lines waiting on Hive's tool servers' answers, by the request id they run
    /// under: the session they wait on, the bridge to answer, and the JSON-RPC id of its line.
    bridge_waits: HashMap<String, (String, u64, serde_json::Value)>,
    bridge_seq: u64,
    /// Codex's models, as the engine reads them for the picker (7b.30: an agent's models too).
    codex_models: Arc<super::codex_models::Catalog>,
    /// Whether Codex is on this machine, looked for once, the first time a session starts
    /// (7b.35 review finding 7): a look walks PATH, on this one task.
    codex_here: std::cell::OnceCell<bool>,
    /// Whether agy is on this machine (7b.39), read once.
    agy_here: std::cell::OnceCell<bool>,
    /// Codex agents started whose thread Codex has not named yet, by the draft's id.
    codex_starts: HashMap<String, CodexStart>,
}

pub(super) async fn run(
    config: EngineConfig,
    mut calls: mpsc::UnboundedReceiver<Call>,
    updates: mpsc::UnboundedSender<Update>,
    shared: Arc<Shared>,
    codex_models: Arc<super::codex_models::Catalog>,
) {
    let (mut owner, mut events, mut checks) = Owner::new(config, updates, shared);
    owner.codex_models = codex_models;
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            call = calls.recv() => {
                let Some(call) = call else { break };
                let result = owner.command(call.command);
                // Published before the answer, so a caller that reads the state once its call
                // returns sees what the call did.
                owner.publish();
                let _ = call.reply.send(result);
            }
            Some(event) = events.recv() => owner.child_event(event),
            Some(check) = checks.recv() => owner.internal(check),
            _ = tick.tick() => owner.tick(),
        }
        owner.publish();
    }
    // Every handle is gone: end the processes.
    for entry in owner.entries.values_mut() {
        if let Some(mut child) = entry.child.take() {
            child.shutdown(STOP_GRACE);
        }
    }
}

impl Owner {
    fn new(
        config: EngineConfig,
        updates: mpsc::UnboundedSender<Update>,
        shared: Arc<Shared>,
    ) -> (
        Self,
        mpsc::Receiver<ChildEvent>,
        mpsc::UnboundedReceiver<Internal>,
    ) {
        let (driver, events) = Driver::new();
        let (internal, checks) = mpsc::unbounded_channel();
        let codex_models = Arc::new(super::codex_models::Catalog::new(
            config.codex_program.clone(),
            config.env.clone(),
            config.codex_models_cache.clone(),
        ));
        let owner = Owner {
            config,
            driver,
            entries: HashMap::new(),
            children: HashMap::new(),
            retiring: HashMap::new(),
            restarts: HashMap::new(),
            withdrawals: HashMap::new(),
            updates,
            shared,
            internal,
            revision: 0,
            last_pool: Instant::now(),
            open_sites: BTreeSet::new(),
            artifacts: false,
            suggestions: false,
            auto: crate::settings::AutoCompact::default(),
            limits: Default::default(),
            readings: Default::default(),
            limits_asked: HashMap::new(),
            past_limits: HashMap::new(),
            subscription: false,
            notes: None,
            tasks: None,
            inbox: None,
            task_lists: false,
            features: crate::settings::Features::default(),
            editors: None,
            local_servers: Vec::new(),
            agent_sessions: BTreeSet::new(),
            agents_unasked: Default::default(),
            runs: HashMap::new(),
            key_reads: BTreeSet::new(),
            bridge_tokens: HashMap::new(),
            bridge_servers: HashMap::new(),
            bridge_waits: HashMap::new(),
            bridge_seq: 0,
            codex_models,
            codex_here: std::cell::OnceCell::new(),
            agy_here: std::cell::OnceCell::new(),
            codex_starts: HashMap::new(),
        };
        (owner, events, checks)
    }

    fn command(&mut self, command: Command) -> Result<(), String> {
        let now = Instant::now();
        if let Command::Send(target, _) = &command
            && self.restarting(&target.session)
        {
            return Err("The session is restarting: send it again once it has started.".into());
        }
        if let Command::Send(target, _) = &command
            && let Some(why) = self.past_limit(target)
        {
            return Err(format!(
                "Not sent. {why} Send from the message box to go on anyway."
            ));
        }
        match command {
            Command::Bridge {
                token,
                server,
                conn,
                message,
            } => {
                let session = self
                    .bridge_tokens
                    .get(&token)
                    .cloned()
                    .ok_or("No session of Hive's gave that bridge token.")?;
                if !self
                    .bridge_servers
                    .get(&token)
                    .is_some_and(|named| named.contains(&server.as_str()))
                {
                    return Err(format!(
                        "That bridge token was not given for the tool server {server}."
                    ));
                }
                let entry = self.entry(&session)?;
                if entry.child.is_none() {
                    return Err("The session has no process running.".into());
                }
                self.bridge_seq += 1;
                let request_id = format!("bridge-{conn}-{}", self.bridge_seq);
                if let Some(id) = message.get("id").filter(|id| !id.is_null()) {
                    self.bridge_waits
                        .insert(request_id.clone(), (session.clone(), conn, id.clone()));
                }
                let entry = self.entry(&session)?;
                let effects = entry.live.host_message(&server, &request_id, &message);
                self.apply(&session, effects);
                Ok(())
            }
            Command::Warm(target) => self.ensure(target, now),
            Command::Send(target, message) if target.engine == Some(Engine::Antigravity) => {
                let session = target.session.clone();
                let blocks = agy_blocks(&message)?;
                self.ensure(target, now)?;
                let entry = self.entry(&session)?;
                let Some(agy) = entry.agy.as_mut() else {
                    return Err("The session is not an Antigravity one.".into());
                };
                let effects = agy.prompt(&mut entry.live, &message.uuid, blocks, now);
                self.apply_agy(&session, effects);
                Ok(())
            }
            Command::Send(target, message) => {
                let session = target.session.clone();
                if target.engine == Some(Engine::Codex) && !message.attachments.is_empty() {
                    return Err("A Codex session takes text only in this version of Hive.".into());
                }
                self.ensure(target, now)?;
                let entry = self.entry(&session)?;
                if let Some(codex) = entry.codex.as_mut() {
                    let effects = codex.prompt(&mut entry.live, &message.uuid, &message.text, now);
                    self.apply_codex(&session, effects);
                    return Ok(());
                }
                let effects = entry.live.prompt(message.input(), now);
                self.apply(&session, effects);
                Ok(())
            }
            Command::Answer {
                session,
                request_id,
                choice,
            } => {
                if let Some(entry) = self.entries.get_mut(&session)
                    && let Some(codex) = entry.codex.as_mut()
                {
                    let effects = codex.answer(&mut entry.live, &request_id, choice, now)?;
                    self.apply_codex(&session, effects);
                    return Ok(());
                }
                if let Some(entry) = self.entries.get_mut(&session)
                    && let Some(agy) = entry.agy.as_mut()
                {
                    let effects = agy.answer(&mut entry.live, &request_id, choice, now)?;
                    self.apply_agy(&session, effects);
                    return Ok(());
                }
                let effects = self.running(&session)?.answer(&request_id, choice, now)?;
                self.apply(&session, effects);
                Ok(())
            }
            Command::PreviewDone {
                session,
                request_id,
                outcome,
            } => {
                let effects = self
                    .hosting(&session)?
                    .preview_done(&request_id, &outcome)?;
                self.apply(&session, effects);
                Ok(())
            }
            Command::LimitsTold {
                session,
                request_id,
                text,
            } => {
                let effects = self.hosting(&session)?.limits_told(&request_id, text);
                self.apply(&session, effects);
                Ok(())
            }
            Command::AnswerSite {
                session,
                request_id,
                answer,
            } => {
                let effects = self.hosting(&session)?.answer_site(&request_id, answer)?;
                if answer == SiteAnswer::Always {
                    self.open_sites.insert(session.clone());
                }
                self.apply(&session, effects);
                Ok(())
            }
            Command::OpenSites(sessions) => {
                for (session, entry) in &mut self.entries {
                    entry.live.set_any_host(sessions.contains(session));
                }
                self.open_sites = sessions;
                Ok(())
            }
            Command::AnswerAgent {
                session,
                request_id,
                answer,
            } => {
                let effects = self.hosting(&session)?.answer_agent(&request_id, answer)?;
                if answer == SiteAnswer::Always {
                    self.agent_sessions.insert(session.clone());
                }
                self.apply(&session, effects);
                Ok(())
            }
            Command::AgentSessions(sessions) => {
                for (session, entry) in &mut self.entries {
                    entry.live.any_agent = sessions.contains(session);
                }
                self.agent_sessions = sessions;
                Ok(())
            }
            Command::AgentsUnasked(projects) => {
                self.agents_unasked = projects;
                Ok(())
            }
            Command::LocalServers(servers) => {
                self.local_servers = servers;
                Ok(())
            }
            Command::Artifacts(on) => {
                self.artifacts = on;
                Ok(())
            }
            Command::PromptSuggestions(on) => {
                self.suggestions = on;
                Ok(())
            }
            Command::AutoCompact(auto) => {
                self.auto = auto;
                Ok(())
            }
            Command::UsageLimits(limits) => {
                self.limits = limits;
                Ok(())
            }
            Command::UsageReadings(new) => {
                self.take_readings(*new);
                Ok(())
            }
            Command::Subscription(yes) => {
                self.subscription = yes;
                Ok(())
            }
            Command::ServeNotes(store) => {
                self.notes = Some(store);
                Ok(())
            }
            Command::ServeTasks(store) => {
                self.tasks = Some(store);
                Ok(())
            }
            Command::ServeInbox(store) => {
                self.inbox = Some(store);
                Ok(())
            }
            Command::TaskLists(on) => {
                self.task_lists = on;
                Ok(())
            }
            Command::Features(features) => {
                self.features = features;
                Ok(())
            }
            Command::ServeEditors(editors) => {
                self.editors = Some(editors);
                Ok(())
            }
            Command::AnswerElicitation {
                session,
                request_id,
                reply,
            } => {
                // A Codex session's question is answered in Codex's terms (7b.36, c19).
                if let Some(entry) = self.entries.get_mut(&session)
                    && let Some(codex) = entry.codex.as_mut()
                {
                    let effects =
                        codex.answer_elicitation(&mut entry.live, &request_id, reply, now)?;
                    self.apply_codex(&session, effects);
                    return Ok(());
                }
                let effects = self
                    .hosting(&session)?
                    .answer_elicitation(&request_id, reply)?;
                self.apply(&session, effects);
                Ok(())
            }
            Command::AnswerProposal {
                session,
                request_id,
                accept,
                save,
            } => {
                // Accept & Save is offered on a CLAUDE.md's, a skill's and an agent's card (7b.36);
                // any other card takes it as Accept.
                let answer = claude_md::Answer::of(accept, save);
                let store = self.notes.clone().ok_or("Hive serves no project notes.")?;
                let (id, card) = self.hosting(&session)?.take_proposal(&request_id)?;
                if matches!(card.change, Proposed::Phase { .. }) {
                    let (outcome, list) = self.hosting(&session)?.settle_phase(&card, accept);
                    let answer = LiveSession::project_answer(&request_id, &id, &outcome);
                    self.apply(&session, vec![answer]);
                    if let Some(list) = list {
                        let project = card.project;
                        let _ = self.updates.send(Update::Tasks { project, list });
                    }
                    // As a refused CLAUDE.md, skill or agent change is: the user is told too
                    // (7b.35 review finding 2).
                    return match outcome {
                        Outcome::Error(why) => Err(why),
                        _ => Ok(()),
                    };
                }
                if matches!(card.change, Proposed::ClaudeMd { .. }) {
                    let settled = self.hosting(&session)?.settle_claude_md(&card, answer);
                    let said = LiveSession::project_answer(&request_id, &id, &settled.outcome);
                    self.apply(&session, vec![said]);
                    if let Some((file, text)) = settled.edit {
                        let project = card.project.clone();
                        let _ = self.updates.send(Update::ClaudeMdEdit {
                            project,
                            file,
                            text,
                        });
                    }
                    if let Some(file) = settled.saved {
                        let project = card.project;
                        let file = SavedFile::ClaudeMd(file);
                        let _ = self
                            .updates
                            .send(Update::InstructionsSaved { project, file });
                    }
                    return settled.problem.map_or(Ok(()), Err);
                }
                if matches!(card.change, Proposed::Agent { .. }) {
                    let settled = self.hosting(&session)?.settle_agent(&card, answer);
                    let said = LiveSession::project_answer(&request_id, &id, &settled.outcome);
                    self.apply(&session, vec![said]);
                    if let Some((file, text)) = settled.edit {
                        let project = card.project.clone();
                        let _ = self.updates.send(Update::AgentEdit {
                            project,
                            file,
                            text,
                        });
                    }
                    if let Some(file) = settled.saved {
                        let project = card.project;
                        let file = SavedFile::Agent(file);
                        let _ = self
                            .updates
                            .send(Update::InstructionsSaved { project, file });
                    }
                    return settled.problem.map_or(Ok(()), Err);
                }
                if matches!(card.change, Proposed::Skill { .. }) {
                    let settled = self.hosting(&session)?.settle_skill(&card, answer);
                    let said = LiveSession::project_answer(&request_id, &id, &settled.outcome);
                    self.apply(&session, vec![said]);
                    if let Some((file, text)) = settled.edit {
                        let project = card.project.clone();
                        let _ = self.updates.send(Update::SkillEdit {
                            project,
                            file,
                            text,
                        });
                    }
                    if let Some(file) = settled.saved {
                        let project = card.project;
                        let file = SavedFile::Skill(file);
                        let _ = self
                            .updates
                            .send(Update::InstructionsSaved { project, file });
                    }
                    return settled.problem.map_or(Ok(()), Err);
                }
                let settled =
                    project_tools::settle(&mut store.lock(), &card.project, &card.change, accept);
                let answer = LiveSession::project_answer(&request_id, &id, &settled.outcome);
                self.apply(&session, vec![answer]);
                if let Some(notes) = settled.saved {
                    let project = card.project;
                    let _ = self.updates.send(Update::Notes { project, notes });
                }
                settled.problem.map_or(Ok(()), Err)
            }
            Command::Interrupt(session) => {
                if let Some(entry) = self.entries.get_mut(&session)
                    && let Some(codex) = entry.codex.as_mut()
                {
                    let effects = codex.interrupt(&mut entry.live, now)?;
                    self.apply_codex(&session, effects);
                    return Ok(());
                }
                if let Some(entry) = self.entries.get_mut(&session)
                    && let Some(agy) = entry.agy.as_mut()
                {
                    let effects = agy.interrupt(&mut entry.live, now)?;
                    self.apply_agy(&session, effects);
                    return Ok(());
                }
                let effects = self.running(&session)?.interrupt(now)?;
                self.apply(&session, effects);
                Ok(())
            }
            Command::SetModel(session, model) => {
                if self.agy_entry(&session).is_some() {
                    return self.agy_option(&session, "model", model);
                }
                if let Some(entry) = self.codex_entry(&session) {
                    // Another model starts at its own default effort: the one picked may be one
                    // it does not take (7b.29 review finding 6). Another than the one it runs on,
                    // picked or not (re-review RR3).
                    let on = entry
                        .target
                        .model
                        .as_deref()
                        .or(entry.live.state.model.as_deref());
                    let other = on != Some(model.as_str());
                    entry.target.model = Some(model.clone());
                    if other {
                        entry.target.effort = None;
                        entry.live.state.effort = None;
                    }
                    if let Some(codex) = entry.codex.as_mut() {
                        codex.settings_mut().model = Some(model.clone());
                        if other {
                            codex.settings_mut().effort = None;
                        }
                    }
                    entry.live.state.model = Some(model);
                    entry.live.changed = true;
                    return Ok(());
                }
                if let Ok(live) = self.running(&session) {
                    let effects = live.set_model(&model, now);
                    self.apply(&session, effects);
                } else if let Some(target) = self.starting(&session) {
                    target.model = Some(model);
                }
                // Asleep, the composer's choice goes with the next start (`Target::model`).
                Ok(())
            }
            Command::SetEffort(session, level) => {
                if self.agy_entry(&session).is_some() {
                    return self.agy_option(&session, "thought_level", level);
                }
                if let Some(entry) = self.codex_entry(&session) {
                    entry.target.effort = Some(level.clone());
                    if let Some(codex) = entry.codex.as_mut() {
                        codex.settings_mut().effort = Some(level.clone());
                    }
                    entry.live.state.effort = Some(level);
                    entry.live.changed = true;
                    return Ok(());
                }
                if let Ok(live) = self.running(&session) {
                    let effects = live.set_effort(&level, now);
                    self.apply(&session, effects);
                } else if let Some(target) = self.starting(&session) {
                    target.effort = Some(level);
                }
                // Asleep, the composer's choice goes with the next start (`Target::effort`).
                Ok(())
            }
            Command::ReadEffort(session) => {
                if let Ok(live) = self.running(&session) {
                    let effects = live.read_effort(now);
                    self.apply(&session, effects);
                }
                Ok(())
            }
            Command::ReadContext(session) => {
                let effects = self.running(&session)?.read_context(now);
                self.apply(&session, effects);
                Ok(())
            }
            Command::SetRemote(session, enabled, name) => {
                let effects = self.running(&session)?.set_remote(enabled, name, now);
                self.apply(&session, effects);
                Ok(())
            }
            Command::SetMode(session, mode) => {
                if self.agy_entry(&session).is_some() {
                    return self.agy_option(&session, "mode", mode);
                }
                if let Some(entry) = self.codex_entry(&session) {
                    let preset = Preset::named(&mode)
                        .ok_or_else(|| format!("{mode} is not one of Codex's presets."))?;
                    entry.target.mode = Some(mode.clone());
                    if let Some(codex) = entry.codex.as_mut() {
                        codex.set_preset(preset);
                    }
                    entry.live.state.mode = Some(mode);
                    entry.live.changed = true;
                    return Ok(());
                }
                if let Ok(live) = self.running(&session) {
                    let effects = live.set_mode(&mode, now);
                    self.apply(&session, effects);
                } else if let Some(target) = self.starting(&session) {
                    target.mode = Some(mode);
                }
                Ok(())
            }
            Command::Stop(session) => {
                self.stop(&session, now);
                Ok(())
            }
            Command::Restart(target) => self.restart(target, now),
            Command::PastLimit(target, answer) => {
                let _ = answer.send(self.past_limit(&target));
                Ok(())
            }
            Command::AllowPastLimit(target) => {
                if let Some((of, model)) = self.draws_on(&target) {
                    let reached = self.reached(Line::HardStop, of, model.as_deref());
                    let past = self.past_limits.entry(target.session.clone()).or_default();
                    past.fresh(reached, &self.readings, of, model.as_deref(), now_ms());
                }
                if let Some(entry) = self.entries.get_mut(&target.session) {
                    entry.past_stop = false;
                }
                Ok(())
            }
            Command::CancelQueued {
                session,
                message,
                answer,
            } => {
                let effects = self.running(&session)?.cancel_queued(&message, now)?;
                self.withdrawals.insert((session.clone(), message), answer);
                self.apply(&session, effects);
                Ok(())
            }
            Command::Joined(session, messages) => {
                self.joined(&session, &messages, now, false);
                Ok(())
            }
            Command::SendNow(session, message) => {
                let effects = self.running(&session)?.send_now(&message, now)?;
                self.apply(&session, effects);
                Ok(())
            }
            Command::EndAll => {
                let sessions: Vec<String> = self.entries.keys().cloned().collect();
                for session in sessions {
                    // The user agreed to stop what runs (the close question): a turn under way
                    // is stopped first, so the process ends on its closed stdin at once instead
                    // of finishing the turn past the grace.
                    let working = self
                        .entries
                        .get(&session)
                        .is_some_and(|e| matches!(e.live.state.turn, super::Turn::Working { .. }));
                    if working
                        && let Ok(effects) =
                            self.running(&session).and_then(|live| live.interrupt(now))
                    {
                        self.apply(&session, effects);
                    }
                    self.stop(&session, now);
                }
                Ok(())
            }
        }
    }

    fn entry(&mut self, session: &str) -> Result<&mut Entry, String> {
        self.entries
            .get_mut(session)
            .ok_or_else(|| format!("No process has run for session {session}."))
    }

    /// A Codex session's entry: a model, an effort or a preset picked goes to its next turn
    /// (7b.29), whether its process runs, starts or sleeps.
    fn codex_entry(&mut self, session: &str) -> Option<&mut Entry> {
        self.entries
            .get_mut(session)
            .filter(|e| e.codex.is_some() || e.target.engine == Some(Engine::Codex))
    }

    /// An Antigravity session's entry (7b.38), whether its process runs, starts or sleeps.
    fn agy_entry(&mut self, session: &str) -> Option<&mut Entry> {
        self.entries
            .get_mut(session)
            .filter(|e| e.agy.is_some() || e.target.engine == Some(Engine::Antigravity))
    }

    /// One of an Antigravity session's config options picked (7b.38): sent now while its session
    /// is open, else kept for its next start.
    fn agy_option(&mut self, session: &str, config: &str, value: String) -> Result<(), String> {
        let Some(entry) = self.agy_entry(session) else {
            return Err("The session is not an Antigravity one.".into());
        };
        match config {
            "model" => entry.target.model = Some(value.clone()),
            "thought_level" => entry.target.effort = Some(value.clone()),
            _ => entry.target.mode = Some(value.clone()),
        }
        let effects = match entry.agy.as_mut() {
            Some(agy) => agy.set_option(&mut entry.live, config, &value),
            None => {
                match config {
                    "model" => entry.live.state.model = Some(value),
                    "thought_level" => entry.live.state.effort = Some(value),
                    _ => entry.live.state.mode = Some(value),
                }
                entry.live.changed = true;
                Vec::new()
            }
        };
        self.apply_agy(session, effects);
        Ok(())
    }

    /// The live state of a session whose process runs.
    fn running(&mut self, session: &str) -> Result<&mut LiveSession, String> {
        let entry = self.entry(session)?;
        if entry.child.is_none() {
            return Err("The session has no process running.".into());
        }
        // What a Codex session takes is routed before this (7b.28): a message, Stop, a card.
        if entry.codex.is_some() {
            return Err("A Codex session does not take that in this version of Hive.".into());
        }
        if entry.agy.is_some() {
            return Err(
                "An Antigravity session does not take that in this version of Hive.".into(),
            );
        }
        Ok(&mut entry.live)
    }

    /// The live state of a session whose process runs, for what Hive's tools wait on: a preview
    /// call's result, a site, agent or proposal card's answer. A Codex session's calls on them run
    /// as a Claude session's (7b.30), so either engine's is taken.
    fn hosting(&mut self, session: &str) -> Result<&mut LiveSession, String> {
        let entry = self.entry(session)?;
        if entry.child.is_none() {
            return Err("The session has no process running.".into());
        }
        Ok(&mut entry.live)
    }

    /// The target of a session whose process is being checked before it starts: a model or mode
    /// chosen now goes with the start (review R9).
    fn starting(&mut self, session: &str) -> Option<&mut Target> {
        let entry = self.entries.get_mut(session)?;
        (entry.child.is_none() && entry.live.state.process == Process::Starting)
            .then_some(&mut entry.target)
    }

    /// Starts the session's process unless one runs or is starting.
    fn ensure(&mut self, mut target: Target, now: Instant) -> Result<(), String> {
        let session = target.session.clone();
        // An agent's limits are the engine's alone (the UI's target names none): one started
        // again from its tab keeps them (7b.27 review finding 1).
        if let Some(kept) = self.entries.get(&session).map(|e| &e.target)
            && kept.agent_of.is_some()
            && target.agent_of.is_none()
        {
            target.agent_of = kept.agent_of.clone();
            target.tools = kept.tools.clone();
            target.mode = kept.mode.clone();
            if target.local.is_none() {
                target.local = kept.local.clone();
                target.local_env = kept.local_env.clone();
            }
        }
        let open = self.open_sites.contains(&session);
        let agents_allowed = self.agent_sessions.contains(&session);
        let entry = self.entries.entry(session.clone()).or_insert_with(|| {
            let mut live = LiveSession::new(&session, now);
            live.set_any_host(open);
            live.any_agent = agents_allowed;
            Entry {
                live,
                codex: None,
                agy: None,
                child: None,
                target: target.clone(),
                held: Vec::new(),
                limits_told: Default::default(),
                past_stop: false,
                stopped_at: None,
            }
        });
        entry.live.last_used = now;
        let running = entry.child.is_some() || entry.live.state.process == Process::Starting;
        // A server or an engine picked after the process started (the composer's focus warms it
        // first) is a different process: before any turn it starts again on the new target;
        // after one, the session's server and engine are its own (7b.26 review findings 1 and
        // 4; 7b.29 for the engine).
        if running && (entry.target.local != target.local || entry.target.engine != target.engine) {
            // A message on its way counts too, before its turn has begun (re-review RR2).
            if entry.live.state.turns > 0 || entry.live.owes_a_turn() {
                return Err(
                    "This session's model server is its own once a turn has run. \
                     Continue on another model to change it."
                        .into(),
                );
            }
            self.stop(&session, now);
            return self.ensure(target, now);
        }
        if running {
            return Ok(());
        }
        entry.target = target;
        entry.live.starting();
        // A draft started again (after a failed start) has no reply yet: the last failure's
        // reason goes, so the next one is said (7b.39 third round).
        if entry.target.start == Start::New {
            entry.live.last_reply = None;
        }
        // A Codex session's process takes its thread anew each start (7b.28): a new one's for a
        // draft (whose first message starts it, 7b.29), or the session's own. Codex has no
        // listing of where a thread is live, so none is checked.
        if entry.target.engine == Some(Engine::Codex) {
            let begin = if entry.target.start == Start::New {
                Begin::Start
            } else {
                Begin::Resume(session.clone())
            };
            let settings = codex_settings(&entry.target);
            entry.live.state.model = settings.model.clone();
            entry.live.state.effort = settings.effort.clone();
            entry.live.state.mode = Some(settings.preset.name().to_owned());
            let mut codex = CodexSession::new(begin, &entry.target.cwd, settings);
            codex.set_refresh(self.config.codex_refresh);
            entry.codex = Some(codex);
            return self.spawn(&session, now);
        }
        entry.codex = None;
        // An Antigravity session's process takes its session anew each start (7b.38): a new one
        // for a draft (whose first message opens it), or the session's own, loaded and replayed
        // into a fresh log. agy keeps no listing of where a session is live, so none is checked.
        if entry.target.engine == Some(Engine::Antigravity) {
            let begin = match &entry.target.start {
                Start::New => AgyBegin::New,
                // A fork (7b.39, agy 1.5.23+): session/fork on the session it copies.
                Start::Fork { from } => AgyBegin::Fork(from.clone()),
                Start::Resume => AgyBegin::Load(session.clone()),
            };
            let settings = AgySettings {
                model: entry.target.model.clone(),
                thought: entry.target.effort.clone(),
                mode: entry.target.mode.clone(),
            };
            entry.live.state.model = settings.model.clone();
            entry.live.state.effort = settings.thought.clone();
            entry.live.state.mode = settings.mode.clone();
            // A session opened this run keeps its log: its rows stay, and a load replays nothing
            // into it again; else a fresh one.
            let log = match &entry.target.start {
                Start::New => crate::agy::Log::new(),
                // A fork shows the rows it copies (Hive's own copy; agy replays nothing, a13), its
                // own rows written after them.
                Start::Fork { from } => crate::agy::Log::from_bytes(
                    self.config
                        .agy_logs
                        .get(from)
                        .map(|l| l.from(0))
                        .unwrap_or_default(),
                ),
                Start::Resume => self.config.agy_logs.get(&session).unwrap_or_default(),
            };
            self.config.agy_logs.insert(&session, log.clone());
            entry.agy = Some(AgySession::new(begin, &entry.target.cwd, settings, log));
            return self.spawn(&session, now);
        }
        entry.agy = None;
        if entry.target.start == Start::Resume && self.config.check_before_resume {
            let program = self.config.program.clone();
            let env = self.config.env.clone();
            let guessing = self.config.guess_live;
            let internal = self.internal.clone();
            tokio::spawn(async move {
                let live = live::poll(&program, &env).await;
                let live = if guessing { live::guess(live) } else { live };
                let _ = internal.send(Internal::Checked { session, live });
            });
            return Ok(());
        }
        self.spawn(&session, now)
    }

    fn internal(&mut self, message: Internal) {
        let (session, live) = match message {
            Internal::Checked { session, live } => (session, live),
            Internal::Key {
                parent,
                request_id,
                id,
                start,
                key,
            } => return self.key_read(parent, request_id, id, *start, key),
            Internal::CodexModels {
                parent,
                request_id,
                id,
                models,
            } => {
                if !self.key_reads.remove(&(parent.clone(), id.to_string())) {
                    return;
                }
                let agy = self.agy_models();
                let text =
                    agent_runs::models_text(&self.local_servers, Some(&models), agy.as_deref());
                return self.answer_run(&parent, &request_id, &id, Outcome::Text(text));
            }
        };
        let pids = super::own_pids(&self.shared.pids.lock().clone(), &session);
        let Some(entry) = self.entries.get_mut(&session) else {
            return;
        };
        if entry.child.is_some() || entry.live.state.process != Process::Starting {
            return;
        }
        let why = match live.whereabouts(&session, &pids) {
            Whereabouts::Elsewhere { .. } => Some((
                "This session is live in another window, so Hive did not resume it. Fork it to \
                 go on in Hive.",
                Refusal::Elsewhere,
            )),
            Whereabouts::Unknown if !entry.target.resume_unknown => Some((
                "Live status is unknown, so Hive did not resume this session. Resume it anyway \
                 to go on.",
                Refusal::Unknown,
            )),
            _ => None,
        };
        match why {
            Some((why, refusal)) => {
                entry.held.clear();
                entry.live.state.sent.clear();
                entry.live.refused(why.to_owned(), Some(refusal));
            }
            None => {
                // A failure is in the session's notice.
                let _ = self.spawn(&session, Instant::now());
            }
        }
        // An agent refused here has no line or end of a process to say so (re-review 2).
        if self.runs.contains_key(&session) {
            self.settle_runs(Instant::now());
        }
    }

    fn spawn(&mut self, session: &str, now: Instant) -> Result<(), String> {
        if self.entries.get(session).is_some_and(|e| e.codex.is_some()) {
            return self.spawn_codex(session, now);
        }
        if self.entries.get(session).is_some_and(|e| e.agy.is_some()) {
            return self.spawn_agy(session, now);
        }
        // Room on its local server, made only now that it starts (7b.31 review finding 2): after
        // every refusal, a resume's live check among them, so nothing stops for a start that
        // never comes. Refused, it reads as a start that failed.
        let target = self.entries.get(session).expect("ensured").target.clone();
        if let Err(why) = self.room_on_server(&target, now) {
            let entry = self.entries.get_mut(session).expect("ensured");
            entry.held.clear();
            entry.live.state.sent.clear();
            entry.live.refused(why.clone(), Some(Refusal::Failed));
            return Err(why);
        }
        let agents = self.agents_to_run_on();
        let entry = self.entries.get_mut(session).expect("ensured");
        let options = spawn_options(
            &self.config,
            &entry.target,
            self.subscription,
            self.artifacts,
            self.suggestions,
        );
        let child = match self.driver.spawn(&options) {
            Ok(child) => child,
            Err(e) => {
                let why = format!("Hive could not start claude: {e}");
                entry.held.clear();
                entry.live.state.sent.clear();
                entry.live.refused(why.clone(), Some(Refusal::Failed));
                return Err(why);
            }
        };
        let pid = child.pid();
        self.children.insert(child.id(), session.to_owned());
        self.shared.pids.lock().insert(pid, session.to_owned());
        // Started with `--effort`, the process runs at that level (p30); otherwise it is unknown
        // until read.
        entry.live.state.effort = entry.target.effort.clone();
        entry.live.state.local = entry.target.local.clone();
        // An agent may start or drive none of its own (item 264).
        entry.live.is_agent = entry.target.agent_of.is_some();
        entry.live.state.agent_of = entry.target.agent_of.clone();
        // An agent is served its message for its parent, whatever its tools (p56, 2026-12-20).
        entry.live.agent_server = self.config.host_tools && entry.live.is_agent;
        // The project's tools are served on the project's notes, once the store is here.
        entry.live.notes_at = entry.target.project.clone().zip(self.notes.clone());
        entry.live.tasks = self.tasks.clone().filter(|_| self.task_lists);
        entry.live.inbox = self.inbox.clone();
        entry.live.features = self.features;
        entry.live.agent_tools = agents;
        entry.live.chat = entry.target.chat;
        entry.live.own_files = Some(crate::preview_tools::files_host(std::path::Path::new(
            &entry.target.cwd,
        )));
        entry.live.claude_md_at = self.editors.clone().map(|e| (entry.target.cwd.clone(), e));
        let mut effects =
            entry
                .live
                .spawned(pid, hosted(self.config.host_tools, &entry.target), now);
        effects.extend(
            std::mem::take(&mut entry.held)
                .into_iter()
                .map(Effect::Send),
        );
        entry.child = Some(child);
        self.apply(session, effects);
        self.pool(now);
        Ok(())
    }

    /// Starts a Codex session's `codex app-server` (7b.28).
    fn spawn_codex(&mut self, session: &str, now: Instant) -> Result<(), String> {
        let agents = self.agents_to_run_on();
        let entry = self.entries.get_mut(session).expect("ensured");
        let mut options = CodexSpawn::new(self.config.codex_program.clone(), &entry.target.cwd);
        options.env = self.config.env.clone();
        let child = match self.driver.spawn_codex(&options) {
            Ok(child) => child,
            Err(e) => {
                let why = format!("Hive could not start codex: {e}");
                entry.live.state.sent.clear();
                entry.live.refused(why.clone(), Some(Refusal::Failed));
                return Err(why);
            }
        };
        let pid = child.pid();
        self.children.insert(child.id(), session.to_owned());
        self.shared.pids.lock().insert(pid, session.to_owned());
        entry.live.last_used = now;
        // Hive's tools are served as a Claude session's are (7b.30): on the project's notes and
        // editors, the session's own folder's files allowed; an agent gets none of them, only
        // its message for its parent (2026-12-16).
        entry.live.is_agent = entry.target.agent_of.is_some();
        entry.live.state.agent_of = entry.target.agent_of.clone();
        entry.live.notes_at = entry.target.project.clone().zip(self.notes.clone());
        entry.live.tasks = self.tasks.clone().filter(|_| self.task_lists);
        entry.live.inbox = self.inbox.clone();
        entry.live.features = self.features;
        entry.live.agent_tools = agents;
        entry.live.chat = entry.target.chat;
        entry.live.own_files = Some(crate::preview_tools::files_host(std::path::Path::new(
            &entry.target.cwd,
        )));
        entry.live.claude_md_at = self.editors.clone().map(|e| (entry.target.cwd.clone(), e));
        let mut tools = Vec::new();
        // An agent is served only `agent_tools`: its message for its parent, and its limits.
        if self.config.host_tools && entry.live.is_agent {
            tools.push(crate::agent_tools::codex_tools());
        }
        if hosted(self.config.host_tools, &entry.target) && !entry.live.is_agent {
            if entry.live.features.preview {
                tools.push(crate::preview_tools::codex_tools());
            }
            if entry.live.notes_at.is_some() {
                tools.push(crate::project_tools::codex_tools_for(
                    entry.live.served(),
                    entry.live.chat,
                ));
            }
        }
        let effects = match entry.codex.as_mut() {
            Some(codex) => {
                codex.set_tools(tools);
                codex.spawned(&mut entry.live, pid)
            }
            None => Vec::new(),
        };
        entry.child = Some(child);
        self.apply_codex(session, effects);
        self.pool(now);
        Ok(())
    }

    /// Starts an Antigravity session's `agy acp` (7b.38), telemetry off.
    fn spawn_agy(&mut self, session: &str, now: Instant) -> Result<(), String> {
        let entry = self.entries.get_mut(session).expect("ensured");
        let mut options = AgySpawn::new(self.config.agy_program.clone(), &entry.target.cwd);
        options.env = self.config.env.clone();
        let child = match self.driver.spawn_agy(&options) {
            Ok(child) => child,
            Err(e) => {
                let why = format!("Hive could not start agy: {e}");
                entry.live.state.sent.clear();
                entry.live.refused(why.clone(), Some(Refusal::Failed));
                return Err(why);
            }
        };
        let pid = child.pid();
        self.children.insert(child.id(), session.to_owned());
        self.shared.pids.lock().insert(pid, session.to_owned());
        entry.live.last_used = now;
        // Hive's tools are served as a Claude session's are: on the project's notes and editors,
        // the session's own folder's files allowed; reached through the bridge (7b.38). An agent
        // gets none of them.
        entry.live.is_agent = entry.target.agent_of.is_some();
        entry.live.state.agent_of = entry.target.agent_of.clone();
        entry.live.notes_at = entry.target.project.clone().zip(self.notes.clone());
        entry.live.tasks = self.tasks.clone().filter(|_| self.task_lists);
        entry.live.inbox = self.inbox.clone();
        entry.live.features = self.features;
        entry.live.chat = entry.target.chat;
        // The agent tools while there is something to run an agent on, as for any session (7b.39;
        // until then off, review finding 3). An agent gets none, as `is_agent` keeps.
        let agents = !entry.live.is_agent && self.agents_to_run_on();
        let entry = self.entries.get_mut(session).expect("ensured");
        entry.live.agent_tools = agents;
        entry.live.own_files = Some(crate::preview_tools::files_host(std::path::Path::new(
            &entry.target.cwd,
        )));
        entry.live.claude_md_at = self.editors.clone().map(|e| (entry.target.cwd.clone(), e));
        let mut servers = Vec::new();
        if let Some(bridge) = &self.config.bridge
            && hosted(self.config.host_tools, &entry.target)
        {
            let token = hive_protocol::acp::bridge_token();
            self.bridge_tokens.retain(|_, s| s.as_str() != session);
            self.bridge_tokens.insert(token.clone(), session.to_owned());
            let mut named = Vec::new();
            if entry.live.is_agent {
                // An agent is served only `agent_tools`: its message for its parent, and its limits.
                named.push(crate::agent_tools::SERVER);
            } else {
                if entry.live.features.preview {
                    named.push(crate::preview_tools::SERVER);
                }
                if entry.live.notes_at.is_some() {
                    named.push(crate::project_tools::SERVER);
                }
            }
            self.bridge_servers
                .retain(|t, _| self.bridge_tokens.contains_key(t));
            self.bridge_servers.insert(token.clone(), named.clone());
            for server in named {
                servers.push(hive_protocol::acp::bridge_server(
                    server,
                    &bridge.program,
                    &bridge.pipe,
                    &token,
                ));
            }
        }
        let effects = match entry.agy.as_mut() {
            Some(agy) => {
                agy.set_servers(servers);
                agy.spawned(&mut entry.live, pid)
            }
            None => Vec::new(),
        };
        entry.child = Some(child);
        self.apply_agy(session, effects);
        self.pool(now);
        Ok(())
    }

    /// What an Antigravity session's state machine asks for (7b.38).
    fn apply_agy(&mut self, session: &str, effects: Vec<AgyEffect>) {
        let now = Instant::now();
        let mut key = session.to_owned();
        let mut failed: Option<String> = None;
        for effect in effects {
            let Some(entry) = self.entries.get_mut(&key) else {
                return;
            };
            match effect {
                AgyEffect::Send(line) => {
                    let sent = entry
                        .child
                        .as_ref()
                        .is_some_and(|c| c.send_acp(&line).is_ok());
                    if !sent {
                        entry.live.state.notice =
                            Some("The agy process stopped taking input.".into());
                        entry.live.changed = true;
                    }
                }
                AgyEffect::Text(delta) => {
                    if let Some(state) = self.shared.states.lock().get_mut(&delta.session) {
                        delta.apply_to(state);
                    }
                    delta.apply_to(&mut entry.live.state);
                    let _ = self.updates.send(Update::Text(delta));
                }
                AgyEffect::Grew => entry.live.follow_now(now),
                AgyEffect::Session(id) => {
                    let cwd = entry.target.cwd.clone();
                    // A draft's session is named: the session is agy's from now. Only a new one's:
                    // a loaded session is the one asked for.
                    if key != id && matches!(entry.target.start, Start::New | Start::Fork { .. }) {
                        self.config.agy_logs.rename(&key, &id);
                        self.rekey(&key, &id);
                        // An agent's draft: its run, its row and its start go by agy's id (7b.39).
                        self.codex_agent_named(&key, &id, now);
                        key = id.clone();
                    }
                    let _ = self.updates.send(Update::AgySession {
                        session: id,
                        cwd,
                        title: None,
                    });
                }
                AgyEffect::Options(options) => {
                    let choices = crate::agy_sessions::AgyChoices::read(&options);
                    if !choices.is_empty() {
                        let _ = self.updates.send(Update::AgyChoices(choices));
                    }
                }
                AgyEffect::Settled => {
                    // Counted before it goes, so a shell that has saved as many saved this one.
                    self.shared
                        .agy_settled
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let _ = self.updates.send(Update::AgyLog {
                        session: key.clone(),
                    });
                }
                AgyEffect::Title(title) => {
                    let _ = self.updates.send(Update::AgySession {
                        session: key.clone(),
                        cwd: entry.target.cwd.clone(),
                        title: Some(title),
                    });
                }
                AgyEffect::Failed(why) => {
                    entry.live.refused(why.clone(), Some(Refusal::Failed));
                    failed = Some(why);
                }
            }
        }
        if let Some(why) = &failed {
            // An agent's caller hears agy's reason, before the stop's own word (7b.39 review
            // finding 7).
            self.codex_agent_failed(&key, why);
            self.stop(&key, now);
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.live.changed = true;
            }
        }
    }

    /// What a Codex session's state machine asks for (7b.28).
    fn apply_codex(&mut self, session: &str, effects: Vec<CodexEffect>) {
        let now = Instant::now();
        let mut key = session.to_owned();
        let mut failed = None;
        let mut joined = Vec::new();
        for effect in effects {
            let Some(entry) = self.entries.get_mut(&key) else {
                return;
            };
            match effect {
                CodexEffect::Send(line) => {
                    let sent = entry
                        .child
                        .as_ref()
                        .is_some_and(|c| c.send_codex(&line).is_ok());
                    if !sent {
                        entry.live.state.notice =
                            Some("The codex process stopped taking input.".into());
                        entry.live.changed = true;
                    }
                }
                CodexEffect::Text(delta) => {
                    if let Some(state) = self.shared.states.lock().get_mut(&delta.session) {
                        delta.apply_to(state);
                    }
                    delta.apply_to(&mut entry.live.state);
                    let _ = self.updates.send(Update::Text(delta));
                }
                CodexEffect::Grew => entry.live.follow_now(now),
                CodexEffect::Thread(thread) => {
                    // A draft's thread is named: the session is the thread from now (7b.29). Only
                    // a start's: a resumed session is the one the index lists, whatever id its
                    // answer names (7b.29 review finding 7).
                    if key != thread && entry.target.start == Start::New {
                        self.rekey(&key, &thread);
                        self.codex_agent_named(&key, &thread, now);
                        key = thread;
                    }
                }
                CodexEffect::Failed(why) => {
                    entry.live.refused(why.clone(), Some(Refusal::Failed));
                    failed = Some(why);
                }
                CodexEffect::Usage(usage) => {
                    let _ = self.updates.send(Update::CodexUsage(usage));
                }
                // What the process listed stands for the run, and the picker shows it (7b.31).
                CodexEffect::Models(models) => {
                    self.codex_models.refreshed(models.clone());
                    let _ = self.updates.send(Update::CodexModels(models));
                }
                CodexEffect::Sandboxed => {
                    let name = Preset::Sandboxed.name().to_owned();
                    entry.target.mode = Some(name.clone());
                    entry.live.state.mode = Some(name);
                    entry.live.changed = true;
                }
                // A call on Hive's tools runs as a Claude session's (7b.30); its answer comes
                // back through `apply`, which turns it into Codex's.
                CodexEffect::Tool {
                    server,
                    request_id,
                    message,
                } => {
                    let effects = entry.live.host_message(&server, &request_id, &message);
                    self.apply(&key, effects);
                }
                CodexEffect::Joined { uuid, ended } => joined.push((uuid, ended)),
            }
        }
        for (message, ended) in joined {
            self.joined(&key, &[message], now, ended);
        }
        if let Some(why) = &failed {
            self.codex_agent_failed(&key, why);
        }
        if failed.is_some() {
            // A draft's start that failed stays the draft's, its message given back as a Claude
            // session's is (7b.29): its next send starts a thread again.
            self.stop(&key, now);
            if let Some(entry) = self.entries.get_mut(&key) {
                // The stop's own word is not the reason.
                entry.live.changed = true;
            }
        }
    }

    /// A new Codex session takes the id Codex named its thread by (7b.28): its entry, its child
    /// and its process are filed under it from now on, and its state is published under it.
    /// The draft's own state goes, and the UI hears of the rename first, so its tab follows
    /// (7b.29).
    fn rekey(&mut self, old: &str, new: &str) {
        let Some(mut entry) = self.entries.remove(old) else {
            return;
        };
        self.shared.states.lock().remove(old);
        let _ = self.updates.send(Update::Renamed {
            from: old.to_owned(),
            to: new.to_owned(),
        });
        entry.live.state.session = new.to_owned();
        entry.target.session = new.to_owned();
        entry.target.start = Start::Resume;
        entry.live.changed = true;
        for owner in self.children.values_mut() {
            if owner == old {
                *owner = new.to_owned();
            }
        }
        for owner in self.bridge_tokens.values_mut() {
            if owner == old {
                *owner = new.to_owned();
            }
        }
        for (owner, _, _) in self.bridge_waits.values_mut() {
            if owner == old {
                *owner = new.to_owned();
            }
        }
        for owner in self.shared.pids.lock().values_mut() {
            if owner == old {
                *owner = new.to_owned();
            }
        }
        if let Some(past) = self.past_limits.remove(old) {
            self.past_limits.insert(new.to_owned(), past);
        }
        self.entries.insert(new.to_owned(), entry);
    }

    fn apply(&mut self, session: &str, effects: Vec<Effect>) {
        let Some(entry) = self.entries.get_mut(session) else {
            return;
        };
        // The CLI's word on a withdrawal, told once the state it changed is published, so the
        // caller reads the message gone (as every call's state is published before its answer).
        let mut answers = Vec::new();
        let mut runs = Vec::new();
        let mut cancelled = Vec::new();
        let mut wrote = Vec::new();
        let mut unlimited = Vec::new();
        for effect in effects {
            match effect {
                // A session's own limits are its engine's; on the user's own server it has none.
                Effect::Limits { request_id, of } => match of.or(entry.limits_of()) {
                    Some(of) => {
                        let _ = self.updates.send(Update::LimitsAsked {
                            session: session.to_owned(),
                            request_id,
                            of,
                        });
                    }
                    None => unlimited.push(request_id),
                },
                Effect::Run {
                    request_id,
                    id,
                    call,
                } => runs.push((request_id, id, call)),
                Effect::RunCancelled { id } => cancelled.push(id),
                Effect::ToParent {
                    request_id,
                    id,
                    text,
                } => wrote.push((request_id, id, text)),
                // A Codex session's line is only ever a tool call's answer, in Codex's terms
                // (7b.30); anything else is said, never sent to a process that cannot read it.
                // An Antigravity session's line is only ever a tool server's answer to a bridge
                // (7b.38), which goes back to that bridge.
                Effect::Send(line) if entry.agy.is_some() => {
                    let Outbound::Answer(answer) = &line else {
                        entry.live.state.notice =
                            Some("Hive had a Claude line for an Antigravity session.".into());
                        entry.live.changed = true;
                        continue;
                    };
                    let Some((_, conn, id)) = self.bridge_waits.remove(&answer.request_id) else {
                        continue;
                    };
                    let message = match &answer.body {
                        hive_protocol::control::AnswerBody::Mcp(reply) => reply.clone(),
                        hive_protocol::control::AnswerBody::Error(why) => serde_json::json!({
                            "jsonrpc": "2.0", "id": id,
                            "error": {"code": -32603, "message": why},
                        }),
                        _ => serde_json::json!({
                            "jsonrpc": "2.0", "id": id,
                            "error": {"code": -32603, "message": "Hive had no answer for this line."},
                        }),
                    };
                    let _ = self.updates.send(Update::BridgeReply { conn, message });
                }
                Effect::Send(line) if entry.codex.is_some() => {
                    let codex = entry.codex.as_mut().expect("checked");
                    let answer = match &line {
                        Outbound::Answer(answer) => codex.tool_answer(answer),
                        _ => Err("Hive had a Claude line for a Codex session.".into()),
                    };
                    let sent = match answer {
                        Ok(Some(out)) => entry.child.as_ref().map(|c| c.send_codex(&out).is_ok()),
                        Ok(None) => Some(true),
                        Err(why) => {
                            entry.live.state.notice = Some(why);
                            entry.live.changed = true;
                            Some(true)
                        }
                    };
                    if sent != Some(true) {
                        entry.live.state.notice =
                            Some("The codex process stopped taking input.".into());
                        entry.live.changed = true;
                    }
                }
                Effect::Send(line) => match &entry.child {
                    Some(child) => {
                        if child.send(&line).is_err() {
                            entry.live.state.notice =
                                Some("The claude process stopped taking input.".into());
                            entry.live.changed = true;
                        }
                    }
                    None => entry.held.push(line),
                },
                Effect::Text(delta) => {
                    // A delta publishes no state, for what that would cost at each one; the state a
                    // reloading UI reads keeps up with it all the same (item 131).
                    if let Some(state) = self.shared.states.lock().get_mut(&delta.session) {
                        delta.apply_to(state);
                    }
                    let _ = self.updates.send(Update::Text(delta));
                }
                Effect::Context(usage) => {
                    let breakdown = ContextBreakdown::read(session, &usage, now_ms());
                    let _ = self.updates.send(Update::Context(Box::new(breakdown)));
                }
                Effect::Inbox(open) => {
                    let _ = self.updates.send(Update::Inbox(open));
                }
                Effect::Tasks { project, list } => {
                    let _ = self.updates.send(Update::Tasks { project, list });
                }
                Effect::Usage(windows) => {
                    let seen = now_ms();
                    let _ = self
                        .updates
                        .send(Update::Usage(PlanUsage::read(&windows, seen)));
                }
                Effect::Preview {
                    request_id,
                    tool,
                    tab,
                    hosts,
                } => {
                    let call = PreviewCall {
                        session: session.to_owned(),
                        cwd: entry.target.cwd.clone(),
                        request_id,
                        tool,
                        tab,
                        hosts,
                    };
                    let _ = self.updates.send(Update::Preview(Box::new(call)));
                }
                Effect::Withdrawn { message, cancelled } => {
                    if let Some(answer) = self.withdrawals.remove(&(session.to_owned(), message)) {
                        answers.push((answer, cancelled));
                    }
                }
            }
        }
        if !answers.is_empty() {
            self.publish();
            for (answer, cancelled) in answers {
                let _ = answer.send(cancelled);
            }
        }
        for id in cancelled {
            self.drop_waits(session, Some(&id));
        }
        for request_id in unlimited {
            if let Some(entry) = self.entries.get_mut(session) {
                let told = entry
                    .live
                    .limits_told(&request_id, crate::usage_limits::LOCAL.into());
                self.apply(session, told);
            }
        }
        for (request_id, id, call) in runs {
            self.run_agent(session, request_id, id, call, Instant::now());
        }
        for (request_id, id, text) in wrote {
            // A parent no longer in Hive reads no mailbox (review of 38556f3d, nit 2).
            let parent_here = self
                .runs
                .get(session)
                .is_some_and(|run| self.entries.contains_key(&run.parent));
            let outcome = match self.runs.get_mut(session).filter(|_| parent_here) {
                Some(run) => {
                    run.inbox.push(text);
                    Outcome::Text(crate::agent_tools::SENT.into())
                }
                None => {
                    Outcome::Error("No session that started you is running in Hive now.".into())
                }
            };
            self.answer_run(session, &request_id, &id, outcome);
            self.settle_runs(Instant::now());
        }
    }

    /// Answers `parent`'s agent call `request_id` (item 264).
    fn answer_run(
        &mut self,
        parent: &str,
        request_id: &str,
        id: &serde_json::Value,
        outcome: Outcome,
    ) {
        let answer = LiveSession::project_answer(request_id, id, &outcome);
        self.apply(parent, vec![answer]);
    }

    /// Runs `parent`'s agent call (item 264): allowed by its card, or one that starts nothing.
    fn run_agent(
        &mut self,
        parent: &str,
        request_id: String,
        id: serde_json::Value,
        call: AgentRunCall,
        now: Instant,
    ) {
        if let AgentRunCall::Start { model, .. } = &call
            && let Some(why) = self.over_limit(model)
        {
            self.answer_run(parent, &request_id, &id, Outcome::Error(why));
            return;
        }
        let outcome = match call {
            // Without Codex on this machine its models are none, and nothing is started for them.
            AgentRunCall::ListModels if !self.codex_models.installed() => {
                let agy = self.agy_models();
                Ok(agent_runs::models_text(
                    &self.local_servers,
                    None,
                    agy.as_deref(),
                ))
            }
            // Codex's models are read off the owner (Codex's cache, or the list a session's process
            // read, 7b.31), the call answered once they come; a parent that ends or a cancel
            // meanwhile drops it.
            AgentRunCall::ListModels => {
                self.key_reads.insert((parent.to_owned(), id.to_string()));
                let (catalog, internal) = (self.codex_models.clone(), self.internal.clone());
                let parent = parent.to_owned();
                tokio::spawn(async move {
                    let models = catalog.models().await;
                    let _ = internal.send(Internal::CodexModels {
                        parent,
                        request_id,
                        id,
                        models,
                    });
                });
                return;
            }
            AgentRunCall::Start {
                model,
                task,
                mode,
                cwd,
                wait,
            } if model.starts_with(agent_runs::CODEX_PREFIX) => {
                let model = model[agent_runs::CODEX_PREFIX.len()..].to_owned();
                match self.start_codex_agent(parent, &model, task, mode, cwd.as_deref(), now) {
                    Ok(draft) => {
                        self.codex_starts.insert(
                            draft,
                            CodexStart {
                                parent: parent.to_owned(),
                                request_id,
                                id,
                                model,
                                mode,
                                wait,
                                agy: false,
                            },
                        );
                        return;
                    }
                    Err(why) => Err(why),
                }
            }
            // An Antigravity agent (7b.39): started as a Codex one is, answered once agy names its
            // session.
            AgentRunCall::Start {
                model,
                task,
                mode,
                cwd,
                wait,
            } if model.starts_with(agent_runs::AGY_PREFIX) => {
                let model = model[agent_runs::AGY_PREFIX.len()..].to_owned();
                match self.start_agy_agent(parent, &model, task, mode, cwd.as_deref(), now) {
                    Ok(draft) => {
                        self.codex_starts.insert(
                            draft,
                            CodexStart {
                                parent: parent.to_owned(),
                                request_id,
                                id,
                                model,
                                mode,
                                wait,
                                agy: true,
                            },
                        );
                        return;
                    }
                    Err(why) => Err(why),
                }
            }
            AgentRunCall::Start {
                model,
                task,
                mode,
                cwd,
                wait,
            } => match self.agent_plan(parent, &model, task, mode, cwd.as_deref(), wait) {
                Ok(start) => {
                    // The key is read off the owner; the call is answered once it comes.
                    self.key_reads.insert((parent.to_owned(), id.to_string()));
                    let internal = self.internal.clone();
                    let parent = parent.to_owned();
                    tokio::task::spawn_blocking(move || {
                        let key = hive_platform::read_key(&start.server.id).map_err(|e| {
                            format!("The key of {} could not be read: {e}", start.server.name)
                        });
                        let _ = internal.send(Internal::Key {
                            parent,
                            request_id,
                            id,
                            start: Box::new(start),
                            key,
                        });
                    });
                    return;
                }
                Err(why) => Err(why),
            },
            AgentRunCall::Status {
                id: agent,
                reply_chars,
            } => self.owned(parent, &agent).map(|()| {
                // What it wrote, read now (2026-12-16).
                let wrote = self
                    .runs
                    .get_mut(&agent)
                    .and_then(|run| run.inbox.take_text())
                    .unwrap_or_default();
                let entry = self.entries.get(&agent);
                let view = self.view_of(parent, &agent);
                let reply = entry
                    .and_then(|e| e.live.last_reply.as_ref())
                    .map(|(r, _)| r.as_str());
                let window = view
                    .as_ref()
                    .and_then(|v| self.local_servers.iter().find(|s| s.id == v.model))
                    .map(|s| s.context);
                let context = entry.and_then(|e| e.live.context).zip(window);
                let asks = entry
                    .filter(|_| self.parent_decides(&agent))
                    .zip(view.as_ref())
                    .and_then(|(e, v)| agent_runs::asks_text(&e.live.state.cards, v.mode))
                    .unwrap_or_default();
                // Shown here, a request returns no later wait early (review finding 3).
                let open: Vec<String> = entry
                    .filter(|_| !asks.is_empty())
                    .map(|e| {
                        e.live
                            .state
                            .cards
                            .iter()
                            .map(|c| c.request_id.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(run) = self.runs.get_mut(&agent) {
                    run.shown.extend(open);
                }
                view.map_or_else(
                    || format!("Agent {agent} is not known."),
                    |v| agent_runs::status_text(&v, reply, context, reply_chars) + &asks + &wrote,
                )
            }),
            AgentRunCall::Answer {
                id: agent,
                request,
                allow,
                wait,
            } => match self
                .owned(parent, &agent)
                .and_then(|()| self.answer_for_parent(&agent, &request, allow, now))
            {
                // Waits for the reply of the turn the answer lets go on (review finding 4), where
                // one does: a background subagent's request may outlive it (7b.50, third round).
                Ok(taken) if wait.is_some() && self.entries.get(&agent).is_some_and(busy) => {
                    let chars = wait.unwrap_or(agent_runs::REPLY_CHARS);
                    // Said before the reply (re-review 4).
                    self.wait_on_saying(
                        &agent,
                        request_id,
                        id,
                        None,
                        Awaited::Reply { chars },
                        format!("{taken}\n\n"),
                        now,
                    );
                    return;
                }
                other => other,
            },
            AgentRunCall::Message {
                id: agent,
                text,
                wait,
            } => match self
                .owned(parent, &agent)
                .and_then(|()| self.message_agent(&agent, text, now))
            {
                Ok(message) if wait.is_some() => {
                    self.owe(&agent);
                    let chars = wait.unwrap_or(agent_runs::REPLY_CHARS);
                    self.wait_on(
                        &agent,
                        request_id,
                        id,
                        Some(message),
                        Awaited::Reply { chars },
                        now,
                    );
                    return;
                }
                Ok(_) => {
                    self.owe(&agent);
                    // Its list shows it running again at once (re-review RR4).
                    self.settle_runs(now);
                    Ok(format!("Sent to agent {agent}. {}", agent_runs::TOLD_LATER))
                }
                Err(why) => Err(why),
            },
            AgentRunCall::Compact { id: agent } => {
                match self.compact_agent(parent, &agent, request_id.clone(), id.clone(), now) {
                    Ok(()) => return,
                    Err(why) => Err(why),
                }
            }
            AgentRunCall::Stop { id: agent } => self.owned(parent, &agent).map(|()| {
                if let Some(run) = self.runs.get_mut(&agent) {
                    run.stopped = true;
                }
                self.stop(&agent, now);
                self.settle_runs(now);
                format!("Agent {agent} is stopped. Its tab stays for the user to read.")
            }),
        };
        let outcome = match outcome {
            Ok(text) => Outcome::Text(text),
            Err(why) => Outcome::Error(why),
        };
        self.answer_run(parent, &request_id, &id, outcome);
    }

    /// Whether `parent` started `agent`: a session drives only its own agents.
    fn owned(&self, parent: &str, agent: &str) -> Result<(), String> {
        match self.runs.get(agent) {
            Some(run) if run.parent == parent => Ok(()),
            _ => Err(format!("This session started no agent {agent}.")),
        }
    }

    /// Whether the session that started `agent` may answer its requests (2026-12-16): in a project
    /// whose agents the user lets their parent decide for, as the setting stands now, whatever the
    /// mode it was started with (edits since 2026-12-24, read only since 2026-12-27): the parent
    /// could have started it with everything.
    fn parent_decides(&self, agent: &str) -> bool {
        let Some(entry) = self.entries.get(agent) else {
            return false;
        };
        let Some(parent) = entry.target.agent_of.as_deref() else {
            return false;
        };
        self.view_of(parent, agent).is_some()
            && entry
                .target
                .project
                .as_deref()
                .and_then(|p| self.agents_unasked.get(p))
                == Some(&crate::settings::Unasked::Parent)
    }

    /// The parent's answer to `agent`'s request `request` (2026-12-16): allow once or deny, on a
    /// permission card still open, as the user's click would; never Always allow, nor a question.
    fn answer_for_parent(
        &mut self,
        agent: &str,
        request: &str,
        allow: bool,
        now: Instant,
    ) -> Result<String, String> {
        if !self.parent_decides(agent) {
            return Err(
                "The user's project setting does not let this session answer its agents' requests."
                    .into(),
            );
        }
        let open = self.entries.get(agent).is_some_and(|e| {
            e.live
                .state
                .cards
                .iter()
                .any(|c| c.request_id == request && c.questions.is_empty())
        });
        if !open {
            return Err(format!(
                "Agent {agent} has no open request {request}: the user may have answered it."
            ));
        }
        let choice = if allow {
            super::Choice::Allow
        } else {
            super::Choice::Deny {
                message: Some("The session that started this agent denied it.".into()),
            }
        };
        self.command(Command::Answer {
            session: agent.to_owned(),
            request_id: request.to_owned(),
            choice,
        })?;
        // The turn goes on by its word, whoever began it. A request that outlived its turn (a
        // background subagent's) owes nothing, and leaves the mark as it is (re-review 1).
        if self.entries.get(agent).is_some_and(busy) {
            self.owe(agent);
        }
        self.settle_runs(now);
        Ok(format!(
            "Agent {agent}'s request {request} is {}.",
            if allow { "allowed once" } else { "denied" }
        ))
    }

    /// Whether Antigravity agent `agent` runs with nothing asked: started with everything, still
    /// in agy's Auto, in a project whose agents the user lets run with full access, as the setting
    /// stands now. agy has no sandbox, so the sandboxed choice leaves it asking.
    fn agy_unasked(&self, agent: &str) -> bool {
        let Some(entry) = self.entries.get(agent) else {
            return false;
        };
        let Some(parent) = entry.target.agent_of.as_deref() else {
            return false;
        };
        entry.target.engine == Some(Engine::Antigravity)
            && entry.live.state.mode.as_deref() == Some(AgentMode::Everything.agy_mode())
            && self
                .view_of(parent, agent)
                .is_some_and(|run| run.mode == AgentMode::Everything)
            && entry
                .target
                .project
                .as_deref()
                .and_then(|p| self.agents_unasked.get(p))
                == Some(&crate::settings::Unasked::Full)
    }

    /// What a start's answer adds when its parent decides for the agent (2026-12-16).
    fn decides_note(&self, agent: &str) -> &'static str {
        if self.parent_decides(agent) {
            " Its permission requests come to you: agent_status shows them, and a wait returns when one comes."
        } else {
            ""
        }
    }

    /// What a start's answer adds when a Codex agent the project would run sandboxed asks
    /// instead, its sandbox not known to be set up (re-review 2, 2026-12-20).
    fn sandbox_note(&self, agent: &str) -> &'static str {
        let Some(entry) = self.entries.get(agent) else {
            return "";
        };
        let wanted = entry
            .target
            .project
            .as_deref()
            .and_then(|p| self.agents_unasked.get(p))
            == Some(&crate::settings::Unasked::Sandboxed);
        let everything = entry
            .target
            .agent_of
            .as_deref()
            .and_then(|parent| self.view_of(parent, agent))
            .is_some_and(|run| run.mode == AgentMode::Everything);
        if entry.target.engine == Some(Engine::Codex)
            && wanted
            && everything
            && entry.target.mode.as_deref() != Some(Preset::Sandboxed.name())
        {
            " Its requests ask the user: Codex's sandbox is not known to be set up on this computer yet, so it does not run sandboxed with nothing asked."
        } else {
            ""
        }
    }

    /// What a start's answer adds when the agent can write to its parent (2026-12-16), served
    /// `message_parent`: on Codex, Antigravity or, since p56 (2026-12-20), Claude.
    fn writes_note(&self, agent: &str) -> &'static str {
        // As spawned: a Codex agent is given the tool with Hive's tools on, an Antigravity one
        // only through a bridge token (phase-close review finding 6), a Claude one in its
        // initialize (p56).
        let served = self.config.host_tools
            && self
                .entries
                .get(agent)
                .is_some_and(|e| match e.target.engine {
                    Some(Engine::Codex) => true,
                    Some(Engine::Antigravity) => self.bridge_tokens.values().any(|s| s == agent),
                    _ => e.live.agent_server,
                });
        if served {
            " It can leave you messages: agent_status reads them, and a wait returns with them."
        } else {
            ""
        }
    }

    /// The parent's view of `agent`, as its state lists it.
    fn view_of(&self, parent: &str, agent: &str) -> Option<agent_runs::AgentRun> {
        let entry = self.entries.get(parent)?;
        entry
            .live
            .state
            .agents
            .iter()
            .find(|a| a.session == agent)
            .cloned()
    }

    /// Checks an agent start for `parent` on local server `model` with `task` (item 264): the
    /// server is kept, the folder is the parent's or one inside it. What is left is the key.
    fn agent_plan(
        &mut self,
        parent: &str,
        model: &str,
        task: String,
        mode: AgentMode,
        cwd: Option<&str>,
        wait: Option<usize>,
    ) -> Result<AgentStart, String> {
        let server = self
            .local_servers
            .iter()
            .find(|s| s.id == model)
            .cloned()
            .ok_or_else(|| {
                format!(
                    "No model {model} is kept in Hive's Settings: list_agent_models names them."
                )
            })?;
        let (own, project) = {
            let entry = self.entry(parent)?;
            (entry.target.cwd.clone(), entry.target.project.clone())
        };
        let cwd = agent_runs::agent_folder(&own, cwd)?;
        Ok(AgentStart {
            server,
            cwd,
            project,
            task,
            mode,
            wait,
        })
    }

    /// The key of an agent start came: the agent starts, unless its call went meanwhile, and the
    /// call is answered, or waits on the agent's reply.
    fn key_read(
        &mut self,
        parent: String,
        request_id: String,
        id: serde_json::Value,
        start: AgentStart,
        key: Result<Option<String>, String>,
    ) {
        let now = Instant::now();
        if !self.key_reads.remove(&(parent.clone(), id.to_string()))
            || !self.entries.contains_key(&parent)
        {
            return;
        }
        let (wait, mode, server) = (start.wait, start.mode, start.server.clone());
        let outcome = match key.and_then(|key| self.start_agent(&parent, start, key, now)) {
            Ok(agent) if wait.is_some() => {
                let chars = wait.unwrap_or(agent_runs::REPLY_CHARS);
                self.wait_on(&agent, request_id, id, None, Awaited::Reply { chars }, now);
                return;
            }
            Ok(agent) => Outcome::Text(
                agent_runs::started_text(&agent, &server, mode)
                    + self.decides_note(&agent)
                    + self.writes_note(&agent),
            ),
            Err(why) => Outcome::Error(why),
        };
        self.answer_run(&parent, &request_id, &id, outcome);
    }

    /// Starts an agent for `parent` as `start` says, on its server's environment with `key`: a new
    /// session in the parent's folder or one inside it (item 264).
    fn start_agent(
        &mut self,
        parent: &str,
        start: AgentStart,
        key: Option<String>,
        now: Instant,
    ) -> Result<String, String> {
        let AgentStart {
            server,
            cwd,
            project,
            task,
            mode,
            ..
        } = start;
        let agent = agent_runs::new_session_id();
        let target = Target {
            session: agent.clone(),
            cwd,
            start: Start::New,
            model: Some(server.model.clone()),
            effort: None,
            mode: mode.permission_mode().map(str::to_owned),
            resume_unknown: false,
            project,
            local: Some(server.id.clone()),
            local_env: crate::local::LocalEnv::for_server(&server, key),
            tools: mode.tools().map(str::to_owned),
            agent_of: Some(parent.to_owned()),
            chat: false,
            recorded_model: None,
            engine: None,
        };
        // A start refused (its server at its limit, say) leaves no session behind: the agent
        // never was (7b.31 review finding 2).
        if let Err(why) = self.ensure(target, now) {
            self.entries.remove(&agent);
            return Err(why);
        }
        self.agent_folder(parent, &agent);
        let message = super::Outgoing {
            uuid: agent_runs::new_session_id(),
            text: task.clone(),
            attachments: Vec::new(),
        };
        let effects = self.entry(&agent)?.live.prompt(message.input(), now);
        self.apply(&agent, effects);
        self.runs.insert(
            agent.clone(),
            Run {
                parent: parent.to_owned(),
                waiting: Vec::new(),
                stopped: false,
                inbox: Default::default(),
                shown: BTreeSet::new(),
                owed: Some(0),
                asking: None,
                held: false,
                end: None,
            },
        );
        let entry = self.entry(parent)?;
        entry.live.state.agents.push(agent_runs::AgentRun {
            session: agent.clone(),
            model: server.id.clone(),
            mode,
            task: agent_runs::cut(&task, agent_runs::TASK_PREVIEW_CHARS),
            started_ms: now_ms(),
            state: AgentState::Running,
            ended_ms: None,
        });
        entry.live.changed = true;
        let _ = self.updates.send(Update::LocalSession {
            session: agent.clone(),
            server: server.id,
        });
        let _ = self.updates.send(Update::AgentStarted {
            agent: agent.clone(),
            parent: parent.to_owned(),
        });
        Ok(agent)
    }

    /// Sends `agent` another message, starting its process again if it ended (a resume).
    /// The id the message went with, which a wait on it is for.
    fn message_agent(&mut self, agent: &str, text: String, now: Instant) -> Result<String, String> {
        let target = self.entry(agent)?.target.clone();
        if let Some(why) = self.past_limit(&target) {
            return Err(format!("Not sent. {why} Only the user can send it more."));
        }
        let (asleep, mut target) = {
            let entry = self.entry(agent)?;
            let asleep = entry.child.is_none() && entry.live.state.process != Process::Starting;
            (asleep, entry.target.clone())
        };
        if asleep {
            target.start = Start::Resume;
            self.ensure(target, now)?;
        }
        if let Some(run) = self.runs.get_mut(agent) {
            run.stopped = false;
        }
        self.prompt_session(agent, text, now)
    }

    /// `agent`'s parent has given it something to do, whose end the parent is told of (7b.50).
    fn owe(&mut self, agent: &str) {
        let turns = self.entries.get(agent).map_or(0, |e| e.live.state.turns);
        if let Some(run) = self.runs.get_mut(agent) {
            run.owed = Some(turns);
            run.end = None;
        }
    }

    /// Tells `parent` by a message how its agents stand (7b.50, the user's request of 2026-12-22):
    /// an idle session takes a turn on it, a busy one takes it as any message sent then. Only one
    /// in [`Reach::Now`].
    fn tell(&mut self, parent: &str, news: &str, now: Instant) {
        if let Err(why) = self.prompt_session(parent, agent_runs::told_text(news), now) {
            eprintln!("hive: a session was not told of its agent: {why}");
        }
    }

    fn reach(&self, parent: &str) -> Reach {
        if self.restarting(parent) {
            return Reach::Later;
        }
        match self.entries.get(parent).map(|e| &e.live.state.process) {
            // Past a hard stop its news waits: a turn on it would be stopped (7b.51).
            Some(Process::Live { .. }) if self.entries[parent].past_stop => Reach::Later,
            Some(Process::Live { .. }) => Reach::Now,
            Some(Process::Starting) => Reach::Later,
            _ => Reach::No,
        }
    }

    /// Sends `session`, whose process runs or starts, a message in its engine's terms. The id it
    /// went with.
    fn prompt_session(
        &mut self,
        session: &str,
        text: String,
        now: Instant,
    ) -> Result<String, String> {
        let message = super::Outgoing {
            uuid: agent_runs::new_session_id(),
            text,
            attachments: Vec::new(),
        };
        let entry = self.entry(session)?;
        if let Some(codex) = entry.codex.as_mut() {
            let effects = codex.prompt(&mut entry.live, &message.uuid, &message.text, now);
            self.apply_codex(session, effects);
            return Ok(message.uuid);
        }
        // An Antigravity agent's message is agy's prompt (7b.39 review finding 1).
        if let Some(agy) = entry.agy.as_mut() {
            let blocks = vec![hive_protocol::acp::PromptBlock::Text(message.text)];
            let effects = agy.prompt(&mut entry.live, &message.uuid, blocks, now);
            self.apply_agy(session, effects);
            return Ok(message.uuid);
        }
        let effects = entry.live.prompt(message.input(), now);
        self.apply(session, effects);
        Ok(message.uuid)
    }

    /// Messages of `session`'s the transcript shows taken into a turn already running (a
    /// `queued_command` line, p23 on 2.1.322): each owes no turn of its own, and a wait on one
    /// takes the turn it joined, the one running now or, read late, the one just ended.
    /// `ended`: the turn they joined has ended, whatever runs now (a Codex steer answered late,
    /// 7b.48 re-review finding 1).
    fn joined(&mut self, session: &str, messages: &[String], now: Instant, ended: bool) {
        let Some(entry) = self.entries.get_mut(session) else {
            return;
        };
        // Each told once: a Codex steer's answer comes once, a Claude message's join is counted
        // once however often the transcript says so.
        let codex = entry.codex.is_some();
        // Where each message sits among those sent, `None` once its copy has gone.
        let sent_at =
            |sent: &[super::SentPrompt], uuid: &str| sent.iter().position(|s| s.uuid == uuid);
        let mut fresh = Vec::new();
        for message in messages {
            let at = sent_at(&entry.live.state.sent, message);
            if entry.live.joined(message) || codex {
                fresh.push(at);
            }
        }
        let behind: Vec<Option<usize>> = self.runs.get(session).map_or_else(Vec::new, |run| {
            run.waiting
                .iter()
                .map(|w| {
                    w.message
                        .as_deref()
                        .and_then(|m| sent_at(&entry.live.state.sent, m))
                })
                .collect()
        });
        let turn = entry.live.state.turns + u32::from(entry.live.working() && !ended);
        if let Some(run) = self.runs.get_mut(session) {
            for (wait, at) in run.waiting.iter_mut().zip(behind) {
                if wait.message.as_ref().is_some_and(|m| messages.contains(m)) {
                    wait.reply_turn = wait.reply_turn.min(turn);
                } else if wait.message.is_some() && wait.reply_turn > turn {
                    // Sent behind it, its wait counted the joined message as a turn of its own
                    // (7b.48 review finding 7); one sent ahead did not (re-review finding 2).
                    // Where either is no longer known, it counts as behind.
                    let ahead = fresh
                        .iter()
                        .filter(|joined| match (joined, at) {
                            (Some(joined), Some(at)) => *joined < at,
                            _ => true,
                        })
                        .count();
                    let ahead = u32::try_from(ahead).unwrap_or(u32::MAX);
                    wait.reply_turn = wait.reply_turn.saturating_sub(ahead).max(turn);
                }
            }
        }
        if self.runs.contains_key(session) {
            self.settle_runs(now);
        }
    }

    /// Starts a Codex agent for `parent` (7b.30): a new Codex session, a draft until Codex names
    /// its thread, in the parent's folder or one inside it, on `model` and the preset `mode`
    /// maps to, its task its first message. Its run and its row on the parent's list are filed
    /// under the draft until then.
    fn start_codex_agent(
        &mut self,
        parent: &str,
        model: &str,
        task: String,
        mode: AgentMode,
        cwd: Option<&str>,
        now: Instant,
    ) -> Result<String, String> {
        let (own, project) = {
            let entry = self.entry(parent)?;
            (entry.target.cwd.clone(), entry.target.project.clone())
        };
        let cwd = agent_runs::agent_folder(&own, cwd)?;
        let agent = agent_runs::new_session_id();
        let unasked = project
            .as_deref()
            .and_then(|p| self.agents_unasked.get(p))
            .copied();
        let preset = self.codex_agent_preset(mode, unasked);
        // Not known to be set up: the agent's own process says before its thread starts (7b.50).
        let ask = preset != mode.codex_preset_in(unasked);
        let target = Target {
            session: agent.clone(),
            cwd,
            start: Start::New,
            model: Some(model.to_owned()),
            effort: None,
            mode: Some(preset.name().to_owned()),
            resume_unknown: false,
            project,
            local: None,
            local_env: Default::default(),
            tools: None,
            agent_of: Some(parent.to_owned()),
            chat: false,
            recorded_model: None,
            engine: Some(Engine::Codex),
        };
        // As a local agent's (review finding 2): a start that fails keeps no session of the agent
        // that never was (re-review RR-D).
        if let Err(why) = self.ensure(target, now) {
            self.entries.remove(&agent);
            return Err(why);
        }
        self.agent_folder(parent, &agent);
        let uuid = agent_runs::new_session_id();
        let entry = self.entry(&agent)?;
        let codex = entry
            .codex
            .as_mut()
            .ok_or("The agent's Codex session did not start.")?;
        if ask {
            codex.sandboxed_if_ready(now);
        }
        let effects = codex.prompt(&mut entry.live, &uuid, &task, now);
        self.runs.insert(
            agent.clone(),
            Run {
                parent: parent.to_owned(),
                waiting: Vec::new(),
                stopped: false,
                inbox: Default::default(),
                shown: BTreeSet::new(),
                owed: Some(0),
                asking: None,
                held: false,
                end: None,
            },
        );
        let entry = self.entry(parent)?;
        entry.live.state.agents.push(agent_runs::AgentRun {
            session: agent.clone(),
            model: format!("{}{model}", agent_runs::CODEX_PREFIX),
            mode,
            task: agent_runs::cut(&task, agent_runs::TASK_PREVIEW_CHARS),
            started_ms: now_ms(),
            state: AgentState::Running,
            ended_ms: None,
        });
        entry.live.changed = true;
        self.apply_codex(&agent, effects);
        Ok(agent)
    }

    /// The preset a Codex agent starts on: the project's choice, save that "sandboxed, no
    /// asking" where Codex's sandbox is not set up would write nothing and ask nothing, so the
    /// agent runs Default, which asks (phase-close review finding 5, 2026-12-20). Readiness not
    /// known yet, before a Codex session reported it this run, counts as not set up (re-review 2,
    /// the user's choice of 2026-12-20), unless the agent's own process then says it is
    /// (`CodexSession::sandboxed_if_ready`, 7b.50).
    fn codex_agent_preset(
        &self,
        mode: AgentMode,
        unasked: Option<crate::settings::Unasked>,
    ) -> Preset {
        match mode.codex_preset_in(unasked) {
            Preset::Sandboxed if self.codex_models.sandbox_ready() != Some(true) => {
                mode.codex_preset()
            }
            preset => preset,
        }
    }

    /// Starts an agent on an Antigravity model (7b.39): a new agy session for `parent`, on `model`
    /// (agy's default when empty) and the mode its agent mode maps to, its task its first
    /// message, its run and row filed under the draft until agy names the session. An agent is
    /// served none of Hive's tools but its message for its parent (`spawn_agy`, 2026-12-16).
    fn start_agy_agent(
        &mut self,
        parent: &str,
        model: &str,
        task: String,
        mode: AgentMode,
        cwd: Option<&str>,
        now: Instant,
    ) -> Result<String, String> {
        let (own, project) = {
            let entry = self.entry(parent)?;
            (entry.target.cwd.clone(), entry.target.project.clone())
        };
        let cwd = agent_runs::agent_folder(&own, cwd)?;
        let agent = agent_runs::new_session_id();
        let target = Target {
            session: agent.clone(),
            cwd,
            start: Start::New,
            model: (!model.is_empty()).then(|| model.to_owned()),
            effort: None,
            mode: Some(mode.agy_mode().to_owned()),
            resume_unknown: false,
            project,
            local: None,
            local_env: Default::default(),
            tools: None,
            agent_of: Some(parent.to_owned()),
            chat: false,
            recorded_model: None,
            engine: Some(Engine::Antigravity),
        };
        if let Err(why) = self.ensure(target, now) {
            self.entries.remove(&agent);
            return Err(why);
        }
        self.agent_folder(parent, &agent);
        let uuid = agent_runs::new_session_id();
        let entry = self.entry(&agent)?;
        let agy = entry
            .agy
            .as_mut()
            .ok_or("The agent's Antigravity session did not start.")?;
        let effects = agy.prompt(
            &mut entry.live,
            &uuid,
            vec![hive_protocol::acp::PromptBlock::Text(task.clone())],
            now,
        );
        self.runs.insert(
            agent.clone(),
            Run {
                parent: parent.to_owned(),
                waiting: Vec::new(),
                stopped: false,
                inbox: Default::default(),
                shown: BTreeSet::new(),
                owed: Some(0),
                asking: None,
                held: false,
                end: None,
            },
        );
        let entry = self.entry(parent)?;
        entry.live.state.agents.push(agent_runs::AgentRun {
            session: agent.clone(),
            model: format!("{}{model}", agent_runs::AGY_PREFIX),
            mode,
            task: agent_runs::cut(&task, agent_runs::TASK_PREVIEW_CHARS),
            started_ms: now_ms(),
            state: AgentState::Running,
            ended_ms: None,
        });
        entry.live.changed = true;
        self.apply_agy(&agent, effects);
        Ok(agent)
    }

    /// An agent that runs in a folder inside its parent's has the shell show that folder's
    /// project inside the parent's (7b.30), so it is not a project of its own on the Hive view.
    fn agent_folder(&self, parent: &str, agent: &str) {
        let (Some(parent), Some(agent)) = (self.entries.get(parent), self.entries.get(agent))
        else {
            return;
        };
        if agent.target.cwd == parent.target.cwd {
            return;
        }
        if let Some(project) = parent.target.project.clone() {
            let _ = self.updates.send(Update::AgentFolder {
                folder: agent.target.cwd.clone(),
                project,
            });
        }
    }

    /// A Codex agent's draft became the thread Codex named (7b.30): its run and its row follow,
    /// and its start is answered with the id it goes by now.
    fn codex_agent_named(&mut self, draft: &str, thread: &str, now: Instant) {
        if let Some(run) = self.runs.remove(draft) {
            if let Some(entry) = self.entries.get_mut(&run.parent)
                && let Some(row) = entry
                    .live
                    .state
                    .agents
                    .iter_mut()
                    .find(|a| a.session == draft)
            {
                row.session = thread.to_owned();
                entry.live.changed = true;
            }
            let _ = self.updates.send(Update::AgentStarted {
                agent: thread.to_owned(),
                parent: run.parent.clone(),
            });
            self.runs.insert(thread.to_owned(), run);
        }
        let Some(start) = self.codex_starts.remove(draft) else {
            return;
        };
        let notes = format!(
            "{}{}{}",
            self.decides_note(thread),
            self.sandbox_note(thread),
            self.writes_note(thread)
        );
        if let Some(chars) = start.wait {
            // Its notes before the reply (third round 2).
            let said = if notes.is_empty() {
                String::new()
            } else {
                format!("{}\n\n", notes.trim_start())
            };
            self.wait_on_saying(
                thread,
                start.request_id,
                start.id,
                None,
                Awaited::Reply { chars },
                said,
                now,
            );
            return;
        }
        let text = if start.agy {
            agent_runs::agy_started_text(thread, &start.model, start.mode, self.agy_unasked(thread))
        } else {
            let preset = self
                .entries
                .get(thread)
                .and_then(|e| e.target.mode.as_deref())
                .and_then(Preset::named)
                .unwrap_or_else(|| start.mode.codex_preset());
            agent_runs::codex_started_text(thread, &start.model, start.mode, preset)
        } + &notes;
        self.answer_run(
            &start.parent,
            &start.request_id,
            &start.id,
            Outcome::Text(text),
        );
    }

    /// A Codex agent's draft that could not take its thread (7b.30): it reads as failed on its
    /// parent's list, and its start, still waited on, is answered with why. Only an agent's draft:
    /// any other session's end says nothing here, nor one whose thread was named (it is no draft).
    fn codex_agent_failed(&mut self, draft: &str, why: &str) {
        if let Some(entry) = self.entries.get_mut(draft)
            && (entry.codex.is_some() || entry.agy.is_some())
            && entry.target.agent_of.is_some()
            && entry.target.start == Start::New
            // The first reason stands: the stop after a failure would replace it with its own
            // word (7b.39 re-review).
            && !entry.live.last_reply.as_ref().is_some_and(|(_, failed)| *failed)
        {
            // Whether or not its call still waits (re-review RR1: a cancelled one's agent too).
            entry.live.last_reply = Some((why.to_owned(), true));
        }
        let Some(start) = self.codex_starts.remove(draft) else {
            return;
        };
        // The answer below tells its parent (7b.50).
        if let Some(run) = self.runs.get_mut(draft) {
            run.owed = None;
        }
        let engine = if start.agy { "Antigravity" } else { "Codex" };
        let text = format!("The {engine} agent could not start: {why}");
        self.answer_run(
            &start.parent,
            &start.request_id,
            &start.id,
            Outcome::Error(text),
        );
    }

    /// Whether a session starting now is served the agent tools (7b.35, sub-phase H): the user
    /// keeps a model server, or Codex is set up here. Read as each session starts and kept for its
    /// life, since a changed tool list breaks the prompt's cache.
    fn agents_to_run_on(&self) -> bool {
        !self.local_servers.is_empty()
            || *self
                .codex_here
                .get_or_init(|| self.codex_models.installed())
            || self.agy_here()
    }

    /// Whether agy is on this machine (7b.39), found on the `PATH` a start would get.
    fn agy_here(&self) -> bool {
        *self.agy_here.get_or_init(|| {
            let path = self
                .config
                .env
                .iter()
                .rev()
                .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
                .map(|(_, v)| v.clone())
                .or_else(|| std::env::var_os("PATH"));
            super::installed(&self.config.agy_program, path.as_deref())
        })
    }

    /// Antigravity's models for `list_agent_models`: `None` while agy is not here.
    fn agy_models(&self) -> Option<Vec<crate::agy_sessions::AgyChoice>> {
        self.agy_here()
            .then(|| self.shared.agy_models.lock().clone())
    }

    /// Holds `request_id` until `agent`'s reply, for at most [`agent_runs::WAIT_MAX`].
    fn wait_on(
        &mut self,
        agent: &str,
        request_id: String,
        id: serde_json::Value,
        message: Option<String>,
        awaited: Awaited,
        now: Instant,
    ) {
        self.wait_on_saying(agent, request_id, id, message, awaited, String::new(), now);
    }

    /// As [`Self::wait_on`], `said` before its answer (re-review 4): an answer's word on the
    /// request it took, or a start's notes. Set as the wait is made, before anything settles it
    /// (third round 1).
    #[allow(clippy::too_many_arguments)]
    fn wait_on_saying(
        &mut self,
        agent: &str,
        request_id: String,
        id: serde_json::Value,
        message: Option<String>,
        awaited: Awaited,
        said: String,
        now: Instant,
    ) {
        // A Codex session runs each message waiting as a turn of its own, after the one that
        // runs (review finding 2): the message's is the last of those.
        let reply_turn = self.entries.get(agent).map_or(1, |e| match &e.codex {
            Some(codex) => {
                e.live.state.turns + (u32::from(e.live.working()) + codex.queued()).max(1)
            }
            None => e.live.state.turns + e.live.results_owed().max(1),
        });
        if let Some(run) = self.runs.get_mut(agent) {
            run.waiting.push(Wait {
                request_id,
                id,
                since: now,
                reply_turn,
                message,
                awaited,
                said,
            });
        }
        self.settle_runs(now);
    }

    /// `compact_agent` (7b.31): a `/compact` for `parent`'s own agent on a local server, waited
    /// on as a message is; refused for a Codex agent (the user's choice, 2026-11-12), and for one
    /// whose turn runs, which would hold the compaction until it ended.
    fn compact_agent(
        &mut self,
        parent: &str,
        agent: &str,
        request_id: String,
        id: serde_json::Value,
        now: Instant,
    ) -> Result<(), String> {
        self.owned(parent, agent)?;
        let entry = self.entry(agent)?;
        if entry.target.engine == Some(Engine::Codex) || entry.codex.is_some() {
            return Err(format!(
                "Agent {agent} runs on Codex: compact_agent compacts an agent on one of the user's \
                 model servers only."
            ));
        }
        if entry.target.engine == Some(Engine::Antigravity) || entry.agy.is_some() {
            return Err(format!(
                "Agent {agent} runs on Antigravity: compact_agent compacts an agent on one of the \
                 user's model servers only."
            ));
        }
        if entry.target.local.is_none() {
            return Err(format!(
                "Agent {agent} is not on one of the user's model servers, which compact_agent is for."
            ));
        }
        if entry.live.turn_owed() {
            return Err(format!(
                "Agent {agent}'s turn is running: compact it once the turn ends."
            ));
        }
        entry.live.compacted = None;
        let message = self.message_agent(agent, "/compact".into(), now)?;
        // Marked as it is made: a wait settled at once is answered as a compaction too (review
        // finding 7).
        self.wait_on(
            agent,
            request_id,
            id,
            Some(message),
            Awaited::Compaction,
            now,
        );
        Ok(())
    }

    /// A parent that owes no turn and runs no background subagent holds no live agent call: a
    /// tool call cannot outlive the turn or the subagent that made it, so a wait still held (its
    /// cancel lost, or not yet come) goes (7b.27 re-review RR2; a subagent's, third round).
    fn parent_settled(&mut self, parent: &str) {
        if self
            .entries
            .get(parent)
            .is_some_and(|e| !e.live.turn_owed() && !e.live.background_agents_run())
        {
            self.drop_waits(parent, None);
        }
    }

    /// The waits `parent` holds go: its process ended, or the CLI cancelled the call (`id`), and
    /// an answer would reach a process that never asked (review findings 3 and 4).
    fn drop_waits(&mut self, parent: &str, id: Option<&serde_json::Value>) {
        for run in self.runs.values_mut().filter(|r| r.parent == parent) {
            run.waiting.retain(|w| id.is_some_and(|id| w.id != *id));
        }
        // A start whose key is still being read goes too.
        let call_id = id.map(serde_json::Value::to_string);
        self.key_reads
            .retain(|(p, call)| p != parent || call_id.as_ref().is_some_and(|id| call != id));
        // And a Codex start not yet answered (review finding 3): its agent runs on, unanswered.
        self.codex_starts
            .retain(|_, s| s.parent != parent || id.is_some_and(|id| s.id != *id));
    }

    /// Each agent's state on its parent's list, and each wait whose reply came, whose agent ended
    /// or whose time ran out answered (item 264).
    fn settle_runs(&mut self, now: Instant) {
        // The agents whose parent may decide, each with the mode it was started with.
        let deciding: BTreeMap<String, AgentMode> = self
            .runs
            .iter()
            .filter(|(agent, _)| self.parent_decides(agent))
            .filter_map(|(agent, run)| {
                Some((agent.clone(), self.view_of(&run.parent, agent)?.mode))
            })
            .collect();
        let mut answers = Vec::new();
        let mut views = Vec::new();
        let reach: HashMap<String, Reach> = self
            .runs
            .values()
            .map(|run| (run.parent.clone(), self.reach(&run.parent)))
            .collect();
        // What each parent is told by a message (7b.50), its agents' news in one.
        let mut news: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (agent, run) in &mut self.runs {
            let Some(entry) = self.entries.get(agent) else {
                continue;
            };
            let live = &entry.live;
            let busy = busy(entry);
            let alive = entry.child.is_some() || live.state.process == Process::Starting;
            let failed = live.last_reply.as_ref().is_some_and(|(_, failed)| *failed);
            let state = if run.stopped {
                AgentState::Stopped
            } else if live.state.needs_you() {
                AgentState::Waiting
            } else if busy && alive {
                AgentState::Running
            } else if failed {
                AgentState::Failed
            } else {
                AgentState::Done
            };
            views.push((run.parent.clone(), agent.clone(), state));
            let reply = live.last_reply.as_ref();
            let turns = live.state.turns;
            let notice = live.state.notice.as_deref();
            // Its last turn was stopped for a hard stop: what it wrote is not its whole reply.
            let cut_short = match entry.stopped_at {
                Some((_, ended)) if turns == ended + 1 => {
                    "\n\nHive stopped it there: a hard stop the user set on its usage is reached."
                }
                _ => "",
            };
            let window = entry
                .target
                .local
                .as_deref()
                .and_then(|id| self.local_servers.iter().find(|s| s.id == id))
                .map(|s| s.context);
            // A closed card's id goes: a new process numbers its cards from 1 again (re-review 1).
            run.shown
                .retain(|id| live.state.cards.iter().any(|c| &c.request_id == id));
            // Only a request its parent was not shown returns a wait early (review finding 3).
            let fresh: Vec<_> = live
                .state
                .cards
                .iter()
                .filter(|c| !run.shown.contains(&c.request_id))
                .cloned()
                .collect();
            let asks = deciding
                .get(agent)
                .and_then(|mode| agent_runs::asks_text(&fresh, *mode));
            let mut answered = false;
            for wait in std::mem::take(&mut run.waiting) {
                let replied = turns >= wait.reply_turn;
                // The answer lists the requests only from the branch below (re-review 3).
                let lists = !replied && asks.is_some() && !run.stopped && alive;
                let text = if replied && wait.awaited == Awaited::Compaction {
                    Some(agent_runs::compacted_text(
                        agent,
                        live.compacted,
                        window,
                        failed.then(|| reply.map_or("", |(r, _)| r.as_str())),
                    ))
                } else if replied {
                    Some(
                        agent_runs::reply_text(
                            agent,
                            reply.map(|(r, _)| r.as_str()),
                            failed,
                            match wait.awaited {
                                Awaited::Reply { chars } => chars,
                                Awaited::Compaction => agent_runs::REPLY_CHARS,
                            },
                        ) + cut_short,
                    )
                } else if let Some(asks) = asks.as_deref().filter(|_| !run.stopped && alive) {
                    Some(agent_runs::asks_wait_text(agent, asks))
                } else if !run.inbox.unread.is_empty() {
                    Some(format!("Agent {agent} has not replied yet."))
                } else if run.stopped || !alive || !busy {
                    Some(agent_runs::ended_text(agent, notice))
                } else if now.saturating_duration_since(wait.since) >= agent_runs::WAIT_MAX {
                    Some(agent_runs::still_running_text(agent, run.owed.is_some()))
                } else {
                    None
                };
                match text {
                    // What it wrote goes with whichever answer goes first (review finding 2), and
                    // the requests it named are shown.
                    Some(text) => {
                        answered = true;
                        if lists {
                            run.shown.extend(fresh.iter().map(|c| c.request_id.clone()));
                        }
                        let wrote = run.inbox.take_text().unwrap_or_default();
                        let text = format!("{}{text}{wrote}", wait.said);
                        answers.push((run.parent.clone(), wait, text));
                    }
                    None => run.waiting.push(wait),
                }
            }
            if state != AgentState::Waiting {
                run.asking = None;
            }
            // A start not answered yet tells its parent by its answer.
            run.held = false;
            let Some(given_at) = run.owed else {
                continue;
            };
            if self.codex_starts.contains_key(agent) {
                continue;
            }
            // A process that ended with this owed, or a message refused, ended no turn of it: the
            // last reply is an earlier one's.
            let how_it_ended = || {
                if alive && turns > given_at {
                    agent_runs::reply_text(
                        agent,
                        reply.map(|(r, _)| r.as_str()),
                        failed,
                        agent_runs::TOLD_CHARS,
                    ) + cut_short
                } else {
                    agent_runs::ended_text(agent, notice)
                }
            };
            let ended = !matches!(state, AgentState::Running | AgentState::Waiting);
            // Nothing below is taken from the run before its parent can be told (review finding 2).
            match reach.get(&run.parent) {
                Some(Reach::Now) => {}
                Some(Reach::Later) => {
                    run.held = true;
                    if ended {
                        run.end.get_or_insert_with(how_it_ended);
                    }
                    continue;
                }
                _ => {
                    if ended {
                        run.owed = None;
                        run.end = None;
                    } else {
                        // A request still open is told once the parent is up (re-review 3).
                        run.held = state == AgentState::Waiting;
                    }
                    continue;
                }
            }
            match state {
                AgentState::Running => {}
                AgentState::Waiting => {
                    let (since, told) = *run.asking.get_or_insert((now, false));
                    // A wait has its own answer.
                    if !run.waiting.is_empty() || answered {
                        continue;
                    }
                    if let Some(asks) = asks.as_deref() {
                        run.shown.extend(fresh.iter().map(|c| c.request_id.clone()));
                        run.asking = Some((since, true));
                        news.entry(run.parent.clone())
                            .or_default()
                            .push(agent_runs::asks_wait_text(agent, asks));
                    } else if !told
                        && deciding.contains_key(agent)
                        && live.state.cards.iter().any(|c| c.questions.is_empty())
                    {
                        // agent_status listed it: the parent knows.
                        run.asking = Some((since, true));
                    } else if !told
                        && now.saturating_duration_since(since) >= agent_runs::ASKING_TOLD_AFTER
                    {
                        run.asking = Some((since, true));
                        news.entry(run.parent.clone())
                            .or_default()
                            .push(agent_runs::asks_user_text(agent));
                    }
                }
                AgentState::Done | AgentState::Failed | AgentState::Stopped => {
                    run.owed = None;
                    let end = run.end.take();
                    // Its parent stopped it, or read its end as a wait's answer.
                    if run.stopped || answered {
                        continue;
                    }
                    let text = end.unwrap_or_else(how_it_ended);
                    let wrote = run.inbox.take_text().unwrap_or_default();
                    news.entry(run.parent.clone())
                        .or_default()
                        .push(format!("{text}{wrote}"));
                }
            }
        }
        for (parent, agent, state) in views {
            if let Some(entry) = self.entries.get_mut(&parent)
                && let Some(view) = entry
                    .live
                    .state
                    .agents
                    .iter_mut()
                    .find(|a| a.session == agent)
                && view.moved_to(state, now_ms())
            {
                entry.live.changed = true;
            }
        }
        for (parent, wait, text) in answers {
            self.answer_run(&parent, &wait.request_id, &wait.id, Outcome::Text(text));
        }
        for (parent, news) in news {
            self.tell(&parent, &news.join("\n\n"), now);
        }
    }

    fn child_event(&mut self, event: ChildEvent) {
        let now = Instant::now();
        if let ChildEventKind::Exited(_) = &event.kind
            && let Some(child) = self.retiring.remove(&event.child)
        {
            self.children.remove(&event.child);
            self.shared.pids.lock().remove(&child.pid());
            // A restart waiting on this child starts the new process now (7b.47, t659).
            if let Some(target) = self.restarts.remove(&event.child) {
                self.restarted(target, now);
            }
            return;
        }
        // A stopped child's other lines are no longer its session's (7b.42): `stop` has told the
        // session its process ended, and a result or a request arriving in the grace would
        // count a turn or raise a card on a session asleep, or on the process started since.
        if self.retiring.contains_key(&event.child) {
            return;
        }
        let Some(session) = self.children.get(&event.child).cloned() else {
            return;
        };
        let allow_all = matches!(event.kind, ChildEventKind::Acp(_)) && self.agy_unasked(&session);
        let Some(entry) = self.entries.get_mut(&session) else {
            return;
        };
        match event.kind {
            ChildEventKind::Event(line) => {
                let effects = entry.live.on_event(line, now);
                self.apply(&session, effects);
                if self
                    .runs
                    .values()
                    .any(|r| r.parent == session && !r.waiting.is_empty())
                {
                    self.parent_settled(&session);
                }
            }
            ChildEventKind::Codex(message) => match entry.codex.as_mut() {
                Some(codex) => {
                    let effects = codex.on_message(&mut entry.live, message, now);
                    self.apply_codex(&session, effects);
                    // A Codex agent's lines change how it stands (7b.30), under the id it may
                    // have just taken: an agent's only (review finding 8), as for a Claude one.
                    let renamed = !self.entries.contains_key(&session);
                    if renamed || self.runs.contains_key(&session) {
                        self.settle_runs(now);
                    }
                    return;
                }
                None => {
                    entry.live.state.notice =
                        Some("A Codex line reached a Claude session; Hive skipped it.".into());
                    entry.live.changed = true;
                }
            },
            ChildEventKind::Acp(message) => match entry.agy.as_mut() {
                Some(agy) => {
                    agy.allow_all = allow_all;
                    let effects = agy.on_message(&mut entry.live, message, now);
                    self.apply_agy(&session, effects);
                    // A card it raised answers a wait its parent may decide for (2026-12-16).
                    let renamed = !self.entries.contains_key(&session);
                    if renamed || self.runs.contains_key(&session) {
                        self.settle_runs(now);
                    }
                    return;
                }
                None => {
                    entry.live.state.notice = Some(
                        "An Antigravity line reached a session that is not one; Hive skipped it."
                            .into(),
                    );
                    entry.live.changed = true;
                }
            },
            ChildEventKind::Exited(exit) => {
                self.children.remove(&event.child);
                if let Some(child) = entry.child.take() {
                    self.shared.pids.lock().remove(&child.pid());
                }
                entry.live.exited(Some(&exit), now);
                if let Some(codex) = entry.codex.as_mut() {
                    codex.exited(&mut entry.live);
                }
                if let Some(agy) = entry.agy.as_mut() {
                    let effects = agy.exited(&mut entry.live);
                    self.apply_agy(&session, effects);
                }
                // A withdrawal still waiting has no word coming: its caller hears so.
                self.withdrawals.retain(|(s, _), _| *s != session);
                self.drop_waits(&session, None);
                self.let_go_of_bridges(&session);
                // A Codex or Antigravity agent that ended before its session was named never will
                // be (review finding 1).
                self.codex_agent_failed(&session, "its process ended before its session was named");
            }
            ChildEventKind::Oversize(bytes) => {
                entry.live.state.notice = Some(format!(
                    "The CLI wrote a line of {bytes} bytes, too long to read; Hive skipped it."
                ));
                entry.live.changed = true;
            }
            ChildEventKind::ReadError(e) => {
                entry.live.state.notice = Some(format!("Reading the CLI's output failed: {e}"));
                entry.live.changed = true;
            }
            ChildEventKind::Repaired(_) => {}
        }
        // Only an agent's own lines and end change how it stands (7b.27 review finding 7).
        if self.runs.contains_key(&session) {
            self.settle_runs(now);
        }
    }

    /// Ends the session's process, or calls off a start still being checked.
    /// A session whose process has ended lets go of its bridge token, and each bridge line still
    /// waiting on it is answered with why (review finding 8): nothing is kept for a process gone,
    /// and no token outlives the process it was given to.
    fn let_go_of_bridges(&mut self, session: &str) {
        self.bridge_tokens.retain(|_, s| s != session);
        self.bridge_servers
            .retain(|t, _| self.bridge_tokens.contains_key(t));
        let waiting: Vec<String> = self
            .bridge_waits
            .iter()
            .filter(|(_, (s, _, _))| s == session)
            .map(|(request, _)| request.clone())
            .collect();
        for request in waiting {
            if let Some((_, conn, id)) = self.bridge_waits.remove(&request) {
                let _ = self.updates.send(Update::BridgeReply {
                    conn,
                    message: serde_json::json!({
                        "jsonrpc": "2.0", "id": id,
                        "error": {"code": -32603, "message": "The session's agy process ended."},
                    }),
                });
            }
        }
    }

    /// Whether a restart of `session` waits for its old process to exit.
    fn restarting(&self, session: &str) -> bool {
        self.restarts.values().any(|t| t.session == session)
    }

    /// Ends the session's process and, once it has exited, starts a new one on `target`
    /// ([`super::Engine::restart`]). Refused while a turn runs or a card waits. A session that
    /// has run a turn resumes, whatever start its target names.
    fn restart(&mut self, mut target: Target, now: Instant) -> Result<(), String> {
        let session = target.session.clone();
        if self.restarting(&session) {
            return Ok(());
        }
        if let Some(entry) = self.entries.get(&session) {
            let state = &entry.live.state;
            // A message sent and not yet answered counts, before its turn has begun.
            if matches!(state.turn, Turn::Working { .. }) || entry.live.results_owed() > 0 {
                return Err("A turn is running: stop it, or let it end, then restart.".into());
            }
            if state.needs_you() {
                return Err("A card is waiting for you: answer it, then restart.".into());
            }
            if state.turns > 0 {
                target.start = Start::Resume;
            }
        }
        let old = self
            .entries
            .get(&session)
            .and_then(|e| e.child.as_ref().map(Child::id));
        self.stop(&session, now);
        match old {
            Some(id) if self.retiring.contains_key(&id) => {
                self.restarts.insert(id, target);
                // Shown as starting while the old process ends.
                if let Some(entry) = self.entries.get_mut(&session) {
                    entry.live.starting();
                }
                Ok(())
            }
            _ => self.ensure(target, now),
        }
    }

    /// The old process of a restart has exited: the new one starts. A start that fails says
    /// so on the session, as a resume that fails does.
    fn restarted(&mut self, target: Target, now: Instant) {
        let session = target.session.clone();
        if let Some(entry) = self.entries.get_mut(&session) {
            entry.live.state.process = Process::Asleep;
        }
        if let Err(why) = self.ensure(target, now)
            && let Some(entry) = self.entries.get_mut(&session)
        {
            entry.live.state.process = Process::Asleep;
            entry.live.state.notice = Some(format!("The session could not start again: {why}"));
            entry.live.changed = true;
        }
    }

    fn stop(&mut self, session: &str, now: Instant) {
        // A restart waiting on the session's old process is called off.
        self.restarts.retain(|_, t| t.session != session);
        // A withdrawal still waiting has no word coming: its caller hears so.
        self.withdrawals.retain(|(s, _), _| s != session);
        self.drop_waits(session, None);
        self.let_go_of_bridges(session);
        let Some(entry) = self.entries.get_mut(session) else {
            return;
        };
        entry.held.clear();
        match entry.child.take() {
            Some(mut child) => {
                child.shutdown(STOP_GRACE);
                self.retiring.insert(child.id(), child);
                entry.live.exited(None, now);
            }
            None if entry.live.state.process == Process::Starting => entry.live.exited(None, now),
            None => {}
        }
        if let Some(codex) = entry.codex.as_mut() {
            codex.exited(&mut entry.live);
        }
        // What an Antigravity session streamed is written as it stood, and reaches Hive's copy
        // (review finding 2): its effects are applied, not dropped.
        let agy = entry.agy.as_mut().map(|agy| agy.exited(&mut entry.live));
        if let Some(effects) = agy {
            self.apply_agy(session, effects);
        }
        // A Codex or Antigravity agent stopped before its session was named never will be
        // (review finding 1).
        self.codex_agent_failed(session, "it was stopped before its session was named");
    }

    fn tick(&mut self) {
        let now = Instant::now();
        let mut late = Vec::new();
        for (session, entry) in &mut self.entries {
            entry.live.tick(now, self.config.request_timeout);
            if let Some(codex) = entry.codex.as_mut() {
                let effects = codex.tick(now);
                if !effects.is_empty() {
                    late.push((session.clone(), effects));
                }
            }
            match entry.live.follow_until {
                Some(until) if now < until => {
                    let _ = self.updates.send(Update::Grew {
                        session: session.clone(),
                    });
                }
                Some(_) => entry.live.follow_until = None,
                None => {}
            }
        }
        for (session, effects) in late {
            self.apply_codex(&session, effects);
        }
        if now.saturating_duration_since(self.last_pool) >= POOL_EVERY {
            self.pool(now);
            self.wind_down(now);
        }
        // The tick settles only while a wait may run out of time, or an agent's on the user is yet
        // to be told of (7b.50), or its news waits for its parent.
        let due =
            |r: &Run| !r.waiting.is_empty() || r.held || r.asking.is_some_and(|(_, told)| !told);
        if self.runs.values().any(due) {
            self.settle_runs(now);
        }
    }

    /// Keeps each engine's newest reading: two given at once may come out of order.
    fn take_readings(&mut self, new: crate::usage_limits::Readings) {
        let held = &mut self.readings;
        let seen = |ms: Option<u64>| ms.unwrap_or(0);
        if seen(new.claude.as_ref().map(|u| u.seen_ms))
            >= seen(held.claude.as_ref().map(|u| u.seen_ms))
        {
            held.claude = new.claude;
        }
        if seen(new.codex.as_ref().map(|u| u.seen_ms))
            >= seen(held.codex.as_ref().map(|u| u.seen_ms))
        {
            held.codex = new.codex;
        }
        if seen(new.agy.as_ref().map(|u| u.seen_ms)) >= seen(held.agy.as_ref().map(|u| u.seen_ms)) {
            held.agy = new.agy;
        }
    }

    /// Holds the working sessions to the user's usage limits (7b.51): each that has reached one is
    /// told once a window to wind down (not on Antigravity, which hears nothing mid-turn), and an engine they work on whose usage was read a while
    /// ago is read again. An idle session is told nothing. Codex reports its usage by itself as a
    /// turn runs, so nothing reads it.
    fn wind_down(&mut self, now: Instant) {
        use crate::usage_limits::{AGAIN, EVERY};
        let now_ms = now_ms();
        let mut working = BTreeMap::new();
        for (session, entry) in &mut self.entries {
            let Some(of) = entry.limits_of().filter(|of| self.limits.on(*of)) else {
                entry.limits_told = Default::default();
                entry.past_stop = false;
                continue;
            };
            let model = entry.model().map(str::to_owned);
            let (limits, readings) = (&self.limits, &self.readings);
            let on = model.as_deref();
            let reached = |line| crate::wind_down::reached(limits, line, readings, of, on, now_ms);
            let mut wind = reached(Line::WindDown);
            let told = &mut entry.limits_told;
            told.forget(&wind, readings, of, on, now_ms);
            let mut stop = reached(Line::HardStop);
            if let Some(past) = self.past_limits.get_mut(session) {
                past.forget(&stop, readings, of, on, now_ms);
                // Sent past it by the user, it is neither stopped nor told to wind down for it.
                stop.retain(|r| !past.holds(r));
                wind.retain(|r| !past.holds(r));
            }
            entry.past_stop = !stop.is_empty();
            if entry.child.is_some() && busy(entry) {
                working.insert(session.clone(), (of, model, wind, stop));
            }
        }
        let engines: std::collections::HashSet<LimitsOf> =
            working.values().map(|(of, ..)| *of).collect();
        for of in engines {
            let seen_ms = match of {
                LimitsOf::Claude => self.readings.claude.as_ref().map(|u| u.seen_ms),
                LimitsOf::Antigravity => self.readings.agy.as_ref().map(|u| u.seen_ms),
                LimitsOf::Codex => continue,
            };
            let old =
                seen_ms.is_none_or(|ms| u128::from(now_ms.saturating_sub(ms)) >= EVERY.as_millis());
            let asked = self.limits_asked.get(&of);
            if old && asked.is_none_or(|at| now.saturating_duration_since(*at) >= AGAIN) {
                self.limits_asked.insert(of, now);
                let _ = self.updates.send(Update::LimitsDue(of));
            }
        }
        for (session, (of, model, reached, stop)) in working {
            if !stop.is_empty() {
                self.stop_past_limit(&session, of, &stop, now);
                continue;
            }
            // One starting or restarting is looked at again once it is up.
            if reached.is_empty() || self.reach(&session) != Reach::Now {
                continue;
            }
            let Some(entry) = self.entries.get_mut(&session) else {
                continue;
            };
            // agy takes no message while a prompt runs: told, it would start another turn after
            // the one it is about. Only its hard stop ends a turn that runs.
            if entry.agy.is_some() {
                continue;
            }
            let model = model.as_deref();
            let told = &mut entry.limits_told;
            let fresh = told.fresh(reached, &self.readings, of, model, now_ms);
            if fresh.is_empty() {
                continue;
            }
            let text = crate::wind_down::told_text(of, &fresh, now_ms);
            if let Err(why) = self.prompt_session(&session, text, now) {
                eprintln!("hive: a session was not told of a usage limit: {why}");
            }
        }
    }

    /// Stops `session`'s running turn as the user's Stop does, a hard stop of the user's being
    /// reached, and says why in its chat. No process ends. One with no turn to stop yet is looked
    /// at again.
    fn stop_past_limit(&mut self, session: &str, of: LimitsOf, stop: &[Reached], now: Instant) {
        let Some(entry) = self.entries.get(session) else {
            return;
        };
        let turns = entry.live.state.turns;
        if entry.stopped_at.is_some_and(|(at, ended)| {
            ended == turns && now.saturating_duration_since(at) < STOP_AGAIN
        }) || self
            .command(Command::Interrupt(session.to_owned()))
            .is_err()
        {
            return;
        }
        if let Some(entry) = self.entries.get_mut(session) {
            entry.stopped_at = Some((now, turns));
            entry.live.state.notice = Some(format!(
                "Hive stopped this turn. {}",
                crate::wind_down::stopped_text(of, stop, now_ms())
            ));
            entry.live.changed = true;
        }
    }

    /// The user's limits of `line` reached by a session on `of` and `model`.
    fn reached(&self, line: Line, of: LimitsOf, model: Option<&str>) -> Vec<Reached> {
        crate::wind_down::reached(&self.limits, line, &self.readings, of, model, now_ms())
    }

    /// Whose limits a message to `target` draws on, and the model it goes to: the one picked, or
    /// the one its session runs on, or with no process the one its transcript recorded. An agent's
    /// engine is its own, which the UI does not name.
    fn draws_on(&self, target: &Target) -> Option<(LimitsOf, Option<String>)> {
        let entry = self.entries.get(&target.session);
        let of = match entry.filter(|e| e.target.agent_of.is_some()) {
            Some(agent) => agent.limits_of()?,
            None => match target.engine {
                Some(Engine::Codex) => LimitsOf::Codex,
                Some(Engine::Antigravity) => LimitsOf::Antigravity,
                _ if target.local.is_some() => return None,
                _ => LimitsOf::Claude,
            },
        };
        let running = || entry.and_then(|e| e.model().map(str::to_owned));
        let recorded = || target.recorded_model.clone();
        Some((of, target.model.clone().or_else(running).or_else(recorded)))
    }

    /// Why a message to `target` does not go: a hard stop is reached that the user has not sent
    /// this session past.
    fn past_limit(&self, target: &Target) -> Option<String> {
        let (of, model) = self.draws_on(target)?;
        let mut stop = self.reached(Line::HardStop, of, model.as_deref());
        if let Some(past) = self.past_limits.get(&target.session) {
            stop.retain(|r| !past.holds(r));
        }
        (!stop.is_empty()).then(|| crate::wind_down::stopped_text(of, &stop, now_ms()))
    }

    /// Why no agent starts on `model`, a `start_agent` call's: the user's limit on its engine is
    /// reached (7b.51). One on the user's own model server has none.
    fn over_limit(&self, model: &str) -> Option<String> {
        let (of, model) = if let Some(model) = model.strip_prefix(agent_runs::CODEX_PREFIX) {
            (LimitsOf::Codex, model)
        } else {
            let model = model.strip_prefix(agent_runs::AGY_PREFIX)?;
            (LimitsOf::Antigravity, model)
        };
        let reached = self.reached(Line::WindDown, of, Some(model));
        (!reached.is_empty()).then(|| crate::wind_down::refused_text(of, &reached, now_ms()))
    }

    fn pool(&mut self, now: Instant) {
        self.last_pool = now;
        let slots = self.pool_slots();
        for session in pool::to_stop(&slots, &self.config.pool, now) {
            self.stop(&session, now);
        }
        self.compact_idle(now);
    }

    /// Auto compact while idle (7b.47, t721): each running Claude or Codex session idle past the
    /// minutes set, its context past its engine's mark, is compacted as the user's `/compact` or
    /// Codex's compaction would. Not an agent's (`compact_agent` is its session's), not an
    /// Antigravity session's, not one restarting, and not one the pool keeps out (a Codex thread
    /// with no rollout yet, or one whose message waits).
    fn compact_idle(&mut self, now: Instant) {
        let auto = self.auto;
        if !auto.on {
            return;
        }
        let sessions: Vec<pool::Compactable> = self
            .entries
            .iter()
            .filter(|(session, e)| {
                e.child.is_some()
                    && e.agy.is_none()
                    && e.target.agent_of.is_none()
                    && !e.past_stop
                    && !self.restarting(session)
            })
            .filter_map(|(session, e)| {
                Some(pool::Compactable {
                    slot: self.poolable(session)?,
                    context: e.live.context,
                    mark: u64::from(if e.codex.is_some() {
                        auto.codex_at
                    } else {
                        auto.claude_at
                    }),
                    done: e.live.auto_done,
                })
            })
            .collect();
        let idle = Duration::from_secs(u64::from(auto.idle_minutes) * 60);
        for session in pool::to_compact(&sessions, idle, now) {
            let Some(entry) = self.entries.get_mut(&session) else {
                continue;
            };
            // Not again until the user sends a message, whatever comes of this one.
            entry.live.auto_done = true;
            // The user's last use, given back when the compaction's turn ends (7b.47 close).
            let kept = entry.live.last_used;
            if let Some(codex) = entry.codex.as_mut() {
                match codex.compact(&mut entry.live, now) {
                    Ok(effects) => {
                        entry.live.auto_pending = Some(auto.idle_minutes);
                        entry.live.auto_kept = Some(kept);
                        self.apply_codex(&session, effects);
                    }
                    Err(why) => eprintln!("hive: Codex session {session} was not compacted: {why}"),
                }
                continue;
            }
            let message = super::Outgoing {
                uuid: agent_runs::new_session_id(),
                text: "/compact".into(),
                attachments: Vec::new(),
            };
            let effects = entry.live.prompt(message.input(), now);
            // After `prompt`, which ends the hold for a message of the user's.
            entry.live.auto_done = true;
            entry.live.auto_pending = Some(auto.idle_minutes);
            entry.live.auto_kept = Some(kept);
            self.apply(&session, effects);
        }
    }

    /// Makes room for `target`'s process on its local server, when the server has a limit
    /// (`LocalServer::sessions`, 7b.31): at the limit, the server's least recently used idle
    /// processes stop (the user's choice, 2026-11-13); when too few are idle, none stops and the
    /// start is refused with why, never queued (decided 2026-11-12). Processes starting count, as
    /// they will run.
    fn room_on_server(&mut self, target: &Target, now: Instant) -> Result<(), String> {
        let Some(id) = target.local.as_deref() else {
            return Ok(());
        };
        let Some(server) = self.local_servers.iter().find(|s| s.id == id) else {
            return Ok(());
        };
        let Some(limit) = server.sessions else {
            return Ok(());
        };
        let name = server.name.clone();
        let on: Vec<&String> = self
            .entries
            .iter()
            .filter(|(session, e)| {
                **session != target.session
                    && e.target.local.as_deref() == Some(id)
                    && (e.child.is_some() || e.live.state.process == Process::Starting)
            })
            .map(|(session, _)| session)
            .collect();
        let limit = limit as usize;
        if on.len() < limit {
            return Ok(());
        }
        let slots: Vec<Slot> = on
            .iter()
            .filter(|s| self.entries.get(**s).is_some_and(|e| e.child.is_some()))
            .filter_map(|s| self.poolable(s))
            .collect();
        let Some(stop) = pool::to_free(&slots, on.len() + 1 - limit) else {
            let sessions = if limit == 1 { "session" } else { "sessions" };
            return Err(format!(
                "{name} runs at most {limit} {sessions} at once (its limit in Settings, Local \
                 models), and each one running is busy. Wait for one to finish, stop one, or raise \
                 the limit."
            ));
        };
        for session in stop {
            self.stop(&session, now);
        }
        Ok(())
    }

    /// The running processes as the warm pool sees them.
    fn pool_slots(&self) -> Vec<Slot> {
        self.entries
            .iter()
            .filter(|(_, e)| e.child.is_some())
            .filter_map(|(session, _)| self.poolable(session))
            .collect()
    }

    /// `session`'s slot in the warm pool, or `None` for one the pool must not stop: a Codex thread
    /// this process started that has run no turn has no rollout, so ended it could never be
    /// resumed (7b.28 review finding 2, seen on 0.167.2), nor one whose message waits for its
    /// thread or turn (7b.29). A resumed thread has a rollout (re-review RR1), and a draft's
    /// process with no message waiting has no thread yet: the pool may stop either.
    fn poolable(&self, session: &str) -> Option<Slot> {
        let entry = self.entries.get(session)?;
        if entry
            .codex
            .as_ref()
            .is_some_and(|c| c.fresh() || c.waiting())
        {
            return None;
        }
        // An Antigravity draft's message waits for its session: not one to stop (7b.38).
        if entry.agy.as_ref().is_some_and(AgySession::waiting) {
            return None;
        }
        let mut slot = entry.live.slot();
        // An agent whose end it is yet to be told of runs on as a background job does (7b.50).
        slot.jobs |= self
            .runs
            .values()
            .any(|r| r.owed.is_some() && r.parent == session);
        Some(slot)
    }

    /// Sends every changed state to the shell and the handle.
    fn publish(&mut self) {
        for (session, entry) in self.entries.iter_mut() {
            // Before the state that shows them: the shell records each (7b.47, t721).
            for (row, minutes) in entry.live.auto_named.drain(..) {
                let session = session.clone();
                let _ = self.updates.send(Update::AutoCompacted {
                    session,
                    row,
                    minutes,
                });
            }
            if !entry.live.changed {
                continue;
            }
            entry.live.changed = false;
            self.revision += 1;
            entry.live.state.revision = self.revision;
            let state = entry.live.state.clone();
            self.shared
                .states
                .lock()
                .insert(state.session.clone(), state.clone());
            let _ = self.updates.send(Update::State(Box::new(state)));
        }
    }
}

/// A message as an Antigravity prompt (7b.38): its text, a text file's contents after it, and
/// its images; agy takes no PDF.
fn agy_blocks(message: &super::Outgoing) -> Result<Vec<hive_protocol::acp::PromptBlock>, String> {
    use hive_protocol::acp::PromptBlock;
    let mut text = message.text.clone();
    let mut images = Vec::new();
    for attachment in &message.attachments {
        match attachment {
            super::OutgoingAttachment::Image { media_type, data } => {
                images.push(PromptBlock::Image {
                    mime_type: media_type.clone(),
                    data: data.clone(),
                })
            }
            super::OutgoingAttachment::Text { title, text: body } => {
                text.push_str(&format!(
                    "\n\n{}:\n{body}",
                    title.as_deref().unwrap_or("A file")
                ));
            }
            super::OutgoingAttachment::Pdf { .. } => {
                return Err("An Antigravity session takes no PDF in this version of Hive.".into());
            }
        }
    }
    let mut blocks = images;
    if !text.trim().is_empty() {
        blocks.push(PromptBlock::Text(text));
    }
    Ok(blocks)
}

/// What a Codex session's turns run on, from its target (7b.29): a mode that is none of Codex's
/// presets (a Claude mode, or none) is the default preset.
fn codex_settings(target: &Target) -> TurnSettings {
    TurnSettings {
        model: target.model.clone(),
        effort: target.effort.clone(),
        preset: target
            .mode
            .as_deref()
            .and_then(Preset::named)
            .unwrap_or_default(),
    }
}

/// Whether a process started on `target` is served Hive's own tools (the preview's and the
/// project's), as the engine is configured. An agent held to a tool list (read only, edits) is
/// served none: the preview's clicks, typing and scripts, and the proposal cards, are not read
/// only (7b.27 review finding 6). A Codex or Antigravity agent is served only `agent_tools`
/// whatever this says (2026-12-16), an Antigravity one's bridge token opening that alone.
fn hosted(host_tools: bool, target: &Target) -> bool {
    host_tools && target.tools.is_none()
}

/// Phase 7b.27, item 264, in the owner: a session's agent calls once allowed. The agent runs on
/// fake-claude replaying p10 (2.1.322); the parent session runs no process, so its answers wait in
/// its held lines, where the tests read them.
#[cfg(test)]
mod agent_tests {
    use super::*;
    use crate::local::LocalServer;
    use serde_json::{Value, json};

    fn fake_claude() -> std::path::PathBuf {
        let deps = std::env::current_exe().unwrap();
        let dir = deps.parent().unwrap().parent().unwrap();
        dir.join(format!("fake-claude{}", std::env::consts::EXE_SUFFIX))
    }

    fn server() -> LocalServer {
        LocalServer {
            id: format!("hive-test-agent-{}", std::process::id()),
            name: "Test server".into(),
            url: "http://localhost:9".into(),
            model: "qwen3-coder".into(),
            context: 65_536,
            sessions: None,
        }
    }

    struct Rig {
        owner: Owner,
        events: mpsc::Receiver<ChildEvent>,
        checks: mpsc::UnboundedReceiver<Internal>,
        _updates: mpsc::UnboundedReceiver<Update>,
        tmp: tempfile::TempDir,
    }

    fn rig() -> Rig {
        rig_with(None)
    }

    /// The rig with its agents on fake-claude replaying `probe` (2.1.322) in place of p10.
    fn rig_on(probe: &str) -> Rig {
        let mut r = rig();
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../fixtures/cli-2.1.322/stream/{probe}.jsonl"));
        r.owner.config.customize = Some(Arc::new(move |_: &Target, options| {
            options.env.push((
                "FAKE_CLAUDE_FIXTURE".into(),
                fixture.clone().into_os_string(),
            ));
        }));
        r
    }

    /// The rig with fake-codex replaying `codex` (a 0.167.2 stream) as its Codex (7b.30); without,
    /// a Codex that is not on this machine, so no test reaches the user's own.
    fn rig_with(codex: Option<&str>) -> Rig {
        rig_both(codex, None)
    }

    /// The rig with fake-agy replaying `agy` (a 1.5.24 stream, the newest tested) as its Antigravity CLI (7b.39);
    /// without, an agy that is not on this machine, so no test reaches the user's own.
    fn rig_both(codex: Option<&str>, agy: Option<&str>) -> Rig {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/cli-2.1.322/stream/p10.jsonl");
        let mut config = EngineConfig::new(fake_claude().into());
        match codex {
            Some(probe) => {
                let deps = std::env::current_exe().unwrap();
                let dir = deps.parent().unwrap().parent().unwrap();
                config.codex_program = dir
                    .join(format!("fake-codex{}", std::env::consts::EXE_SUFFIX))
                    .into_os_string();
                // A probe of 0.167.2 by its name, another version's as `codex-<version>/<probe>`.
                let (version, probe) = probe.split_once('/').unwrap_or(("codex-0.167.2", probe));
                let stream = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join(format!("../../fixtures/{version}/stream/{probe}.jsonl"));
                config
                    .env
                    .push(("FAKE_CODEX_FIXTURE".into(), stream.into_os_string()));
            }
            None => config.codex_program = "hive-test-no-codex-here".into(),
        }
        match agy {
            Some(probe) => {
                let deps = std::env::current_exe().unwrap();
                let dir = deps.parent().unwrap().parent().unwrap();
                config.agy_program = dir
                    .join(format!("fake-agy{}", std::env::consts::EXE_SUFFIX))
                    .into_os_string();
                let stream = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join(format!("../../fixtures/agy-1.5.24/stream/{probe}.jsonl"));
                config
                    .env
                    .push(("FAKE_AGY_FIXTURE".into(), stream.into_os_string()));
            }
            None => config.agy_program = "hive-test-no-agy-here".into(),
        }
        config.check_before_resume = false;
        config.customize = Some(Arc::new(move |_: &Target, options| {
            options.env.push((
                "FAKE_CLAUDE_FIXTURE".into(),
                fixture.clone().into_os_string(),
            ));
        }));
        let (updates, updates_rx) = mpsc::unbounded_channel();
        let (mut owner, events, checks) = Owner::new(config, updates, Arc::new(Shared::default()));
        owner.local_servers = vec![server()];
        let tmp = tempfile::tempdir().unwrap();
        let parent = Target {
            session: "parent".into(),
            cwd: tmp.path().to_string_lossy().into_owned(),
            start: Start::Resume,
            model: None,
            effort: None,
            mode: None,
            resume_unknown: false,
            project: Some("p".into()),
            local: None,
            local_env: Default::default(),
            tools: None,
            agent_of: None,
            chat: false,
            recorded_model: None,
            engine: None,
        };
        owner.entries.insert(
            "parent".into(),
            Entry {
                live: LiveSession::new("parent", Instant::now()),
                codex: None,
                agy: None,
                child: None,
                target: parent,
                held: Vec::new(),
                limits_told: Default::default(),
                past_stop: false,
                stopped_at: None,
            },
        );
        Rig {
            owner,
            events,
            checks,
            _updates: updates_rx,
            tmp,
        }
    }

    impl Rig {
        fn call(&mut self, request_id: &str, call: AgentRunCall) {
            self.owner
                .run_agent("parent", request_id.into(), json!(7), call, Instant::now());
        }

        /// A start: its key is read off the owner, and the start goes on once it comes.
        async fn call_start(&mut self, request_id: &str, call: AgentRunCall) {
            self.call(request_id, call);
            if self.owner.key_reads.is_empty() {
                return;
            }
            let read = tokio::time::timeout(Duration::from_secs(10), self.checks.recv())
                .await
                .expect("the key is read")
                .expect("the owner runs");
            self.owner.internal(read);
        }

        /// The text of the parent's answer to `request_id`, once one is held.
        fn answer(&self, request_id: &str) -> Option<String> {
            self.owner.entries["parent"].held.iter().find_map(|line| {
                let v = line.to_value();
                (v["response"]["request_id"] == request_id).then(|| {
                    let result: &Value = &v["response"]["response"]["mcp_response"]["result"];
                    result["content"][0]["text"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned()
                })
            })
        }

        /// Runs the agents' events until `request_id` is answered.
        async fn until_answered(&mut self, request_id: &str) -> String {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
            loop {
                if let Some(text) = self.answer(request_id) {
                    return text;
                }
                let event = tokio::time::timeout_at(deadline, self.events.recv())
                    .await
                    .expect("timed out")
                    .expect("the driver runs");
                self.owner.child_event(event);
            }
        }

        fn start(&self, wait: bool) -> AgentRunCall {
            AgentRunCall::Start {
                model: server().id,
                task: "hello".into(),
                mode: AgentMode::ReadOnly,
                cwd: None,
                wait: wait.then_some(agent_runs::REPLY_CHARS),
            }
        }

        fn agent(&self) -> String {
            self.owner.entries["parent"].live.state.agents[0]
                .session
                .clone()
        }
    }

    #[test]
    fn the_models_are_the_kept_servers() {
        let mut r = rig();
        r.call("m1", AgentRunCall::ListModels);
        let text = r.answer("m1").unwrap();
        assert!(
            text.contains(&server().id) && text.contains("qwen3-coder"),
            "{text}"
        );
        r.owner.local_servers.clear();
        r.call("m2", AgentRunCall::ListModels);
        assert!(r.answer("m2").unwrap().contains("no model server"));
    }

    /// 7b.30 (the user's report, 2026-11-12: a message_agent with wait stayed "running" though
    /// the agent had replied): a message sent while the agent's turn runs a tool is taken into
    /// that turn (p23), which ends with one result for both. Counted as a turn of its own, the
    /// message left a result owed that never came: the wait held to its cap and the agent read
    /// running. Told by the transcript that it joined, the wait takes the turn it joined.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_wait_on_a_message_the_running_turn_took_answers_at_that_turns_end() {
        let mut r = rig_on("p23-queued");
        let task = AgentRunCall::Start {
            model: server().id,
            task: "Use the Bash tool to run exactly: sleep 8 && echo first  Then reply with its output.".into(),
            mode: AgentMode::Everything,
            cwd: None,
            wait: None,
        };
        r.call_start("s1", task).await;
        let agent = r.agent();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        // Until the tool runs: the CLI said its task started.
        while r.owner.entries[&agent].live.state.jobs.is_empty()
            && r.owner.entries[&agent].live.state.foreground.is_empty()
        {
            let event = tokio::time::timeout_at(deadline, r.events.recv())
                .await
                .expect("timed out before the tool ran")
                .expect("the driver runs");
            r.owner.child_event(event);
        }
        r.call(
            "m1",
            AgentRunCall::Message {
                id: agent.clone(),
                text: "Reply with exactly: second".into(),
                wait: Some(agent_runs::REPLY_CHARS),
            },
        );
        let message = r.owner.entries[&agent]
            .live
            .state
            .sent
            .last()
            .unwrap()
            .uuid
            .clone();
        // The turn ends, with one result for both.
        while r.owner.entries[&agent].live.state.turns == 0 {
            let event = tokio::time::timeout_at(deadline, r.events.recv())
                .await
                .expect("timed out before the turn ended")
                .expect("the driver runs");
            r.owner.child_event(event);
        }
        assert_eq!(
            r.answer("m1"),
            None,
            "a turn of its own was expected: the symptom"
        );
        // The shell read the transcript's queued_command for it.
        r.owner
            .command(Command::Joined(agent.clone(), vec![message]))
            .unwrap();
        let text = r.answer("m1").expect("answered at the turn it joined");
        assert!(
            text.contains("replied") && text.contains("second"),
            "{text}"
        );
        assert!(!r.owner.entries[&agent].live.turn_owed(), "no result owed");
        assert_eq!(
            r.owner.entries["parent"].live.state.agents[0].state,
            AgentState::Done
        );
        r.owner.stop(&agent, Instant::now());
    }

    /// 7b.30 (the user's report): an agent started in a folder inside its parent's has the shell
    /// show that folder's project inside the parent's project; one in the parent's own folder
    /// asks nothing.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_in_a_folder_inside_its_parents_asks_for_a_sub_project() {
        let mut r = rig();
        let sub = r.tmp.path().join("sim");
        std::fs::create_dir(&sub).unwrap();
        let start = |cwd: Option<String>| AgentRunCall::Start {
            model: server().id,
            task: "hello".into(),
            mode: AgentMode::ReadOnly,
            cwd,
            wait: None,
        };
        r.call_start("s0", start(None)).await;
        r.call_start("s1", start(Some("sim".into()))).await;
        let mut asked = Vec::new();
        while let Ok(update) = r._updates.try_recv() {
            if let Update::AgentFolder { folder, project } = update {
                asked.push((folder, project));
            }
        }
        assert_eq!(
            asked,
            vec![(sub.to_string_lossy().into_owned(), "p".to_owned())]
        );
        for agent in r.owner.entries["parent"].live.state.agents.clone() {
            r.owner.stop(&agent.session, Instant::now());
        }
    }

    /// 7b.31: compact_agent compacts the session's own agent on a local server (p52, recorded on
    /// one) and answers with its context before and after against the server's window; mid-turn
    /// it is refused, and so is an agent another session started.
    #[tokio::test(flavor = "multi_thread")]
    async fn compact_agent_answers_with_the_context_before_and_after() {
        let mut r = rig_on("p52-local-compact");
        r.call_start("s1", r.start(false)).await;
        let agent = r.agent();
        // Its task's turn runs: no compaction then.
        r.call("c0", AgentRunCall::Compact { id: agent.clone() });
        let refused = r.answer("c0").unwrap();
        assert!(refused.contains("turn is running"), "{refused}");
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while r.owner.entries[&agent].live.turn_owed() {
            let event = tokio::time::timeout_at(deadline, r.events.recv())
                .await
                .expect("timed out")
                .expect("the driver runs");
            r.owner.child_event(event);
        }
        r.call("c1", AgentRunCall::Compact { id: agent.clone() });
        assert_eq!(r.answer("c1"), None, "answered once the compaction ends");
        assert_eq!(
            r.owner.entries[&agent]
                .live
                .state
                .sent
                .last()
                .map(|s| s.text.as_str()),
            Some("/compact")
        );
        let text = r.until_answered("c1").await;
        // p52: 13313 before, 3197 after; the rig's server has a 65536-token window.
        assert_eq!(
            text,
            "Agent ".to_owned()
                + &agent
                + " is compacted: its context went from 13313 tokens (21% of the server's 65536) \
                   to 3197 tokens (5% of the server's 65536)."
        );
        r.call(
            "c2",
            AgentRunCall::Compact {
                id: "not-ours".into(),
            },
        );
        assert!(r.answer("c2").is_some_and(|t| !t.contains("compacted")));
        r.owner.stop(&agent, Instant::now());
    }

    /// Feeds `r`'s child events until `session` owes no turn.
    async fn turn_done(r: &mut Rig, session: &str) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while r.owner.entries[session].live.turn_owed() {
            let event = tokio::time::timeout_at(deadline, r.events.recv())
                .await
                .expect("timed out")
                .expect("the driver runs");
            r.owner.child_event(event);
        }
    }

    /// 7b.47 (t721), on p52 (2.1.322): a running session idle past the minutes set, its context
    /// past the mark, is sent `/compact` once; the compaction's row is tagged, by the boundary's
    /// uuid, and the shell is told to record it.
    #[tokio::test(flavor = "multi_thread")]
    async fn t721_an_idle_session_past_its_mark_is_compacted_once_and_its_row_named() {
        let mut r = rig_on("p52-local-compact");
        let auto = crate::settings::AutoCompact {
            on: true,
            idle_minutes: 10,
            claude_at: 10_000,
            codex_at: 2_000_000,
        };
        r.owner.command(Command::AutoCompact(auto)).unwrap();
        let target = r.owner.entries["parent"].target.clone();
        r.owner
            .command(Command::Send(
                target,
                super::super::Outgoing {
                    uuid: "u1".into(),
                    text: "Name three planets of the solar system, one per line, then stop.".into(),
                    attachments: Vec::new(),
                },
            ))
            .unwrap();
        turn_done(&mut r, "parent").await;
        assert!(
            r.owner.entries["parent"].live.context >= Some(10_000),
            "p52's first reply sent past 13k"
        );
        let sent = |r: &Rig| r.owner.entries["parent"].live.state.sent.len();
        let before = sent(&r);
        let now = Instant::now();
        r.owner.compact_idle(now + Duration::from_secs(9 * 60));
        assert_eq!(sent(&r), before, "not idle long enough");
        let used = r.owner.entries["parent"].live.last_used;
        r.owner.compact_idle(now + Duration::from_secs(11 * 60));
        assert_eq!(
            r.owner.entries["parent"]
                .live
                .state
                .sent
                .last()
                .map(|s| s.text.as_str()),
            Some("/compact")
        );
        turn_done(&mut r, "parent").await;
        // Not the user's use: the pool goes by their last, as before it (7b.47 close).
        let live = &r.owner.entries["parent"].live;
        assert_eq!((live.last_used, live.auto_kept), (used, None));
        // Once: still past the mark (the context read is the last reply's), but done.
        r.owner.compact_idle(now + Duration::from_secs(30 * 60));
        assert_eq!(sent(&r), before + 1);
        let row = "compaction:877eaa61-717d-4c4b-ae7d-a4fb0715bf4f";
        assert_eq!(
            r.owner.entries["parent"].live.state.auto_compacted,
            std::collections::BTreeMap::from([(row.to_owned(), 10)])
        );
        r.owner.publish();
        let mut recorded = Vec::new();
        while let Ok(update) = r._updates.try_recv() {
            if let Update::AutoCompacted {
                session,
                row,
                minutes,
            } = update
            {
                recorded.push((session, row, minutes));
            }
        }
        assert_eq!(recorded, vec![("parent".to_owned(), row.to_owned(), 10)]);
        r.owner.stop("parent", Instant::now());
    }

    /// 7b.47 (t721): auto compact off, an agent, or a mark not reached leaves a session alone.
    #[tokio::test(flavor = "multi_thread")]
    async fn t721_off_an_agent_or_under_the_mark_compacts_nothing() {
        let mut r = rig();
        r.owner.spawn("parent", Instant::now()).unwrap();
        let later = Instant::now() + Duration::from_secs(60 * 60);
        let on = crate::settings::AutoCompact {
            on: true,
            idle_minutes: 1,
            claude_at: 50_000,
            codex_at: 50_000,
        };
        let entry = r.owner.entries.get_mut("parent").unwrap();
        entry.live.context = Some(50_000);
        let sent = |r: &Rig| r.owner.entries["parent"].live.state.sent.len();
        r.owner.auto = crate::settings::AutoCompact { on: false, ..on };
        r.owner.compact_idle(later);
        assert_eq!(sent(&r), 0, "off");
        r.owner.auto = on;
        r.owner.entries.get_mut("parent").unwrap().target.agent_of = Some("p".into());
        r.owner.compact_idle(later);
        assert_eq!(sent(&r), 0, "an agent's is its session's to compact");
        r.owner.entries.get_mut("parent").unwrap().target.agent_of = None;
        r.owner.entries.get_mut("parent").unwrap().live.context = Some(49_999);
        r.owner.compact_idle(later);
        assert_eq!(sent(&r), 0, "under the mark");
        r.owner.stop("parent", Instant::now());
    }

    /// 7b.31: a Codex agent is not compacted (the user's choice, 2026-11-12: local agents only).
    #[tokio::test(flavor = "multi_thread")]
    async fn compact_agent_refuses_a_codex_agent() {
        let mut r = rig_with(Some("c01-text"));
        r.call("s1", codex_start(AgentMode::ReadOnly, true));
        r.until_answered("s1").await;
        let agent = r.agent();
        r.call("c1", AgentRunCall::Compact { id: agent.clone() });
        let refused = r.answer("c1").unwrap();
        assert!(refused.contains("runs on Codex"), "{refused}");
        r.owner.stop(&agent, Instant::now());
    }

    /// 7b.32, the user's report (2026-11-14): an agent's start is recorded with its parent, so
    /// the session tabs leave it out; a Codex agent's under the thread Codex named, not its draft.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agents_start_is_recorded_with_its_parent() {
        let started = |r: &mut Rig| {
            let mut seen = Vec::new();
            while let Ok(update) = r._updates.try_recv() {
                if let Update::AgentStarted { agent, parent } = update {
                    seen.push((agent, parent));
                }
            }
            seen
        };
        let mut r = rig();
        r.call_start("s1", r.start(false)).await;
        let agent = r.agent();
        assert_eq!(started(&mut r), vec![(agent.clone(), "parent".to_owned())]);
        r.owner.stop(&agent, Instant::now());

        let mut r = rig_with(Some("c01-text"));
        r.call("s1", codex_start(AgentMode::ReadOnly, false));
        let draft = r.agent();
        assert!(
            started(&mut r).is_empty(),
            "nothing before Codex names the thread"
        );
        r.until_answered("s1").await;
        assert_eq!(
            started(&mut r),
            vec![(C01_THREAD.to_owned(), "parent".to_owned())]
        );
        assert_ne!(draft, C01_THREAD);
        r.owner.stop(C01_THREAD, Instant::now());
    }

    /// 7b.31 re-review RR-D: a Codex agent whose process cannot start keeps no session of the
    /// agent that never was, as a local one's refused start does (finding 2's twin).
    #[tokio::test(flavor = "multi_thread")]
    async fn rr_d_a_codex_start_that_cannot_spawn_keeps_no_session() {
        let mut r = rig_with(None);
        let mut before: Vec<String> = r.owner.entries.keys().cloned().collect();
        before.sort();
        r.call("s1", codex_start(AgentMode::ReadOnly, false));
        assert!(r.answer("s1").is_some(), "answered with why");
        let mut after: Vec<String> = r.owner.entries.keys().cloned().collect();
        after.sort();
        assert_eq!(after, before);
        assert!(r.owner.entries["parent"].live.state.agents.is_empty());
    }

    /// 7b.31 review finding 2: room is made on a server only for a process that will start: a
    /// start refused first (its server its own once a turn ran) stops nothing on the server.
    #[tokio::test(flavor = "multi_thread")]
    async fn review_f2_a_refused_start_stops_nothing_to_make_room() {
        let mut r = rig();
        r.owner.local_servers[0].sessions = Some(1);
        let target = |session: &str, local: Option<String>| Target {
            session: session.into(),
            cwd: r.tmp.path().to_string_lossy().into_owned(),
            start: Start::New,
            model: None,
            effort: None,
            mode: None,
            resume_unknown: false,
            project: Some("p".into()),
            local_env: local
                .as_ref()
                .map(|_| crate::local::LocalEnv::for_server(&server(), None))
                .unwrap_or_default(),
            local,
            tools: None,
            agent_of: None,
            chat: false,
            recorded_model: None,
            engine: None,
        };
        let now = Instant::now();
        // An idle session on the server, at its limit of 1.
        r.owner
            .ensure(target("on-server", Some(server().id)), now)
            .unwrap();
        // A Claude session that has run a turn, asked to move onto the server: refused.
        r.owner.ensure(target("claude", None), now).unwrap();
        r.owner.entries.get_mut("claude").unwrap().live.state.turns = 1;
        let refused = r
            .owner
            .ensure(target("claude", Some(server().id)), now)
            .unwrap_err();
        assert!(refused.contains("its own once a turn has run"), "{refused}");
        assert!(
            r.owner.entries["on-server"].child.is_some(),
            "the idle one was stopped for a start that never came"
        );
        r.owner.stop("on-server", now);
        r.owner.stop("claude", now);
    }

    /// 7b.31: a server at its limit (`LocalServer::sessions`) makes room by stopping its least
    /// recently used idle process (the user's choice, 2026-11-13), and refuses a start, with why,
    /// when every process on it is busy; a server with no limit takes any number.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_server_at_its_limit_stops_an_idle_process_or_refuses_a_start() {
        let mut r = rig();
        r.call_start("s1", r.start(true)).await;
        r.until_answered("s1").await;
        let first = r.agent();
        assert!(
            r.owner.entries[&first].child.is_some(),
            "the first is up, idle"
        );
        r.owner.local_servers[0].sessions = Some(1);

        r.call_start("s2", r.start(false)).await;
        let second = r.owner.entries["parent"].live.state.agents[1]
            .session
            .clone();
        assert!(r.answer("s2").unwrap().contains(&second));
        assert!(
            r.owner.entries[&first].child.is_none(),
            "the idle one stopped to make room"
        );
        assert!(r.owner.entries[&second].child.is_some());

        // The second's turn runs: no room, and nothing stops.
        r.call_start("s3", r.start(false)).await;
        let refused = r.answer("s3").unwrap();
        assert!(
            refused.contains("Test server runs at most 1 session at once"),
            "{refused}"
        );
        assert_eq!(r.owner.entries["parent"].live.state.agents.len(), 2);
        assert!(r.owner.entries[&second].child.is_some());
        // The refused agent never was: no session of it is kept (review finding 2).
        let sessions: Vec<&String> = r.owner.entries.keys().collect();
        assert_eq!(sessions.len(), 3, "{sessions:?}");

        // No limit: the third starts beside the second.
        r.owner.local_servers[0].sessions = None;
        r.call_start("s4", r.start(false)).await;
        assert_eq!(r.owner.entries["parent"].live.state.agents.len(), 3);
        assert!(r.owner.entries[&second].child.is_some());
        for agent in r.owner.entries["parent"].live.state.agents.clone() {
            r.owner.stop(&agent.session, Instant::now());
        }
    }

    /// 7b.31: a session started from the picker on a server counts against its limit too, and a
    /// process already up on its target needs no room.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_picker_session_counts_against_its_servers_limit() {
        let mut r = rig();
        r.owner.local_servers[0].sessions = Some(1);
        let target = |session: &str| Target {
            session: session.into(),
            cwd: r.tmp.path().to_string_lossy().into_owned(),
            start: Start::New,
            model: Some("qwen3-coder".into()),
            effort: None,
            mode: None,
            resume_unknown: false,
            project: Some("p".into()),
            local: Some(server().id),
            local_env: crate::local::LocalEnv::for_server(&server(), None),
            tools: None,
            agent_of: None,
            chat: false,
            recorded_model: None,
            engine: None,
        };
        let (a, b) = (target("draft-a"), target("draft-b"));
        let now = Instant::now();
        r.owner.ensure(a.clone(), now).unwrap();
        // Up on its target already: no room is needed, and it is not stopped for its own start.
        r.owner.ensure(a, now).unwrap();
        assert!(r.owner.entries["draft-a"].child.is_some());
        // The picker's next session on the server: the idle one goes for it.
        r.owner.ensure(b, now).unwrap();
        assert!(r.owner.entries["draft-a"].child.is_none());
        assert!(r.owner.entries["draft-b"].child.is_some());
        r.owner.stop("draft-b", now);
    }

    /// 7b.30 review finding 1: a Codex start whose process ends before Codex names the thread
    /// is answered with why (c09 has no thread/start: fake-codex ends at it).
    #[tokio::test(flavor = "multi_thread")]
    async fn review_1_a_codex_start_whose_process_ends_first_answers() {
        let mut r = rig_with(Some("c09-model-list"));
        r.call("s1", codex_start(AgentMode::ReadOnly, false));
        let text = r.until_answered("s1").await;
        assert!(text.contains("could not start"), "{text}");
        assert!(r.owner.codex_starts.is_empty());
    }

    /// 7b.30 review finding 1: one stopped before its thread is named answers too.
    #[tokio::test(flavor = "multi_thread")]
    async fn review_1_a_codex_start_stopped_first_answers() {
        let mut r = rig_with(Some("c01-text"));
        r.call("s1", codex_start(AgentMode::ReadOnly, false));
        let draft = r.agent();
        r.owner.stop(&draft, Instant::now());
        let text = r.answer("s1").expect("answered at the stop");
        assert!(text.contains("could not start"), "{text}");
        assert!(r.owner.codex_starts.is_empty());
    }

    /// 7b.30 re-review RR1: a Codex agent whose start call was cancelled, and whose process then
    /// ended before its thread was named, still reads as failed on its parent's list.
    #[tokio::test(flavor = "multi_thread")]
    async fn rr1_a_cancelled_codex_start_that_fails_reads_failed() {
        let mut r = rig_with(Some("c09-model-list"));
        r.call("s1", codex_start(AgentMode::ReadOnly, false));
        let draft = r.agent();
        r.owner.drop_waits("parent", Some(&json!(7)));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while r.owner.entries[&draft].child.is_some() {
            let event = tokio::time::timeout_at(deadline, r.events.recv())
                .await
                .expect("timed out before the process ended")
                .expect("the driver runs");
            r.owner.child_event(event);
        }
        r.owner.settle_runs(Instant::now());
        assert_eq!(r.answer("s1"), None, "the call was cancelled");
        assert_eq!(
            r.owner.entries["parent"].live.state.agents[0].state,
            AgentState::Failed
        );
    }

    /// 7b.30 review finding 3: a Codex start whose call the parent's CLI cancelled is not
    /// answered once the thread is named, as a Claude start whose key is read is not.
    #[tokio::test(flavor = "multi_thread")]
    async fn review_3_a_cancelled_codex_start_is_not_answered() {
        let mut r = rig_with(Some("c01-text"));
        r.call("s1", codex_start(AgentMode::ReadOnly, true));
        r.owner.drop_waits("parent", Some(&json!(7)));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while !r.owner.runs.contains_key(C01_THREAD) {
            let event = tokio::time::timeout_at(deadline, r.events.recv())
                .await
                .expect("timed out")
                .expect("the driver runs");
            r.owner.child_event(event);
        }
        assert_eq!(r.answer("s1"), None);
        assert!(
            r.owner.runs[C01_THREAD].waiting.is_empty(),
            "no wait for it"
        );
        r.owner.stop(C01_THREAD, Instant::now());
    }

    /// 7b.30 review finding 2: a wait on a message to a Codex agent whose turn runs is for the
    /// message's own turn, which Codex runs after it: never the running turn's reply. c01 runs
    /// one turn; the message's turn/start then ends fake-codex, so the wait hears the agent
    /// ended before it replied, not c01's "ok".
    #[tokio::test(flavor = "multi_thread")]
    async fn review_2_a_wait_on_a_busy_codex_agent_is_for_its_own_turn() {
        let mut r = rig_with(Some("c01-text"));
        r.call("s1", codex_start(AgentMode::ReadOnly, false));
        r.until_answered("s1").await;
        assert!(
            r.owner.entries[C01_THREAD].live.working(),
            "its task's turn runs"
        );
        r.call(
            "m1",
            AgentRunCall::Message {
                id: C01_THREAD.into(),
                text: "more".into(),
                wait: Some(agent_runs::REPLY_CHARS),
            },
        );
        let text = r.until_answered("m1").await;
        assert!(text.contains("ended before it replied"), "{text}");
    }

    /// 7b.48 review finding 7: a wait on a message sent behind another counts the other's turn;
    /// when the other joins the running turn instead, the wait is one turn sooner. Here two
    /// messages reach a Codex agent within the first's steer: once it is taken, the second's wait
    /// is for the turn after the running one, not the one after that.
    #[tokio::test(flavor = "multi_thread")]
    async fn r7_a_wait_behind_a_message_that_joins_comes_a_turn_sooner_on_codex() {
        const THREAD: &str = "01a27777-49a6-7922-88b6-cb8cbb4ab0f3";
        let mut r = rig_with(Some("codex-0.177.3/c22-steer"));
        r.call("s1", codex_start(AgentMode::ReadOnly, false));
        r.until_answered("s1").await;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while r.owner.entries[THREAD].live.state.overlay.is_none() {
            let event = tokio::time::timeout_at(deadline, r.events.recv())
                .await
                .expect("timed out before its reply streamed")
                .expect("the driver runs");
            r.owner.child_event(event);
        }
        for (request, text) in [("m1", "Stop counting now."), ("m2", "Then say done.")] {
            r.call(
                request,
                AgentRunCall::Message {
                    id: THREAD.into(),
                    text: text.into(),
                    wait: Some(agent_runs::REPLY_CHARS),
                },
            );
        }
        let turns = |r: &Rig| -> Vec<u32> {
            r.owner.runs[THREAD]
                .waiting
                .iter()
                .map(|w| w.reply_turn)
                .collect()
        };
        assert_eq!(turns(&r), vec![2, 3], "each counts what is owed before it");
        while r.owner.runs[THREAD].waiting[0].reply_turn != 1 {
            let event = tokio::time::timeout_at(deadline, r.events.recv())
                .await
                .expect("timed out before the first joined")
                .expect("the driver runs");
            r.owner.child_event(event);
        }
        assert_eq!(turns(&r), vec![1, 2]);
        r.owner.stop(THREAD, Instant::now());
    }

    /// 7b.48 re-review finding 1: a steer answered after its turn ended joined that turn, though
    /// the message behind it has started the next by the time the owner hears of it. Here the
    /// first turn has ended (one turn done) and the second runs when the steer's answer says so.
    #[tokio::test(flavor = "multi_thread")]
    async fn rr1_a_steer_answered_after_its_turn_ended_takes_that_turns_reply() {
        const THREAD: &str = "01a27777-49a6-7922-88b6-cb8cbb4ab0f3";
        let mut r = rig_with(Some("codex-0.177.3/c22-steer"));
        r.call("s1", codex_start(AgentMode::ReadOnly, false));
        r.until_answered("s1").await;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while r.owner.entries[THREAD].live.state.overlay.is_none() {
            let event = tokio::time::timeout_at(deadline, r.events.recv())
                .await
                .expect("timed out before its reply streamed")
                .expect("the driver runs");
            r.owner.child_event(event);
        }
        for (request, text) in [("m1", "Stop counting now."), ("m2", "Then say done.")] {
            r.call(
                request,
                AgentRunCall::Message {
                    id: THREAD.into(),
                    text: text.into(),
                    wait: Some(agent_runs::REPLY_CHARS),
                },
            );
        }
        let turns = |r: &Rig| -> Vec<u32> {
            r.owner.runs[THREAD]
                .waiting
                .iter()
                .map(|w| w.reply_turn)
                .collect()
        };
        assert_eq!(turns(&r), vec![2, 3]);
        let m1 = r.owner.runs[THREAD].waiting[0].message.clone().unwrap();
        let entry = r.owner.entries.get_mut(THREAD).unwrap();
        entry.live.state.turns = 1;
        assert!(entry.live.working(), "m2's turn runs");
        r.owner.joined(THREAD, &[m1], Instant::now(), true);
        assert_eq!(
            turns(&r),
            vec![2],
            "m1 answered by the turn that ended, m2's is next"
        );
        r.owner.stop(THREAD, Instant::now());
    }

    /// 7b.48 review finding 7 on Claude Code: as on Codex, and counted once however often the
    /// transcript says the first joined.
    #[tokio::test(flavor = "multi_thread")]
    async fn r7_a_wait_behind_a_message_that_joins_comes_a_turn_sooner_on_claude() {
        let mut r = rig_on("p23-queued");
        let task = AgentRunCall::Start {
            model: server().id,
            task: "Use the Bash tool to run exactly: sleep 8 && echo first  Then reply with its output.".into(),
            mode: AgentMode::Everything,
            cwd: None,
            wait: None,
        };
        r.call_start("s1", task).await;
        let agent = r.agent();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while r.owner.entries[&agent].live.state.jobs.is_empty()
            && r.owner.entries[&agent].live.state.foreground.is_empty()
        {
            let event = tokio::time::timeout_at(deadline, r.events.recv())
                .await
                .expect("timed out before the tool ran")
                .expect("the driver runs");
            r.owner.child_event(event);
        }
        for (request, text) in [
            ("m1", "Reply with exactly: second"),
            ("m2", "And then: third"),
        ] {
            r.call(
                request,
                AgentRunCall::Message {
                    id: agent.clone(),
                    text: text.into(),
                    wait: Some(agent_runs::REPLY_CHARS),
                },
            );
        }
        let first = r.owner.entries[&agent]
            .live
            .state
            .sent
            .iter()
            .find(|s| s.text == "Reply with exactly: second")
            .unwrap()
            .uuid
            .clone();
        let turns = |r: &Rig| -> Vec<u32> {
            r.owner.runs[&agent]
                .waiting
                .iter()
                .map(|w| w.reply_turn)
                .collect()
        };
        assert_eq!(turns(&r), vec![2, 3]);
        for _ in 0..2 {
            r.owner
                .command(Command::Joined(agent.clone(), vec![first.clone()]))
                .unwrap();
        }
        assert_eq!(turns(&r), vec![1, 2]);
        r.owner.stop(&agent, Instant::now());
    }

    /// 7b.48 re-review finding 2: only a message sent behind the one that joined counted it as a
    /// turn of its own. One sent ahead that did not join (a slash command waits for the turn's
    /// end, p40) keeps its wait.
    #[tokio::test(flavor = "multi_thread")]
    async fn rr2_a_wait_ahead_of_a_message_that_joins_keeps_its_turn() {
        let mut r = rig_on("p23-queued");
        let task = AgentRunCall::Start {
            model: server().id,
            task: "Use the Bash tool to run exactly: sleep 8 && echo first  Then reply with its output.".into(),
            mode: AgentMode::Everything,
            cwd: None,
            wait: None,
        };
        r.call_start("s1", task).await;
        let agent = r.agent();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while r.owner.entries[&agent].live.state.jobs.is_empty()
            && r.owner.entries[&agent].live.state.foreground.is_empty()
        {
            let event = tokio::time::timeout_at(deadline, r.events.recv())
                .await
                .expect("timed out before the tool ran")
                .expect("the driver runs");
            r.owner.child_event(event);
        }
        for (request, text) in [
            ("m1", "Reply with exactly: second"),
            ("m2", "And then: third"),
            ("m3", "And last: fourth"),
        ] {
            r.call(
                request,
                AgentRunCall::Message {
                    id: agent.clone(),
                    text: text.into(),
                    wait: Some(agent_runs::REPLY_CHARS),
                },
            );
        }
        let second = r.owner.entries[&agent]
            .live
            .state
            .sent
            .iter()
            .find(|s| s.text == "And then: third")
            .unwrap()
            .uuid
            .clone();
        let turns = |r: &Rig| -> Vec<u32> {
            r.owner.runs[&agent]
                .waiting
                .iter()
                .map(|w| w.reply_turn)
                .collect()
        };
        assert_eq!(turns(&r), vec![2, 3, 4]);
        r.owner
            .command(Command::Joined(agent.clone(), vec![second]))
            .unwrap();
        assert_eq!(
            turns(&r),
            vec![2, 1, 3],
            "m1 still owes its turn; m3 is one sooner"
        );
        r.owner.stop(&agent, Instant::now());
    }

    /// The user's request (2026-12-14), probe c22 on 0.177.3: a message to a Codex agent whose
    /// turn runs is slipped into that turn, so a wait on it hears that turn's reply, the one the
    /// message changed ("heather"), with no turn of its own after.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_wait_on_a_message_steered_into_a_codex_agents_turn_hears_that_turns_reply() {
        const THREAD: &str = "01a27777-49a6-7922-88b6-cb8cbb4ab0f3";
        let mut r = rig_with(Some("codex-0.177.3/c22-steer"));
        r.call("s1", codex_start(AgentMode::ReadOnly, false));
        r.until_answered("s1").await;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while r.owner.entries[THREAD].live.state.overlay.is_none() {
            let event = tokio::time::timeout_at(deadline, r.events.recv())
                .await
                .expect("timed out before its reply streamed")
                .expect("the driver runs");
            r.owner.child_event(event);
        }
        r.call(
            "m1",
            AgentRunCall::Message {
                id: THREAD.into(),
                text: "Stop counting now. Reply with just the word heather.".into(),
                wait: Some(agent_runs::REPLY_CHARS),
            },
        );
        let text = r.until_answered("m1").await;
        assert!(text.contains("heather"), "{text}");
        assert!(!text.contains("ended before"), "{text}");
        r.owner.stop(THREAD, Instant::now());
    }

    /// 7b.30: with Codex here its models are listed after the servers, `codex:` before each id,
    /// read off the owner (since 7b.31 from Codex's cache, as the fixture holds it).
    #[tokio::test(flavor = "multi_thread")]
    async fn codexs_models_are_listed_once_read() {
        let mut r = rig_with(Some("c09-model-list"));
        let cache = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/codex-0.167.2/cache/models_cache.json");
        r.owner.codex_models = Arc::new(super::super::codex_models::Catalog::new(
            r.owner.config.codex_program.clone(),
            r.owner.config.env.clone(),
            Some(cache),
        ));
        r.call("m1", AgentRunCall::ListModels);
        assert_eq!(r.answer("m1"), None, "read off the owner");
        let read = tokio::time::timeout(Duration::from_secs(30), r.checks.recv())
            .await
            .expect("the models are read")
            .expect("the owner runs");
        r.owner.internal(read);
        let text = r.answer("m1").unwrap();
        assert!(text.contains(&server().id), "{text}");
        assert!(text.contains("- codex:gpt-5.6-luna:"), "{text}");
        assert!(text.contains("ChatGPT plan"), "{text}");
    }

    /// The Codex agent's rig: its parent's task as c01 recorded it (a draft's first message, a
    /// thread named, the reply `ok`).
    const C01_THREAD: &str = "01a1d04b-f7dd-7913-81b3-7030f6da6ff3";

    fn codex_start(mode: AgentMode, wait: bool) -> AgentRunCall {
        AgentRunCall::Start {
            model: "codex:gpt-5.6-luna".into(),
            task: "Reply with ok.".into(),
            mode,
            cwd: None,
            wait: wait.then_some(agent_runs::REPLY_CHARS),
        }
    }

    /// 7b.30: a start on a Codex model is a Codex session of the parent's, on the model and the
    /// preset its mode maps to; it answers once Codex names the thread, with that id, which the
    /// run and the parent's row go by from then.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_codex_start_answers_with_the_thread_codex_named() {
        let mut r = rig_with(Some("c01-text"));
        r.call("s1", codex_start(AgentMode::ReadOnly, false));
        assert_eq!(r.answer("s1"), None, "not before Codex names the thread");
        let draft = r.agent();
        {
            let entry = &r.owner.entries[&draft];
            assert_eq!(entry.target.engine, Some(Engine::Codex));
            assert_eq!(entry.target.model.as_deref(), Some("gpt-5.6-luna"));
            assert_eq!(entry.target.mode.as_deref(), Some("read-only"));
            assert_eq!(entry.target.agent_of.as_deref(), Some("parent"));
            assert_eq!(entry.target.cwd, r.tmp.path().to_string_lossy());
        }
        let text = r.until_answered("s1").await;
        assert!(
            text.contains(C01_THREAD) && text.contains("Codex (gpt-5.6-luna)"),
            "{text}"
        );
        assert!(!text.contains(&draft), "{text}");
        assert_eq!(r.agent(), C01_THREAD, "the parent's row follows");
        assert!(r.owner.runs.contains_key(C01_THREAD) && !r.owner.runs.contains_key(&draft));
        let entry = &r.owner.entries[C01_THREAD];
        assert!(entry.live.is_agent, "an agent gets none of Hive's tools");
        assert_eq!(
            r.owner.entries["parent"].live.state.agents[0].model,
            "codex:gpt-5.6-luna"
        );
        r.owner.stop(C01_THREAD, Instant::now());
    }

    /// A start that waits answers with the agent's reply, the turn's final answer, and status
    /// reads it; the parent's row reads done.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_codex_start_that_waits_answers_with_its_reply() {
        let mut r = rig_with(Some("c01-text"));
        r.call("s1", codex_start(AgentMode::Everything, true));
        assert_eq!(
            r.owner.entries[&r.agent()].target.mode.as_deref(),
            Some("workspace-write"),
            "everything runs on Default, never Full access"
        );
        let text = r.until_answered("s1").await;
        assert!(text.contains("replied") && text.contains("ok"), "{text}");
        r.call(
            "st",
            AgentRunCall::Status {
                id: C01_THREAD.into(),
                reply_chars: agent_runs::REPLY_CHARS,
            },
        );
        let status = r.answer("st").unwrap();
        assert!(status.contains("done") && status.contains("ok"), "{status}");
        r.owner.stop(C01_THREAD, Instant::now());
        // A stop after its thread was named says nothing of a start (review finding 1's fix).
        assert_eq!(
            r.owner.entries[C01_THREAD].live.last_reply,
            Some(("ok".to_owned(), false))
        );
    }

    #[test]
    fn a_codex_agents_mode_never_maps_to_full_access() {
        use hive_protocol::codex::Preset;
        assert_eq!(AgentMode::ReadOnly.codex_preset(), Preset::ReadOnly);
        assert_eq!(AgentMode::Edits.codex_preset(), Preset::Default);
        assert_eq!(AgentMode::Everything.codex_preset(), Preset::Default);
    }

    /// The user's request (2026-12-15): in a project whose agents run without asking, only
    /// `everything` changes, to the sandbox with nothing asked or to Full access, as the user chose.
    #[test]
    fn a_projects_choice_changes_only_an_everything_agents_preset() {
        use crate::settings::Unasked;
        use hive_protocol::codex::Preset;
        for unasked in [None, Some(Unasked::Sandboxed), Some(Unasked::Full)] {
            assert_eq!(
                AgentMode::ReadOnly.codex_preset_in(unasked),
                Preset::ReadOnly
            );
            assert_eq!(AgentMode::Edits.codex_preset_in(unasked), Preset::Default);
        }
        assert_eq!(AgentMode::Everything.codex_preset_in(None), Preset::Default);
        assert_eq!(
            AgentMode::Everything.codex_preset_in(Some(Unasked::Sandboxed)),
            Preset::Sandboxed
        );
        assert_eq!(
            AgentMode::Everything.codex_preset_in(Some(Unasked::Full)),
            Preset::FullAccess
        );
    }

    /// The parent's project's choice, as the settings gave it to the engine, is what a Codex
    /// agent starts on; another project's is not.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_codex_agent_starts_as_its_parents_project_lets_it() {
        use crate::settings::Unasked;
        for (key, mode, expected) in [
            (None, AgentMode::Everything, "sandboxed"),
            (Some("another"), AgentMode::Everything, "workspace-write"),
            (None, AgentMode::Edits, "workspace-write"),
        ] {
            let mut r = rig_with(Some("c01-text"));
            let project = r.owner.entries["parent"].target.project.clone().unwrap();
            let key = key.map_or(project, str::to_owned);
            r.owner
                .command(Command::AgentsUnasked(
                    [(key, Unasked::Sandboxed)].into_iter().collect(),
                ))
                .unwrap();
            // A sandbox known to be set up (re-review 2: not known, it asks).
            r.owner
                .codex_models
                .refreshed(super::super::codex_models::CodexModels {
                    models: Vec::new(),
                    default_model: None,
                    sandbox_ready: Some(true),
                });
            r.call("s1", codex_start(mode, false));
            let draft = r.agent();
            assert_eq!(
                r.owner.entries[&draft].target.mode.as_deref(),
                Some(expected),
                "{mode:?}"
            );
            r.owner.stop(&draft, Instant::now());
        }
    }

    /// Phase-close review finding 5 (2026-12-20): where Codex says its Windows sandbox is not set
    /// up, "sandboxed, no asking" would write nothing and ask nothing: the agent runs Default,
    /// which asks, and a sandbox set up, or not known, keeps the choice.
    #[tokio::test(flavor = "multi_thread")]
    async fn rv5_no_sandbox_here_leaves_a_sandboxed_agent_asking() {
        use crate::settings::Unasked;
        for (ready, expected) in [
            (Some(false), "workspace-write"),
            (Some(true), "sandboxed"),
            // Not known yet: as not set up (re-review 2, the user's choice of 2026-12-20).
            (None, "workspace-write"),
        ] {
            let mut r = rig_with(Some("c01-text"));
            let project = r.owner.entries["parent"].target.project.clone().unwrap();
            r.owner
                .command(Command::AgentsUnasked(
                    [(project, Unasked::Sandboxed)].into_iter().collect(),
                ))
                .unwrap();
            r.owner
                .codex_models
                .refreshed(super::super::codex_models::CodexModels {
                    models: Vec::new(),
                    default_model: None,
                    sandbox_ready: ready,
                });
            r.call("s1", codex_start(AgentMode::Everything, false));
            let draft = r.agent();
            assert_eq!(
                r.owner.entries[&draft].target.mode.as_deref(),
                Some(expected),
                "{ready:?}"
            );
            assert_eq!(
                r.owner.sandbox_note(&draft).is_empty(),
                expected == "sandboxed",
                "the start says why it asks: {ready:?}"
            );
            let text = r.until_answered("s1").await;
            assert_eq!(
                text.contains("not known to be set up"),
                expected != "sandboxed",
                "the start's answer: {text}"
            );
            r.owner.stop(C01_THREAD, Instant::now());
        }
    }

    /// 7b.50: the first Codex agent since Hive opened runs sandboxed where its own process says the
    /// sandbox is set up (c14 read "ready"), though no Codex session had said so before.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_first_codex_agent_learns_its_sandbox_from_its_own_process() {
        use crate::settings::Unasked;
        let mut r = rig_with(Some("codex-0.179.0/c14-session-models"));
        r.owner.config.codex_refresh = true;
        let project = r.owner.entries["parent"].target.project.clone().unwrap();
        r.owner
            .command(Command::AgentsUnasked(
                [(project, Unasked::Sandboxed)].into_iter().collect(),
            ))
            .unwrap();
        assert_eq!(r.owner.codex_models.sandbox_ready(), None);
        r.call("s1", codex_start(AgentMode::Everything, false));
        let draft = r.agent();
        let mode = |r: &Rig, id: &str| r.owner.entries[id].target.mode.clone();
        assert_eq!(mode(&r, &draft).as_deref(), Some("workspace-write"));
        let text = r.until_answered("s1").await;
        assert!(!text.contains("not known to be set up"), "{text}");
        let agent = r.agent();
        assert_ne!(agent, draft, "Codex named the thread");
        assert_eq!(mode(&r, &agent).as_deref(), Some("sandboxed"));
        let live = &r.owner.entries[&agent].live.state;
        assert_eq!(
            live.mode.as_deref(),
            Some("sandboxed"),
            "and the UI shows it"
        );
        r.owner.stop(&agent, Instant::now());
    }

    /// 7b.50: the tick starts a held thread whose readiness never came. The entry has no process
    /// here, so what reaches it shows as the notice of one that takes no input.
    #[test]
    fn the_tick_starts_a_held_codex_thread_past_its_time() {
        for (waited, starts) in [(0, false), (11, true)] {
            let mut r = rig();
            codex_new(&mut r, "draft-1");
            let since = Instant::now()
                .checked_sub(Duration::from_secs(waited))
                .unwrap();
            let entry = r.owner.entries.get_mut("draft-1").unwrap();
            let mut codex =
                CodexSession::new(Begin::Start, &entry.target.cwd, TurnSettings::default());
            codex.set_refresh(true);
            codex.sandboxed_if_ready(since);
            let _ = codex.spawned(&mut entry.live, 1);
            let _ = codex.prompt(&mut entry.live, "u1", "hello", since);
            let answer = hive_protocol::codex::parse(r#"{"id":1,"result":{}}"#);
            let _ = codex.on_message(&mut entry.live, answer, since);
            entry.codex = Some(codex);
            r.owner.tick();
            let notice = &r.owner.entries["draft-1"].live.state.notice;
            assert_eq!(notice.is_some(), starts, "{waited} s: {notice:?}");
        }
    }

    /// Third round 2 (2026-12-20): a start that waits says why its agent asks, before the reply.
    #[tokio::test(flavor = "multi_thread")]
    async fn r3_2_a_waited_start_says_why_its_agent_asks() {
        use crate::settings::Unasked;
        let mut r = rig_with(Some("c01-text"));
        let project = r.owner.entries["parent"].target.project.clone().unwrap();
        r.owner
            .command(Command::AgentsUnasked(
                [(project, Unasked::Sandboxed)].into_iter().collect(),
            ))
            .unwrap();
        r.call("s1", codex_start(AgentMode::Everything, true));
        let text = r.until_answered("s1").await;
        assert!(text.contains("not known to be set up"), "{text}");
        assert!(text.contains("replied"), "the reply follows: {text}");
        r.owner.stop(C01_THREAD, Instant::now());
    }

    /// The start's answer says when the agent runs without asking, which the session could not
    /// tell from its own call.
    #[test]
    fn a_codex_start_says_when_its_agent_runs_without_asking() {
        use hive_protocol::codex::Preset;
        let plain =
            agent_runs::codex_started_text("t", "m", AgentMode::Everything, Preset::Default);
        assert!(!plain.contains("without asking"), "{plain}");
        let sandboxed =
            agent_runs::codex_started_text("t", "m", AgentMode::Everything, Preset::Sandboxed);
        assert!(
            sandboxed.contains("without asking in its sandbox"),
            "{sandboxed}"
        );
        let full =
            agent_runs::codex_started_text("t", "m", AgentMode::Everything, Preset::FullAccess);
        assert!(full.contains("no sandbox"), "{full}");
    }

    /// 2026-12-20 (p56): a local agent, read only included, is served its message for its
    /// parent with Hive's tools on, and its start says so.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_local_agent_is_served_its_message_and_its_start_says_so() {
        let mut r = rig();
        r.owner.config.host_tools = true;
        r.call_start("s1", r.start(false)).await;
        let text = r.answer("s1").unwrap();
        let agent = r.agent();
        assert!(r.owner.entries[&agent].live.agent_server);
        assert!(text.contains("leave you messages"), "{text}");
        r.owner.stop(&agent, Instant::now());
        let mut off = rig();
        off.owner.config.host_tools = false;
        off.call_start("s1", off.start(false)).await;
        let agent = off.agent();
        assert!(
            !off.owner.entries[&agent].live.agent_server,
            "Hive's tools off"
        );
        off.owner.stop(&agent, Instant::now());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_start_runs_a_read_only_session_on_the_server_listed_on_its_parent() {
        let mut r = rig();
        r.call_start("s1", r.start(false)).await;
        let text = r.answer("s1").unwrap();
        let agent = r.agent();
        assert!(
            text.contains(&agent) && text.contains("read only"),
            "{text}"
        );
        let entry = &r.owner.entries[&agent];
        assert_eq!(entry.target.start, Start::New);
        assert_eq!(entry.target.tools.as_deref(), Some("Read,Glob,Grep"));
        assert_eq!(entry.target.local.as_deref(), Some(server().id.as_str()));
        assert_eq!(entry.target.model.as_deref(), Some("qwen3-coder"));
        assert_eq!(entry.target.agent_of.as_deref(), Some("parent"));
        assert_eq!(entry.target.cwd, r.tmp.path().to_string_lossy());
        assert!(entry.live.is_agent, "an agent starts none of its own");
        let args = spawn_options(&r.owner.config, &entry.target, false, false, false).args();
        assert!(
            args.windows(2).any(|w| w == ["--tools", "Read,Glob,Grep"]),
            "{args:?}"
        );
        assert!(
            args.contains(&"--strict-mcp-config".to_owned()),
            "no MCP server from the user's config: {args:?}"
        );
        let mut everything = entry.target.clone();
        everything.tools = AgentMode::Everything.tools().map(str::to_owned);
        let args = spawn_options(&r.owner.config, &everything, false, false, false).args();
        assert!(
            !args
                .iter()
                .any(|a| a == "--tools" || a == "--strict-mcp-config"),
            "{args:?}"
        );
        let listed = &r.owner.entries["parent"].live.state.agents[0];
        assert_eq!(
            (listed.model.as_str(), listed.state),
            (server().id.as_str(), AgentState::Running)
        );
        r.owner.stop(&agent, Instant::now());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_start_that_waits_answers_with_the_agents_reply_and_status_reads_it() {
        let mut r = rig();
        r.call_start("s1", r.start(true)).await;
        assert_eq!(r.answer("s1"), None, "it waits");
        let text = r.until_answered("s1").await;
        assert!(text.contains("replied"), "{text}");
        let agent = r.agent();
        r.call(
            "st",
            AgentRunCall::Status {
                id: agent.clone(),
                reply_chars: agent_runs::REPLY_CHARS,
            },
        );
        let status = r.answer("st").unwrap();
        assert!(status.contains("done"), "{status}");
        assert!(
            status.contains("of 65536 tokens"),
            "the context against the window: {status}"
        );
        assert_eq!(
            r.owner.entries["parent"].live.state.agents[0].state,
            AgentState::Done
        );
        r.owner.stop(&agent, Instant::now());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_message_goes_on_in_the_same_conversation_and_its_wait_takes_the_next_reply() {
        let mut r = rig();
        r.call_start("s1", r.start(true)).await;
        r.until_answered("s1").await;
        let agent = r.agent();
        let first = r.owner.entries[&agent].live.state.turns;
        r.call(
            "m1",
            AgentRunCall::Message {
                id: agent.clone(),
                text: "again".into(),
                // 7b.35: the size the call asked for reaches the answer.
                wait: Some(1),
            },
        );
        assert_eq!(
            r.answer("m1"),
            None,
            "it waits for the turn the message starts"
        );
        let text = r.until_answered("m1").await;
        assert!(text.contains("replied"), "{text}");
        assert!(text.contains("[cut at 1 of "), "{text}");
        assert_eq!(
            r.owner.entries[&agent].live.state.turns,
            first + 1,
            "the next reply's turn"
        );
        r.owner.stop(&agent, Instant::now());
    }

    /// Review finding 1: the UI's target for an agent's session names none of its limits (they
    /// are the engine's alone), so a restart from it kept them only by luck: it must not drop them.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_started_again_from_the_ui_keeps_its_limits() {
        let mut r = rig();
        r.call_start("s1", r.start(false)).await;
        let agent = r.agent();
        r.owner.stop(&agent, Instant::now());
        let mut from_ui = r.owner.entries[&agent].target.clone();
        from_ui.start = Start::Resume;
        from_ui.tools = None;
        from_ui.agent_of = None;
        from_ui.local = None;
        from_ui.local_env = Default::default();
        r.owner.ensure(from_ui, Instant::now()).unwrap();
        let entry = &r.owner.entries[&agent];
        assert_eq!(entry.target.tools.as_deref(), Some("Read,Glob,Grep"));
        assert_eq!(entry.target.agent_of.as_deref(), Some("parent"));
        assert_eq!(entry.target.local.as_deref(), Some(server().id.as_str()));
        assert!(!entry.target.local_env.is_empty());
        assert!(entry.live.is_agent);
        r.owner.stop(&agent, Instant::now());
    }

    /// Review finding 2: an agent that ended (stopped by the user, crashed, refused) before its
    /// reply came is said so, not answered with the turn before's reply.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_wait_on_an_agent_that_ends_first_says_so() {
        let mut r = rig();
        r.call_start("s1", r.start(true)).await;
        let agent = r.agent();
        r.owner.stop(&agent, Instant::now());
        r.owner.settle_runs(Instant::now());
        let text = r.answer("s1").expect("answered");
        assert!(text.contains("ended before it replied"), "{text}");
    }

    /// Review finding 3: a parent's process that ends takes its waits with it; the answer would
    /// reach its next process, which never asked.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_parent_that_ends_leaves_no_answer_for_its_next_process() {
        let mut r = rig();
        r.call_start("s1", r.start(true)).await;
        let agent = r.agent();
        r.owner.stop("parent", Instant::now());
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while r.owner.entries[&agent].live.state.turns == 0 {
            let event = tokio::time::timeout_at(deadline, r.events.recv())
                .await
                .expect("timed out")
                .expect("the driver runs");
            r.owner.child_event(event);
        }
        r.owner.settle_runs(Instant::now());
        assert_eq!(r.answer("s1"), None, "no answer held for the next process");
        r.owner.stop(&agent, Instant::now());
    }

    /// Review finding 4: a call the CLI cancelled is not answered when the agent replies later.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_cancelled_wait_is_not_answered() {
        let mut r = rig();
        r.call_start("s1", r.start(true)).await;
        let agent = r.agent();
        r.owner
            .apply("parent", vec![Effect::RunCancelled { id: json!(7) }]);
        assert!(
            r.owner.runs[&agent].waiting.is_empty(),
            "the wait went with its call"
        );
        r.owner.stop(&agent, Instant::now());
    }

    /// Review finding 5: two waits on one agent are both answered; the second took the first's
    /// place, and the first call hung.
    /// Review finding 6: a read-only or edits agent is served none of Hive's own tools either, whose
    /// preview clicks, typing and scripts, and proposal cards, are not read only; one with every
    /// tool has them, and a session on the user's login keeps them.
    #[test]
    fn a_limited_agent_is_served_none_of_hives_tools() {
        let mut target = rig().owner.entries["parent"].target.clone();
        assert!(hosted(true, &target), "a session");
        assert!(!hosted(false, &target), "an engine with none");
        target.agent_of = Some("parent".into());
        target.tools = AgentMode::ReadOnly.tools().map(str::to_owned);
        assert!(!hosted(true, &target), "read only");
        target.tools = AgentMode::Edits.tools().map(str::to_owned);
        assert!(!hosted(true, &target), "edits");
        target.tools = AgentMode::Everything.tools().map(str::to_owned);
        assert!(hosted(true, &target), "every tool");
    }

    /// Re-review RR1: a wait is for its own message's reply. Two messages queued, each waited on:
    /// the first message's turn ending answers the first wait only.
    #[test]
    fn a_wait_is_for_its_own_messages_turn() {
        let mut r = rig();
        r.owner.runs.insert(
            "a".into(),
            Run {
                parent: "parent".into(),
                waiting: Vec::new(),
                stopped: false,
                inbox: Default::default(),
                shown: BTreeSet::new(),
                owed: Some(0),
                asking: None,
                held: false,
                end: None,
            },
        );
        let mut agent = LiveSession::new("a", Instant::now());
        // Alive as the owner reads it: no child here, so a start under way.
        agent.state.process = Process::Starting;
        let target = r.owner.entries["parent"].target.clone();
        r.owner.entries.insert(
            "a".into(),
            Entry {
                live: agent,
                codex: None,
                agy: None,
                child: None,
                target,
                held: Vec::new(),
                limits_told: Default::default(),
                past_stop: false,
                stopped_at: None,
            },
        );
        let now = Instant::now();
        let message = |text: &str| super::super::Outgoing {
            uuid: text.into(),
            text: text.into(),
            attachments: Vec::new(),
        };
        for (n, text) in ["first", "second"].iter().enumerate() {
            let live = &mut r.owner.entries.get_mut("a").unwrap().live;
            let _ = live.prompt(message(text).input(), now);
            r.owner.wait_on(
                "a",
                format!("w{n}"),
                json!(n),
                None,
                Awaited::Reply {
                    chars: agent_runs::REPLY_CHARS,
                },
                now,
            );
        }
        // The first message's turn ends: the second is still owed.
        let result = hive_protocol::parse(
            r#"{"type":"result","subtype":"success","result":"one","session_id":"a"}"#,
        );
        let live = &mut r.owner.entries.get_mut("a").unwrap().live;
        let _ = live.on_event(result, now);
        r.owner.settle_runs(now);
        assert!(
            r.answer("w0").is_some_and(|t| t.contains("one")),
            "the first wait has its reply"
        );
        assert_eq!(r.answer("w1"), None, "the second waits on its own");
    }

    /// Re-review RR2: a parent that owes no turn holds no live agent call.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_parent_whose_turn_ended_holds_no_wait() {
        let mut r = rig();
        r.call_start("s1", r.start(true)).await;
        let agent = r.agent();
        r.owner.parent_settled("parent");
        assert!(r.owner.runs[&agent].waiting.is_empty());
        r.owner.stop(&agent, Instant::now());
    }

    /// Third round: a parent whose turn ended but whose background subagent runs on may still be
    /// waiting on an agent call (the subagent's): its waits stay.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_parent_with_a_background_subagent_running_keeps_its_waits() {
        use super::super::phase6_tests::{agent_started, turn_ends, turn_starts};
        let mut r = rig();
        let now = Instant::now();
        let parent = &mut r.owner.entries.get_mut("parent").unwrap().live;
        for event in [turn_starts(), agent_started("bg", true), turn_ends()] {
            let _ = parent.on_event(event, now);
        }
        r.call_start("s1", r.start(true)).await;
        let agent = r.agent();
        r.owner.parent_settled("parent");
        assert_eq!(
            r.owner.runs[&agent].waiting.len(),
            1,
            "the subagent's call still waits"
        );
        r.owner.stop(&agent, Instant::now());
    }

    /// Re-review RR4: a message without a wait shows its agent running at once.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_message_without_a_wait_shows_its_agent_running() {
        let mut r = rig();
        r.call_start("s1", r.start(false)).await;
        let agent = r.agent();
        r.call("st", AgentRunCall::Stop { id: agent.clone() });
        r.call(
            "m1",
            AgentRunCall::Message {
                id: agent.clone(),
                text: "again".into(),
                wait: None,
            },
        );
        assert_eq!(
            r.owner.entries["parent"].live.state.agents[0].state,
            AgentState::Running
        );
        r.owner.stop(&agent, Instant::now());
    }

    /// 7b.27 review finding 8 (deferred to 7b.28): the key is read off the owner, so the start
    /// is answered only once the read comes back, and the owner takes other work meanwhile.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_start_reads_its_key_off_the_owner() {
        let mut r = rig();
        r.call("s1", r.start(false));
        assert!(
            r.owner.entries["parent"].live.state.agents.is_empty(),
            "nothing starts before the key is read"
        );
        assert_eq!(r.answer("s1"), None);
        assert_eq!(r.owner.key_reads.len(), 1);
        let read = tokio::time::timeout(Duration::from_secs(10), r.checks.recv())
            .await
            .unwrap()
            .unwrap();
        r.owner.internal(read);
        assert!(r.answer("s1").is_some_and(|t| t.contains("started")));
        let agent = r.agent();
        r.owner.stop(&agent, Instant::now());
    }

    /// A call the CLI cancels while its key is read starts nothing (as its wait would go).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_start_cancelled_while_its_key_is_read_starts_nothing() {
        let mut r = rig();
        r.call("s1", r.start(true));
        r.owner.drop_waits("parent", Some(&json!(7)));
        let read = tokio::time::timeout(Duration::from_secs(10), r.checks.recv())
            .await
            .unwrap()
            .unwrap();
        r.owner.internal(read);
        assert!(r.owner.entries["parent"].live.state.agents.is_empty());
        assert_eq!(r.owner.entries.len(), 1, "no agent's entry");
        assert_eq!(r.answer("s1"), None);
    }

    /// A new Codex session's draft entry, before Codex names its thread (7b.29: under the
    /// draft's own id).
    fn codex_new(r: &mut Rig, key: &str) {
        let mut target = r.owner.entries["parent"].target.clone();
        target.session = key.into();
        target.start = Start::New;
        target.engine = Some(Engine::Codex);
        r.owner.entries.insert(
            key.into(),
            Entry {
                live: LiveSession::new(key, Instant::now()),
                codex: Some(CodexSession::new(
                    Begin::Start,
                    &target.cwd,
                    TurnSettings::default(),
                )),
                agy: None,
                child: None,
                target,
                held: Vec::new(),
                limits_told: Default::default(),
                past_stop: false,
                stopped_at: None,
            },
        );
    }

    /// 7b.29: a draft's start that failed stays the draft's, its reason shown, so its tab can
    /// send again (7b.28's provisional key, which no tab knew, left nothing).
    #[test]
    fn a_codex_start_that_fails_stays_the_drafts() {
        let mut r = rig();
        codex_new(&mut r, "draft-1");
        r.owner
            .apply_codex("draft-1", vec![CodexEffect::Failed("not logged in".into())]);
        let entry = &r.owner.entries["draft-1"];
        assert_eq!(entry.live.state.notice.as_deref(), Some("not logged in"));
        assert_eq!(entry.target.start, Start::New, "the next send starts again");
    }

    /// 7b.29: Codex naming a draft's thread renames the session, the UI told before the thread's
    /// first state, and the draft's state gone.
    #[test]
    fn a_named_thread_takes_the_drafts_place() {
        let mut r = rig();
        codex_new(&mut r, "draft-1");
        r.owner.entries.get_mut("draft-1").unwrap().live.changed = true;
        r.owner.publish();
        assert!(r.owner.shared.states.lock().contains_key("draft-1"));
        while r._updates.try_recv().is_ok() {}
        r.owner
            .apply_codex("draft-1", vec![CodexEffect::Thread("th-1".into())]);
        assert!(!r.owner.entries.contains_key("draft-1"));
        let entry = &r.owner.entries["th-1"];
        assert_eq!(entry.live.state.session, "th-1");
        assert_eq!(
            entry.target.start,
            Start::Resume,
            "its next start resumes it"
        );
        assert!(!r.owner.shared.states.lock().contains_key("draft-1"));
        assert!(matches!(
            r._updates.try_recv(),
            Ok(Update::Renamed { from, to }) if from == "draft-1" && to == "th-1"
        ));
        r.owner.publish();
        assert!(matches!(
            r._updates.try_recv(),
            Ok(Update::State(state)) if state.session == "th-1"
        ));
    }

    /// 7b.29: a model, an effort and a preset picked reach a Codex session's next turn, asleep
    /// or not; a mode that is no preset is refused.
    #[test]
    fn the_pickers_reach_a_codex_sessions_next_turn() {
        let mut r = rig();
        codex_ready(&mut r, "th-1", Begin::Resume("th-1".into()));
        r.owner.entries.get_mut("th-1").unwrap().target.engine = Some(Engine::Codex);
        r.owner
            .command(Command::SetModel("th-1".into(), "gpt-5.6-terra".into()))
            .unwrap();
        r.owner
            .command(Command::SetEffort("th-1".into(), "high".into()))
            .unwrap();
        r.owner
            .command(Command::SetMode("th-1".into(), "read-only".into()))
            .unwrap();
        assert_eq!(
            r.owner
                .command(Command::SetMode("th-1".into(), "acceptEdits".into())),
            Err("acceptEdits is not one of Codex's presets.".into())
        );
        let entry = r.owner.entries.get_mut("th-1").unwrap();
        assert_eq!(entry.target.model.as_deref(), Some("gpt-5.6-terra"));
        assert_eq!(entry.target.effort.as_deref(), Some("high"));
        assert_eq!(entry.target.mode.as_deref(), Some("read-only"));
        assert_eq!(entry.live.state.mode.as_deref(), Some("read-only"));
        assert_eq!(
            *entry.codex.as_mut().unwrap().settings_mut(),
            TurnSettings {
                model: Some("gpt-5.6-terra".into()),
                effort: Some("high".into()),
                preset: Preset::ReadOnly,
            }
        );
        // A target's mode that is no preset (a Claude mode) starts on the default one.
        let mut target = entry.target.clone();
        target.mode = Some("plan".into());
        assert_eq!(codex_settings(&target).preset, Preset::Default);
    }

    /// 7b.28 review finding 2: a Codex thread that ran no turn lives only in its process (it has
    /// no rollout to resume from), so the warm pool never stops it.
    #[test]
    fn the_pool_keeps_a_codex_thread_that_ran_no_turn() {
        let mut r = rig();
        assert!(r.owner.pool_slots().is_empty(), "nothing runs yet");
        codex_ready(&mut r, "th-1", Begin::Start);
        assert!(
            r.owner.poolable("th-1").is_none(),
            "started here, no turn: kept"
        );
        turn_ends(&mut r, "th-1");
        assert!(
            r.owner.poolable("th-1").is_some(),
            "a turn ran: a slot as any"
        );
    }

    /// 7b.28 re-review RR1: a resumed thread has a rollout, so the pool may stop it before any
    /// turn of this process ends.
    #[test]
    fn the_pool_may_stop_a_resumed_codex_thread() {
        let mut r = rig();
        codex_ready(&mut r, "th-1", Begin::Resume("th-1".into()));
        assert!(r.owner.poolable("th-1").is_some());
    }

    /// 7b.29: a draft's warm process with no message has no thread, so the pool may stop it; one
    /// whose first message waits for its thread is about to work, so it stays.
    #[test]
    fn the_pool_keeps_a_draft_whose_message_waits() {
        let mut r = rig();
        codex_new(&mut r, "draft-1");
        assert!(r.owner.poolable("draft-1").is_some(), "no message: a slot");
        let entry = r.owner.entries.get_mut("draft-1").unwrap();
        let codex = entry.codex.as_mut().unwrap();
        let _ = codex.prompt(&mut entry.live, "u1", "hello", Instant::now());
        assert!(r.owner.poolable("draft-1").is_none(), "its message waits");
    }

    /// 7b.29 review finding 7: only a draft's start is renamed; a resumed session whose
    /// thread/resume answer names another id stays the session the index lists.
    #[test]
    fn a_resumed_session_is_never_renamed() {
        let mut r = rig();
        codex_new(&mut r, "s-old");
        r.owner.entries.get_mut("s-old").unwrap().target.start = Start::Resume;
        while r._updates.try_recv().is_ok() {}
        r.owner
            .apply_codex("s-old", vec![CodexEffect::Thread("th-other".into())]);
        assert!(r.owner.entries.contains_key("s-old"));
        assert!(!r.owner.entries.contains_key("th-other"));
        assert!(!matches!(r._updates.try_recv(), Ok(Update::Renamed { .. })));
    }

    /// 7b.29 review finding 6: another Codex model starts at its own default effort, so an
    /// effort the new model does not take never reaches its turn; an effort picked after the
    /// model stays.
    #[test]
    fn another_codex_model_starts_at_its_default_effort() {
        let mut r = rig();
        codex_ready(&mut r, "th-1", Begin::Resume("th-1".into()));
        r.owner
            .command(Command::SetEffort("th-1".into(), "ultra".into()))
            .unwrap();
        r.owner
            .command(Command::SetModel("th-1".into(), "gpt-5.6-luna".into()))
            .unwrap();
        let entry = r.owner.entries.get_mut("th-1").unwrap();
        assert_eq!(entry.target.effort, None);
        assert_eq!(entry.live.state.effort, None);
        assert_eq!(entry.codex.as_mut().unwrap().settings_mut().effort, None);
        r.owner
            .command(Command::SetEffort("th-1".into(), "low".into()))
            .unwrap();
        let entry = r.owner.entries.get_mut("th-1").unwrap();
        assert_eq!(
            entry
                .codex
                .as_mut()
                .unwrap()
                .settings_mut()
                .effort
                .as_deref(),
            Some("low")
        );
    }

    /// 7b.29 re-review RR3: the model the session runs on, picked again, keeps its effort, as
    /// the UI has it: compared with what runs, not only with what was picked.
    #[test]
    fn the_same_codex_model_picked_again_keeps_its_effort() {
        let mut r = rig();
        codex_ready(&mut r, "th-1", Begin::Resume("th-1".into()));
        let entry = r.owner.entries.get_mut("th-1").unwrap();
        entry.target.model = None;
        entry.live.state.model = Some("gpt-5.6-terra".into());
        r.owner
            .command(Command::SetEffort("th-1".into(), "high".into()))
            .unwrap();
        r.owner
            .command(Command::SetModel("th-1".into(), "gpt-5.6-terra".into()))
            .unwrap();
        let entry = r.owner.entries.get_mut("th-1").unwrap();
        assert_eq!(entry.target.effort.as_deref(), Some("high"));
        assert_eq!(
            entry
                .codex
                .as_mut()
                .unwrap()
                .settings_mut()
                .effort
                .as_deref(),
            Some("high")
        );
    }

    /// `key`'s Codex thread made ready, as `begin` takes it: a new one once a message waits.
    fn codex_ready(r: &mut Rig, key: &str, begin: Begin) {
        codex_new(r, key);
        let entry = r.owner.entries.get_mut(key).unwrap();
        let mut codex =
            CodexSession::new(begin.clone(), &entry.target.cwd, TurnSettings::default());
        let now = Instant::now();
        let _ = codex.spawned(&mut entry.live, 1);
        if begin == Begin::Start {
            let _ = codex.prompt(&mut entry.live, "u1", "hello", now);
        }
        let _ = codex.on_message(
            &mut entry.live,
            hive_protocol::codex::parse(r#"{"id":1,"result":{}}"#),
            now,
        );
        let _ = codex.on_message(
            &mut entry.live,
            hive_protocol::codex::parse(r#"{"id":2,"result":{"thread":{"id":"th-1"}}}"#),
            now,
        );
        entry.codex = Some(codex);
    }

    fn turn_ends(r: &mut Rig, key: &str) {
        let entry = r.owner.entries.get_mut(key).unwrap();
        let codex = entry.codex.as_mut().unwrap();
        let _ = codex.on_message(
            &mut entry.live,
            hive_protocol::codex::parse(
                r#"{"method":"turn/completed","params":{"threadId":"th-1","turn":{"id":"t1","status":"completed"}}}"#,
            ),
            Instant::now(),
        );
    }

    /// A key that could not be read answers the call with why.
    #[test]
    fn a_key_that_cannot_be_read_answers_why() {
        let mut r = rig();
        r.owner
            .key_reads
            .insert(("parent".into(), json!(7).to_string()));
        let start = r
            .owner
            .agent_plan(
                "parent",
                &server().id,
                "hello".into(),
                AgentMode::ReadOnly,
                None,
                None,
            )
            .unwrap();
        r.owner.internal(Internal::Key {
            parent: "parent".into(),
            request_id: "s1".into(),
            id: json!(7),
            start: Box::new(start),
            key: Err("The key of qwen could not be read: locked".into()),
        });
        assert!(r.answer("s1").is_some_and(|t| t.contains("locked")));
        assert!(r.owner.entries["parent"].live.state.agents.is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn two_waits_on_one_agent_are_both_answered() {
        let mut r = rig();
        r.call_start("s1", r.start(false)).await;
        let agent = r.agent();
        r.owner.wait_on(
            &agent,
            "w1".into(),
            json!(8),
            None,
            Awaited::Reply {
                chars: agent_runs::REPLY_CHARS,
            },
            Instant::now(),
        );
        r.owner.wait_on(
            &agent,
            "w2".into(),
            json!(9),
            None,
            Awaited::Reply {
                chars: agent_runs::REPLY_CHARS,
            },
            Instant::now(),
        );
        r.owner.stop(&agent, Instant::now());
        r.owner.settle_runs(Instant::now());
        assert!(r.answer("w1").is_some(), "the first");
        assert!(r.answer("w2").is_some(), "the second");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_drives_only_its_own_agents_and_a_stop_ends_one() {
        let mut r = rig();
        r.call(
            "x",
            AgentRunCall::Status {
                id: "someone-else".into(),
                reply_chars: agent_runs::REPLY_CHARS,
            },
        );
        assert!(r.answer("x").unwrap().contains("started no agent"));
        // Another session's agent is not this one's to drive.
        r.owner.runs.insert(
            "theirs".into(),
            Run {
                parent: "other".into(),
                waiting: Vec::new(),
                stopped: false,
                inbox: Default::default(),
                shown: BTreeSet::new(),
                owed: Some(0),
                asking: None,
                held: false,
                end: None,
            },
        );
        r.call(
            "y",
            AgentRunCall::Stop {
                id: "theirs".into(),
            },
        );
        assert!(r.answer("y").unwrap().contains("started no agent"));
        r.call_start("s1", r.start(false)).await;
        let agent = r.agent();
        r.call("st", AgentRunCall::Stop { id: agent.clone() });
        assert!(r.answer("st").unwrap().contains("stopped"));
        assert!(r.owner.entries[&agent].child.is_none());
        assert_eq!(
            r.owner.entries["parent"].live.state.agents[0].state,
            AgentState::Stopped
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_start_on_a_server_not_kept_or_outside_the_folder_is_refused() {
        let mut r = rig();
        r.call(
            "s1",
            AgentRunCall::Start {
                model: "gone".into(),
                task: "t".into(),
                mode: AgentMode::ReadOnly,
                cwd: None,
                wait: None,
            },
        );
        assert!(r.answer("s1").unwrap().contains("No model gone"));
        let outside = tempfile::tempdir().unwrap();
        r.call(
            "s2",
            AgentRunCall::Start {
                model: server().id,
                task: "t".into(),
                mode: AgentMode::ReadOnly,
                cwd: Some(outside.path().to_string_lossy().into_owned()),
                wait: None,
            },
        );
        assert!(r.answer("s2").unwrap().contains("inside it"));
        assert!(r.owner.entries["parent"].live.state.agents.is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_wait_past_the_cap_answers_that_the_agent_still_runs() {
        let mut r = rig();
        r.call_start("s1", r.start(false)).await;
        let agent = r.agent();
        // Not pumped, the agent still owes its first reply.
        r.owner.wait_on(
            &agent,
            "w1".into(),
            json!(8),
            None,
            Awaited::Reply {
                chars: agent_runs::REPLY_CHARS,
            },
            Instant::now(),
        );
        assert_eq!(r.answer("w1"), None, "it waits");
        let later = Instant::now() + agent_runs::WAIT_MAX + Duration::from_secs(1);
        r.owner.settle_runs(later);
        let text = r.answer("w1").unwrap();
        assert!(text.contains("still running"), "{text}");
        r.owner.stop(&agent, Instant::now());
    }

    /// The user's limit of `share` percent on every engine's week, with each week `used` percent
    /// used as read `ago` before now.
    fn limit_weeks(r: &mut Rig, share: u32, used: f64, ago: Duration) {
        use crate::engine::{CodexUsage, CodexWindow, UsageWindow};
        let week = crate::wind_down::EngineLimit {
            week: crate::wind_down::WindowLimit {
                wind_down: Some(share),
                hard_stop: None,
            },
            ..Default::default()
        };
        let resets_at = Some(now_ms() / 1000 + 86_400);
        let used = used / 100.0;
        let seen_ms = now_ms() - ago.as_millis() as u64;
        let window = CodexWindow {
            used,
            minutes: Some(7 * 24 * 60),
            resets_at,
        };
        r.owner
            .command(Command::UsageLimits(crate::wind_down::UsageLimits {
                claude: week,
                codex: week,
                antigravity: week,
            }))
            .unwrap();
        r.owner
            .command(Command::UsageReadings(Box::new(
                crate::usage_limits::Readings {
                    claude: Some(PlanUsage {
                        seven_day: Some(UsageWindow { used, resets_at }),
                        seen_ms,
                        ..PlanUsage::default()
                    }),
                    codex: Some(CodexUsage {
                        primary: Some(window),
                        seen_ms,
                        ..CodexUsage::default()
                    }),
                    agy: Some(crate::agy_usage::AgyUsage {
                        groups: vec![crate::agy_usage::AgyUsageGroup {
                            name: "Gemini Models".into(),
                            windows: vec![window],
                        }],
                        seen_ms,
                    }),
                },
            )))
            .unwrap();
    }

    fn limits_due(r: &mut Rig) -> Vec<LimitsOf> {
        let mut due = Vec::new();
        while let Ok(update) = r._updates.try_recv() {
            if let Update::LimitsDue(of) = update {
                due.push(of);
            }
        }
        due
    }

    /// 7b.51 (the user's request of 2026-12-23): a session working past the user's limit is told
    /// once to wind down, an idle one nothing, and one on the user's own server never.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_working_session_past_the_users_limit_is_told_once() {
        let mut r = rig();
        let now = Instant::now();
        r.owner.spawn("parent", now).unwrap();
        wake_parent(&mut r);
        limit_weeks(&mut r, 80, 85.0, Duration::ZERO);
        r.owner.wind_down(now);
        assert!(told(&r).is_empty(), "an idle session: {:?}", told(&r));

        r.owner
            .prompt_session("parent", "Do the work.".into(), now)
            .unwrap();
        limit_weeks(&mut r, 90, 85.0, Duration::ZERO);
        r.owner.wind_down(now);
        assert_eq!(told(&r).len(), 1, "under the limit");
        limit_weeks(&mut r, 80, 85.0, Duration::ZERO);
        r.owner.wind_down(now);
        r.owner.wind_down(now);
        assert_eq!(told(&r).len(), 2, "told once: {:?}", told(&r));
        assert!(
            told(&r)[1].contains("Claude's weekly limit is 85% used"),
            "{:?}",
            told(&r)
        );

        let entry = r.owner.entries.get_mut("parent").unwrap();
        entry.limits_told = Default::default();
        entry.target.local = Some("s".into());
        r.owner.wind_down(now);
        assert_eq!(told(&r).len(), 2, "a local session has no limit");
        r.owner.stop("parent", now);
    }

    /// Puts a hard stop at `share` percent on every engine's week, beside the wind-down set.
    fn hard_stop_weeks(r: &mut Rig, share: u32) {
        let mut limits = r.owner.limits;
        for engine in [
            &mut limits.claude,
            &mut limits.codex,
            &mut limits.antigravity,
        ] {
            engine.week.hard_stop = Some(share);
        }
        r.owner.command(Command::UsageLimits(limits)).unwrap();
    }

    fn send(r: &mut Rig, text: &str) -> Result<(), String> {
        let target = r.owner.entries["parent"].target.clone();
        let message = super::super::Outgoing {
            uuid: text.into(),
            text: text.into(),
            attachments: Vec::new(),
        };
        r.owner.command(Command::Send(target, message))
    }

    /// 7b.51: past a hard stop a message is refused with why, and news of an agent waits; the
    /// user's Send anyway lets that session work, not told to wind down, until the window starts
    /// again, and no other.
    #[tokio::test(flavor = "multi_thread")]
    async fn past_a_hard_stop_only_the_users_send_anyway_goes() {
        let mut r = rig();
        let now = Instant::now();
        r.owner.spawn("parent", now).unwrap();
        wake_parent(&mut r);
        limit_weeks(&mut r, 80, 95.0, Duration::ZERO);
        hard_stop_weeks(&mut r, 96);
        let target = r.owner.entries["parent"].target.clone();
        assert_eq!(r.owner.past_limit(&target), None, "under it");
        hard_stop_weeks(&mut r, 95);
        r.owner.wind_down(now);
        assert!(r.owner.reach("parent") == Reach::Later);
        let refused = send(&mut r, "one").unwrap_err();
        assert!(refused.contains("past your hard stop at 95%"), "{refused}");
        assert!(told(&r).is_empty(), "nothing went: {:?}", told(&r));

        // The user's own server and another engine's reading have no say.
        let mut local = target.clone();
        local.local = Some("s".into());
        assert_eq!(r.owner.past_limit(&local), None);

        r.owner
            .command(Command::AllowPastLimit(target.clone()))
            .unwrap();
        send(&mut r, "two").unwrap();
        r.owner.wind_down(now);
        assert_eq!(told(&r), ["two"], "neither stopped nor told");
        assert_eq!(r.owner.entries["parent"].live.state.notice, None);
        let mut other = target.clone();
        other.session = "another".into();
        assert!(r.owner.past_limit(&other).is_some(), "the others stay");

        // The next week holds it again.
        let mut next = r.owner.readings.clone();
        let claude = next.claude.as_mut().unwrap();
        claude.seen_ms += 1;
        claude.seven_day.as_mut().unwrap().resets_at = Some(now_ms() / 1000 - 1);
        r.owner.take_readings(next.clone());
        r.owner.wind_down(now);
        assert_eq!(r.owner.past_limit(&target), None, "the week is over");
        let claude = next.claude.as_mut().unwrap();
        claude.seen_ms += 1;
        claude.seven_day.as_mut().unwrap().resets_at = Some(now_ms() / 1000 + 600_000);
        r.owner.take_readings(next);
        assert!(r.owner.past_limit(&target).is_some());
        r.owner.stop("parent", now);
    }

    /// Phase close finding 3: a session with no process is held to the limits of the model its
    /// transcript recorded, and to every model's of its engine where nothing names one.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_resume_is_checked_for_the_model_its_transcript_recorded() {
        use crate::engine::UsageWindow;
        let mut r = rig();
        limit_weeks(&mut r, 80, 10.0, Duration::ZERO);
        hard_stop_weeks(&mut r, 90);
        let mut next = r.owner.readings.clone();
        let claude = next.claude.as_mut().unwrap();
        claude.fable = Some(UsageWindow {
            used: 0.95,
            resets_at: Some(now_ms() / 1000 + 86_400),
        });
        claude.fable_seen_ms = Some(claude.seen_ms);
        r.owner.take_readings(next);
        let mut target = r.owner.entries["parent"].target.clone();
        target.session = "yesterdays".into();
        target.recorded_model = Some("claude-opus-5-6".into());
        assert_eq!(r.owner.past_limit(&target), None);
        target.recorded_model = Some("claude-fable-5-2".into());
        assert!(r.owner.past_limit(&target).is_some());
        // The model picked for the resume is what it will run on.
        target.model = Some("claude-opus-5-6".into());
        assert_eq!(r.owner.past_limit(&target), None);
    }

    /// Phase close finding 2: agy takes no message while a prompt runs, so one telling it to wind
    /// down would only start another turn after the one it is about.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_working_agy_session_is_not_sent_a_turn_to_wind_down() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        limit_weeks(&mut r, 90, 85.0, Duration::ZERO);
        r.call("s1", agy_start(AgentMode::ReadOnly));
        let agent = r.agent();
        let now = Instant::now();
        let before = r.owner.entries[&agent].live.state.sent.len();
        assert!(busy(&r.owner.entries[&agent]), "it has its task");
        // Up, as a session at its work is.
        let entry = r.owner.entries.get_mut(&agent).unwrap();
        entry.live.state.process = Process::Live {
            pid: 1,
            since_ms: now_ms(),
        };
        limit_weeks(&mut r, 80, 85.0, Duration::ZERO);
        r.owner.wind_down(now);
        assert!(r.owner.reach(&agent) == Reach::Now, "it could be told");
        assert_eq!(r.owner.entries[&agent].live.state.sent.len(), before);
        r.owner.stop(&agent, now);
    }

    /// A turn running at a hard stop is stopped and its chat says why, once for each turn.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_turn_past_a_hard_stop_is_stopped() {
        let mut r = rig();
        let now = Instant::now();
        r.owner.spawn("parent", now).unwrap();
        wake_parent(&mut r);
        send(&mut r, "work").unwrap();
        let entry = r.owner.entries.get_mut("parent").unwrap();
        entry.live.state.turn = Turn::Working { since_ms: 1 };
        limit_weeks(&mut r, 80, 95.0, Duration::ZERO);
        hard_stop_weeks(&mut r, 90);
        r.owner.wind_down(now);
        let entry = &r.owner.entries["parent"];
        let notice = entry.live.state.notice.clone().unwrap();
        assert!(notice.starts_with("Hive stopped this turn."), "{notice}");
        assert_eq!(told(&r), ["work"], "stopped, not told to wind down");
        assert_eq!(entry.stopped_at, Some((now, 0)));
        let soon = now + Duration::from_secs(5);
        r.owner.wind_down(soon);
        assert_eq!(r.owner.entries["parent"].stopped_at, Some((now, 0)));
        r.owner.wind_down(now + STOP_AGAIN);
        let again = r.owner.entries["parent"].stopped_at;
        assert_eq!(again, Some((now + STOP_AGAIN, 0)), "it had not ended");
        r.owner.stop("parent", now);
    }

    /// The usage is read again while a session works under a limit, once its reading is old, and
    /// not asked for again at once; with no limit set, or nothing working, never.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_old_reading_is_read_again_only_while_a_limited_session_works() {
        use crate::usage_limits::{AGAIN, EVERY};
        let mut r = rig();
        let now = Instant::now();
        r.owner.spawn("parent", now).unwrap();
        wake_parent(&mut r);
        limit_weeks(&mut r, 80, 10.0, EVERY);
        r.owner.wind_down(now);
        assert_eq!(limits_due(&mut r), [], "nothing works");
        r.owner
            .prompt_session("parent", "Do the work.".into(), now)
            .unwrap();
        r.owner.wind_down(now);
        r.owner.wind_down(now);
        assert_eq!(limits_due(&mut r), [LimitsOf::Claude]);
        r.owner.wind_down(now + AGAIN);
        assert_eq!(limits_due(&mut r), [LimitsOf::Claude], "it never came");
        limit_weeks(&mut r, 80, 10.0, Duration::ZERO);
        r.owner.wind_down(now + AGAIN * 2);
        assert_eq!(limits_due(&mut r), [], "just read");
        limit_weeks(&mut r, 80, 99.0, EVERY);
        assert_eq!(
            r.owner
                .readings
                .claude
                .as_ref()
                .unwrap()
                .seven_day
                .unwrap()
                .used,
            0.1,
            "an older reading does not replace a newer"
        );
        r.owner.readings = Default::default();
        r.owner
            .command(Command::UsageLimits(Default::default()))
            .unwrap();
        r.owner.wind_down(now + AGAIN * 3);
        assert_eq!(limits_due(&mut r), [], "no limit set");
        r.owner.stop("parent", now);
    }

    /// No agent starts on an engine past the user's limit; one on another model group, or on the
    /// user's own server, still does.
    #[tokio::test(flavor = "multi_thread")]
    async fn no_agent_starts_on_an_engine_past_the_users_limit() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        limit_weeks(&mut r, 80, 80.0, Duration::ZERO);
        r.call("s1", agy_start(AgentMode::Edits));
        let refused = r.answer("s1").expect("refused at once");
        assert!(refused.contains("No agent was started"), "{refused}");
        assert!(refused.contains("Antigravity's weekly limit"), "{refused}");
        assert!(r.owner.runs.is_empty() && r.owner.codex_starts.is_empty());
        assert!(r.owner.over_limit("codex:gpt-6.3-astra").is_some());
        assert!(r.owner.over_limit("agy:gemini-4-neon").is_some());
        assert!(r.owner.over_limit("agy:claude-opus-5-6").is_none());
        assert!(r.owner.over_limit(&server().id).is_none());
        limit_weeks(&mut r, 81, 80.0, Duration::ZERO);
        r.call("s2", agy_start(AgentMode::Edits));
        let agent = r.agent();
        r.owner.stop(&agent, Instant::now());
    }

    /// 7b.51: a session's `usage_limits` asks the shell for its own engine's limits, or for the
    /// one it names; the answer goes back once, and one with no call waiting goes nowhere. On the
    /// user's own model server there is no plan limit, which is said without the shell.
    #[tokio::test(flavor = "multi_thread")]
    async fn usage_limits_asks_the_shell_for_the_right_engines() {
        let mut r = rig();
        let now = Instant::now();
        let (notes, _) = notes::NotesStore::load(r.tmp.path());
        r.owner.notes = Some(Arc::new(parking_lot::Mutex::new(notes)));
        r.owner.spawn("parent", now).unwrap();
        let ask = |r: &mut Rig, request: &str, args: serde_json::Value| {
            while r._updates.try_recv().is_ok() {}
            let effects = r
                .owner
                .entries
                .get_mut("parent")
                .unwrap()
                .live
                .host_message(
                    crate::project_tools::SERVER,
                    request,
                    &json!({"jsonrpc": "2.0", "id": request, "method": "tools/call",
                    "params": {"name": "usage_limits", "arguments": args}}),
                );
            r.owner.apply("parent", effects);
            let mut asked = Vec::new();
            while let Ok(update) = r._updates.try_recv() {
                if let Update::LimitsAsked {
                    session,
                    request_id,
                    of,
                } = update
                {
                    assert_eq!((session.as_str(), request_id.as_str()), ("parent", request));
                    asked.push(of);
                }
            }
            asked
        };
        assert_eq!(ask(&mut r, "u1", json!({})), [LimitsOf::Claude]);
        assert_eq!(
            ask(&mut r, "u2", json!({"engine": "codex"})),
            [LimitsOf::Codex]
        );
        let live = &mut r.owner.entries.get_mut("parent").unwrap().live;
        let told = format!("{:?}", live.limits_told("u1", "8% used".into()));
        assert!(told.contains("8% used") && told.contains("u1"), "{told}");
        assert!(live.limits_told("u1", "again".into()).is_empty(), "once");
        // On a local server: its own are none, another's are asked for.
        r.owner.entries.get_mut("parent").unwrap().target.local = Some("qwen".into());
        assert_eq!(ask(&mut r, "u3", json!({})), []);
        let live = &mut r.owner.entries.get_mut("parent").unwrap().live;
        assert!(
            live.limits_told("u3", "late".into()).is_empty(),
            "answered already"
        );
        assert_eq!(
            ask(&mut r, "u4", json!({"engine": "claude"})),
            [LimitsOf::Claude]
        );
        // The process gone, no call waits.
        r.owner.stop("parent", now);
        let live = &mut r.owner.entries.get_mut("parent").unwrap().live;
        assert!(live.limits_told("u4", "late".into()).is_empty());
    }

    /// 7b.51: an agent has the tool on its own server, its own engine's limits the default.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agy_agent_asks_for_antigravitys_limits() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        r.owner.config.host_tools = true;
        r.owner.config.bridge = Some(super::super::Bridge {
            program: "hive-app.exe".into(),
            pipe: r"\\.\pipe\hive-test-mcp".into(),
        });
        r.call("s1", agy_start(AgentMode::ReadOnly));
        let agent = r.agent();
        let token = r
            .owner
            .bridge_tokens
            .iter()
            .find(|(_, s)| **s == agent)
            .map(|(t, _)| t.clone())
            .unwrap();
        r.owner
            .command(Command::Bridge {
                token,
                server: crate::agent_tools::SERVER.into(),
                conn: 3,
                message: json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call",
                    "params": {"name": "usage_limits", "arguments": {}}}),
            })
            .unwrap();
        let mut asked = None;
        while let Ok(update) = r._updates.try_recv() {
            if let Update::LimitsAsked {
                session,
                request_id,
                of,
            } = update
            {
                assert_eq!((&session, of), (&agent, LimitsOf::Antigravity));
                asked = Some(request_id);
            }
        }
        r.owner
            .command(Command::LimitsTold {
                session: agent.clone(),
                request_id: asked.expect("the shell is asked"),
                text: "25% used".into(),
            })
            .unwrap();
        let mut replied = false;
        while let Ok(update) = r._updates.try_recv() {
            if let Update::BridgeReply { conn, message } = update {
                replied = conn == 3 && message.to_string().contains("25% used");
            }
        }
        assert!(replied, "the bridge gets the answer");
        r.owner.stop(&agent, Instant::now());
    }

    /// 7b.35 sub-phase H: a session starting with a model server kept is served the agent tools;
    /// one starting with none, and no Codex here, is not.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_is_served_the_agent_tools_only_with_something_to_run_them_on() {
        let mut r = rig();
        let now = Instant::now();
        r.owner.spawn("parent", now).unwrap();
        assert!(
            r.owner.entries["parent"].live.agent_tools,
            "a server is kept"
        );
        r.owner.stop("parent", now);
        r.owner.local_servers.clear();
        r.owner.spawn("parent", now).unwrap();
        assert!(
            !r.owner.entries["parent"].live.agent_tools,
            "no server, and no Codex on this machine"
        );
        r.owner.stop("parent", now);
    }

    /// 7b.40: a chat's session is served the chat's project tools from its start; any other is not.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_chats_session_is_served_the_chats_tools() {
        let mut r = rig();
        let now = Instant::now();
        r.owner.spawn("parent", now).unwrap();
        assert!(!r.owner.entries["parent"].live.chat, "no chat");
        r.owner.stop("parent", now);
        r.owner.entries.get_mut("parent").unwrap().target.chat = true;
        r.owner.spawn("parent", now).unwrap();
        assert!(r.owner.entries["parent"].live.chat, "a chat");
        r.owner.stop("parent", now);
    }

    /// 7b.35: the user's Accept on a session's ask makes the phase active through the owner, and
    /// the list goes out to the window for an open Tasks pane.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_accepted_ask_makes_the_phase_active_and_tells_the_window() {
        use crate::tasks::{Author, Stamp, Status, TasksStore};
        let mut r = rig();
        let now = Instant::now();
        let (notes, _) = notes::NotesStore::load(r.tmp.path());
        let (mut store, _) = TasksStore::load(r.tmp.path());
        let user = Stamp {
            by: Author::User,
            at_ms: 1,
        };
        let phase = store
            .add_phase("p", "Next", Status::Planned, None, user)
            .unwrap()
            .0
            .id;
        let store = Arc::new(parking_lot::Mutex::new(store));
        r.owner.notes = Some(Arc::new(parking_lot::Mutex::new(notes)));
        r.owner.tasks = Some(store.clone());
        r.owner.task_lists = true;
        r.owner.spawn("parent", now).unwrap();
        let ask = hive_protocol::parse(
            &json!({"type": "control_request", "request_id": "c1",
                "request": {"subtype": "mcp_message", "server_name": crate::project_tools::SERVER,
                    "message": {"method": "tools/call", "jsonrpc": "2.0", "id": 2,
                        "params": {"name": "update_phase",
                            "arguments": {"phase": phase, "status": "active"}}}}})
            .to_string(),
        );
        let effects = r
            .owner
            .entries
            .get_mut("parent")
            .unwrap()
            .live
            .on_event(ask, now);
        assert!(effects.is_empty(), "it waits on the card");
        while r._updates.try_recv().is_ok() {}
        r.owner
            .command(Command::AnswerProposal {
                session: "parent".into(),
                request_id: "c1".into(),
                accept: true,
                save: false,
            })
            .unwrap();
        assert_eq!(store.lock().get("p").phases[0].status, Status::Active);
        let mut told = false;
        while let Ok(update) = r._updates.try_recv() {
            if let Update::Tasks { project, list } = update {
                told = project == "p" && list.phases[0].status == Status::Active;
            }
        }
        assert!(told, "the window is told");
        r.owner.stop("parent", now);
    }

    /// 7b.35 review finding 2: an Accept that cannot make the phase active says so to the user,
    /// as a refused CLAUDE.md, skill or agent change does.
    #[tokio::test(flavor = "multi_thread")]
    async fn rv2_an_accept_that_fails_tells_the_user() {
        use crate::tasks::{Author, Stamp, Status, TasksStore, UserChange};
        let mut r = rig();
        let now = Instant::now();
        let (notes, _) = notes::NotesStore::load(r.tmp.path());
        let (mut store, _) = TasksStore::load(r.tmp.path());
        let user = Stamp {
            by: Author::User,
            at_ms: 1,
        };
        let phase = store
            .add_phase("p", "Next", Status::Planned, None, user)
            .unwrap()
            .0
            .id;
        let store = Arc::new(parking_lot::Mutex::new(store));
        r.owner.notes = Some(Arc::new(parking_lot::Mutex::new(notes)));
        r.owner.tasks = Some(store.clone());
        r.owner.task_lists = true;
        r.owner.spawn("parent", now).unwrap();
        let ask = hive_protocol::parse(
            &json!({"type": "control_request", "request_id": "c1",
                "request": {"subtype": "mcp_message", "server_name": crate::project_tools::SERVER,
                    "message": {"method": "tools/call", "jsonrpc": "2.0", "id": 2,
                        "params": {"name": "update_phase",
                            "arguments": {"phase": phase, "status": "active"}}}}})
            .to_string(),
        );
        r.owner
            .entries
            .get_mut("parent")
            .unwrap()
            .live
            .on_event(ask, now);
        // The user deletes the phase before answering the card.
        crate::tasks::apply_user(
            &mut store.lock(),
            "p",
            UserChange::DeletePhase {
                phase: phase.clone(),
            },
        )
        .unwrap();
        let said = r.owner.command(Command::AnswerProposal {
            session: "parent".into(),
            request_id: "c1".into(),
            accept: true,
            save: false,
        });
        assert!(
            said.as_ref()
                .is_err_and(|e| e.contains("could not be made active")),
            "{said:?}"
        );
        r.owner.stop("parent", now);
    }

    /// A child's end as the driver reports one that closed when asked.
    fn gone() -> hive_protocol::driver::Exit {
        hive_protocol::driver::Exit {
            code: Some(0),
            killed: false,
            stderr_tail: String::new(),
            stderr_truncated: false,
            problems: Vec::new(),
        }
    }

    /// 7b.47 (t659): while a restart waits for the old process to exit, the session shows as
    /// starting, a message is refused rather than reaching neither process, and the new process
    /// starts only on the old one's exit; a Stop meanwhile calls the restart off.
    #[tokio::test(flavor = "multi_thread")]
    async fn t659_a_restart_waits_for_the_old_process_and_refuses_a_message_meanwhile() {
        let mut r = rig();
        let now = Instant::now();
        r.owner.spawn("parent", now).unwrap();
        let old = r.owner.entries["parent"]
            .child
            .as_ref()
            .map(Child::id)
            .unwrap();
        let target = r.owner.entries["parent"].target.clone();
        r.owner.command(Command::Restart(target.clone())).unwrap();
        assert!(
            r.owner.entries["parent"].child.is_none(),
            "no new process before the old exits"
        );
        assert_eq!(
            r.owner.entries["parent"].live.state.process,
            Process::Starting
        );
        let sent = r.owner.command(Command::Send(
            target.clone(),
            super::super::Outgoing {
                uuid: "u1".into(),
                text: "hi".into(),
                attachments: Vec::new(),
            },
        ));
        assert!(sent.is_err_and(|e| e.contains("restarting")));
        r.owner.child_event(ChildEvent {
            child: old,
            kind: ChildEventKind::Exited(gone()),
        });
        assert!(
            r.owner.entries["parent"].child.is_some(),
            "the new process started"
        );
        assert!(!r.owner.restarting("parent"));
        // Restarted and stopped before the old one ends: nothing starts after.
        let second = r.owner.entries["parent"]
            .child
            .as_ref()
            .map(Child::id)
            .unwrap();
        r.owner.command(Command::Restart(target)).unwrap();
        r.owner.stop("parent", now);
        r.owner.child_event(ChildEvent {
            child: second,
            kind: ChildEventKind::Exited(gone()),
        });
        assert!(r.owner.entries["parent"].child.is_none());
    }

    /// 7b.35 review finding 7: whether Codex is here is looked for once, not at every start
    /// on the owner's one task.
    #[tokio::test(flavor = "multi_thread")]
    async fn rv7_codex_is_looked_for_once() {
        let mut r = rig_with(Some("c01-text"));
        r.owner.local_servers.clear();
        assert!(r.owner.agents_to_run_on(), "fake-codex is here");
        r.owner.config.codex_program = "hive-test-no-codex-here".into();
        r.owner.codex_models = Arc::new(super::super::codex_models::Catalog::new(
            r.owner.config.codex_program.clone(),
            r.owner.config.env.clone(),
            r.owner.config.codex_models_cache.clone(),
        ));
        assert!(r.owner.agents_to_run_on(), "read once, as the run began");
    }

    /// 7b.38: an Antigravity session's bridge. Its process is started with Hive's tool servers
    /// named in bridge mode under a token of its own; a bridge's line under that token is answered
    /// as the session's tool servers answer (here the preview's tool list), back to that bridge;
    /// a token Hive did not give is refused.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_bridges_line_is_answered_back_to_it() {
        let deps = std::env::current_exe().unwrap();
        let dir = deps.parent().unwrap().parent().unwrap();
        let mut config = EngineConfig::new(fake_claude().into());
        config.agy_program = dir
            .join(format!("fake-agy{}", std::env::consts::EXE_SUFFIX))
            .into_os_string();
        let stream = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/agy-1.5.21/stream/a02-text.jsonl");
        config
            .env
            .push(("FAKE_AGY_FIXTURE".into(), stream.into_os_string()));
        config.host_tools = true;
        config.bridge = Some(super::super::Bridge {
            program: "hive-app.exe".into(),
            pipe: r"\\.\pipe\hive-test-mcp".into(),
        });
        let (updates, mut updates_rx) = mpsc::unbounded_channel();
        let (mut owner, _events, _checks) =
            Owner::new(config, updates, Arc::new(Shared::default()));
        let tmp = tempfile::tempdir().unwrap();
        let target = Target {
            session: "draft".into(),
            cwd: tmp.path().to_string_lossy().into_owned(),
            start: Start::New,
            model: None,
            effort: None,
            mode: None,
            resume_unknown: false,
            project: None,
            local: None,
            local_env: Default::default(),
            tools: None,
            agent_of: None,
            chat: false,
            recorded_model: None,
            engine: Some(Engine::Antigravity),
        };
        owner.command(Command::Warm(target)).unwrap();
        let token = owner
            .bridge_tokens
            .iter()
            .find(|(_, s)| s.as_str() == "draft")
            .map(|(t, _)| t.clone())
            .expect("the session has a token");
        let refused = owner.command(Command::Bridge {
            token: "not-ours".into(),
            server: crate::preview_tools::SERVER.into(),
            conn: 7,
            message: json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
        });
        assert!(refused.is_err());
        owner
            .command(Command::Bridge {
                token,
                server: crate::preview_tools::SERVER.into(),
                conn: 7,
                message: json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
            })
            .unwrap();
        let reply = loop {
            match updates_rx.try_recv() {
                Ok(Update::BridgeReply { conn, message }) => break (conn, message),
                Ok(_) => continue,
                Err(_) => panic!("no answer reached the bridge"),
            }
        };
        assert_eq!(reply.0, 7);
        assert_eq!(reply.1["id"], 1);
        let tools = reply.1["result"]["tools"].as_array().expect("a tool list");
        assert!(tools.iter().any(|t| t["name"] == "screenshot"), "{tools:?}");
    }

    /// An owner running fake-agy on a02, with a bridge, and a warm Antigravity draft `draft`; its
    /// child events, which a test feeds the owner when it waits on one.
    #[allow(clippy::type_complexity)]
    fn agy_owner() -> (
        Owner,
        mpsc::UnboundedReceiver<Update>,
        tempfile::TempDir,
        mpsc::Receiver<ChildEvent>,
    ) {
        let deps = std::env::current_exe().unwrap();
        let dir = deps.parent().unwrap().parent().unwrap();
        let mut config = EngineConfig::new(fake_claude().into());
        config.agy_program = dir
            .join(format!("fake-agy{}", std::env::consts::EXE_SUFFIX))
            .into_os_string();
        let stream = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/agy-1.5.21/stream/a02-text.jsonl");
        config
            .env
            .push(("FAKE_AGY_FIXTURE".into(), stream.into_os_string()));
        config.host_tools = true;
        config.bridge = Some(super::super::Bridge {
            program: "hive-app.exe".into(),
            pipe: r"\\.\pipe\hive-test-mcp".into(),
        });
        let (updates, updates_rx) = mpsc::unbounded_channel();
        let (mut owner, events, _checks) = Owner::new(config, updates, Arc::new(Shared::default()));
        let tmp = tempfile::tempdir().unwrap();
        let target = Target {
            session: "draft".into(),
            cwd: tmp.path().to_string_lossy().into_owned(),
            start: Start::New,
            model: None,
            effort: None,
            mode: None,
            resume_unknown: false,
            project: None,
            local: None,
            local_env: Default::default(),
            tools: None,
            agent_of: None,
            chat: false,
            recorded_model: None,
            engine: Some(Engine::Antigravity),
        };
        owner.command(Command::Warm(target)).unwrap();
        (owner, updates_rx, tmp, events)
    }

    /// Review finding 3 (7b.38) kept agent tools off an Antigravity session until 7b.39, which
    /// runs agents from an agy parent: since, it is served them as any session is, while there is
    /// something to run an agent on (here fake-agy is on this machine).
    #[tokio::test(flavor = "multi_thread")]
    async fn r3_an_antigravity_session_is_served_the_agent_tools_as_any_session() {
        let (mut owner, _updates, _tmp, _events) = agy_owner();
        assert!(owner.agents_to_run_on());
        assert!(owner.entries["draft"].live.agent_tools);
        owner.stop("draft", Instant::now());
    }
    /// Review finding 8 (7b.38): a session's stop lets go of its bridge token, and a bridge's line
    /// still waiting on it is answered with an error, so nothing is kept for it.
    #[tokio::test(flavor = "multi_thread")]
    async fn r8_a_stop_lets_go_of_the_sessions_bridge_token_and_waits() {
        let (mut owner, mut updates_rx, _tmp, _events) = agy_owner();
        let token = owner
            .bridge_tokens
            .iter()
            .find(|(_, s)| s.as_str() == "draft")
            .map(|(t, _)| t.clone())
            .expect("the session has a token");
        // A preview call waits on the shell.
        owner
            .command(Command::Bridge {
                token,
                server: crate::preview_tools::SERVER.into(),
                conn: 7,
                message: json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                                "params": {"name": "list_tabs", "arguments": {}}}),
            })
            .unwrap();
        assert!(!owner.bridge_waits.is_empty(), "the call waits");
        while updates_rx.try_recv().is_ok() {}
        owner.stop("draft", Instant::now());
        assert!(
            !owner.bridge_tokens.values().any(|s| s == "draft"),
            "the token is let go"
        );
        assert!(owner.bridge_waits.is_empty(), "no wait is kept");
        let answered = std::iter::from_fn(|| updates_rx.try_recv().ok()).any(|u| {
            matches!(u, Update::BridgeReply { conn: 7, ref message }
                if message["id"] == 2 && message["error"].is_object())
        });
        assert!(answered, "the waiting bridge hears why");
    }

    /// Review finding 8, its other path (the phase close's item a): an Antigravity process that
    /// ends by itself lets go of its bridge token and answers a bridge still waiting, as a stop
    /// does.
    #[tokio::test(flavor = "multi_thread")]
    async fn r8_a_process_that_ends_by_itself_lets_go_of_its_bridges() {
        let (mut owner, mut updates_rx, _tmp, mut events) = agy_owner();
        let token = owner
            .bridge_tokens
            .iter()
            .find(|(_, s)| s.as_str() == "draft")
            .map(|(t, _)| t.clone())
            .expect("the session has a token");
        owner
            .command(Command::Bridge {
                token,
                server: crate::preview_tools::SERVER.into(),
                conn: 9,
                message: json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
                                "params": {"name": "list_tabs", "arguments": {}}}),
            })
            .unwrap();
        assert!(!owner.bridge_waits.is_empty(), "the call waits");
        owner.entries["draft"].child.as_ref().unwrap().kill();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while owner.entries["draft"].child.is_some() {
            let event = tokio::time::timeout_at(deadline, events.recv())
                .await
                .expect("timed out before the process ended")
                .expect("the driver runs");
            owner.child_event(event);
        }
        assert!(
            !owner.bridge_tokens.values().any(|s| s == "draft"),
            "the token is let go"
        );
        assert!(owner.bridge_waits.is_empty(), "no wait is kept");
        let answered = std::iter::from_fn(|| updates_rx.try_recv().ok()).any(|u| {
            matches!(u, Update::BridgeReply { conn: 9, ref message }
                if message["id"] == 3 && message["error"].is_object())
        });
        assert!(answered, "the waiting bridge hears why");
    }

    fn agy_start(mode: AgentMode) -> AgentRunCall {
        AgentRunCall::Start {
            model: "agy:".into(),
            task: "Create a file named plan-probe.txt in this folder containing the word ok. Keep \
                   your answer short."
                .into(),
            mode,
            cwd: None,
            wait: None,
        }
    }

    /// 7b.39 (t386): a start on an Antigravity model is an Antigravity session of the parent's, on
    /// agy's default model ("agy:") and the mode its agent mode maps to (read only: Plan, decided
    /// by the user 2026-12-03); it answers once agy names the session, with that id, which the
    /// run and the parent's row go by from then.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agy_start_answers_with_the_session_agy_named() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        r.call("s1", agy_start(AgentMode::ReadOnly));
        assert_eq!(r.answer("s1"), None, "not before agy names the session");
        let draft = r.agent();
        {
            let entry = &r.owner.entries[&draft];
            assert_eq!(entry.target.engine, Some(Engine::Antigravity));
            assert_eq!(entry.target.model, None, "agy's default model");
            assert_eq!(entry.target.mode.as_deref(), Some("plan"));
            assert_eq!(entry.target.agent_of.as_deref(), Some("parent"));
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while r.answer("s1").is_none() {
            let event = tokio::time::timeout_at(deadline, r.events.recv())
                .await
                .expect("timed out before agy named the session")
                .expect("the driver runs");
            r.owner.child_event(event);
        }
        let named = r.agent();
        assert_ne!(named, draft, "the row goes by agy's id");
        let text = r.answer("s1").unwrap();
        assert!(text.contains(&named), "{text}");
        assert!(text.contains("Antigravity"), "{text}");
        assert_eq!(r.owner.entries["parent"].live.state.agents[0].model, "agy:");
        r.owner.stop(&named, Instant::now());
    }

    /// 7b.39 (t386): agy on this machine is something to run an agent on; an agy parent is served
    /// the agent tools then (no longer always off, 81ee438), and the models offered name agy's.
    #[tokio::test(flavor = "multi_thread")]
    async fn agy_here_is_something_to_run_an_agent_on() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        r.owner.local_servers.clear();
        assert!(r.owner.agents_to_run_on());
        r.owner
            .shared
            .agy_models
            .lock()
            .push(crate::agy_sessions::AgyChoice {
                value: "gemini-4-neon".into(),
                name: "Gemini 4 Neon".into(),
            });
        r.call("m1", AgentRunCall::ListModels);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while r.answer("m1").is_none() {
            let internal = tokio::time::timeout_at(deadline, r.checks.recv())
                .await
                .expect("the model list came")
                .expect("the owner runs");
            r.owner.internal(internal);
        }
        let text = r.answer("m1").unwrap();
        assert!(text.contains("agy:gemini-4-neon"), "{text}");
        assert!(text.contains("agy:"), "{text}");
        let none = rig_both(None, None);
        let mut none = none;
        none.owner.local_servers.clear();
        assert!(
            !none.owner.agents_to_run_on(),
            "no server, no Codex, no agy"
        );
    }

    /// An Antigravity agent runs with nothing asked only when started with everything, still in
    /// Auto, in a project the user set to full access, as the setting stands now (2026-12-16):
    /// agy has no sandbox, so the sandboxed choice leaves it asking.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agy_agent_runs_unasked_only_with_everything_and_full_access() {
        use crate::settings::Unasked;
        for (key, how, mode, expected) in [
            (None, Unasked::Full, AgentMode::Everything, true),
            (None, Unasked::Sandboxed, AgentMode::Everything, false),
            (None, Unasked::Full, AgentMode::Edits, false),
            (Some("another"), Unasked::Full, AgentMode::Everything, false),
        ] {
            let mut r = rig_both(None, Some("a12-plan-mode"));
            let project = r.owner.entries["parent"].target.project.clone().unwrap();
            let key = key.map_or(project, str::to_owned);
            r.owner
                .command(Command::AgentsUnasked([(key, how)].into_iter().collect()))
                .unwrap();
            r.call("s1", agy_start(mode));
            let agent = r.agent();
            assert_eq!(r.owner.agy_unasked(&agent), expected, "{how:?} {mode:?}");
            if mode == AgentMode::Edits {
                // The user put it in Auto from its picker: started with edits, it still asks.
                r.owner.entries.get_mut(&agent).unwrap().live.state.mode = Some("auto".into());
                assert!(!r.owner.agy_unasked(&agent), "started with edits");
            }
            if expected {
                // Through the owner, as agy's request reaches it.
                let child = r.owner.entries[&agent]
                    .child
                    .as_ref()
                    .map(Child::id)
                    .unwrap();
                let ask = |id: &str| ChildEvent {
                    child,
                    kind: ChildEventKind::Acp(hive_protocol::acp::parse(&format!(
                        r#"{{"jsonrpc":"2.0","id":"{id}","method":"session/request_permission","params":{{"sessionId":"s","toolCall":{{"toolCallId":"c{id}","name":"run_command","status":"pending"}},"options":[{{"optionId":"allow","name":"Allow","kind":"allow_once"}},{{"optionId":"deny","name":"Deny","kind":"reject_once"}}]}}}}"#
                    ))),
                };
                r.owner.child_event(ask("1"));
                assert!(
                    r.owner.entries[&agent].live.state.cards.is_empty(),
                    "allowed with no card"
                );
                r.owner.entries.get_mut(&agent).unwrap().live.state.mode = Some("default".into());
                assert!(!r.owner.agy_unasked(&agent), "out of Auto, it asks again");
                r.owner.entries.get_mut(&agent).unwrap().live.state.mode = Some("auto".into());
                r.owner
                    .command(Command::AgentsUnasked(Default::default()))
                    .unwrap();
                assert!(!r.owner.agy_unasked(&agent), "the setting as it stands");
                r.owner.child_event(ask("2"));
                assert_eq!(
                    r.owner.entries[&agent].live.state.cards.len(),
                    1,
                    "the setting off, a card asks"
                );
            }
            r.owner.stop(&agent, Instant::now());
        }
    }

    /// The user's request of 2026-12-16: where the project lets the session that started an agent
    /// decide, a wait returns once the agent asks, agent_status shows the request by its id, and
    /// message_agent's answer allows or denies it once, as the user's click; a request already
    /// answered, or one asked where the setting does not let the parent decide, is refused.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_session_that_started_an_agent_answers_its_requests_where_the_user_lets_it() {
        use crate::settings::Unasked;
        let mut r = rig_both(None, Some("a12-plan-mode"));
        let project = r.owner.entries["parent"].target.project.clone().unwrap();
        r.owner
            .command(Command::AgentsUnasked(
                [(project.clone(), Unasked::Parent)].into_iter().collect(),
            ))
            .unwrap();
        r.call("s1", agy_start(AgentMode::Everything));
        let agent = r.agent();
        assert!(r.owner.parent_decides(&agent));
        assert!(
            r.owner.decides_note(&agent).contains("come to you"),
            "the start says where its requests go"
        );
        r.call(
            "m1",
            AgentRunCall::Message {
                id: agent.clone(),
                text: "Go on.".into(),
                wait: Some(agent_runs::REPLY_CHARS),
            },
        );
        assert_eq!(r.answer("m1"), None, "the wait runs");
        let child = r.owner.entries[&agent]
            .child
            .as_ref()
            .map(Child::id)
            .unwrap();
        let ask = |id: &str| ChildEvent {
            child,
            kind: ChildEventKind::Acp(hive_protocol::acp::parse(&format!(
                r#"{{"jsonrpc":"2.0","id":"{id}","method":"session/request_permission","params":{{"sessionId":"s","toolCall":{{"toolCallId":"c{id}","name":"run_command","title":"python x.py","rawInput":{{"CommandLine":"python x.py"}},"status":"pending"}},"options":[{{"optionId":"allow","name":"Allow","kind":"allow_once"}},{{"optionId":"deny","name":"Deny","kind":"reject_once"}}]}}}}"#
            ))),
        };
        r.owner.child_event(ask("1"));
        let card = r.owner.entries[&agent].live.state.cards[0]
            .request_id
            .clone();
        let waited = r.answer("m1").expect("the wait returns once it asks");
        assert!(
            waited.contains("waits on an answer") && waited.contains(&card),
            "{waited}"
        );
        assert!(waited.contains("python x.py"), "{waited}");
        r.call(
            "st",
            AgentRunCall::Status {
                id: agent.clone(),
                reply_chars: agent_runs::REPLY_CHARS,
            },
        );
        let status = r.answer("st").unwrap();
        assert!(status.contains(&format!("request {card}")), "{status}");
        let answer = |allow| AgentRunCall::Answer {
            id: agent.clone(),
            request: card.clone(),
            allow,
            wait: None,
        };
        r.call("a1", answer(true));
        let said = r.answer("a1").unwrap();
        assert!(said.contains("allowed once"), "{said}");
        assert!(r.owner.entries[&agent].live.state.cards.is_empty());
        assert_eq!(
            r.owner.entries[&agent]
                .live
                .state
                .decisions
                .last()
                .map(|d| d.choice.as_str()),
            Some("allowed"),
            "answered as the user's Allow"
        );
        r.call("a2", answer(false));
        let again = r.answer("a2").unwrap();
        assert!(again.contains("no open request"), "{again}");
        // Another request, and the user takes the choice away: the parent may not answer it.
        r.owner.child_event(ask("2"));
        let second = r.owner.entries[&agent].live.state.cards[0]
            .request_id
            .clone();
        r.owner
            .command(Command::AgentsUnasked(Default::default()))
            .unwrap();
        r.call(
            "a3",
            AgentRunCall::Answer {
                id: agent.clone(),
                request: second,
                allow: true,
                wait: None,
            },
        );
        let refused = r.answer("a3").unwrap();
        assert!(refused.contains("does not let"), "{refused}");
        assert_eq!(r.owner.entries[&agent].live.state.cards.len(), 1);
        r.call(
            "st2",
            AgentRunCall::Status {
                id: agent.clone(),
                reply_chars: agent_runs::REPLY_CHARS,
            },
        );
        let hidden = r.answer("st2").unwrap();
        assert!(!hidden.contains("It asks"), "{hidden}");
        r.owner.stop(&agent, Instant::now());
    }

    /// An agent in a project set to let its parent decide is its parent's to answer for, whatever
    /// it was started with (edits since 2026-12-24, read only since 2026-12-27).
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_in_a_deciding_project_is_its_parents_to_answer() {
        use crate::settings::Unasked;
        for (how, mode, expected) in [
            (Unasked::Parent, AgentMode::Everything, true),
            (Unasked::Parent, AgentMode::Edits, true),
            (Unasked::Parent, AgentMode::ReadOnly, true),
            (Unasked::Full, AgentMode::ReadOnly, false),
            (Unasked::Full, AgentMode::Edits, false),
            (Unasked::Full, AgentMode::Everything, false),
        ] {
            let mut r = rig_both(None, Some("a12-plan-mode"));
            let project = r.owner.entries["parent"].target.project.clone().unwrap();
            r.owner
                .command(Command::AgentsUnasked(
                    [(project, how)].into_iter().collect(),
                ))
                .unwrap();
            r.call("s1", agy_start(mode));
            let agent = r.agent();
            assert_eq!(r.owner.parent_decides(&agent), expected, "{how:?} {mode:?}");
            assert!(
                !r.owner.parent_decides("parent"),
                "a session of no parent's"
            );
            r.owner.stop(&agent, Instant::now());
        }
    }

    /// The user's request of 2026-12-16: an Antigravity agent is served message_parent through
    /// the bridge, and only it; what it leaves waits in its mailbox, a wait on it returns with it,
    /// and agent_status reads it once. A session that is no agent is served no such tool.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agy_agent_leaves_its_parent_a_message_read_once() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        r.owner.config.host_tools = true;
        r.owner.config.bridge = Some(super::super::Bridge {
            program: "hive-app.exe".into(),
            pipe: r"\\.\pipe\hive-test-mcp".into(),
        });
        r.call("s1", agy_start(AgentMode::ReadOnly));
        let agent = r.agent();
        let token = r
            .owner
            .bridge_tokens
            .iter()
            .find(|(_, s)| **s == agent)
            .map(|(t, _)| t.clone())
            .expect("a read-only agent has a bridge too");
        assert_eq!(
            r.owner.entries[&agent].agy.as_ref().unwrap().served(),
            vec![crate::agent_tools::SERVER.to_owned()],
            "its one server"
        );
        assert!(r.owner.writes_note(&agent).contains("leave you messages"));
        r.call(
            "m1",
            AgentRunCall::Message {
                id: agent.clone(),
                text: "Go on.".into(),
                wait: Some(agent_runs::REPLY_CHARS),
            },
        );
        assert_eq!(r.answer("m1"), None, "the wait runs");
        let write = |text: &str| Command::Bridge {
            token: token.clone(),
            server: crate::agent_tools::SERVER.into(),
            conn: 3,
            message: json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call",
                "params": {"name": "message_parent", "arguments": {"text": text}}}),
        };
        r.owner
            .command(write("Which folder holds the stories?"))
            .unwrap();
        let waited = r.answer("m1").expect("the wait returns with it");
        assert!(
            waited.contains("not replied yet")
                && waited.contains("Which folder holds the stories?"),
            "{waited}"
        );
        r.owner.command(write("Found it.")).unwrap();
        let status = |r: &mut Rig, key: &str| {
            r.call(
                key,
                AgentRunCall::Status {
                    id: agent.clone(),
                    reply_chars: agent_runs::REPLY_CHARS,
                },
            );
            r.answer(key).unwrap()
        };
        let first = status(&mut r, "st1");
        assert!(
            first.contains("It wrote to you") && first.contains("Found it."),
            "{first}"
        );
        assert!(!first.contains("Which folder"), "the wait read that one");
        let second = status(&mut r, "st2");
        assert!(!second.contains("It wrote to you"), "read once: {second}");
        // A session that is no agent is served no such tool.
        let parent = r.owner.entries.get_mut("parent").unwrap();
        let effects = parent.live.host_message(
            crate::agent_tools::SERVER,
            "x",
            &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": "message_parent", "arguments": {"text": "hi"}}}),
        );
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, super::super::session::Effect::ToParent { .. })),
            "{effects:?}"
        );
        r.owner.stop(&agent, Instant::now());
    }

    /// Phase-close review finding 1 (2026-12-20): a bridge token opens only the servers Hive named
    /// when it gave it. An Antigravity agent's token names hive-agent alone; a bridge the agent
    /// starts itself with that token and another server's name is refused, as is a session's
    /// token for a server it was not served.
    #[tokio::test(flavor = "multi_thread")]
    async fn rv1_a_bridge_token_opens_only_the_servers_it_was_given_for() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        r.owner.config.host_tools = true;
        r.owner.config.bridge = Some(super::super::Bridge {
            program: "hive-app.exe".into(),
            pipe: r"\\.\pipe\hive-test-mcp".into(),
        });
        r.call("s1", agy_start(AgentMode::Everything));
        let agent = r.agent();
        let token = r
            .owner
            .bridge_tokens
            .iter()
            .find(|(_, s)| **s == agent)
            .map(|(t, _)| t.clone())
            .unwrap();
        let call = |server: &str| Command::Bridge {
            token: token.clone(),
            server: server.into(),
            conn: 5,
            message: json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
        };
        for server in [crate::project_tools::SERVER, crate::preview_tools::SERVER] {
            let refused = r.owner.command(call(server));
            assert!(
                refused.as_ref().is_err_and(|e| e.contains("not given")),
                "{server}: {refused:?}"
            );
        }
        assert!(r.owner.command(call(crate::agent_tools::SERVER)).is_ok());
        r.owner.stop(&agent, Instant::now());
    }

    /// Phase-close review findings 2 and 3 (2026-12-20): a message the agent left reaches the
    /// parent with whichever answer a wait gets, a request's included; and a request the parent
    /// was shown returns no later wait at once, which waits for the reply instead.
    #[tokio::test(flavor = "multi_thread")]
    async fn rv2_rv3_a_wait_carries_what_the_agent_wrote_and_returns_once_per_request() {
        use crate::settings::Unasked;
        let mut r = rig_both(None, Some("a12-plan-mode"));
        r.owner.config.host_tools = true;
        r.owner.config.bridge = Some(super::super::Bridge {
            program: "hive-app.exe".into(),
            pipe: r"\\.\pipe\hive-test-mcp".into(),
        });
        let project = r.owner.entries["parent"].target.project.clone().unwrap();
        r.owner
            .command(Command::AgentsUnasked(
                [(project, Unasked::Parent)].into_iter().collect(),
            ))
            .unwrap();
        r.call("s1", agy_start(AgentMode::Everything));
        let agent = r.agent();
        let token = r
            .owner
            .bridge_tokens
            .iter()
            .find(|(_, s)| **s == agent)
            .map(|(t, _)| t.clone())
            .unwrap();
        // It writes while no wait runs, then asks.
        r.owner
            .command(Command::Bridge {
                token,
                server: crate::agent_tools::SERVER.into(),
                conn: 3,
                message: json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call",
                    "params": {"name": "message_parent", "arguments": {"text": "About to run the migration."}}}),
            })
            .unwrap();
        let child = r.owner.entries[&agent]
            .child
            .as_ref()
            .map(Child::id)
            .unwrap();
        r.owner.child_event(ChildEvent {
            child,
            kind: ChildEventKind::Acp(hive_protocol::acp::parse(
                r#"{"jsonrpc":"2.0","id":"p1","method":"session/request_permission","params":{"sessionId":"s","toolCall":{"toolCallId":"c1","name":"run_command","title":"python m.py","status":"pending"},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]}}"#,
            )),
        });
        let wait = |_key: &str| AgentRunCall::Message {
            id: agent.clone(),
            text: "Go on.".into(),
            wait: Some(agent_runs::REPLY_CHARS),
        };
        r.call("m1", wait("m1"));
        let first = r.answer("m1").expect("the request returns the wait");
        assert!(first.contains("waits on an answer"), "{first}");
        assert!(
            first.contains("About to run the migration."),
            "what it wrote comes with the request: {first}"
        );
        // Shown that request, a second wait is not answered by it.
        r.call("m2", wait("m2"));
        assert_eq!(r.answer("m2"), None, "it waits for the reply");
        r.owner.stop(&agent, Instant::now());
    }

    /// Phase-close review finding 4 (2026-12-20): an answer with wait answers the call once the
    /// turn it lets go on replies, not at once.
    #[tokio::test(flavor = "multi_thread")]
    async fn rv4_an_answer_with_wait_waits_for_the_reply() {
        use crate::settings::Unasked;
        let mut r = rig_both(None, Some("a12-plan-mode"));
        let project = r.owner.entries["parent"].target.project.clone().unwrap();
        r.owner
            .command(Command::AgentsUnasked(
                [(project, Unasked::Parent)].into_iter().collect(),
            ))
            .unwrap();
        r.call("s1", agy_start(AgentMode::Everything));
        let agent = r.agent();
        let child = r.owner.entries[&agent]
            .child
            .as_ref()
            .map(Child::id)
            .unwrap();
        r.owner.child_event(ChildEvent {
            child,
            kind: ChildEventKind::Acp(hive_protocol::acp::parse(
                r#"{"jsonrpc":"2.0","id":"p1","method":"session/request_permission","params":{"sessionId":"s","toolCall":{"toolCallId":"c1","name":"run_command","title":"python m.py","status":"pending"},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]}}"#,
            )),
        });
        let card = r.owner.entries[&agent].live.state.cards[0]
            .request_id
            .clone();
        r.call(
            "a1",
            AgentRunCall::Answer {
                id: agent.clone(),
                request: card,
                allow: true,
                wait: Some(agent_runs::REPLY_CHARS),
            },
        );
        assert!(
            r.owner.entries[&agent].live.state.cards.is_empty(),
            "answered"
        );
        assert_eq!(r.answer("a1"), None, "the call waits for the reply");
        assert_eq!(r.owner.runs[&agent].waiting.len(), 1);
        r.owner.stop(&agent, Instant::now());
    }

    /// Phase-close review finding 6 (2026-12-20): with no bridge, an Antigravity agent is served
    /// nothing, so its start does not say it can leave messages.
    #[tokio::test(flavor = "multi_thread")]
    async fn rv6_an_agy_agent_with_no_bridge_is_not_said_to_write() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        r.owner.config.host_tools = true;
        r.owner.config.bridge = None;
        r.call("s1", agy_start(AgentMode::ReadOnly));
        let agent = r.agent();
        assert_eq!(
            r.owner.writes_note(&agent),
            "",
            "no bridge, no message_parent"
        );
        r.owner.stop(&agent, Instant::now());
    }

    /// An agy agent in a project set to let its parent decide, with an open card `request`.
    fn deciding_agent_with_card(r: &mut Rig, request: &str) -> String {
        use crate::settings::Unasked;
        let project = r.owner.entries["parent"].target.project.clone().unwrap();
        r.owner
            .command(Command::AgentsUnasked(
                [(project, Unasked::Parent)].into_iter().collect(),
            ))
            .unwrap();
        r.call("s1", agy_start(AgentMode::Everything));
        let agent = r.agent();
        let card = super::super::PermissionCard {
            request_id: request.into(),
            tool_use_id: None,
            tool: "run_command".into(),
            title: Some("Antigravity asks to run python m.py".into()),
            description: None,
            input: "{}".into(),
            rule: None,
            blocked_path: None,
            since_ms: 0,
            agent_id: None,
            questions: Vec::new(),
        };
        r.owner
            .entries
            .get_mut(&agent)
            .unwrap()
            .live
            .state
            .cards
            .push(card);
        agent
    }

    /// The parent's process shown as up: what Hive tells it is among the messages it was sent.
    fn wake_parent(r: &mut Rig) {
        r.owner
            .entries
            .get_mut("parent")
            .unwrap()
            .live
            .state
            .process = Process::Live {
            pid: 1,
            since_ms: 0,
        };
    }

    fn told(r: &Rig) -> Vec<String> {
        let sent = &r.owner.entries["parent"].live.state.sent;
        sent.iter().map(|s| s.text.clone()).collect()
    }

    /// Runs the agents' events until the parent is told something.
    async fn until_told(r: &mut Rig) -> String {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while told(r).is_empty() {
            let event = tokio::time::timeout_at(deadline, r.events.recv())
                .await
                .expect("timed out before the parent was told")
                .expect("the driver runs");
            r.owner.child_event(event);
        }
        told(r).remove(0)
    }

    /// 7b.50 (the user's request of 2026-12-22): a session that did not wait is told by Hive when
    /// its agent's turn ends, with the agent's id and its reply, once.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_parent_is_told_when_its_codex_agent_ends() {
        let mut r = rig_with(Some("c01-text"));
        wake_parent(&mut r);
        r.call("s1", codex_start(AgentMode::ReadOnly, false));
        let text = until_told(&mut r).await;
        assert!(text.starts_with("[From Hive, not the user"), "{text}");
        assert!(
            text.contains(&format!("Agent {C01_THREAD} replied:")),
            "{text}"
        );
        let started = r.answer("s1").unwrap();
        assert!(started.contains("Hive messages you"), "{started}");
        // A turn after it that the parent did not ask for (the user's, in the agent's tab).
        r.owner.settle_runs(Instant::now());
        let entry = r.owner.entries.get_mut(C01_THREAD).unwrap();
        entry.live.state.turns += 1;
        entry.live.last_reply = Some(("To the user.".into(), false));
        r.owner.settle_runs(Instant::now());
        assert_eq!(told(&r).len(), 1, "told once: {:?}", told(&r));
        r.owner.stop(C01_THREAD, Instant::now());
    }

    /// The same for an Antigravity agent and one on the user's own server.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_parent_is_told_when_its_agy_or_local_agent_ends() {
        let mut r = rig_both(None, Some("a02-text"));
        wake_parent(&mut r);
        r.call("s1", agy_start(AgentMode::ReadOnly));
        let text = until_told(&mut r).await;
        let agent = r.agent();
        assert!(text.contains(&agent), "{text}");
        r.owner.stop(&agent, Instant::now());

        let mut r = rig();
        wake_parent(&mut r);
        r.call_start("s1", r.start(false)).await;
        let agent = r.agent();
        r.owner.stop(&agent, Instant::now());
        r.owner.settle_runs(Instant::now());
        assert_eq!(told(&r).len(), 1, "one that ends in the user's hands too");
        assert!(told(&r)[0].contains(&agent));
    }

    /// A wait's answer is the word of the end: no message follows it. Nor does one follow the
    /// parent's own stop.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_parent_that_waited_or_stopped_its_agent_is_not_told() {
        let mut r = rig_with(Some("c01-text"));
        wake_parent(&mut r);
        r.call("s1", codex_start(AgentMode::ReadOnly, true));
        let text = r.until_answered("s1").await;
        assert!(text.contains("replied"), "{text}");
        r.owner.settle_runs(Instant::now());
        assert_eq!(told(&r), Vec::<String>::new());
        r.owner.stop(C01_THREAD, Instant::now());

        let mut r = rig();
        wake_parent(&mut r);
        r.call_start("s1", r.start(false)).await;
        let agent = r.agent();
        r.call("st", AgentRunCall::Stop { id: agent });
        r.owner.settle_runs(Instant::now());
        assert_eq!(told(&r), Vec::<String>::new());
    }

    /// A start that fails says so in its answer alone; one whose call was cancelled has no answer,
    /// so its parent is told.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_failed_start_is_said_once() {
        for cancelled in [false, true] {
            let mut r = rig_with(Some("c01-text"));
            wake_parent(&mut r);
            r.call("s1", codex_start(AgentMode::ReadOnly, false));
            let draft = r.agent();
            if cancelled {
                r.owner.drop_waits("parent", Some(&json!(7)));
            }
            r.owner
                .apply_codex(&draft, vec![CodexEffect::Failed("no login".into())]);
            r.owner.settle_runs(Instant::now());
            assert_eq!(r.answer("s1").is_some(), !cancelled);
            let told = told(&r);
            assert_eq!(told.len(), usize::from(cancelled), "{told:?}");
            assert!(told.iter().all(|t| t.contains("no login")), "{told:?}");
        }
    }

    /// A turn that fails, a spent usage limit say, tells the parent why.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_parent_is_told_why_its_agents_turn_failed() {
        let mut r = rig_with(Some("c01-text"));
        wake_parent(&mut r);
        r.call("s1", codex_start(AgentMode::ReadOnly, false));
        r.until_answered("s1").await;
        let entry = r.owner.entries.get_mut(C01_THREAD).unwrap();
        let ended = json!({"method": "turn/completed", "params": {"threadId": C01_THREAD,
            "turn": {"id": "t", "status": "failed",
                "error": {"message": "You've hit your usage limit."}}}});
        let message = hive_protocol::codex::parse(&ended.to_string());
        let codex = entry.codex.as_mut().unwrap();
        let effects = codex.on_message(&mut entry.live, message, Instant::now());
        r.owner.apply_codex(C01_THREAD, effects);
        r.owner.settle_runs(Instant::now());
        let told = told(&r);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(
            told[0].contains("turn failed:\n\nYou've hit your usage limit."),
            "{told:?}"
        );
        r.owner.stop(C01_THREAD, Instant::now());
    }

    /// An agent whose session is named, so its start is answered, with a card open.
    fn named_agent_with_card(r: &mut Rig) -> String {
        let agent = deciding_agent_with_card(r, "agy-1");
        r.owner.codex_starts.clear();
        agent
    }

    /// An agent that waits on the user tells its parent after a while, once; one whose parent may
    /// decide tells it at once, with the request, and one the parent was shown says no more.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_parent_is_told_its_agent_waits_for_permission() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        wake_parent(&mut r);
        let agent = named_agent_with_card(&mut r);
        let now = Instant::now();
        r.owner.settle_runs(now);
        r.owner.settle_runs(now);
        assert_eq!(told(&r).len(), 1, "{:?}", told(&r));
        assert!(told(&r)[0].contains("request agy-1"), "{:?}", told(&r));
        r.owner.stop(&agent, now);

        let mut r = rig_both(None, Some("a12-plan-mode"));
        wake_parent(&mut r);
        let agent = named_agent_with_card(&mut r);
        r.owner.agents_unasked.clear();
        r.owner.settle_runs(now);
        assert!(told(&r).is_empty(), "the user may answer at once");
        let later = now + agent_runs::ASKING_TOLD_AFTER;
        r.owner.settle_runs(later);
        r.owner.settle_runs(later);
        assert_eq!(told(&r).len(), 1, "{:?}", told(&r));
        assert!(told(&r)[0].contains("waits on the user"), "{:?}", told(&r));
        r.owner.stop(&agent, now);

        let mut r = rig_both(None, Some("a12-plan-mode"));
        wake_parent(&mut r);
        let agent = named_agent_with_card(&mut r);
        r.call(
            "q",
            AgentRunCall::Status {
                id: agent.clone(),
                reply_chars: 100,
            },
        );
        r.owner.settle_runs(now);
        r.owner.settle_runs(later);
        assert!(
            told(&r).is_empty(),
            "agent_status listed it: {:?}",
            told(&r)
        );
        r.owner.stop(&agent, now);
    }

    /// Review of 7b.50, finding 1: an agent whose process ends on its second task did not reply to
    /// it, and its first reply is not told as if it had (fake-codex ends at a turn c01 lacks).
    #[tokio::test(flavor = "multi_thread")]
    async fn rv1_an_agent_that_dies_on_its_next_task_is_not_said_to_have_replied() {
        let mut r = rig_with(Some("c01-text"));
        wake_parent(&mut r);
        r.call("s1", codex_start(AgentMode::ReadOnly, false));
        let first = until_told(&mut r).await;
        assert!(first.contains("replied:"), "{first}");
        r.owner
            .entries
            .get_mut("parent")
            .unwrap()
            .live
            .state
            .sent
            .clear();
        r.call(
            "m1",
            AgentRunCall::Message {
                id: C01_THREAD.into(),
                text: "And then?".into(),
                wait: None,
            },
        );
        let second = until_told(&mut r).await;
        assert!(!second.contains("replied:"), "{second}");
        assert!(second.contains("ended before it replied"), "{second}");
    }

    /// Finding 1's two halves: a message refused by a process that stays up, and a process that
    /// ends with a message still waiting after a turn that did end.
    #[tokio::test(flavor = "multi_thread")]
    async fn rv1_neither_a_refusal_nor_an_end_with_work_waiting_is_a_reply() {
        for dies in [false, true] {
            let mut r = rig_with(Some("c01-text"));
            wake_parent(&mut r);
            r.call("s1", codex_start(AgentMode::ReadOnly, false));
            until_told(&mut r).await;
            let turns = r.owner.entries[C01_THREAD].live.state.turns;
            let run = r.owner.runs.get_mut(C01_THREAD).unwrap();
            run.owed = Some(turns - u32::from(dies));
            if dies {
                r.owner.stop(C01_THREAD, Instant::now());
            }
            r.owner.settle_runs(Instant::now());
            let last = told(&r).pop().unwrap();
            assert!(last.contains("ended before it replied"), "{dies}: {last}");
            r.owner.stop(C01_THREAD, Instant::now());
        }
    }

    /// Finding 2: what an agent wrote its parent is kept for one with no process to be told, and
    /// one that is restarting is told once it is back.
    #[tokio::test(flavor = "multi_thread")]
    async fn rv2_a_parent_that_cannot_be_told_loses_nothing() {
        let mut r = rig();
        r.call_start("s1", r.start(false)).await;
        let agent = r.agent();
        r.owner
            .runs
            .get_mut(&agent)
            .unwrap()
            .inbox
            .push("The key is X.".into());
        r.owner.stop(&agent, Instant::now());
        r.owner.settle_runs(Instant::now());
        r.call(
            "q",
            AgentRunCall::Status {
                id: agent,
                reply_chars: 100,
            },
        );
        let status = r.answer("q").unwrap();
        assert!(status.contains("The key is X."), "{status}");

        let mut r = rig();
        wake_parent(&mut r);
        r.call_start("s1", r.start(false)).await;
        let agent = r.agent();
        let child = r.owner.entries[&agent].child.as_ref().unwrap().id();
        let target = r.owner.entries["parent"].target.clone();
        r.owner.restarts.insert(child, target);
        r.owner.stop(&agent, Instant::now());
        r.owner.settle_runs(Instant::now());
        assert!(told(&r).is_empty(), "it is restarting");
        r.owner.restarts.clear();
        r.owner.tick();
        assert_eq!(told(&r).len(), 1, "{:?}", told(&r));
    }

    /// A Codex agent whose first turn has ended and been told of, its parent up.
    async fn ended_agent(r: &mut Rig) {
        wake_parent(r);
        r.call("s1", codex_start(AgentMode::ReadOnly, false));
        until_told(r).await;
        let parent = r.owner.entries.get_mut("parent").unwrap();
        parent.live.state.sent.clear();
    }

    /// Re-review 1: a request answered after the turn ended (a background subagent's) moves no
    /// mark: the turn's reply is told as one, and nothing where it was told already.
    #[tokio::test(flavor = "multi_thread")]
    async fn rr1_answering_after_the_turn_moves_no_mark() {
        for told_before in [false, true] {
            let mut r = rig_both(None, Some("a12-plan-mode"));
            wake_parent(&mut r);
            r.call("s1", agy_start(AgentMode::Everything));
            until_told(&mut r).await;
            let agent = r.agent();
            let parent = r.owner.entries.get_mut("parent").unwrap();
            parent.live.state.sent.clear();
            let project = parent.target.project.clone().unwrap();
            r.owner
                .command(Command::AgentsUnasked(
                    [(project, crate::settings::Unasked::Parent)]
                        .into_iter()
                        .collect(),
                ))
                .unwrap();
            let entry = &r.owner.entries[&agent];
            let turns = entry.live.state.turns;
            let child = entry.child.as_ref().map(Child::id).unwrap();
            r.owner.child_event(ChildEvent {
                child,
                kind: ChildEventKind::Acp(hive_protocol::acp::parse(
                    r#"{"jsonrpc":"2.0","id":"p1","method":"session/request_permission","params":{"sessionId":"s","toolCall":{"toolCallId":"c1","name":"run_command","title":"python m.py","status":"pending"},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]}}"#,
                )),
            });
            let card = r.owner.entries[&agent].live.state.cards[0]
                .request_id
                .clone();
            r.owner.runs.get_mut(&agent).unwrap().owed = (!told_before).then(|| turns - 1);
            r.call(
                "a1",
                AgentRunCall::Answer {
                    id: agent.clone(),
                    request: card,
                    allow: false,
                    wait: Some(agent_runs::REPLY_CHARS),
                },
            );
            let told = told(&r);
            assert_eq!(told.len(), usize::from(!told_before), "{told:?}");
            // Third round: there is no reply to wait for, so none is said to be missing.
            let answer = r.answer("a1").unwrap();
            assert!(answer.contains("denied"), "{answer}");
            assert!(!answer.contains("ended before"), "{answer}");
            assert!(told.iter().all(|t| t.contains("replied:")), "{told:?}");
            r.owner.stop(&agent, Instant::now());
        }
    }

    /// Re-review 2: an agent whose resume is refused is told of, though no line of it comes.
    #[tokio::test(flavor = "multi_thread")]
    async fn rr2_an_agent_whose_resume_is_refused_is_told_of() {
        let mut r = rig();
        r.call_start("s1", r.start(false)).await;
        let agent = r.agent();
        r.owner.stop(&agent, Instant::now());
        r.owner.settle_runs(Instant::now());
        wake_parent(&mut r);
        r.owner.config.check_before_resume = true;
        r.call(
            "m1",
            AgentRunCall::Message {
                id: agent.clone(),
                text: "Go on.".into(),
                wait: None,
            },
        );
        assert!(told(&r).is_empty());
        r.owner.internal(Internal::Checked {
            session: agent,
            live: Live::Unavailable("no listing".into()),
        });
        let told = told(&r);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains("Live status is unknown"), "{told:?}");
    }

    /// Re-review 3: a request raised while the parent had no process is told once it has one.
    #[tokio::test(flavor = "multi_thread")]
    async fn rr3_a_request_waits_for_its_parents_process() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        let agent = named_agent_with_card(&mut r);
        r.owner.settle_runs(Instant::now());
        assert!(told(&r).is_empty());
        wake_parent(&mut r);
        r.owner.tick();
        assert_eq!(told(&r).len(), 1, "{:?}", told(&r));
        r.owner.stop(&agent, Instant::now());
    }

    /// Re-review 4 and 5: a parent still starting is told once it is up, and a reply that waited
    /// for it stays one though the agent's process has ended since.
    #[tokio::test(flavor = "multi_thread")]
    async fn rr4_rr5_a_reply_waits_for_a_starting_parent() {
        let mut r = rig_with(Some("c01-text"));
        ended_agent(&mut r).await;
        let turns = r.owner.entries[C01_THREAD].live.state.turns;
        r.owner.runs.get_mut(C01_THREAD).unwrap().owed = Some(turns - 1);
        let parent = r.owner.entries.get_mut("parent").unwrap();
        parent.live.state.process = Process::Starting;
        r.owner.settle_runs(Instant::now());
        assert!(told(&r).is_empty(), "{:?}", told(&r));
        r.owner.stop(C01_THREAD, Instant::now());
        r.owner.settle_runs(Instant::now());
        wake_parent(&mut r);
        r.owner.tick();
        assert_eq!(told(&r).len(), 1, "{:?}", told(&r));
        assert!(told(&r)[0].contains("replied:"), "{:?}", told(&r));
    }

    /// Finding 3: a wait that runs out promises a message only where one will come.
    #[tokio::test(flavor = "multi_thread")]
    async fn rv3_a_wait_that_runs_out_promises_only_what_comes() {
        for owed in [true, false] {
            let mut r = rig();
            r.call_start("s1", r.start(false)).await;
            let agent = r.agent();
            if !owed {
                r.owner.runs.get_mut(&agent).unwrap().owed = Default::default();
            }
            let now = Instant::now();
            let awaited = Awaited::Compaction;
            r.owner
                .wait_on(&agent, "w".into(), json!(8), None, awaited, now);
            r.owner.settle_runs(now + agent_runs::WAIT_MAX);
            let text = r.answer("w").unwrap();
            assert!(text.contains("still running"), "{text}");
            assert_eq!(text.contains("Hive messages you"), owed, "{text}");
            r.owner.stop(&agent, now);
        }
    }

    /// The tick is what tells of an agent that waits on the user, no line of it coming meanwhile.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_tick_tells_of_an_agent_that_waits_on_the_user() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        wake_parent(&mut r);
        let agent = named_agent_with_card(&mut r);
        r.owner.agents_unasked.clear();
        let since = Instant::now()
            .checked_sub(agent_runs::ASKING_TOLD_AFTER)
            .unwrap();
        r.owner.runs.get_mut(&agent).unwrap().asking = Some((since, false));
        r.owner.tick();
        assert_eq!(told(&r).len(), 1, "{:?}", told(&r));
        r.owner.stop(&agent, Instant::now());
    }

    /// A parent with no process is not started to be told; one that has yet to be told keeps its
    /// process, as one with a background job does.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_parent_is_kept_for_its_agents_end_and_never_started_for_it() {
        let mut r = rig();
        r.call_start("s1", r.start(false)).await;
        let agent = r.agent();
        assert!(r.owner.poolable("parent").unwrap().jobs);
        r.owner.stop(&agent, Instant::now());
        r.owner.settle_runs(Instant::now());
        assert!(told(&r).is_empty());
        assert!(!r.owner.poolable("parent").unwrap().jobs);
        let parent = &r.owner.entries["parent"];
        assert_eq!(parent.live.state.process, Process::Asleep);
    }

    /// Re-review 1 (2026-12-20): request ids start again on a new process, so a closed card's id
    /// is no longer counted as shown; a new card under the same id returns a wait early.
    #[tokio::test(flavor = "multi_thread")]
    async fn rr1_a_closed_cards_id_is_not_kept_as_shown() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        let agent = deciding_agent_with_card(&mut r, "agy-1");
        r.owner
            .runs
            .get_mut(&agent)
            .unwrap()
            .shown
            .insert("agy-1".into());
        // The card closes (its process went), and a new one comes under the same id.
        r.owner
            .entries
            .get_mut(&agent)
            .unwrap()
            .live
            .state
            .cards
            .clear();
        r.owner.settle_runs(Instant::now());
        let again = r.owner.entries[&agent].live.state.cards.clone();
        assert!(again.is_empty());
        let _ = deciding_card_again(&mut r, &agent, "agy-1");
        r.call(
            "m1",
            AgentRunCall::Message {
                id: agent.clone(),
                text: "Go on.".into(),
                wait: Some(agent_runs::REPLY_CHARS),
            },
        );
        let waited = r.answer("m1").expect("the new request returns the wait");
        assert!(waited.contains("request agy-1"), "{waited}");
        r.owner.stop(&agent, Instant::now());
    }

    fn deciding_card_again(r: &mut Rig, agent: &str, request: &str) -> usize {
        let mut card = super::super::PermissionCard {
            request_id: request.into(),
            tool_use_id: None,
            tool: "run_command".into(),
            title: None,
            description: None,
            input: "{}".into(),
            rule: None,
            blocked_path: None,
            since_ms: 0,
            agent_id: None,
            questions: Vec::new(),
        };
        card.title = Some("Antigravity asks to run python n.py".into());
        let cards = &mut r.owner.entries.get_mut(agent).unwrap().live.state.cards;
        cards.push(card);
        cards.len()
    }

    /// Re-review 3 (2026-12-20): a wait answered by the agent's reply, which names no request,
    /// does not count an open card as shown.
    #[tokio::test(flavor = "multi_thread")]
    async fn rr3_only_a_listed_request_counts_as_shown() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        let agent = deciding_agent_with_card(&mut r, "agy-7");
        {
            let entry = r.owner.entries.get_mut(&agent).unwrap();
            entry.live.state.turns = 1;
            entry.live.last_reply = Some(("Done.".into(), false));
        }
        r.owner.runs.get_mut(&agent).unwrap().waiting.push(Wait {
            request_id: "w1".into(),
            id: json!("w1"),
            since: Instant::now(),
            reply_turn: 1,
            message: None,
            awaited: Awaited::Reply {
                chars: agent_runs::REPLY_CHARS,
            },
            said: String::new(),
        });
        r.owner.settle_runs(Instant::now());
        assert!(
            r.owner.runs[&agent].waiting.is_empty(),
            "answered by its reply"
        );
        assert!(
            !r.owner.runs[&agent].shown.contains("agy-7"),
            "the reply did not list it"
        );
        r.owner.stop(&agent, Instant::now());
    }

    /// Re-review 4 (2026-12-20): an answer with wait says the answer was taken before the reply.
    #[tokio::test(flavor = "multi_thread")]
    async fn rr4_an_answer_with_wait_says_it_was_taken() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        let agent = deciding_agent_with_card(&mut r, "agy-3");
        // Hive's own card list and agy's asked list differ here: answer through the parent's call
        // only where agy knows the card, so this test raises it through agy.
        r.owner
            .entries
            .get_mut(&agent)
            .unwrap()
            .live
            .state
            .cards
            .clear();
        let child = r.owner.entries[&agent]
            .child
            .as_ref()
            .map(Child::id)
            .unwrap();
        r.owner.child_event(ChildEvent {
            child,
            kind: ChildEventKind::Acp(hive_protocol::acp::parse(
                r#"{"jsonrpc":"2.0","id":"p1","method":"session/request_permission","params":{"sessionId":"s","toolCall":{"toolCallId":"c1","name":"run_command","title":"python m.py","status":"pending"},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]}}"#,
            )),
        });
        let card = r.owner.entries[&agent].live.state.cards[0]
            .request_id
            .clone();
        r.owner.runs.get_mut(&agent).unwrap().owed = None;
        r.call(
            "a1",
            AgentRunCall::Answer {
                id: agent.clone(),
                request: card,
                allow: false,
                wait: Some(agent_runs::REPLY_CHARS),
            },
        );
        assert_eq!(r.answer("a1"), None);
        // Its wait may run out: the end is then told (review of 7b.50, finding 3).
        assert!(r.owner.runs[&agent].owed.is_some());
        let turn = r.owner.runs[&agent].waiting[0].reply_turn;
        {
            let entry = r.owner.entries.get_mut(&agent).unwrap();
            entry.live.state.turns = turn;
            entry.live.last_reply = Some(("I could not run it.".into(), false));
        }
        r.owner.settle_runs(Instant::now());
        let said = r.answer("a1").expect("answered with the reply");
        assert!(
            said.contains("denied") && said.contains("I could not run it."),
            "{said}"
        );
        r.owner.stop(&agent, Instant::now());
    }

    /// Third round 1 (2026-12-20): an answer whose wait is answered at once, by a message the
    /// agent left, still says the answer was taken.
    #[tokio::test(flavor = "multi_thread")]
    async fn r3_1_an_answer_answered_at_once_still_says_it_was_taken() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        let agent = deciding_agent_with_card(&mut r, "agy-3");
        r.owner
            .entries
            .get_mut(&agent)
            .unwrap()
            .live
            .state
            .cards
            .clear();
        let child = r.owner.entries[&agent]
            .child
            .as_ref()
            .map(Child::id)
            .unwrap();
        r.owner.child_event(ChildEvent {
            child,
            kind: ChildEventKind::Acp(hive_protocol::acp::parse(
                r#"{"jsonrpc":"2.0","id":"p1","method":"session/request_permission","params":{"sessionId":"s","toolCall":{"toolCallId":"c1","name":"run_command","title":"python m.py","status":"pending"},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]}}"#,
            )),
        });
        let card = r.owner.entries[&agent].live.state.cards[0]
            .request_id
            .clone();
        r.owner
            .runs
            .get_mut(&agent)
            .unwrap()
            .inbox
            .push("Waiting on your word.".into());
        r.call(
            "a1",
            AgentRunCall::Answer {
                id: agent.clone(),
                request: card,
                allow: true,
                wait: Some(agent_runs::REPLY_CHARS),
            },
        );
        let said = r
            .answer("a1")
            .expect("the message answers the wait at once");
        assert!(
            said.contains("allowed once") && said.contains("Waiting on your word."),
            "{said}"
        );
        r.owner.stop(&agent, Instant::now());
    }

    /// Review of 38556f3d, nit 2 (2026-12-20): a message for a parent no longer in Hive is
    /// refused, not kept in a mailbox nobody reads.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_message_for_a_parent_gone_from_hive_is_refused() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        r.owner.config.host_tools = true;
        r.owner.config.bridge = Some(super::super::Bridge {
            program: "hive-app.exe".into(),
            pipe: r"\\.\pipe\hive-test-mcp".into(),
        });
        r.call("s1", agy_start(AgentMode::ReadOnly));
        let agent = r.agent();
        let token = r
            .owner
            .bridge_tokens
            .iter()
            .find(|(_, s)| **s == agent)
            .map(|(t, _)| t.clone())
            .unwrap();
        r.owner.entries.remove("parent");
        r.owner
            .command(Command::Bridge {
                token,
                server: crate::agent_tools::SERVER.into(),
                conn: 3,
                message: json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call",
                    "params": {"name": "message_parent", "arguments": {"text": "Anyone there?"}}}),
            })
            .unwrap();
        assert!(
            r.owner.runs[&agent].inbox.unread.is_empty(),
            "kept for a parent that is gone"
        );
        r.owner.stop(&agent, Instant::now());
    }

    /// 2026-12-16: a Codex agent is served message_parent and none of Hive's other tools.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_codex_agent_is_served_only_its_message_for_its_parent() {
        let mut r = rig_with(Some("c01-text"));
        r.owner.config.host_tools = true;
        r.call("s1", codex_start(AgentMode::Everything, false));
        let draft = r.agent();
        let names: Vec<String> = r.owner.entries[&draft]
            .codex
            .as_ref()
            .unwrap()
            .tools()
            .iter()
            .filter_map(|t| t["name"].as_str().map(str::to_owned))
            .collect();
        assert_eq!(names, vec![crate::agent_tools::SERVER.to_owned()]);
        let text = r.until_answered("s1").await;
        assert!(
            text.contains("leave you messages"),
            "the start says so: {text}"
        );
        r.owner.stop(C01_THREAD, Instant::now());
    }

    /// The start's answer says when an Antigravity agent runs without asking.
    #[test]
    fn an_agy_start_says_when_its_agent_runs_without_asking() {
        let plain = agent_runs::agy_started_text("t", "", AgentMode::Everything, false);
        assert!(!plain.contains("without asking"), "{plain}");
        let full = agent_runs::agy_started_text("t", "", AgentMode::Everything, true);
        assert!(full.contains("without asking"), "{full}");
    }

    /// 7b.39 review finding 1: message_agent to an Antigravity agent goes to agy as a prompt,
    /// not down Claude's stream-json path; sent before agy names the session, it waits in the
    /// session's queue behind the task.
    #[tokio::test(flavor = "multi_thread")]
    async fn message_agent_to_an_agy_agent_is_agys_prompt() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        r.call("s1", agy_start(AgentMode::ReadOnly));
        let agent = r.agent();
        r.call(
            "m1",
            AgentRunCall::Message {
                id: agent.clone(),
                text: "And then?".into(),
                wait: None,
            },
        );
        let queued = r.owner.entries[&agent].agy.as_ref().unwrap().queued_texts();
        assert_eq!(
            queued.last().map(String::as_str),
            Some("And then?"),
            "{queued:?}"
        );
        r.owner.stop(&agent, Instant::now());
    }

    /// 7b.39 review finding 2: an Antigravity agent whose task waits for agy to open its session
    /// is running, not done, as a Codex agent waiting for its thread.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agy_agent_waiting_for_its_session_runs() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        r.call("s1", agy_start(AgentMode::ReadOnly));
        let agent = r.agent();
        r.owner.settle_runs(Instant::now());
        assert_eq!(
            r.owner.entries["parent"].live.state.agents[0].state,
            AgentState::Running
        );
        r.owner.stop(&agent, Instant::now());
    }

    /// 7b.39 review finding 7: an Antigravity agent that fails to start answers its caller with
    /// agy's reason, not the stop's word about Codex.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_failed_agy_agent_start_says_agys_reason() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        r.call("s1", agy_start(AgentMode::ReadOnly));
        let agent = r.agent();
        r.owner.apply_agy(
            &agent,
            vec![super::super::agy::AgyEffect::Failed(
                "model not found".into(),
            )],
        );
        let text = r.answer("s1").expect("the start is answered");
        assert!(text.contains("model not found"), "{text}");
        assert!(!text.contains("Codex"), "{text}");
        // Re-review: the stop after it keeps the reason the agent's status reads.
        let kept = r.owner.entries[&agent].live.last_reply.clone();
        assert_eq!(kept, Some(("model not found".into(), true)));
        // Third round: a draft started again and failing again says the new reason.
        let target = r.owner.entries[&agent].target.clone();
        r.owner.ensure(target, Instant::now()).unwrap();
        r.owner.apply_agy(
            &agent,
            vec![super::super::agy::AgyEffect::Failed("quota spent".into())],
        );
        let kept = r.owner.entries[&agent].live.last_reply.clone();
        assert_eq!(kept, Some(("quota spent".into(), true)));
    }

    /// 7b.39 (t386): compact_agent refuses an Antigravity agent, as a Codex one, since it compacts
    /// an agent on one of the user's model servers only.
    #[tokio::test(flavor = "multi_thread")]
    async fn compact_agent_refuses_an_agy_agent() {
        let mut r = rig_both(None, Some("a12-plan-mode"));
        r.call("s1", agy_start(AgentMode::ReadOnly));
        let agent = r.agent();
        r.call("c1", AgentRunCall::Compact { id: agent.clone() });
        let text = r.answer("c1").unwrap();
        assert!(text.contains("Antigravity"), "{text}");
        r.owner.stop(&agent, Instant::now());
    }

    /// 7b.39 (t516): a fork of an Antigravity session starts with session/fork on it, its log
    /// holding the source's rows (Hive's own copy), since agy replays nothing into a fork.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agy_fork_starts_from_the_source_with_its_rows() {
        let mut r = rig_both(None, Some("a13-fork"));
        let source = crate::agy::Log::new();
        source.push(&crate::agy::Entry::Prompt {
            id: "u1".into(),
            text: "Remember the word cobalt.".into(),
            images: 0,
        });
        r.owner.config.agy_logs.insert("src", source.clone());
        let target = Target {
            session: "fork-draft".into(),
            cwd: r.tmp.path().to_string_lossy().into_owned(),
            start: Start::Fork { from: "src".into() },
            model: None,
            effort: None,
            mode: None,
            resume_unknown: false,
            project: None,
            local: None,
            local_env: Default::default(),
            tools: None,
            agent_of: None,
            chat: false,
            recorded_model: None,
            engine: Some(Engine::Antigravity),
        };
        r.owner.command(Command::Warm(target)).unwrap();
        let fork = r
            .owner
            .config
            .agy_logs
            .get("fork-draft")
            .expect("the fork's log");
        assert_eq!(fork.from(0), source.from(0));
        assert!(matches!(
            r.owner.entries["fork-draft"].agy.as_ref().map(|a| a.begin().clone()),
            Some(super::super::agy::Begin::Fork(from)) if from == "src"
        ));
        r.owner.stop("fork-draft", Instant::now());
    }
}
