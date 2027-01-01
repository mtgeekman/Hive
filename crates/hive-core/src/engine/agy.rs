//! An Antigravity session in the engine (7b.38, plan-antigravity): one `agy acp` process holding
//! one ACP session, moved by its JSON-RPC lines and the user's commands. Like
//! [`super::codex::CodexSession`] it does no I/O: each method returns what to send, and changes
//! the session's [`LiveState`], which the owner publishes as any session's.
//!
//! The process starts with `initialize`, then `session/load` for a session Hive is loading (the
//! user's Load conversation, which replays it), or for a new one `session/new` once its first
//! message waits, as Codex's thread does, so a session with no message is none. `agy` names a new
//! session's id, which the owner keys the session by from then on. A message waits while a prompt
//! runs and goes as the next `session/prompt`, which answers only as its turn ends. Stop is
//! `session/cancel`, a notification; the prompt then answers `cancelled`.
//!
//! The chat's rows come from the session's [`Log`] in memory (the user's choice of 2026-12-01):
//! each whole item, as it ends, is one line of it. A prompt is written as it is sent, under the
//! uuid its sent copy shows by; a reply or the agent's thinking when the next kind of update comes
//! or the turn ends, its text streaming meanwhile as overlay text under the same id; a tool call
//! when it ends, with its output. A load's replay is written the same way. Each permission `agy`
//! asks for is a card with Allow and Deny (and Always allow when `agy` offers an `allow_always`
//! option); any other request is refused, so a turn never waits on a request no one sees.
//!
//! A session's model, thinking level and mode are `agy`'s config options (probe a07), set with
//! `session/set_config_option` once the session is open and kept until then.

use std::collections::HashMap;
use std::time::Instant;

use hive_protocol::acp::{
    AgentRequest, ConfigOption, Content, Message, Notification, Outbound, PermissionOption,
    PromptBlock, SessionSetup, ToolCall, TurnEnd, Update,
};
use serde_json::Value;

use super::session::{LiveSession, now_ms};
use super::{Choice, Decision, PermissionCard, Process, SentPrompt, TextDelta, Turn};
use crate::agy::{Entry, Log};
use crate::render::PREVIEW_BYTES;

/// How the process takes its session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Begin {
    /// A new session, in this folder.
    New,
    /// The session with this id, replayed (`session/load`).
    Load(String),
    /// A new session holding the conversation of the one with this id (`session/fork`, agy
    /// 1.5.23+, 7b.39): ready at once, with no replay (probe a13).
    Fork(String),
}

/// What the owner should do after a change.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum AgyEffect {
    Send(Outbound),
    Text(TextDelta),
    /// The session is open: a new one's id, which the owner keys the session by.
    Session(String),
    /// The process could not take its session: why. The owner ends it.
    Failed(String),
    /// The log grew: the owner has the open transcript read it.
    Grew,
    /// agy named the session's title.
    Title(String),
    /// agy's config options as it now says them: the pickers' lists.
    Options(Vec<ConfigOption>),
    /// The session's rows have settled (a turn ended, a load's replay finished): Hive keeps its
    /// copy of them now.
    Settled,
}

/// The config options a session asks for, sent once it is open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct AgySettings {
    pub model: Option<String>,
    pub thought: Option<String>,
    pub mode: Option<String>,
}

enum Pending {
    Initialize,
    Session,
    Prompt { uuid: String },
    SetOption,
}

/// The text a reply or the agent's thinking has streamed so far, kept until it ends.
struct Streaming {
    id: String,
    thought: bool,
    text: String,
}

/// A permission card waiting on the user, by its request id.
struct Asked {
    /// The JSON-RPC id the answer goes under.
    id: Value,
    options: Vec<PermissionOption>,
    since: Instant,
}

