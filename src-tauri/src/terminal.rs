//! The shell's side of the projects' terminals, one per tab of a project's dock (item 233): the
//! commands, the `terminal-state` event, and each terminal's output, sent in order as raw bytes
//! over the channel the UI hands in.
//!
//! The UI sends a terminal's input one write at a time (the next waits for the last), so
//! keystrokes keep their order across commands.

use std::path::Path;
use std::sync::Arc;

use hive_core::terminal::{OnState, Sink, Size, TerminalInfo, Terminals};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Emitter, State};

use crate::hive::Hive;

/// A terminal started or ended.
pub const STATE_EVENT: &str = "terminal-state";

/// The run's terminals, each start and end told to the UI.
pub fn start(app: &AppHandle) -> Terminals {
    let app = app.clone();
    let on_state: OnState = Arc::new(move |info: TerminalInfo| {
        let _ = app.emit(STATE_EVENT, info);
    });
    Terminals::with_shells(hive_platform::shells(), on_state)
}

/// Sends what the terminal prints to the UI's channel.
fn sink(output: Channel<InvokeResponseBody>) -> Sink {
    Box::new(move |bytes: &[u8]| {
        // A channel whose webview is gone takes nothing; the next attach replaces it.
        let _ = output.send(InvokeResponseBody::Raw(bytes.to_vec()));
    })
}

/// Runs `f` on the terminals off the async threads: a start, a write and an end can block.
async fn blocking<T: Send + 'static>(
    hive: &State<'_, Arc<Hive>>,
    f: impl FnOnce(&Terminals) -> std::io::Result<T> + Send + 'static,
) -> Result<T, String> {
    let hive = hive.inner().clone();
    tauri::async_runtime::spawn_blocking(move || f(hive.terminals()))
        .await
        .map_err(|e| format!("the terminal task failed: {e}"))?
        .map_err(|e| e.to_string())
}

/// Starts the project's terminal in `cwd` (the user asked for it: pillar 2 never starts one),
/// running `shell` (item 243), or the default with none.
#[tauri::command]
pub async fn terminal_start(
    hive: State<'_, Arc<Hive>>,
    project: String,
    tab: u32,
    shell: Option<String>,
    cwd: String,
    size: Cells,
    output: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    blocking(&hive, move |t| {
        t.start_in(
            (project.as_str(), tab),
            shell.as_deref(),
            Path::new(&cwd),
            Size {
                cols: size.cols,
                rows: size.rows,
            },
            sink(output),
        )
    })
    .await
}

/// A terminal's size as the UI sends it, in character cells.
#[derive(serde::Deserialize)]
pub struct Cells {
    cols: u16,
    rows: u16,
}

/// The shells a tab may run on this machine, the default first (item 243).
#[tauri::command]
pub fn terminal_shells(hive: State<'_, Arc<Hive>>) -> Vec<hive_core::terminal::ShellChoice> {
    hive.terminals().shells()
}

/// Sends the project's terminal output, from what it kept onward, to a new channel: a UI that
/// has reloaded. Answers how many kept bytes were replayed first.
#[tauri::command]
pub async fn terminal_attach(
    hive: State<'_, Arc<Hive>>,
    project: String,
    tab: u32,
    output: Channel<InvokeResponseBody>,
) -> Result<usize, String> {
    blocking(&hive, move |t| {
        t.attach((project.as_str(), tab), sink(output))
    })
    .await
}

#[tauri::command]
pub async fn terminal_write(
    hive: State<'_, Arc<Hive>>,
    project: String,
    tab: u32,
    data: String,
) -> Result<(), String> {
    blocking(&hive, move |t| {
        t.write((project.as_str(), tab), data.as_bytes())
    })
    .await
}

/// Types a line for the user's Run, in place of one left unsent at the prompt.
#[tauri::command]
pub async fn terminal_run(
    hive: State<'_, Arc<Hive>>,
    project: String,
    tab: u32,
    data: String,
) -> Result<(), String> {
    blocking(&hive, move |t| {
        t.run((project.as_str(), tab), data.as_bytes())
    })
    .await
}

#[tauri::command]
pub async fn terminal_resize(
    hive: State<'_, Arc<Hive>>,
    project: String,
    tab: u32,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    blocking(&hive, move |t| {
        t.resize((project.as_str(), tab), Size { cols, rows })
    })
    .await
}

/// Ends one of the project's terminals and the console programs running in it.
#[tauri::command]
pub async fn terminal_end(
    hive: State<'_, Arc<Hive>>,
    project: String,
    tab: u32,
) -> Result<(), String> {
    blocking(&hive, move |t| t.end((project.as_str(), tab))).await
}

/// Closes one of the project's terminal tabs: ends it as `terminal_end` does, then forgets it
/// (item 233).
#[tauri::command]
pub async fn terminal_close(
    hive: State<'_, Arc<Hive>>,
    project: String,
    tab: u32,
) -> Result<(), String> {
    blocking(&hive, move |t| t.close((project.as_str(), tab))).await
}

/// Whether a tab's shell runs a command, which closing it would end: its close asks then (item
/// 233). Reads the shell's processes, so off the async threads.
#[tauri::command]
pub async fn terminal_busy(
    hive: State<'_, Arc<Hive>>,
    project: String,
    tab: u32,
) -> Result<bool, String> {
    blocking(&hive, move |t| Ok(t.runs_command((project.as_str(), tab)))).await
}

/// Every terminal of this run, for a UI that has just loaded; changes come as `terminal-state`.
#[tauri::command]
pub fn terminals(hive: State<'_, Arc<Hive>>) -> Vec<TerminalInfo> {
    hive.terminals().list()
}
