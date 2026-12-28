//! The shell's side of the session engine: what it says reaches the UI as events, a session it
//! says has grown is read from its transcript, and the taskbar shows when a session needs the
//! user (a flash while the window is in the background, and a badge; decided at the 5b open).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use hive_core::engine::{CodexUsage, Engine, EngineConfig, PlanUsage, Update};
use hive_core::notes::ProjectNotes;
use hive_core::render::Change;
use hive_core::state::SessionPage;
use tauri::{AppHandle, Emitter, Manager, UserAttentionType};
use tokio::sync::mpsc;

use crate::hive::{Hive, OVERVIEW_EVENT, lock, program};

/// A session's live state changed.
pub const LIVE_EVENT: &str = "live-state";
/// Text streamed into the reply being written.
pub const TEXT_EVENT: &str = "live-text";
/// A new Codex session's draft became the thread Codex named (7b.29): `{from, to}`.
pub const RENAMED_EVENT: &str = "session-renamed";
/// Rows read from a session's transcript as it grew.
pub const GREW_EVENT: &str = "session-grew";
/// A process Hive runs reported the plan's usage limits (Phase 7b.3).
pub const USAGE_EVENT: &str = "plan-usage";
/// Codex's limits on the ChatGPT plan, as a Codex process reported them (7b.30).
pub const CODEX_USAGE_EVENT: &str = "codex-usage";
/// A Codex session's process listed Codex's models (7b.31): the picker's Codex list.
pub const CODEX_MODELS_EVENT: &str = "codex-models";
/// A session's process said what fills its context, as the UI asked (Phase 7b.3).
pub const CONTEXT_EVENT: &str = "context-usage";
/// A project's notes changed as the user accepted a session's proposal (Phase 7b.7).
pub const NOTES_EVENT: &str = "notes-changed";
/// A session's tool changed a project's task list (7b.33).
pub const TASKS_EVENT: &str = "tasks-changed";
/// A session left the user a message, or changed one (7b.52): the open ones now.
pub const INBOX_EVENT: &str = "inbox-changed";
/// The user accepted a session's change to a CLAUDE.md (item 161): the editor's text, unsaved.
pub const CLAUDE_MD_EVENT: &str = "claude-md-edit";
pub const SKILL_EVENT: &str = "skill-edit";
/// An agent's change or new agent the user accepted on a card, for the agents editor (item 206).
pub const AGENT_EVENT: &str = "agent-edit";
/// The user's Accept & Save wrote a session's change to a file (7b.36), for an editor holding it.
pub const SAVED_EVENT: &str = "instructions-saved";
/// The user asked to close Hive while a turn ran, a card waited, Remote Control was on or a
/// terminal ran a command (`hive::CloseAsked` says which).
pub const CLOSE_EVENT: &str = "close-asked";

/// When Antigravity's usage was last read, in milliseconds since the Unix epoch.
static AGY_USAGE_READ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Antigravity's usage as one read found it (7b.39), for the top bar.
pub const AGY_USAGE_EVENT: &str = "agy-usage";

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Whether a usage read is due ([`hive_core::agy_usage::EVERY`] since the last), taking it.
fn usage_due() -> bool {
    let now = now_ms();
    let last = AGY_USAGE_READ.load(std::sync::atomic::Ordering::SeqCst);
    let every = hive_core::agy_usage::EVERY.as_millis() as u64;
    now.saturating_sub(last) >= every
        && AGY_USAGE_READ
            .compare_exchange(
                last,
                now,
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::SeqCst,
            )
            .is_ok()
}

