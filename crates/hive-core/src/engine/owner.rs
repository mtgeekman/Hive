//! The owner task: the process driver, every child, the check before a resume, and the timers
//! (Hive's request timeouts, transcript follow-ups, the warm pool).

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hive_protocol::{Child, ChildEvent, ChildEventKind, ChildId, Driver, Outbound};
use tokio::sync::{mpsc, oneshot};
use tokio::time::MissedTickBehavior;

use super::pool::{self, Slot};
use super::session::{Effect, LiveSession, now_ms};
use super::{
    Call, Command, ContextBreakdown, EngineConfig, PlanUsage, PreviewCall, Process, Proposed,
    Refusal, Shared, SiteAnswer, Start, Target, Update, spawn_options,
};
use crate::live::{self, Live, Whereabouts};
use crate::notes;
use crate::project_tools;

const TICK: Duration = Duration::from_millis(100);

/// How often the warm pool's policy runs (and after every start).
const POOL_EVERY: Duration = Duration::from_secs(5);
/// How long a process Hive ends has to exit before it is killed.
pub(super) const STOP_GRACE: Duration = Duration::from_secs(5);

struct Entry {
    live: LiveSession,
    child: Option<Child>,
    target: Target,
    /// Lines for the process that were ready before it was.
    held: Vec<Outbound>,
}

enum Internal {
    /// The listing taken before resuming `session`.
    Checked { session: String, live: Live },
}

struct Owner {
    config: EngineConfig,
    driver: Driver,
    entries: HashMap<String, Entry>,
    /// Which session each running child belongs to.
    children: HashMap<ChildId, String>,
    /// Children Hive is ending, kept until they exit.
    retiring: HashMap<ChildId, Child>,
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
    /// Whether the CLI's sessions run on the claude.ai login (Phase 7b.17, item 164).
    subscription: bool,
    /// The notes store the window state holds, once the shell gives it (Phase 7b.7): a process
    /// started with a project is served the project's tools on it.
    notes: Option<notes::Shared>,
    editors: Option<crate::claude_md::Editors>,
}

