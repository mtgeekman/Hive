//! The shell's hold on core's window state: the startup scan, run while the webview loads; the
//! CLI check for the banners; and the live tick, which polls `claude agents --json` and
//! rescans the session files every few seconds while the window is focused, and at once when
//! it regains focus (decided at the Phase 4 open). What changes reaches the UI as events.

use std::collections::HashSet;
use std::ffi::OsString;
use std::sync::{Arc, Mutex, MutexGuard};

use hive_core::cache::Shared;
use hive_core::claude_paths::ClaudeRoot;
use hive_core::engine::Engine;
use hive_core::live::{LiveWatch, POLL_EVERY};
use hive_core::overview::{CliStatus, LoginState, check_cli, check_login};
use hive_core::state::{State, Window};
use hive_core::terminal::Terminals;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{mpsc, oneshot};

use crate::ready::{Focus, Ready, rescan_timer};

/// Events the UI listens for.
pub const OVERVIEW_EVENT: &str = "overview";
pub const CLI_STATUS_EVENT: &str = "cli-status";
pub const HISTORY_EVENT: &str = "session-history";

pub struct Hive {
    /// Made by the startup scan, or why it failed.
    state: Ready<Result<Window, String>>,
    /// Hive's own `claude` processes.
    engine: Engine,
    /// The projects' terminals.
    terminals: Terminals,
    cli: Mutex<CliStatus>,
    /// Filled once the engine has been told the login, which says what a process is named.
    login_told: Ready<Result<(), String>>,
    /// Window focus and the bench's pause, for the tick.
    signals: mpsc::UnboundedSender<Signal>,
    /// Sessions whose history is being read.
    reading: Mutex<HashSet<String>>,
    /// Held across a change of the settings and of the engine's copy of it: two awaited steps, so
    /// two quick changes could otherwise reach the two in opposite orders (7b.10 review finding 4).
    both_copies: tokio::sync::Mutex<()>,
    /// Which sessions' growth is being read (Phase 7b.12).
    follows: crate::engine::Follows,
}

/// A panic while a lock was held leaves what it guards as it was; keep using it.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The `claude` Hive runs: `HIVE_CLAUDE` when set (fake-claude, in development), else the one on
/// PATH, an npm install's `claude.cmd` too (item 139). With none there yet, the bare name, which
/// finds one installed later and otherwise says it found none.
pub fn program() -> OsString {
    std::env::var_os("HIVE_CLAUDE")
        .or_else(|| {
            let path = std::env::var_os("PATH")?;
            hive_platform::claude_on_path(&path).map(Into::into)
        })
        .unwrap_or_else(|| "claude".into())
}

impl Hive {
    /// Core's state, once the startup scan has finished, or why it failed.
    pub async fn state(&self) -> Result<&Window, String> {
        self.state.get().await.as_ref().map_err(Clone::clone)
    }

    pub fn cli_status(&self) -> CliStatus {
        lock(&self.cli).clone()
    }

    /// Waits until the engine knows the login (7b.17 review 2): a process keeps its name for life,
    /// so one started sooner would run as `sdk-cli` until it ends. `auth status` takes about 0.2 s
    /// and has a time limit of its own.
    pub async fn login_told(&self) {
        let _ = self.login_told.get().await;
    }

    /// Hive's page began (7b.53): what its last one held is gone. Nothing to do before the state
    /// is ready, when there was no page before.
    pub fn page_began(&self) {
        if let Some(Ok(window)) = self.state.now() {
            window.with(|s| s.forget_editors());
        }
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn terminals(&self) -> &Terminals {
        &self.terminals
    }

    pub fn follows(&self) -> &crate::engine::Follows {
        &self.follows
    }

    /// Holds off any other change that has a copy in the engine until this is dropped.
    pub async fn both_copies(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.both_copies.lock().await
    }

    /// Runs `f` on core's state off the async threads, once the state is ready.
    pub async fn with_state<T: Send + 'static>(
        self: &Arc<Self>,
        f: impl FnOnce(&mut State) -> T + Send + 'static,
    ) -> Result<T, String> {
        self.with_window(move |window| window.with(f)).await
    }