/// Runs `agy usage --json` (no window, no input), keeps what it reads and tells the UI; a read
/// that fails is said in the log and changes nothing shown.
async fn read_agy_usage(app: AppHandle, hive: Arc<Hive>) {
    let (program, path) = hive.engine().agy_command();
    // Killed past its deadline, in a process tree of its own (7b.39 review finding 5).
    let output = match hive_core::agy_usage::run(&program, path).await {
        Ok(output) => output,
        Err(e) => return eprintln!("hive: agy usage did not run: {e}"),
    };
    let usage = match hive_core::agy_usage::read(&String::from_utf8_lossy(&output.stdout), now_ms())
    {
        Ok(usage) => usage,
        Err(e) => return eprintln!("hive: {e}"),
    };
    let _ = app.emit(AGY_USAGE_EVENT, &usage);
    let saved = hive
        .with_state(move |state| state.set_agy_usage(usage))
        .await;
    if let Ok(Err(e)) | Err(e) = saved {
        eprintln!("hive: {e}");
    }
    give_readings(&hive).await;
}

/// Gives the engine each engine's usage as Hive now holds it, for the user's limits (7b.51).
async fn give_readings(hive: &Arc<Hive>) {
    let given = match hive.with_state(|state| state.usage_readings()).await {
        Ok(readings) => hive.engine().usage_readings(readings).await,
        Err(e) => Err(e),
    };
    if let Err(e) = given {
        eprintln!("hive: the usage limits were not held to the newest reading: {e}");
    }
}

/// When a read of Claude's limits last failed, in milliseconds since the Unix epoch; held through
/// a read, so two sessions asking at once share one.
static PLAN_READ: tokio::sync::Mutex<u64> = tokio::sync::Mutex::const_new(0);

/// Reads Claude's limits again when what Hive keeps is older than
/// [`hive_core::usage_limits::EVERY`] (7b.51), keeps them and tells the top bar. A read that fails
/// is said in the log; what Hive keeps stands, and says its own age.
async fn refresh_plan(app: &AppHandle, hive: &Arc<Hive>) {
    use hive_core::usage_limits::{AGAIN, EVERY, read, run};
    let mut failed = PLAN_READ.lock().await;
    let kept = hive
        .with_state(|state| state.settings().plan_usage.as_ref().map(|u| u.seen_ms))
        .await;
    let now = now_ms();
    let within = |at: u64, span: std::time::Duration| {
        now.saturating_sub(at) < u64::try_from(span.as_millis()).unwrap_or(u64::MAX)
    };
    if matches!(kept, Ok(Some(at)) if within(at, EVERY)) || within(*failed, AGAIN) {
        return;
    }
    let usage = match run(&crate::hive::program(), &[]).await {
        Ok(output) => read(&String::from_utf8_lossy(&output.stdout), now_ms()),
        Err(e) => Err(format!("claude's /usage did not run: {e}")),
    };
    match usage {
        Ok(usage) => keep_plan(app, hive, usage).await,
        Err(e) => {
            *failed = now_ms();
            eprintln!("hive: {e}");
        }
    }
}

/// Answers a session's `usage_limits` call (7b.51).
async fn tell_limits(
    app: AppHandle,
    hive: Arc<Hive>,
    session: String,
    request_id: String,
    of: hive_core::usage_limits::LimitsOf,
) {
    if of == hive_core::usage_limits::LimitsOf::Claude {
        refresh_plan(&app, &hive).await;
    }
    let text = hive
        .with_state(move |state| {
            hive_core::usage_limits::text(of, &state.usage_readings(), now_ms())
        })
        .await
        .unwrap_or_else(|e| format!("Hive could not read the limits it keeps: {e}"));
    if let Err(e) = hive.engine().limits_told(&session, &request_id, text).await {
        eprintln!("hive: {e}");
    }
}

/// How many of the engine's [`Update::AgyLog`]s have been saved, or failed to save: a quitting Hive
/// waits until it reaches [`hive_core::engine::Engine::agy_settled`] (7b.39, task t514).
pub static AGY_SAVED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Antigravity's model, thinking and mode lists as a session read them (7b.38), for the pickers.
pub const AGY_CHOICES_EVENT: &str = "agy-choices";

