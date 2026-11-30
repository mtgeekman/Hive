//! The bench mode (`HIVE_BENCH=1`; off otherwise): the UI times the launch, view switches and a
//! drag in the real window and hands each result here, which prints it as one JSON line on
//! stdout for `cargo xtask launch-bench`. The last result ends the app.
//!
//! The live scenario (`HIVE_BENCH_SCENARIO=live`, from `cargo xtask live-bench`) is the scripted
//! run of the real app the chat verifier names: the app reads a scratch Claude root
//! (`HIVE_BENCH_ROOT`, with its layout and settings in `HIVE_BENCH_LAYOUT`), runs fake-claude (`HIVE_CLAUDE`),
//! and gives each process it starts the next recording in `HIVE_BENCH_REPLAYS` (`stream>transcript`
//! pairs joined by `;`), writing its transcript into `HIVE_BENCH_TRANSCRIPTS`. Nothing of the
//! user's Claude data is read or touched.
//!
//! `HIVE_DATA`, from `cargo xtask launch-bench` and `try`, is not only for bench mode: it names the
//! folder a build keeps its layout, settings and notes in while it runs beside the user's Hive.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::engine::Customize;
use tauri::{AppHandle, Manager};

static STARTED: OnceLock<Instant> = OnceLock::new();

const DATA_VAR: &str = "HIVE_DATA";

/// Notes when `main` began; called first thing.
pub fn mark_start() {
    STARTED.get_or_init(Instant::now);
}