pub(super) async fn run(
    config: EngineConfig,
    mut calls: mpsc::UnboundedReceiver<Call>,
    updates: mpsc::UnboundedSender<Update>,
    shared: Arc<Shared>,
) {
    let (driver, mut events) = Driver::new();
    let (internal, mut checks) = mpsc::unbounded_channel();
    let mut owner = Owner {
        config,
        driver,
        entries: HashMap::new(),
        children: HashMap::new(),
        retiring: HashMap::new(),
        withdrawals: HashMap::new(),
        updates,
        shared,
        internal,
        revision: 0,
        last_pool: Instant::now(),
        open_sites: BTreeSet::new(),
        artifacts: false,
        subscription: false,
        notes: None,
        editors: None,
    };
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
    fn command(&mut self, command: Command) -> Result<(), String> {
        let now = Instant::now();
        match command {
            Command::Warm(target) => self.ensure(target, now),
            Command::Send(target, message) => {
                let session = target.session.clone();
                self.ensure(target, now)?;
                let entry = self.entry(&session)?;
                let effects = entry.live.prompt(message.input(), now);
                self.apply(&session, effects);
                Ok(())
            }
            Command::Answer {
                session,
                request_id,
                choice,
            } => {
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
                    .running(&session)?
                    .preview_done(&request_id, &outcome)?;
                self.apply(&session, effects);
                Ok(())
            }
            Command::AnswerSite {
                session,
                request_id,
                answer,
            } => {
                let effects = self.running(&session)?.answer_site(&request_id, answer)?;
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
            Command::Artifacts(on) => {
                self.artifacts = on;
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
            Command::ServeEditors(editors) => {
                self.editors = Some(editors);
                Ok(())
            }
            Command::AnswerProposal {
                session,
                request_id,
                accept,
            } => {
                let store = self.notes.clone().ok_or("Hive serves no project notes.")?;
                let (id, card) = self.running(&session)?.take_proposal(&request_id)?;
                if matches!(card.change, Proposed::ClaudeMd { .. }) {
                    let settled = self.running(&session)?.settle_claude_md(&card, accept);
                    let answer = LiveSession::project_answer(&request_id, &id, &settled.outcome);
                    self.apply(&session, vec![answer]);
                    if let Some((file, text)) = settled.edit {
                        let project = card.project;
                        let _ = self.updates.send(Update::ClaudeMdEdit {
                            project,
                            file,
                            text,
                        });
                    }
                    return settled.problem.map_or(Ok(()), Err);
                }
                if matches!(card.change, Proposed::Agent { .. }) {
                    let settled = self.running(&session)?.settle_agent(&card, accept);
                    let answer = LiveSession::project_answer(&request_id, &id, &settled.outcome);
                    self.apply(&session, vec![answer]);
                    if let Some((file, text)) = settled.edit {
                        let project = card.project;
                        let _ = self.updates.send(Update::AgentEdit {
                            project,
                            file,
                            text,
                        });
                    }
                    return settled.problem.map_or(Ok(()), Err);
                }
                if matches!(card.change, Proposed::Skill { .. }) {
                    let settled = self.running(&session)?.settle_skill(&card, accept);
                    let answer = LiveSession::project_answer(&request_id, &id, &settled.outcome);
                    self.apply(&session, vec![answer]);
                    if let Some((file, text)) = settled.edit {
                        let project = card.project;
                        let _ = self.updates.send(Update::SkillEdit {
                            project,
                            file,
                            text,
                        });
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
                let effects = self.running(&session)?.interrupt(now)?;
                self.apply(&session, effects);
                Ok(())
            }
            Command::SetModel(session, model) => {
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

    /// The live state of a session whose process runs.
    fn running(&mut self, session: &str) -> Result<&mut LiveSession, String> {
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
    fn ensure(&mut self, target: Target, now: Instant) -> Result<(), String> {
        let session = target.session.clone();
        let open = self.open_sites.contains(&session);
        let entry = self.entries.entry(session.clone()).or_insert_with(|| {
            let mut live = LiveSession::new(&session, now);
            live.set_any_host(open);
            Entry {
                live,
                child: None,
                target: target.clone(),
                held: Vec::new(),
            }
        });
        entry.live.last_used = now;
        let running = entry.child.is_some() || entry.live.state.process == Process::Starting;
        // A server picked after the process started (the composer's focus warms it first) is a
        // different process: before any turn it starts again on the new target; after one, the
        // session's server is its own (7b.26 review findings 1 and 4).
        if running && entry.target.local != target.local {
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
        let Internal::Checked { session, live } = message;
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
    }

    fn spawn(&mut self, session: &str, now: Instant) -> Result<(), String> {
        let entry = self.entries.get_mut(session).expect("ensured");
        let options = spawn_options(
            &self.config,
            &entry.target,
            self.subscription,
            self.artifacts,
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
        // The project's tools are served on the project's notes, once the store is here.
        entry.live.notes_at = entry.target.project.clone().zip(self.notes.clone());
        entry.live.own_files = Some(crate::preview_tools::files_host(std::path::Path::new(
            &entry.target.cwd,
        )));
        entry.live.claude_md_at = self.editors.clone().map(|e| (entry.target.cwd.clone(), e));
        let mut effects = entry.live.spawned(pid, self.config.host_tools, now);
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

    fn apply(&mut self, session: &str, effects: Vec<Effect>) {
        let Some(entry) = self.entries.get_mut(session) else {
            return;
        };
        // The CLI's word on a withdrawal, told once the state it changed is published, so the
        // caller reads the message gone (as every call's state is published before its answer).
        let mut answers = Vec::new();
        for effect in effects {
            match effect {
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
    }

    fn child_event(&mut self, event: ChildEvent) {
        let now = Instant::now();
        if let ChildEventKind::Exited(_) = &event.kind
            && let Some(child) = self.retiring.remove(&event.child)
        {
            self.children.remove(&event.child);
            self.shared.pids.lock().remove(&child.pid());
            return;
        }
        let Some(session) = self.children.get(&event.child).cloned() else {
            return;
        };
        let Some(entry) = self.entries.get_mut(&session) else {
            return;
        };
        match event.kind {
            ChildEventKind::Event(line) => {
                let effects = entry.live.on_event(line, now);
                self.apply(&session, effects);
            }
            ChildEventKind::Exited(exit) => {
                self.children.remove(&event.child);
                if let Some(child) = entry.child.take() {
                    self.shared.pids.lock().remove(&child.pid());
                }
                entry.live.exited(Some(&exit), now);
                // A withdrawal still waiting has no word coming: its caller hears so.
                self.withdrawals.retain(|(s, _), _| *s != session);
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
    }

    /// Ends the session's process, or calls off a start still being checked.
    fn stop(&mut self, session: &str, now: Instant) {
        // A withdrawal still waiting has no word coming: its caller hears so.
        self.withdrawals.retain(|(s, _), _| s != session);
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
    }

    fn tick(&mut self) {
        let now = Instant::now();
        for (session, entry) in &mut self.entries {
            entry.live.tick(now, self.config.request_timeout);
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
        if now.saturating_duration_since(self.last_pool) >= POOL_EVERY {
            self.pool(now);
        }
    }

    fn pool(&mut self, now: Instant) {
        self.last_pool = now;
        let slots: Vec<Slot> = self
            .entries
            .iter()
            .filter(|(_, e)| e.child.is_some())
            .map(|(_, e)| e.live.slot())
            .collect();
        for session in pool::to_stop(&slots, &self.config.pool, now) {
            self.stop(&session, now);
        }
    }

    /// Sends every changed state to the shell and the handle.
    fn publish(&mut self) {
        for entry in self.entries.values_mut() {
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