/// The engine for Hive's own processes, and the task that forwards what it says.
/// `logs` are the Antigravity sessions' logs, which the window state opens their rows from;
/// `bridge` is how those sessions reach Hive's tools (7b.38).
pub fn start(
    logs: hive_core::agy::Logs,
    bridge: Option<hive_core::engine::Bridge>,
) -> (Engine, mpsc::UnboundedReceiver<Update>) {
    let mut config = EngineConfig::new(program());
    config.agy_logs = logs;
    config.bridge = bridge;
    config.customize = crate::bench::replays();
    // Each process gets the preview pane's tools (Phase 7b.6), which `preview::run` carries out.
    config.host_tools = true;
    config.guess_live = true;
    // The picker's Codex list from Codex's own cache, refreshed by each Codex session (7b.31).
    config.codex_models_cache = hive_core::codex_paths::CodexRoot::for_current_user()
        .map(|root| hive_core::codex_paths::models_cache(&root));
    config.codex_refresh = true;
    // The engine's owner task runs on Tauri's runtime.
    tauri::async_runtime::block_on(async move { Engine::start(config) })
}

/// The `claude-md-edit` event.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeMdEdit {
    project: String,
    file: hive_core::claude_md::ClaudeMdKind,
    text: String,
}

/// The `skill-edit` event.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SkillEdit {
    project: String,
    file: hive_core::skills::SkillFile,
    text: String,
}

/// The `agent-edit` event.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AgentEdit {
    project: String,
    file: hive_core::agents::AgentFile,
    text: String,
}

/// The `instructions-saved` event.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    project: String,
    saved: hive_core::engine::SavedFile,
}

/// The `session-renamed` event.
#[derive(Clone, serde::Serialize)]
struct Renamed {
    from: String,
    to: String,
}

/// The `notes-changed` event: a project's notes as they now read.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct NotesChanged {
    project: String,
    notes: ProjectNotes,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct TasksChanged {
    project: String,
    list: hive_core::tasks::TaskList,
}

/// The `session-grew` event.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Grew {
    session: String,
    changes: Vec<Change>,
    /// The session's last page, when this read opened it (its transcript had just appeared).
    opened: Option<SessionPage>,
    /// Why the transcript could not be read.
    error: Option<String>,
}

/// Which sessions' growth is being read, and whether another read was asked for during it: one
/// read at a time for each session, so two cannot answer out of order, and none is lost
/// (the engine's hints and the UI's poll both ask, 5b's closing re-review).
#[derive(Default)]
pub struct Follows {
    reading: Mutex<HashMap<String, bool>>,
}

impl Follows {
    /// Whether the caller is to read `session` now; if not, the read under way goes round again.
    fn begin(&self, session: &str) -> bool {
        let mut reading = lock(&self.reading);
        match reading.get_mut(session) {
            Some(again) => {
                *again = true;
                false
            }
            None => {
                reading.insert(session.to_owned(), false);
                true
            }
        }
    }

    /// Whether the caller is to read `session` once more, asked for since it began; if not, it has
    /// let go of the session.
    fn finish(&self, session: &str) -> bool {
        let mut reading = lock(&self.reading);
        if reading.get(session) == Some(&true) {
            reading.insert(session.to_owned(), false);
            true
        } else {
            reading.remove(session);
            false
        }
    }
}

/// A report of usage limits to keep: Claude's plan's, or Codex's (7b.30).
enum Kept {
    Plan(PlanUsage),
    Codex(CodexUsage),
}

/// Keeps the plan's usage for the next run's top bar, each in the order it came (7b.3 review RV7).
/// Claude's plan's is shown as kept: core merges a report with the last Fable window, and the top
/// bar shows that one result (7b.32 review finding 6), saved or not (re-review RR1).
async fn keep_usage(app: AppHandle, hive: Arc<Hive>, mut usages: mpsc::UnboundedReceiver<Kept>) {
    while let Some(usage) = usages.recv().await {
        match usage {
            Kept::Plan(usage) => keep_plan(&app, &hive, usage).await,
            Kept::Codex(usage) => {
                if let Ok(Err(e)) | Err(e) = hive
                    .with_state(move |state| state.set_codex_usage(usage))
                    .await
                {
                    eprintln!("hive: {e}");
                }
                give_readings(&hive).await;
            }
        }
    }
}