/// The shell's own moments of a launch, for the launch bench's breakdown: each name's first
/// noting, in ms since `main` began. Kept only in bench mode.
static MOMENTS: Mutex<Vec<(&'static str, f64)>> = Mutex::new(Vec::new());

/// Notes that `name` happened now; only its first time counts, and only in bench mode.
pub fn moment(name: &'static str) {
    if !enabled() {
        return;
    }
    let Some(started) = STARTED.get() else {
        return;
    };
    let at = started.elapsed().as_secs_f64() * 1000.0;
    let mut moments = MOMENTS.lock().unwrap_or_else(|e| e.into_inner());
    if moments.iter().all(|(noted, _)| *noted != name) {
        moments.push((name, at));
    }
}

pub fn enabled() -> bool {
    std::env::var_os("HIVE_BENCH").is_some_and(|v| v == "1")
}

#[tauri::command]
pub fn bench_mode() -> bool {
    enabled()
}

/// In bench mode the window stays out of the user's way (asked 2026-10-25): the benches start the
/// app again and again while the user works or plays in other windows. Opening without the focus
/// was not enough (something activated the window after it showed, most likely WebView2), so the
/// window also can never be activated (Windows' no-activate style: the benches click and type
/// through the page, never the system) and stays below every other window ([`send_below`]).
pub fn open_unfocused<R: tauri::Runtime>(context: &mut tauri::Context<R>) {
    if enabled() {
        leave_focus(&mut context.config_mut().app.windows);
    }
}

fn leave_focus(windows: &mut [tauri::utils::config::WindowConfig]) {
    for window in windows {
        window.focus = false;
        window.focusable = false;
        window.always_on_bottom = true;
    }
}

/// Sends the bench's window below every other once it exists: Tauri's always-on-bottom alone left
/// it opening on top, where it stayed until other windows were used (2026-11-05, seen with a
/// z-order watcher). Opening it hidden and showing it here did not help: showing put it on top for
/// the whole run. One that cannot be moved stays where it is; the benches still run.
pub fn send_below(app: &AppHandle) {
    if enabled()
        && let Some(window) = app.get_window("main")
        && let Err(e) = hive_platform::send_to_bottom(&window)
    {
        eprintln!("hive bench: {e}");
    }
}

/// Gives the window the screen's work area when the launch bench asks (`HIVE_BENCH_MAXIMIZED=1`,
/// from `--maximized`): the drags measured at the screen's own size, not only at 1280 x 800.
/// Sized rather than maximized: maximizing activates the window, which would take the focus.
pub fn shape_window(app: &AppHandle) {
    if !enabled() || std::env::var_os("HIVE_BENCH_MAXIMIZED").is_none_or(|v| v != "1") {
        return;
    }
    if let Some(window) = app.get_window("main")
        && let Ok(Some(monitor)) = window.current_monitor()
    {
        // A window that refuses is measured at its own size; the report prints the size.
        let area = *monitor.work_area();
        let _ = window.set_position(area.position);
        let _ = window.set_size(area.size);
    }
}

/// The folder of the layout, settings and notes: `own`, unless `HIVE_DATA` names another.
pub fn data_folder(own: PathBuf) -> PathBuf {
    chosen_folder(own, std::env::var_os(DATA_VAR))
}

fn chosen_folder(own: PathBuf, asked: Option<OsString>) -> PathBuf {
    asked
        .filter(|dir| !dir.is_empty())
        .map_or(own, PathBuf::from)
}

/// Says in the title bar that a window is a build being tried on a copy of the user's files, since
/// it looks just like the Hive beside it, whose sessions closing the wrong one would end.
pub fn mark_tried(app: &AppHandle) {
    if !enabled()
        && std::env::var_os(DATA_VAR).is_some_and(|dir| !dir.is_empty())
        && let Some(window) = app.get_window("main")
    {
        // A title that does not take leaves a window that works, so nothing is reported.
        let _ = window.set_title("Hive (trying a build)");
    }
}

/// The scratch Claude root and the folder holding the layout and settings of the live scenario,
/// in bench mode only.
pub fn scratch_root() -> Option<(ClaudeRoot, PathBuf)> {
    if !enabled() {
        return None;
    }
    let root = std::env::var_os("HIVE_BENCH_ROOT")?;
    let layout = std::env::var_os("HIVE_BENCH_LAYOUT")?;
    Some((ClaudeRoot::at(PathBuf::from(root)), PathBuf::from(layout)))
}

/// In the live scenario, gives each process the engine starts the next recording to replay and
/// the file to write its transcript to.
pub fn replays() -> Option<Customize> {
    if !enabled() {
        return None;
    }
    let transcripts = PathBuf::from(std::env::var_os("HIVE_BENCH_TRANSCRIPTS")?);
    let queue: VecDeque<(String, String)> = std::env::var("HIVE_BENCH_REPLAYS")
        .ok()?
        .split(';')
        .filter_map(|pair| pair.split_once('>'))
        .map(|(stream, from)| (stream.to_owned(), from.to_owned()))
        .collect();
    let queue = Arc::new(Mutex::new(queue));
    Some(Arc::new(move |target, options| {
        let next = queue.lock().ok().and_then(|mut q| q.pop_front());
        let Some((stream, from)) = next else {
            return;
        };
        let file = transcripts.join(format!("{}.jsonl", target.session));
        options.env.extend([
            ("FAKE_CLAUDE_FIXTURE".into(), stream.into()),
            ("FAKE_CLAUDE_TRANSCRIPT_FROM".into(), from.into()),
            ("FAKE_CLAUDE_TRANSCRIPT".into(), file.into_os_string()),
        ]);
    }))
}

/// What `cargo xtask launch-bench` tells the bench script: the largest sessions on disk, largest
/// first (`HIVE_BENCH_LARGEST`, session ids joined by commas); the first one shown is opened
/// cold, the spec's worst case. `scenario` is `live` for `cargo xtask live-bench`.
#[tauri::command]
pub fn bench_config() -> Result<serde_json::Value, String> {
    if !enabled() {
        return Err("Hive is not in bench mode".into());
    }
    let largest: Vec<String> = std::env::var("HIVE_BENCH_LARGEST")
        .unwrap_or_default()
        .split(',')
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect();
    let scenario = std::env::var("HIVE_BENCH_SCENARIO").unwrap_or_default();
    Ok(serde_json::json!({ "largest": largest, "scenario": scenario }))
}

/// Hive's memory as the spec's target measures it: the private working set of this process and
/// every process below it (its WebView2 processes).
#[tauri::command]
pub async fn bench_memory() -> Result<serde_json::Value, String> {
    if !enabled() {
        return Err("Hive is not in bench mode".into());
    }
    let pid = std::process::id();
    let memory =
        tauri::async_runtime::spawn_blocking(move || hive_platform::private_working_set(pid))
            .await
            .map_err(|e| format!("reading memory stopped: {e}"))?
            .map_err(|e| format!("cannot read Hive's memory: {e}"))?;
    let each: Vec<_> = memory
        .each
        .iter()
        .map(|p| serde_json::json!({ "pid": p.pid, "name": p.name, "bytes": p.bytes, "part": p.part }))
        .collect();
    Ok(serde_json::json!({
        "bytes": memory.bytes,
        "rootBytes": memory.root_bytes,
        "processes": memory.processes,
        "gone": memory.gone,
        "each": each,
    }))
}

/// Pauses or resumes the live tick, apart from the window's focus, so the bench can check that
/// its switches start no process; returns once the tick has acted on it.
#[tauri::command]
pub async fn bench_pause(app: AppHandle, paused: bool) -> Result<(), String> {
    if !enabled() {
        return Err("Hive is not in bench mode".into());
    }
    crate::hive::pause_for_bench(&app, paused).await
}

/// Prints `line` with the milliseconds since `main` began; `last` ends the app.
#[tauri::command]
pub fn bench_line(app: AppHandle, mut line: serde_json::Value, last: bool) -> Result<(), String> {
    if !enabled() {
        return Err("Hive is not in bench mode".into());
    }
    let since = STARTED
        .get()
        .map_or(0.0, |s| s.elapsed().as_secs_f64() * 1000.0);
    if let Some(fields) = line.as_object_mut() {
        fields.insert("sinceMainMs".into(), since.into());
        let moments: serde_json::Map<String, serde_json::Value> = MOMENTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(name, at)| ((*name).to_owned(), (*at).into()))
            .collect();
        fields.insert("shellMs".into(), moments.into());
    }
    let mut out = std::io::stdout().lock();
    writeln!(out, "{line}")
        .and_then(|()| out.flush())
        .map_err(|e| format!("cannot write the bench line: {e}"))?;
    if last {
        app.exit(0);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_beside_the_users_hive_keeps_its_files_in_the_folder_it_is_told() {
        let own = PathBuf::from("own");
        assert_eq!(chosen_folder(own.clone(), None), own, "the user's Hive");
        assert_eq!(
            chosen_folder(own.clone(), Some(OsString::from("the copy"))),
            PathBuf::from("the copy")
        );
        assert_eq!(chosen_folder(own.clone(), Some(OsString::new())), own);
    }

    #[test]
    fn the_benchs_windows_stay_out_of_the_way() {
        let mut windows = vec![tauri::utils::config::WindowConfig::default(); 2];
        assert!(
            windows
                .iter()
                .all(|w| w.focus && w.focusable && !w.always_on_bottom),
            "a window takes the focus unless told"
        );
        leave_focus(&mut windows);
        assert!(
            windows
                .iter()
                .all(|w| !w.focus && !w.focusable && w.always_on_bottom)
        );
    }
}