    /// Runs `f` on the window off the async threads, once the state is ready; a session read
    /// goes through the window, which decides what it holds while reading.
    pub async fn with_window<T: Send + 'static>(
        self: &Arc<Self>,
        f: impl FnOnce(&Window) -> T + Send + 'static,
    ) -> Result<T, String> {
        self.state().await?;
        let hive = self.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let window = hive.state.now().and_then(|s| s.as_ref().ok());
            f(window.expect("awaited above, and ready"))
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

/// What the tick hears besides its timers.
enum Signal {
    Focus(bool),
    /// The bench's pause, answered once the tick has acted on it.
    Pause(bool, oneshot::Sender<()>),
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

/// The startup scan begun before the window exists (7b.43): Tauri's setup runs only once
/// WebView2 is up, about a third of a second into a launch, and a scan begun there finished
/// after the page had asked for its overview, which then waited on it.
pub struct EarlyScan {
    /// The Claude data and the folder of Hive's files it scans, to check against Tauri's.
    root: std::path::PathBuf,
    layout_dir: std::path::PathBuf,
    scan: std::thread::JoinHandle<State>,
}

/// Begins the startup scan on a thread of its own, first thing in `main` once this start is
/// known to run. Where Hive's files are is [`crate::home`]'s choice, as for the single-instance
/// claim; `start` scans again should its folders differ, so a mismatch costs time and never shows
/// another folder's layout.
pub fn scan_early() -> Option<EarlyScan> {
    let (root, layout_dir) = match crate::bench::scratch_root() {
        Some(scratch) => scratch,
        None => (
            ClaudeRoot::for_current_user()?,
            crate::links::data_folder()?,
        ),
    };
    let (scanned, files) = (root.dir().to_path_buf(), layout_dir.clone());
    let scan = std::thread::Builder::new()
        .name("hive-scan".into())
        .spawn(move || open_state(root, &layout_dir))
        .ok()?;
    Some(EarlyScan {
        root: scanned,
        layout_dir: files,
        scan,
    })
}

/// Opens core's state: the scan of Claude's sessions, and Codex's threads when Codex keeps a
/// data directory here (7b.28), with Hive's own files from `layout_dir`.
fn open_state(root: ClaudeRoot, layout_dir: &std::path::Path) -> State {
    crate::bench::moment("scanBegan");
    let codex = hive_core::codex_paths::CodexRoot::for_current_user();
    let mut state = State::open_with(root, codex, layout_dir)
        .closing_own(&crate::home::own_paths(layout_dir), layout_dir);
    if let Some(antigravity) = hive_core::antigravity_paths::AntigravityRoot::for_current_user() {
        state = state.closing_antigravity(antigravity);
    }
    crate::bench::moment("stateOpened");
    state
}

/// Starts the scan (or takes the one `main` began), the CLI check and the tick; called once from
/// Tauri's setup.
pub fn start(app: &AppHandle, early: Option<EarlyScan>) -> Result<(), String> {
    let layout_dir =
        crate::links::data_folder().ok_or("cannot find a folder for Hive's settings")?;
    let (root, layout_dir) = match crate::bench::scratch_root() {
        Some(scratch) => scratch,
        None => (
            ClaudeRoot::for_current_user()
                .ok_or("cannot find the user's home folder, so not the Claude data either")?,
            layout_dir,
        ),
    };
    let (signals, received) = mpsc::unbounded_channel();
    // The Antigravity sessions' logs (7b.38): the engine writes them, the state opens their rows.
    let agy_logs = hive_core::agy::Logs::default();
    // How an Antigravity session reaches Hive's tools (7b.38): this program in bridge mode, over a
    // pipe named after Hive's data folder.
    let bridge = crate::links::data_folder()
        .zip(std::env::current_exe().ok())
        .map(|(data, program)| hive_core::engine::Bridge {
            program: program.to_string_lossy().into_owned(),
            pipe: hive_platform::bridge_pipe_name(&data),
        });
    let (engine, updates) = crate::engine::start(agy_logs.clone(), bridge.clone());
    if let Some(bridge) = &bridge {
        crate::bridge::serve(engine.clone(), &bridge.pipe);
    }
    let hive = Arc::new(Hive {
        state: Ready::new(),
        login_told: Ready::new(),
        engine,
        terminals: crate::terminal::start(app),
        cli: Mutex::new(CliStatus::default()),
        signals,
        reading: Mutex::new(HashSet::new()),
        both_copies: tokio::sync::Mutex::new(()),
        follows: crate::engine::Follows::default(),
    });
    app.manage(hive.clone());

    let scanned = hive.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // The sessions whose preview may open any host but a closed site, as the settings file
        // keeps them (7b.6 review finding 2), and the notes store the project's tools work on (Phase 7b.7) go to
        // the engine before any session the UI starts can call a tool: before the state is
        // filled, since a warm or a send waits on the fill and would otherwise reach the engine
        // first, starting a process with no project tools for its life (7b.7 review F8).
        let engine = scanned.engine.clone();
        scanned.state.fill(|| {
            // The scan `main` began, when it was of these same folders and did not panic; else
            // one made here, as before 7b.43.
            let early = early
                .filter(|e| e.root == root.dir() && e.layout_dir == layout_dir)
                .and_then(|e| e.scan.join().ok());
            let state = match early {
                Some(state) => state,
                None => open_state(root, &layout_dir),
            }
            .with_agy_logs(agy_logs)
            .with_home_notice(crate::home::notice());
            // Antigravity's models as Hive keeps them, for the models an agent can run on (7b.39).
            engine.set_agy_models(state.agy_choices().models);
            let copies = state.for_engine();
            for problem in tauri::async_runtime::block_on(copies.give(&engine)) {
                eprintln!("hive: {problem}");
            }
            Ok(Window::new(state))
        });
        crate::bench::moment("stateReady");
    });

    let (checked, emitter) = (hive.clone(), app.clone());
    tauri::async_runtime::spawn(async move {
        let status = check_cli(&program(), &[]).await;
        give_login(&checked, &status.login).await;
        checked.login_told.fill(|| Ok(()));
        *lock(&checked.cli) = status.clone();
        let _ = emitter.emit(CLI_STATUS_EVENT, status);
    });

    tauri::async_runtime::spawn(crate::engine::forward(app.clone(), hive.clone(), updates));
    tauri::async_runtime::spawn(tick(app.clone(), hive, received));
    Ok(())
}

