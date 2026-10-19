//! The bench mode (`HIVE_BENCH=1`; off otherwise): the UI times the launch, view switches and a
//! drag in the real window and hands each result here, which prints it as one JSON line on
//! stdout for `cargo xtask launch-bench`. The last result ends the app.

use std::io::Write;
use std::sync::OnceLock;
use std::time::Instant;

use tauri::AppHandle;

static STARTED: OnceLock<Instant> = OnceLock::new();

/// Notes when `main` began; called first thing.
pub fn mark_start() {
    STARTED.get_or_init(Instant::now);
}

fn enabled() -> bool {
    std::env::var_os("HIVE_BENCH").is_some_and(|v| v == "1")
}

#[tauri::command]
pub fn bench_mode() -> bool {
    enabled()
}

/// What `cargo xtask launch-bench` tells the bench script: the largest sessions on disk, largest
/// first (`HIVE_BENCH_LARGEST`, session ids joined by commas); the first one shown is opened
/// cold, the spec's worst case.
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
    Ok(serde_json::json!({ "largest": largest }))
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
    Ok(serde_json::json!({
        "bytes": memory.bytes,
        "rootBytes": memory.root_bytes,
        "processes": memory.processes,
        "gone": memory.gone,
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