/// Keeps one report of Claude's plan's usage and shows it as kept.
async fn keep_plan(app: &AppHandle, hive: &Arc<Hive>, usage: PlanUsage) {
    let reported = usage.clone();
    let shown = match hive
        .with_state(move |state| state.set_plan_usage(usage))
        .await
    {
        Ok((kept, saved)) => {
            if let Err(e) = saved {
                eprintln!("hive: {e}");
            }
            kept
        }
        // No state to merge with (the startup scan failed): the report as it came.
        Err(e) => {
            eprintln!("hive: {e}");
            reported
        }
    };
    let _ = app.emit(USAGE_EVENT, &shown);
    give_readings(hive).await;
}

/// Forwards the engine's updates until the engine stops. A read or a save here would hold up what
/// is said after it, a turn's streamed text and its cards among them (5b review R6), so each runs
/// on its own.
pub async fn forward(
    app: AppHandle,
    hive: Arc<Hive>,
    mut updates: mpsc::UnboundedReceiver<Update>,
) {
    let (keep, usages) = mpsc::unbounded_channel();
    tauri::async_runtime::spawn(keep_usage(app.clone(), hive.clone(), usages));
    while let Some(update) = updates.recv().await {
        match update {
            Update::State(state) => {
                let _ = app.emit(LIVE_EVENT, &*state);
                let now = hive.engine().needing_you();
                attention(&app, |held| held.waiting = now);
            }
            Update::Text(delta) => {
                let _ = app.emit(TEXT_EVENT, delta);
            }
            Update::Renamed { from, to } => {
                let _ = app.emit(RENAMED_EVENT, Renamed { from, to });
            }
            Update::AgentStarted { agent, parent } => {
                // Saved off the forward: the session tabs leave the agent out (7b.32).
                let hive = hive.clone();
                tauri::async_runtime::spawn(async move {
                    let saved = hive
                        .with_state(move |state| state.remember_agent(&agent, &parent))
                        .await;
                    if let Ok(Err(e)) | Err(e) = saved {
                        eprintln!("hive: {e}");
                    }
                });
            }
            Update::BridgeReply { conn, message } => crate::bridge::reply(conn, message),
            Update::AgyLog { session } => {
                // Saved off the forward, so the session opens to its rows after a restart; counted
                // once done, saved or not, for a quitting Hive to wait on (task t514).
                let saving = hive.clone();
                tauri::async_runtime::spawn(async move {
                    let saved = saving
                        .with_state(move |state| state.save_agy_log(&session))
                        .await;
                    if let Ok(Err(e)) | Err(e) = saved {
                        eprintln!("hive: {e}");
                    }
                    AGY_SAVED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                });
                // After a session's rows settle, Antigravity's usage, at most every 5 minutes
                // (7b.39, the spec's amendment of 2026-12-03); never from a view.
                if usage_due() {
                    tauri::async_runtime::spawn(read_agy_usage(app.clone(), hive.clone()));
                }
            }
            Update::AgyChoices(choices) => {
                let _ = app.emit(AGY_CHOICES_EVENT, &choices);
                // The newest models for the models an agent can run on (7b.39).
                hive.engine().set_agy_models(choices.models.clone());
                // Kept off the forward, for the pickers across restarts (7b.38).
                let hive = hive.clone();
                tauri::async_runtime::spawn(async move {
                    let saved = hive
                        .with_state(move |state| state.set_agy_choices(choices))
                        .await;
                    if let Ok(Err(e)) | Err(e) = saved {
                        eprintln!("hive: {e}");
                    }
                });
            }
            Update::AgySession {
                session,
                cwd,
                title,
            } => {
                // Recorded off the forward, so the project lists it across restarts (7b.38); the
                // Hive view follows, the UI finding the session's folder there once its draft goes.
                let (app, hive) = (app.clone(), hive.clone());
                tauri::async_runtime::spawn(async move {
                    let at = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_millis() as u64);
                    let saved = hive
                        .with_state(move |state| {
                            state.record_agy(&session, &cwd, title.as_deref(), at)
                        })
                        .await;
                    match saved {
                        Ok(Ok(Some(overview))) => {
                            let _ = app.emit(OVERVIEW_EVENT, overview);
                        }
                        Ok(Ok(None)) => {}
                        Ok(Err(e)) | Err(e) => eprintln!("hive: {e}"),
                    }
                });
            }
            Update::AutoCompacted {
                session,
                row,
                minutes,
            } => {
                // Saved off the forward, so the row keeps its tag after a restart (7b.47, t721).
                let hive = hive.clone();
                tauri::async_runtime::spawn(async move {
                    let saved = hive
                        .with_state(move |state| {
                            state.remember_auto_compaction(&session, &row, minutes)
                        })
                        .await;
                    if let Ok(Err(e)) | Err(e) = saved {
                        eprintln!("hive: {e}");
                    }
                });
            }
            Update::LocalSession { session, server } => {
                // An agent on a local server (item 264) is recorded to it, as a session started
                // from the picker is, so it resumes there; saved off the forward.
                let hive = hive.clone();
                tauri::async_runtime::spawn(async move {
                    let saved = hive
                        .with_state(move |state| state.remember_local_session(&session, &server))
                        .await;
                    if let Ok(Err(e)) | Err(e) = saved {
                        eprintln!("hive: {e}");
                    }
                });
            }
            Update::Grew { session } => {
                let (app, hive) = (app.clone(), hive.clone());
                tauri::async_runtime::spawn(async move { follow(&app, &hive, session).await });
            }
            Update::Context(breakdown) => {
                let _ = app.emit(CONTEXT_EVENT, &*breakdown);
            }
            Update::Notes { project, notes } => {
                let _ = app.emit(NOTES_EVENT, NotesChanged { project, notes });
            }
            Update::Inbox(open) => {
                count_inbox(&app, &open);
                let _ = app.emit(INBOX_EVENT, open);
            }
            Update::Tasks { project, list } => {
                let _ = app.emit(TASKS_EVENT, TasksChanged { project, list });
            }
            Update::ClaudeMdEdit {
                project,
                file,
                text,
            } => {
                let _ = app.emit(
                    CLAUDE_MD_EVENT,
                    ClaudeMdEdit {
                        project,
                        file,
                        text,
                    },
                );
            }
            Update::SkillEdit {
                project,
                file,
                text,
            } => {
                let _ = app.emit(
                    SKILL_EVENT,
                    SkillEdit {
                        project,
                        file,
                        text,
                    },
                );
            }
            Update::AgentEdit {
                project,
                file,
                text,
            } => {
                let _ = app.emit(
                    AGENT_EVENT,
                    AgentEdit {
                        project,
                        file,
                        text,
                    },
                );
            }
            Update::InstructionsSaved { project, file } => {
                let _ = app.emit(
                    SAVED_EVENT,
                    Saved {
                        project,
                        saved: file,
                    },
                );
            }
            // Claude's limits may take a read of some seconds first: it runs on its own.
            Update::LimitsAsked {
                session,
                request_id,
                of,
            } => {
                let (app, hive) = (app.clone(), hive.clone());
                tauri::async_runtime::spawn(tell_limits(app, hive, session, request_id, of));
            }
            // A session works under one of the user's limits: its engine's usage is read again.
            Update::LimitsDue(of) => {
                use hive_core::usage_limits::LimitsOf;
                let (app, hive) = (app.clone(), hive.clone());
                match of {
                    LimitsOf::Claude => {
                        tauri::async_runtime::spawn(async move { refresh_plan(&app, &hive).await });
                    }
                    LimitsOf::Antigravity if usage_due() => {
                        tauri::async_runtime::spawn(read_agy_usage(app, hive));
                    }
                    LimitsOf::Antigravity | LimitsOf::Codex => {}
                }
            }
            // A call can wait on a page's load for 30 s: it runs on its own.
            Update::Preview(call) => {
                tauri::async_runtime::spawn(crate::preview::run(app.clone(), hive.clone(), *call));
            }
            // Shown once kept, as core merged it (7b.32 review finding 6).
            Update::Usage(usage) => {
                let _ = keep.send(Kept::Plan(usage));
            }
            Update::AgentFolder { folder, project } => {
                // Saved off the forward; the Hive view follows when it changed (7b.30).
                let (app, hive) = (app.clone(), hive.clone());
                tauri::async_runtime::spawn(async move {
                    match hive
                        .with_state(move |state| state.agent_folder(&folder, &project))
                        .await
                    {
                        Ok(Ok(Some(overview))) => {
                            let _ = app.emit(OVERVIEW_EVENT, overview);
                        }
                        Ok(Ok(None)) => {}
                        Ok(Err(e)) | Err(e) => eprintln!("hive: {e}"),
                    }
                });
            }
            Update::CodexUsage(usage) => {
                let _ = app.emit(CODEX_USAGE_EVENT, &usage);
                let _ = keep.send(Kept::Codex(usage));
            }
            Update::CodexModels(models) => {
                let _ = app.emit(CODEX_MODELS_EVENT, &models);
            }
        }
    }
}