pub(super) struct AgySession {
    begin: Begin,
    cwd: String,
    log: Log,
    settings: AgySettings,
    session: Option<String>,
    initialized: bool,
    ready: bool,
    next_id: u64,
    pending: HashMap<u64, Pending>,
    /// Messages waiting for the session, or for the prompt that runs: (uuid, blocks).
    queued: Vec<(String, Vec<PromptBlock>)>,
    /// A prompt runs: its answer has not come.
    prompting: bool,
    streaming: Option<Streaming>,
    /// The user's text a load replays, gathered until the next kind of update.
    replayed: Option<String>,
    /// A load's replay is not written: the log holds the conversation already (it ran this run).
    skip_replay: bool,
    /// Tool calls as they stand, by id, until each ends.
    calls: HashMap<String, ToolCall>,
    /// When each call still open was first seen, in milliseconds (7b.45); none for a load's
    /// replay, whose time Hive does not know.
    seen: HashMap<String, u64>,
    asked: HashMap<String, Asked>,
    /// agy's config options as it last said them.
    options: Vec<ConfigOption>,
    /// Hive's tool servers, as the stdio MCP servers `session/new` and `session/load` name.
    servers: Vec<Value>,
    items: u64,
    cards_made: u64,
    seq: u64,
    /// The turn's reply so far, the session's last reply once it ends, which an agent's caller
    /// reads.
    reply: Option<String>,
    /// Every request agy asks is allowed once with no card: an agent started with everything in
    /// a project whose agents the user lets run with full access. The owner sets it before each
    /// message, from the setting as it stands.
    pub(super) allow_all: bool,
}

impl AgySession {
    pub(super) fn new(begin: Begin, cwd: &str, settings: AgySettings, log: Log) -> Self {
        let skip_replay = matches!(begin, Begin::Load(_)) && log.has_rows();
        // New rows are numbered past every row the log holds (review finding 1): a restart on a
        // log with rows, a pool stop's or a past session's from Hive's copy, writes after them, and
        // each numbered row is one line, so the count of lines is past every number given.
        let items = log.from(0).iter().filter(|b| **b == b'\n').count() as u64;
        Self {
            session: match &begin {
                Begin::Load(id) => Some(id.clone()),
                Begin::New | Begin::Fork(_) => None,
            },
            begin,
            cwd: cwd.to_owned(),
            log,
            settings,
            initialized: false,
            ready: false,
            next_id: 0,
            pending: HashMap::new(),
            queued: Vec::new(),
            prompting: false,
            streaming: None,
            replayed: None,
            skip_replay,
            calls: HashMap::new(),
            seen: HashMap::new(),
            asked: HashMap::new(),
            options: Vec::new(),
            servers: Vec::new(),
            items,
            cards_made: 0,
            seq: 0,
            reply: None,
            allow_all: false,
        }
    }

    /// How the process takes its session, for the owner's tests.
    #[cfg(test)]
    pub(super) fn begin(&self) -> &Begin {
        &self.begin
    }