/// Why closing Hive waits for the user's say (the `close-asked` event): a turn runs or a card
/// waits in a session Hive runs, Remote Control is on for one (Phase 7b.4: closing ends the
/// remote session), or a command runs in a project's terminal (decided at the Phase 7 open; a
/// terminal at its prompt closes unasked).
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloseAsked {
    pub sessions: bool,
    pub remote: bool,
    /// The projects whose terminal runs a command.
    pub terminals: Vec<String>,
    /// A CLAUDE.md, skills or agents editor holds unsaved text.
    pub unsaved: bool,
}

/// What closing Hive now would stop that the user should agree to, if anything.
pub fn close_asked(app: &AppHandle) -> Option<CloseAsked> {
    let hive = app.try_state::<Arc<Hive>>()?;
    let asked = CloseAsked {
        sessions: hive.engine.busy(),
        remote: hive.engine.remote(),
        terminals: hive.terminals.running_commands(),
        unsaved: hive
            .state
            .now()
            .and_then(|s| s.as_ref().ok())
            .is_some_and(|w| w.with(|s| s.claude_md_unsaved())),
    };
    (asked.sessions || asked.remote || asked.unsaved || !asked.terminals.is_empty())
        .then_some(asked)
}

/// Set once Hive has begun to close: the window's close then goes ahead.
static CLOSING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether Hive has begun to close (see [`close`]).
pub fn closing() -> bool {
    CLOSING.load(std::sync::atomic::Ordering::SeqCst)
}

/// Closes Hive (item 252): the window hides at once, every process Hive runs ends as Stop ends
/// one ([`Engine::end_all`]: a turn under way stopped, stdin closed, a few seconds at most), and
/// then Hive exits. Exiting straight away had its Job Object kill those processes before the CLI
/// wrote each session's `cost-state` line, so the spend bars lost what they had spent since.
/// A second call while closing does nothing.
pub fn close(app: &AppHandle) {
    if CLOSING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    if let Some(window) = app.get_window(crate::preview::MAIN) {
        let _ = window.hide();
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(hive) = app.try_state::<Arc<Hive>>() {
            hive.engine.end_all().await;
            // Hive's copy of each Antigravity session's rows, as its stop left them, is saved
            // before Hive exits (7b.39, task t514): for at most 3 s.
            let owed = hive.engine.agy_settled();
            let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
            while crate::engine::AGY_SAVED.load(std::sync::atomic::Ordering::SeqCst) < owed
                && std::time::Instant::now() < until
            {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        }
        // Settings' Make portable (7b.46): the copy runs once every file Hive writes on its way
        // out is written, then this exe starts again, on the copy.
        // A copy that fails leaves its why in the folder Hive stays on, for the next start to
        // show; that start waits for this process to end (`--after`), or it would find this
        // Hive still holding the folder, hand over to it and end (7b.46 review finding 1).
        if MAKE_PORTABLE.load(std::sync::atomic::Ordering::SeqCst) {
            if let Err(why) = crate::home::make_portable() {
                eprintln!("hive: Make portable: {why}");
                if let Some(home) = crate::home::get() {
                    hive_core::home::record_failure(&home.data, &why);
                }
            }
            if let Ok(exe) = std::env::current_exe()
                && let Err(e) = std::process::Command::new(exe)
                    .args([crate::home::AFTER, &std::process::id().to_string()])
                    .spawn()
            {
                eprintln!("hive: Hive did not start again: {e}");
            }
        }
        app.exit(0);
    });
}