/// Reads what the session's transcript gained and sends it to the UI: on the engine's hint for
/// Hive's own sessions, and on the UI's asking for a session live in another window, whose view
/// follows its file (`follow_session`). One read at a time for each session: asked during one,
/// this says nothing and that read goes round again.
pub async fn follow(app: &AppHandle, hive: &Arc<Hive>, session: String) {
    if !hive.follows().begin(&session) {
        return;
    }
    loop {
        read_growth(app, hive, session.clone()).await;
        if !hive.follows().finish(&session) {
            return;
        }
    }
}

async fn read_growth(app: &AppHandle, hive: &Arc<Hive>, session: String) {
    let id = session.clone();
    let grown = match hive.with_window(move |window| window.follow(&id)).await {
        Ok(Ok(grown)) => grown,
        Ok(Err(error)) | Err(error) => {
            let _ = app.emit(
                GREW_EVENT,
                Grew {
                    session,
                    changes: Vec::new(),
                    opened: None,
                    error: Some(error),
                },
            );
            return;
        }
    };
    // A message the CLI took into its running turn owes no turn of its own (7b.30).
    let joined = grown.joined();
    if !joined.is_empty()
        && let Err(e) = hive.engine().joined(&session, joined).await
    {
        eprintln!("hive: {e}");
    }
    if let Some(overview) = grown.overview {
        let _ = app.emit(OVERVIEW_EVENT, overview);
    }
    if grown.changes.is_empty() && grown.opened.is_none() {
        return;
    }
    let _ = app.emit(
        GREW_EVENT,
        Grew {
            session,
            changes: grown.changes,
            opened: grown.opened,
            error: None,
        },
    );
}

