//! The shell's hold on core's window state: the startup scan, run while the webview loads; the
//! CLI check for the banners; and the live tick, which polls `claude agents --json` and
//! rescans the session files every few seconds while the window is focused, and at once when
//! it regains focus (decided at the Phase 4 open). What changes reaches the UI as events.

use std::collections::HashSet;
use std::ffi::OsString;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use hive_core::cache::Shared;
use hive_core::claude_paths::ClaudeRoot;
use hive_core::live::{LiveWatch, POLL_EVERY};
use hive_core::overview::{CliStatus, LoginState, check_cli, check_login};
use hive_core::state::State;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{Notify, mpsc};

/// Events the UI listens for.
pub const OVERVIEW_EVENT: &str = "overview";
pub const CLI_STATUS_EVENT: &str = "cli-status";
pub const HISTORY_EVENT: &str = "session-history";

pub struct Hive {
    /// Set once the startup scan finishes.
    state: OnceLock<Mutex<State>>,
    ready: Notify,
    cli: Mutex<CliStatus>,
    /// Window focus, for the tick.
    focus: mpsc::UnboundedSender<bool>,
    /// Sessions whose history is being read.
    reading: Mutex<HashSet<String>>,
}

/// A panic while a lock was held leaves what it guards as it was; keep using it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The `claude` Hive runs: `HIVE_CLAUDE` when set (fake-claude, in development), else `claude`
/// on PATH.
fn program() -> OsString {
    std::env::var_os("HIVE_CLAUDE").unwrap_or_else(|| "claude".into())
}

impl Hive {
    /// Core's state, once the startup scan has finished.
    pub async fn state(&self) -> &Mutex<State> {
        loop {
            let notified = self.ready.notified();
            if let Some(state) = self.state.get() {
                return state;
            }
            notified.await;
        }
    }

    pub fn cli_status(&self) -> CliStatus {
        lock(&self.cli).clone()
    }

    /// Runs `f` on core's state off the async threads, once the state is ready.
    pub async fn with_state<T: Send + 'static>(
        self: &Arc<Self>,
        f: impl FnOnce(&mut State) -> T + Send + 'static,
    ) -> Result<T, String> {
        self.state().await;
        let hive = self.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let state = hive.state.get().expect("awaited above");
            f(&mut lock(state))
        })
        .await
        .map_err(|e| format!("Hive's state task failed: {e}"))
    }

    /// Starts reading a session's history behind its tail, unless that is already under way,
    /// and tells the UI when it is done.
    pub fn read_history(self: &Arc<Self>, app: &AppHandle, session: String, shared: Shared) {
        if !lock(&self.reading).insert(session.clone()) {
            return;
        }
        let (hive, app) = (self.clone(), app.clone());
        tauri::async_runtime::spawn(async move {
            let read = tauri::async_runtime::spawn_blocking(move || {
                hive_core::state::read_history(&shared)
            })
            .await;
            lock(&hive.reading).remove(&session);
            let event = match read {
                Ok(Ok(())) => History {
                    session,
                    error: None,
                },
                Ok(Err(e)) => History::failed(&session, e.to_string()),
                Err(e) => History::failed(&session, e.to_string()),
            };
            let _ = app.emit(HISTORY_EVENT, event);
        });
    }
}

/// The `session-history` event: a session's whole file has been read, or reading it failed.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct History {
    session: String,
    error: Option<String>,
}

impl History {
    fn failed(session: &str, why: String) -> Self {
        Self {
            session: session.to_owned(),
            error: Some(why),
        }
    }
}

/// Starts the scan, the CLI check and the tick; called once from Tauri's setup.
pub fn start(app: &AppHandle) -> Result<(), String> {
    let layout_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("cannot find Hive's settings folder: {e}"))?;
    let root = ClaudeRoot::for_current_user()
        .ok_or("cannot find the user's home folder, so not the Claude data either")?;
    let (focus, focus_changes) = mpsc::unbounded_channel();
    let hive = Arc::new(Hive {
        state: OnceLock::new(),
        ready: Notify::new(),
        cli: Mutex::new(CliStatus::default()),
        focus,
        reading: Mutex::new(HashSet::new()),
    });
    app.manage(hive.clone());

    let scanned = hive.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = State::open(root, &layout_dir);
        if scanned.state.set(Mutex::new(state)).is_err() {
            unreachable!("only the startup scan sets the state");
        }
        scanned.ready.notify_waiters();
    });

    let (checked, emitter) = (hive.clone(), app.clone());
    tauri::async_runtime::spawn(async move {
        let status = check_cli(&program(), &[]).await;
        *lock(&checked.cli) = status.clone();
        let _ = emitter.emit(CLI_STATUS_EVENT, status);
    });

    tauri::async_runtime::spawn(tick(app.clone(), hive, focus_changes));
    Ok(())
}

/// Tells the tick the window gained or lost focus.
pub fn focused(app: &AppHandle, focused: bool) {
    if let Some(hive) = app.try_state::<Arc<Hive>>() {
        let _ = hive.focus.send(focused);
    }
}

async fn tick(app: AppHandle, hive: Arc<Hive>, mut focus: mpsc::UnboundedReceiver<bool>) {
    let mut live = LiveWatch::start(program(), Vec::new(), POLL_EVERY);
    let mut focused = true;
    let mut timer = tokio::time::interval(POLL_EVERY);
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            Some(listing) = live.changed() => {
                let changed = hive.with_state(move |state| state.set_live(listing)).await;
                emit_overview(&app, changed);
            }
            _ = timer.tick(), if focused => rescan(&app, &hive).await,
            Some(now) = focus.recv() => {
                if now == focused {
                    continue;
                }
                focused = now;
                if now {
                    live.resume();
                    rescan(&app, &hive).await;
                    recheck_login(&app, &hive);
                } else {
                    live.pause();
                }
            }
            else => return,
        }
    }
}

async fn rescan(app: &AppHandle, hive: &Arc<Hive>) {
    let changed = hive.with_state(State::rescan).await;
    emit_overview(app, changed);
}

fn emit_overview(app: &AppHandle, changed: Result<Option<hive_core::overview::Overview>, String>) {
    if let Ok(Some(overview)) = changed {
        let _ = app.emit(OVERVIEW_EVENT, overview);
    }
}

/// Asks again whether the CLI is logged in, while the banner says it is not.
fn recheck_login(app: &AppHandle, hive: &Arc<Hive>) {
    if lock(&hive.cli).login == LoginState::LoggedIn {
        return;
    }
    let (hive, app) = (hive.clone(), app.clone());
    tauri::async_runtime::spawn(async move {
        let login = check_login(&program(), &[]).await;
        let status = {
            let mut cli = lock(&hive.cli);
            if cli.login == login {
                return;
            }
            cli.login = login;
            cli.clone()
        };
        let _ = app.emit(CLI_STATUS_EVENT, status);
    });
}