/// Set by Settings' Make portable (7b.46): [`close`] copies Hive's folder beside the exe and
/// starts it again.
static MAKE_PORTABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Settings' Make portable (7b.46): refused while a turn runs, a terminal runs a command, Remote
/// Control is on or an editor holds unsaved text, since Hive closes to move; else checked
/// ([`crate::home::check_portable`]), then Hive closes, copies and starts again.
pub fn make_portable(app: &AppHandle) -> Result<(), String> {
    if close_asked(app).is_some() {
        return Err(
            "Something is running or unsaved (a turn, a terminal's command, Remote Control or an \
             editor): finish it first, since Hive restarts to move."
                .into(),
        );
    }
    crate::home::check_portable()?;
    MAKE_PORTABLE.store(true, std::sync::atomic::Ordering::SeqCst);
    close(app);
    Ok(())
}

/// Tells the tick the window gained or lost focus.
pub fn focused(app: &AppHandle, focused: bool) {
    if let Some(hive) = app.try_state::<Arc<Hive>>() {
        let _ = hive.signals.send(Signal::Focus(focused));
    }
}

/// Pauses or resumes the live tick for the bench; returns once the tick has acted on it.
pub async fn pause_for_bench(app: &AppHandle, paused: bool) -> Result<(), String> {
    let hive = app.try_state::<Arc<Hive>>().ok_or("Hive has not started")?;
    let (done, acted) = oneshot::channel();
    hive.signals
        .send(Signal::Pause(paused, done))
        .map_err(|_| "the live tick has stopped".to_owned())?;
    acted
        .await
        .map_err(|_| "the live tick has stopped".to_owned())
}

async fn tick(app: AppHandle, hive: Arc<Hive>, mut signals: mpsc::UnboundedReceiver<Signal>) {
    let mut live = LiveWatch::start(program(), Vec::new(), POLL_EVERY, true);
    let mut focus_now = Focus::new();
    let mut timer = rescan_timer(POLL_EVERY);
    loop {
        tokio::select! {
            Some(listing) = live.changed() => {
                let changed = hive.with_state(move |state| state.set_live(listing)).await;
                emit_overview(&app, changed);
            }
            _ = timer.tick(), if focus_now.is_active() => rescan(&app, &hive).await,
            Some(signal) = signals.recv() => {
                let (changed, done) = match signal {
                    Signal::Focus(focused) => (focus_now.change(focused), None),
                    Signal::Pause(paused, done) => (focus_now.pause(paused), Some(done)),
                };
                match changed {
                    Some(true) => {
                        live.resume();
                        rescan(&app, &hive).await;
                        recheck_login(&app, &hive);
                    }
                    Some(false) => live.pause(),
                    None => {}
                }
                if let Some(done) = done {
                    let _ = done.send(());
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

/// Tells the engine how the CLI is logged in, for what it starts from now on. Without it, a process
/// keeps the CLI's default name, which works on any login.
async fn give_login(hive: &Hive, login: &LoginState) {
    if let Err(e) = hive.engine.subscription(login.is_subscription()).await {
        eprintln!("the login was not given to the engine: {e}");
    }
}

/// Asks again whether the CLI is logged in, while the banner says it is not.
fn recheck_login(app: &AppHandle, hive: &Arc<Hive>) {
    if matches!(lock(&hive.cli).login, LoginState::LoggedIn { .. }) {
        return;
    }
    let (hive, app) = (hive.clone(), app.clone());
    tauri::async_runtime::spawn(async move {
        let login = check_login(&program(), &[]).await;
        give_login(&hive, &login).await;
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