/// What the taskbar button asks the user for.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Asking {
    /// The sessions waiting on the user.
    waiting: u32,
    /// The messages sessions left that the user has not read (7b.52).
    unread: u32,
    /// The user turned the messages off, so theirs are kept and not asked for.
    messages_off: bool,
}

impl Asking {
    fn total(self) -> u32 {
        self.waiting + self.messages()
    }

    fn messages(self) -> u32 {
        if self.messages_off { 0 } else { self.unread }
    }

    /// The badge's words, for a screen reader.
    fn words(self) -> String {
        let sessions = match self.waiting {
            0 => None,
            1 => Some("1 session needs you".to_owned()),
            n => Some(format!("{n} sessions need you")),
        };
        let messages = match self.messages() {
            0 => None,
            1 => Some("1 unread message".to_owned()),
            n => Some(format!("{n} unread messages")),
        };
        [sessions, messages]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ")
    }
}

static ASKING: Mutex<Asking> = Mutex::new(Asking {
    waiting: 0,
    unread: 0,
    messages_off: false,
});

/// Counts the unread of the messages now open, for the taskbar (7b.52).
pub fn count_inbox(app: &AppHandle, open: &[hive_core::inbox::InboxMessage]) {
    let unread = open.iter().filter(|m| !m.read).count() as u32;
    attention(app, |held| held.unread = unread);
}