    /// The session's last reply, which an agent's caller reads (`start_agent` on Antigravity
    /// comes in 7b.39; until then only the tests read it).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn reply(&self) -> Option<&str> {
        self.reply.as_deref()
    }

    fn request(&mut self, pending: Pending, make: impl FnOnce(u64) -> Outbound) -> AgyEffect {
        self.next_id += 1;
        self.pending.insert(self.next_id, pending);
        AgyEffect::Send(make(self.next_id))
    }

    fn next_item(&mut self, prefix: &str) -> String {
        self.items += 1;
        format!("{prefix}{}", self.items)
    }

    /// The names of the tool servers the session is given, for the owner's tests.
    #[cfg(test)]
    pub(super) fn served(&self) -> Vec<String> {
        self.servers
            .iter()
            .filter_map(|s| s["name"].as_str().map(str::to_owned))
            .collect()
    }

    /// Hive's tool servers the session is given (an agent's is its message for its parent).
    pub(super) fn set_servers(&mut self, servers: Vec<Value>) {
        self.servers = servers;
    }

    /// The process is up: initialize it.
    pub(super) fn spawned(&mut self, live: &mut LiveSession, pid: u32) -> Vec<AgyEffect> {
        live.state.process = Process::Live {
            pid,
            since_ms: now_ms(),
        };
        live.changed = true;
        let version = env!("CARGO_PKG_VERSION");
        vec![self.request(Pending::Initialize, |id| Outbound::initialize(id, version))]
    }

    /// A message from the user: sent once the session is open and no prompt runs.
    pub(super) fn prompt(
        &mut self,
        live: &mut LiveSession,
        uuid: &str,
        blocks: Vec<PromptBlock>,
        now: Instant,
    ) -> Vec<AgyEffect> {
        live.last_used = now;
        let text = blocks
            .iter()
            .filter_map(|b| match b {
                PromptBlock::Text(t) => Some(t.as_str()),
                PromptBlock::Image { .. } => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        let images = blocks
            .iter()
            .filter(|b| matches!(b, PromptBlock::Image { .. }))
            .count();
        // What went wrong before was said; the session goes on. A message Hive itself sends is no
        // sign the user read it.
        if !text.starts_with(crate::agent_runs::FROM_HIVE) {
            live.state.notice = None;
        }
        live.state.sent.push(SentPrompt {
            uuid: uuid.to_owned(),
            told: crate::render::hive_line(&text),
            text,
            attachments: u32::try_from(images).unwrap_or(u32::MAX),
            sent_ms: now_ms(),
            joined_turn: false,
        });
        live.changed = true;
        self.queued.push((uuid.to_owned(), blocks));
        self.flush(live)
    }

    /// Sets one of the session's config options (`model`, `thought_level`, `mode`): now if the
    /// session is open, else as it opens.
    pub(super) fn set_option(
        &mut self,
        live: &mut LiveSession,
        config: &str,
        value: &str,
    ) -> Vec<AgyEffect> {
        match config {
            "model" => {
                self.settings.model = Some(value.to_owned());
                live.state.model = Some(value.to_owned());
            }
            "thought_level" => {
                self.settings.thought = Some(value.to_owned());
                live.state.effort = Some(value.to_owned());
            }
            "mode" => {
                self.settings.mode = Some(value.to_owned());
                live.state.mode = Some(value.to_owned());
            }
            _ => {}
        }
        live.changed = true;
        let Some(session) = self.session.clone().filter(|_| self.ready) else {
            return Vec::new();
        };
        let (config, value) = (config.to_owned(), value.to_owned());
        vec![self.request(Pending::SetOption, |id| {
            Outbound::set_option(id, &session, &config, &value)
        })]
    }

    /// The options the session asked for before it was open, sent as it opens.
    fn apply_settings(&mut self) -> Vec<AgyEffect> {
        let Some(session) = self.session.clone() else {
            return Vec::new();
        };
        let wanted = [
            ("model", self.settings.model.clone()),
            ("thought_level", self.settings.thought.clone()),
            ("mode", self.settings.mode.clone()),
        ];
        let mut effects = Vec::new();
        for (config, value) in wanted {
            let Some(value) = value else { continue };
            let current = self
                .options
                .iter()
                .find(|o| o.id == config)
                .and_then(|o| o.current_value.as_deref());
            if current == Some(value.as_str()) {
                continue;
            }
            let session = session.clone();
            effects.push(self.request(Pending::SetOption, |id| {
                Outbound::set_option(id, &session, config, &value)
            }));
        }
        effects
    }

    /// A new session, once the process is initialized and a message waits for it.
    fn open_new(&mut self) -> Vec<AgyEffect> {
        let asked = self.pending.values().any(|p| matches!(p, Pending::Session));
        if !self.initialized || self.ready || asked || self.queued.is_empty() {
            return Vec::new();
        }
        let (cwd, servers) = (self.cwd.clone(), self.servers.clone());
        vec![self.request(Pending::Session, |id| {
            Outbound::session_new(id, &cwd, &servers)
        })]
    }

    /// The next waiting message as a prompt, when it may go. Its row is written as it goes.
    fn flush(&mut self, live: &mut LiveSession) -> Vec<AgyEffect> {
        if self.begin == Begin::New && !self.ready {
            return self.open_new();
        }
        if !self.ready || self.prompting || self.queued.is_empty() {
            return Vec::new();
        }
        let Some(session) = self.session.clone() else {
            return Vec::new();
        };
        let (uuid, blocks) = self.queued.remove(0);
        let text = blocks
            .iter()
            .filter_map(|b| match b {
                PromptBlock::Text(t) => Some(t.as_str()),
                PromptBlock::Image { .. } => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        let images = blocks
            .iter()
            .filter(|b| matches!(b, PromptBlock::Image { .. }))
            .count();
        self.log.push(&Entry::Prompt {
            id: uuid.clone(),
            text,
            images: u32::try_from(images).unwrap_or(u32::MAX),
        });
        self.prompting = true;
        self.reply = None;
        live.state.turn = Turn::Working { since_ms: now_ms() };
        live.changed = true;
        let send = self.request(Pending::Prompt { uuid }, |id| {
            Outbound::prompt(id, &session, &blocks)
        });
        vec![AgyEffect::Grew, send]
    }

    /// Stop: the running prompt is cancelled, and answers `cancelled`.
    pub(super) fn interrupt(
        &mut self,
        live: &mut LiveSession,
        now: Instant,
    ) -> Result<Vec<AgyEffect>, String> {
        let Some(session) = self.session.clone().filter(|_| self.prompting) else {
            return Err("Nothing is running.".into());
        };
        live.last_used = now;
        let mut effects = vec![AgyEffect::Send(Outbound::cancel(&session))];
        effects.extend(self.cancel_asked(live));
        Ok(effects)
    }

    /// Every permission request still waiting, answered `cancelled`, its card gone (review
    /// finding 4): ACP asks this of a client after `session/cancel`, and a turn that has ended
    /// waits on none of them.
    fn cancel_asked(&mut self, live: &mut LiveSession) -> Vec<AgyEffect> {
        let asked: Vec<(String, Asked)> = self.asked.drain().collect();
        if asked.is_empty() {
            return Vec::new();
        }
        live.state
            .cards
            .retain(|c| !asked.iter().any(|(request, _)| *request == c.request_id));
        live.changed = true;
        asked
            .into_iter()
            .map(|(_, a)| AgyEffect::Send(Outbound::permission(a.id, None)))
            .collect()
    }

    /// The user's answer on one of this session's cards.
    pub(super) fn answer(
        &mut self,
        live: &mut LiveSession,
        request_id: &str,
        choice: Choice,
        now: Instant,
    ) -> Result<Vec<AgyEffect>, String> {
        let Some(waiting) = self.asked.get(request_id) else {
            return Err("That card is no longer waiting.".into());
        };
        // Fail closed (re-review RR3, the user's choice of 2026-12-03): with no one-time allow,
        // Allow grants nothing for the session behind the user's back; the card stays up for
        // Always.
        if matches!(choice, Choice::Allow)
            && !waiting.options.iter().any(|o| o.kind == "allow_once")
        {
            // Always only where the card offers it (third round T3).
            let lasting = waiting.options.iter().any(|o| o.kind == "allow_always");
            return Err(if lasting {
                "Antigravity offers no one-time allow for this call: Always allows it for the \
                 rest of the session."
            } else {
                "Antigravity offers no way to allow this call: only Deny answers it."
            }
            .into());
        }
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
        let kind_of = |kind: &str| {
            asked
                .options
                .iter()
                .find(|o| o.kind == kind)
                .map(|o| o.option_id.clone())
        };
        // Deny with no one-time reject takes the lasting one: no option sends `cancelled`, which
        // ends the turn (review finding 6), and refusing for good grants nothing (RR3). Allow
        // with no one-time allow was refused above.
        let (word, option) = match &choice {
            Choice::Allow => ("allowed", kind_of("allow_once")),
            Choice::Always => (
                "always",
                kind_of("allow_always").or_else(|| kind_of("allow_once")),
            ),
            Choice::Deny { .. } | Choice::Answers { .. } => (
                "denied",
                kind_of("reject_once").or_else(|| kind_of("reject_always")),
            ),
        };
        if let Some(card) = card {
            live.state.decisions.push(Decision {
                tool_use_id: card.tool_use_id,
                tool: card.tool,
                choice: word.to_owned(),
                rule: None,
                waited_ms: now.saturating_duration_since(asked.since).as_millis() as u64,
            });
            let over = live.state.decisions.len().saturating_sub(50);
            live.state.decisions.drain(..over);
        }
        Ok(vec![AgyEffect::Send(Outbound::permission(
            asked.id,
            option.as_deref(),
        ))])
    }

    /// One line from the agent.
    pub(super) fn on_message(
        &mut self,
        live: &mut LiveSession,
        message: Message,
        now: Instant,
    ) -> Vec<AgyEffect> {
        match message {
            Message::Response { id, result, error } => {
                let pending = id.as_u64().and_then(|n| self.pending.remove(&n));
                self.answered(live, pending, result, error.map(|e| e.message), now)
            }
            Message::Notification(Notification::Update { update, .. }) => {
                self.updated(live, update)
            }
            Message::Notification(Notification::Other { .. }) => Vec::new(),
            Message::Request { id, request } => self.asked_of(live, id, request, now),
            Message::Unreadable { why, .. } => {
                live.state.notice = Some(format!("A line from Antigravity did not read: {why}"));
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
    ) -> Vec<AgyEffect> {
        match pending {
            Some(Pending::Initialize) => {
                if let Some(why) = error {
                    return vec![AgyEffect::Failed(format!(
                        "Antigravity refused to start: {why}"
                    ))];
                }
                self.initialized = true;
                match self.begin.clone() {
                    Begin::New => self.open_new(),
                    Begin::Fork(from) => {
                        let (cwd, servers) = (self.cwd.clone(), self.servers.clone());
                        vec![self.request(Pending::Session, |id| {
                            Outbound::session_fork(id, &from, &cwd, &servers)
                        })]
                    }
                    Begin::Load(session) => {
                        let (cwd, servers) = (self.cwd.clone(), self.servers.clone());
                        vec![self.request(Pending::Session, |id| {
                            Outbound::session_load(id, &session, &cwd, &servers)
                        })]
                    }
                }
            }
            Some(Pending::Session) => {
                if let Some(why) = error {
                    return vec![AgyEffect::Failed(match self.begin {
                        Begin::New => format!("Antigravity could not start a session: {why}"),
                        Begin::Fork(_) => format!("Antigravity could not fork the session: {why}"),
                        Begin::Load(_) => format!("Antigravity could not load the session: {why}"),
                    })];
                }
                let setup = SessionSetup::read(result.as_ref().unwrap_or(&Value::Null));
                let mut effects = self.settle_text();
                if !setup.config_options.is_empty() {
                    self.options = setup.config_options;
                    self.show_options(live);
                    effects.push(AgyEffect::Options(self.options.clone()));
                }
                let session = match (&self.begin, setup.session_id) {
                    (Begin::New | Begin::Fork(_), Some(id)) => id,
                    (Begin::Load(id), _) => id.clone(),
                    (Begin::New | Begin::Fork(_), None) => {
                        return vec![AgyEffect::Failed(
                            "Antigravity's new session named no id.".into(),
                        )];
                    }
                };
                self.session = Some(session.clone());
                self.ready = true;
                live.changed = true;
                // A load answers once its replay is written: the rows are agy's whole session.
                let loaded = matches!(self.begin, Begin::Load(_));
                effects.push(AgyEffect::Session(session));
                if loaded {
                    effects.push(AgyEffect::Settled);
                }
                effects.extend(self.apply_settings());
                effects.extend(self.flush(live));
                effects
            }
            Some(Pending::Prompt { uuid }) => {
                let mut effects = self.settle_text();
                // A call the turn left open is written as it stands.
                let open: Vec<ToolCall> = self.calls.drain().map(|(_, c)| c).collect();
                for call in open {
                    effects.extend(self.write_call(call));
                }
                self.prompting = false;
                helpers_ended(live, "done");
                effects.extend(self.cancel_asked(live));
                // The turn's reply, which an agent's caller reads (7b.39); failed when agy refused
                // the message.
                live.last_reply = Some((self.reply.clone().unwrap_or_default(), error.is_some()));
                live.state.turn = Turn::Idle;
                live.state.turns += 1;
                match error {
                    Some(why) => {
                        live.state.notice = Some(format!("Antigravity refused the message: {why}"));
                        live.failed_for(&why);
                    }
                    None => {
                        let end = TurnEnd::read(result.as_ref().unwrap_or(&Value::Null));
                        if end.stop_reason.as_deref() == Some("refusal") {
                            live.state.notice = Some("Antigravity refused to answer.".into());
                        }
                    }
                }
                live.keep_sent_until_landed(&uuid, now);
                live.changed = true;
                effects.push(AgyEffect::Grew);
                effects.push(AgyEffect::Settled);
                effects.extend(self.flush(live));
                effects
            }
            Some(Pending::SetOption) => {
                match (result, error) {
                    (_, Some(why)) => {
                        live.state.notice =
                            Some(format!("Antigravity did not take the setting: {why}"));
                        live.changed = true;
                    }
                    (Some(result), None) => {
                        let options = SessionSetup::read(&result).config_options;
                        if !options.is_empty() {
                            self.options = options;
                            self.show_options(live);
                        }
                    }
                    _ => {}
                }
                Vec::new()
            }
            None => Vec::new(),
        }
    }

    /// The model, thinking level and mode agy says the session is on.
    fn show_options(&self, live: &mut LiveSession) {
        let current = |id: &str| {
            self.options
                .iter()
                .find(|o| o.id == id)
                .and_then(|o| o.current_value.clone())
        };
        live.state.model = current("model").or(live.state.model.take());
        live.state.effort = current("thought_level").or(live.state.effort.take());
        live.state.mode = current("mode").or(live.state.mode.take());
        live.changed = true;
    }

    /// Writes the reply or thinking that streamed, and the user's text a load replayed, now that
    /// another kind of update came.
    fn settle_text(&mut self) -> Vec<AgyEffect> {
        let mut grew = false;
        if let Some(text) = self.replayed.take() {
            let id = self.next_item("u");
            self.log.push(&Entry::Prompt {
                id,
                text,
                images: 0,
            });
            grew = true;
        }
        if let Some(s) = self.streaming.take() {
            let entry = if s.thought {
                Entry::Thought {
                    id: s.id,
                    text: s.text,
                }
            } else {
                self.reply = Some(s.text.clone());
                Entry::Reply {
                    id: s.id,
                    text: s.text,
                }
            };
            self.log.push(&entry);
            grew = true;
        }
        if grew {
            vec![AgyEffect::Grew]
        } else {
            Vec::new()
        }
    }

    /// A running call's row: its start, no end and no output.
    fn write_running(&mut self, call: &ToolCall) -> Vec<AgyEffect> {
        self.log.push(&Entry::Tool {
            id: call.id.clone(),
            name: call
                .name
                .clone()
                .or(call.kind.clone())
                .unwrap_or_else(|| "tool".into()),
            title: call.title.clone(),
            tool_kind: call.kind.clone(),
            failed: false,
            input: call.raw_input.clone().unwrap_or(Value::Null),
            output: None,
            started_ms: self.seen.get(&call.id).copied(),
            ended_ms: None,
        });
        vec![AgyEffect::Grew]
    }

    fn write_call(&mut self, call: ToolCall) -> Vec<AgyEffect> {
        // A call of the session open now has its times; one a load replays has none.
        let started_ms = self.seen.remove(&call.id);
        let ended_ms = self.ready.then(now_ms);
        let started_ms = started_ms.or(ended_ms);
        self.log.push(&Entry::Tool {
            id: call.id,
            name: call
                .name
                .or(call.kind.clone())
                .unwrap_or_else(|| "tool".into()),
            title: call.title,
            tool_kind: call.kind,
            failed: call.status.as_deref() == Some("failed"),
            input: call.raw_input.unwrap_or(Value::Null),
            output: call.output.or_else(|| {
                call.raw_output.map(|o| {
                    o.as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| o.to_string())
                })
            }),
            started_ms,
            ended_ms,
        });
        vec![AgyEffect::Grew]
    }

    fn updated(&mut self, live: &mut LiveSession, update: Update) -> Vec<AgyEffect> {
        // The replay of a load the log already holds is passed over until the session opens.
        if self.skip_replay
            && !self.ready
            && matches!(
                update,
                Update::AgentMessage(_)
                    | Update::AgentThought(_)
                    | Update::UserMessage(_)
                    | Update::ToolCall { .. }
            )
        {
            return Vec::new();
        }
        match update {
            Update::AgentMessage(content) => self.stream(live, false, content),
            Update::AgentThought(content) => self.stream(live, true, content),
            Update::UserMessage(content) => {
                let mut effects = Vec::new();
                if self.streaming.is_some() {
                    effects.extend(self.settle_text());
                }
                if let Content::Text(text) = content {
                    self.replayed
                        .get_or_insert_with(String::new)
                        .push_str(&text);
                }
                effects
            }
            Update::ToolCall { call, .. } => {
                let mut effects = self.settle_text();
                let call = *call;
                // A helper a load replays is the past's (7b.39 review finding 3).
                if self.ready {
                    helper_started(live, &call);
                    self.seen.entry(call.id.clone()).or_insert_with(now_ms);
                }
                if call.ended() {
                    self.calls.remove(&call.id);
                    effects.extend(self.write_call(call));
                } else {
                    // A call of the open session is a row as agy first reports it, running, so
                    // the chat and the timeline show it before it ends; its row as it ends takes
                    // its place (7b.45, the user's check of 2026-12-04).
                    if self.ready && !self.calls.contains_key(&call.id) {
                        effects.extend(self.write_running(&call));
                    }
                    self.calls.insert(call.id.clone(), call);
                }
                effects
            }
            Update::ConfigOptions(options) => {
                self.options = options;
                self.show_options(live);
                vec![AgyEffect::Options(self.options.clone())]
            }
            Update::Mode(mode) => {
                live.state.mode = Some(mode);
                live.changed = true;
                Vec::new()
            }
            Update::Title(title) => vec![AgyEffect::Title(title)],
            Update::Usage { .. } | Update::Commands(_) | Update::Other { .. } => Vec::new(),
        }
    }

    /// A piece of a reply, or of the agent's thinking: kept, and streamed as overlay text under
    /// the id its row will have.
    fn stream(
        &mut self,
        live: &mut LiveSession,
        thought: bool,
        content: Content,
    ) -> Vec<AgyEffect> {
        let Content::Text(text) = content else {
            return Vec::new();
        };
        let mut effects = Vec::new();
        if self.replayed.is_some()
            || self
                .streaming
                .as_ref()
                .is_some_and(|s| s.thought != thought)
        {
            effects.extend(self.settle_text());
        }
        if self.streaming.is_none() {
            let id = self.next_item(if thought { "t" } else { "r" });
            self.streaming = Some(Streaming {
                id,
                thought,
                text: String::new(),
            });
        }
        let Some(streaming) = self.streaming.as_mut() else {
            return effects;
        };
        streaming.text.push_str(&text);
        self.seq += 1;
        effects.push(AgyEffect::Text(TextDelta {
            session: live.state.session.clone(),
            message_id: Some(format!("agy:{}", streaming.id)),
            index: 0,
            kind: if thought { "thinking" } else { "text" }.into(),
            tool: None,
            text,
            seq: self.seq,
        }));
        effects
    }

    fn asked_of(
        &mut self,
        live: &mut LiveSession,
        id: Value,
        request: AgentRequest,
        now: Instant,
    ) -> Vec<AgyEffect> {
        let AgentRequest::Permission { call, options, .. } = request else {
            let method = match &request {
                AgentRequest::Other { method, .. } => method.clone(),
                AgentRequest::Permission { .. } => unreachable!(),
            };
            return vec![AgyEffect::Send(Outbound::refuse(id, &method))];
        };
        // Hive's own tools are allowed with no card, as in a Claude or Codex session: each raises
        // its own cards where it must (a site to open, a proposal to accept). So is every request
        // of an agent the user lets run with full access, agy's Auto asking still before what it
        // takes for irreversible.
        if (self.allow_all
            || call.name.as_deref().is_some_and(|name| {
                OWN_TOOLS.iter().any(|server| {
                    name.strip_prefix("mcp_")
                        .and_then(|n| n.strip_prefix(server))
                        .is_some_and(|rest| rest.starts_with('_'))
                })
            }))
            // A one-time allow only: what agy's lasting allow covers (this tool, its server, a
            // whole kind of call) is not known, so with none a card asks (third round T2, the
            // user's fail-closed rule of 2026-12-03).
            && let Some(allow) = options.iter().find(|o| o.kind == "allow_once")
        {
            return vec![AgyEffect::Send(Outbound::permission(
                id,
                Some(&allow.option_id),
            ))];
        }
        self.cards_made += 1;
        let request_id = format!("agy-{}", self.cards_made);
        let input = call
            .raw_input
            .as_ref()
            .map(Value::to_string)
            .unwrap_or_default();
        live.state.cards.push(PermissionCard {
            request_id: request_id.clone(),
            tool_use_id: Some(call.id.clone()),
            tool: call
                .name
                .clone()
                .or(call.kind.clone())
                .unwrap_or_else(|| "tool".into()),
            title: call
                .title
                .clone()
                .map(|t| format!("Antigravity asks to run {t}")),
            description: None,
            input: cut(input),
            rule: options
                .iter()
                .any(|o| o.kind == "allow_always")
                .then(|| super::codex::FOR_THIS_SESSION.to_owned()),
            blocked_path: None,
            since_ms: now_ms(),
            agent_id: None,
            questions: Vec::new(),
        });
        self.asked.insert(
            request_id,
            Asked {
                id,
                options,
                since: now,
            },
        );
        live.last_used = now;
        live.changed = true;
        Vec::new()
    }

    /// The text of each message waiting, oldest first.
    #[cfg(test)]
    pub(super) fn queued_texts(&self) -> Vec<String> {
        self.queued
            .iter()
            .map(|(_, blocks)| {
                blocks
                    .iter()
                    .filter_map(|b| match b {
                        PromptBlock::Text(t) => Some(t.clone()),
                        _ => None,
                    })
                    .collect()
            })
            .collect()
    }

    /// Whether a message waits for the session or for its prompt.
    pub(super) fn waiting(&self) -> bool {
        !self.queued.is_empty()
    }

    /// The process ended: its prompt, cards and waiting messages with it; what streamed is
    /// written as it stood.
    pub(super) fn exited(&mut self, live: &mut LiveSession) -> Vec<AgyEffect> {
        let mut effects = self.settle_text();
        let open: Vec<ToolCall> = self.calls.drain().map(|(_, c)| c).collect();
        for call in open {
            effects.extend(self.write_call(call));
        }
        // Only a session agy answered has rows that are its own: a load cut short holds part of
        // a replay, which as Hive's copy would hide Load conversation (re-review RR1).
        let answered = self.ready;
        self.ready = false;
        self.initialized = false;
        self.prompting = false;
        self.pending.clear();
        self.queued.clear();
        self.asked.clear();
        live.state.cards.clear();
        helpers_ended(live, "stopped");
        if let Some(notice) = &live.state.notice
            && let Some(rest) = notice.strip_prefix("The claude process ended")
        {
            live.state.notice = Some(format!("The agy process ended{rest}"));
        }
        // What it wrote reaches Hive's copy, as a turn's end does (review finding 2); a session
        // agy never answered has no rows of its own and no copy.
        if answered && self.session.is_some() {
            effects.push(AgyEffect::Settled);
        }
        effects
    }
}

/// Hive's own tool servers, whose tools agy names `mcp_<server>_<tool>`.
const OWN_TOOLS: &[&str] = &[
    crate::preview_tools::SERVER,
    crate::project_tools::SERVER,
    crate::agent_tools::SERVER,
];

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

/// agy's own tool for a helper agent (7b.39, task t518, probe a15).
const HELPER_TOOL: &str = "invoke_subagent";

/// A helper agy started (7b.39, task t518, option A): an agent of the session, named by the role
/// the call gives it and holding its task, running from the call. agy reports no id or end of it,
/// so the call's id stands for it, and the turn's end ends it ([`helpers_ended`]).
fn helper_started(live: &mut LiveSession, call: &ToolCall) {
    if call.name.as_deref() != Some(HELPER_TOOL)
        || live.state.jobs.iter().any(|j| j.task_id == call.id)
    {
        return;
    }
    let input = call.raw_input.as_ref();
    let text = |key: &str| input.and_then(|i| i[key].as_str()).map(str::to_owned);
    live.state.jobs.push(super::LiveJob {
        task_id: call.id.clone(),
        tool_use_id: Some(call.id.clone()),
        kind: "agent".into(),
        description: text("Role").or_else(|| text("TypeName")),
        state: "started".into(),
        started_ms: now_ms(),
        ended_ms: None,
        prompt: text("Prompt"),
    });
    live.changed = true;
}

/// The turn ended, or the process: each helper still running ends as `state`.
fn helpers_ended(live: &mut LiveSession, state: &str) {
    for job in live.state.jobs.iter_mut().filter(|j| j.state == "started") {
        job.state = state.to_owned();
        job.ended_ms = Some(now_ms());
        live.changed = true;
    }
}

#[cfg(test)]
mod tests;