/// Counts the messages on the taskbar only while the user has them on (7b.52).
pub fn messages_on(app: &AppHandle, on: bool) {
    attention(app, |held| held.messages_off = !on);
}

/// Flashes the taskbar button when there is more for the user than there was and the window is in
/// the background, and keeps the badge on the button while there is anything.
fn attention(app: &AppHandle, change: impl FnOnce(&mut Asking)) {
    let (before, now) = {
        let mut held = lock(&ASKING);
        let before = *held;
        change(&mut held);
        (before, *held)
    };
    if now == before {
        return;
    }
    let Some(window) = app.get_window("main") else {
        return;
    };
    if now.total() > before.total() && !window.is_focused().unwrap_or(false) {
        let _ = window.request_user_attention(Some(UserAttentionType::Informational));
    }
    if now.total() == 0 {
        let _ = window.request_user_attention(None);
    }
    tauri::async_runtime::spawn_blocking(move || {
        // As it is by now, so of two changes at once the later is what stays.
        let now = *lock(&ASKING);
        // The badge is a convenience; a taskbar that refuses it changes nothing else.
        if let Err(e) = hive_platform::set_badge(&window, now.total(), &now.words()) {
            eprintln!("hive: the taskbar badge was not set: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{Asking, Follows};

    #[test]
    fn the_badge_counts_and_names_sessions_and_messages() {
        let say = |waiting, unread| {
            let asking = Asking {
                waiting,
                unread,
                messages_off: false,
            };
            (asking.total(), asking.words())
        };
        assert_eq!(say(0, 0), (0, String::new()));
        assert_eq!(say(1, 0), (1, "1 session needs you".into()));
        assert_eq!(
            say(2, 1),
            (3, "2 sessions need you, 1 unread message".into())
        );
        assert_eq!(say(0, 3), (3, "3 unread messages".into()));
        // Messages turned off are neither counted nor named (phase close finding 5).
        let off = Asking {
            waiting: 1,
            unread: 2,
            messages_off: true,
        };
        assert_eq!(
            (off.total(), off.words()),
            (1, "1 session needs you".into())
        );
    }

    #[test]
    fn one_read_at_a_time_for_a_session_and_others_are_free() {
        let follows = Follows::default();
        assert!(follows.begin("a"));
        assert!(!follows.begin("a"), "a read of it is under way");
        assert!(follows.begin("b"), "another session's is not held up");
    }

    #[test]
    fn a_read_asked_for_during_one_is_read_after_it_once() {
        let follows = Follows::default();
        assert!(follows.begin("a"));
        assert!(!follows.begin("a"));
        assert!(!follows.begin("a"), "two asks come to one more read");
        assert!(follows.finish("a"), "once more");
        assert!(!follows.finish("a"), "and no more");
    }

    #[test]
    fn a_read_asked_for_during_the_read_after_goes_round_again() {
        let follows = Follows::default();
        assert!(follows.begin("a"));
        assert!(!follows.begin("a"));
        assert!(follows.finish("a"));
        assert!(!follows.begin("a"));
        assert!(follows.finish("a"));
        assert!(!follows.finish("a"));
    }

    #[test]
    fn a_read_finished_lets_go_of_the_session() {
        let follows = Follows::default();
        assert!(follows.begin("a"));
        assert!(!follows.finish("a"));
        assert!(follows.begin("a"), "the next read is free to begin");
    }
}
