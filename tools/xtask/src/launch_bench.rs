//! `cargo xtask launch-bench`: starts the release app in its bench mode (`HIVE_BENCH=1`) on the
//! user's real data, several times, and reports what the spec's targets name: launch to an
//! interactive Hive view (from starting the process to the first painted frame of the populated
//! hive, as the UI reports it), switches between views already in memory (to the next painted
//! frame), cold opens to the painted frame showing the session's newest row, the largest
//! session's cold open, and Hive's memory (private working set of the app and its WebView2
//! processes) with those sessions open, split by the part each process plays, with V8's heap in
//! use beside it; plus frame times during drags for reference (across the
//! hive, at its edge, and in the busiest project's Focus view), and a check that a row in view
//! stays in place when earlier rows arrive. A memory reading far above the runs' median is
//! printed with every process it counted, so it can be explained. `--maximized` gives the window
//! the screen's work area, the user's own screen size. `--check` fails when a budgeted p90 or the
//! memory breaks its budget. The app's window opens without the focus, cannot be activated and
//! stays below the other windows (`src-tauri/src/bench.rs`). Local only: CI runners have no
//! desktop session.
//!
//! The first run is not counted: it warms the WebView2 profile and the file cache, as the Phase 0
//! measurement of the empty shell did.
//!
//! The app runs beside any Hive the user has open: it reads their Claude data, but on a copy of
//! their layout, settings and notes, with a WebView2 profile of its own (see [`crate::beside`]).

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::beside::Apart;

/// Spec Performance targets.
pub const LAUNCH_BUDGET_MS: f64 = 800.0;
pub const SWITCH_BUDGET_MS: f64 = 50.0;
/// The cold open's budget, for the p90 session and the worst case alike (P3).
pub const COLD_OPEN_BUDGET_MS: f64 = 300.0;
/// Hive's own memory with 10 sessions open.
pub const MEMORY_BUDGET_MB: f64 = 400.0;
/// The same with the largest session on disk also open and read whole: its own budget, above
/// the 10-session one, since the user's data only grows (spec amendment 2026-10-29). Over it,
/// the memory a session read whole takes is to be looked at, not the budget raised again.
pub const MEMORY_LARGEST_BUDGET_MB: f64 = 500.0;
/// How long one run may take before it is killed.
const RUN_TIMEOUT: Duration = Duration::from_secs(240);
/// A memory reading this many times the runs' median is printed with its processes.
pub const OUTLIER_FACTOR: f64 = 1.5;

pub struct Args {
    pub exe: PathBuf,
    pub runs: usize,
    /// The largest sessions on disk, largest first; the first one shown is opened cold, the
    /// worst case.
    pub largest: Vec<String>,
    /// Gives the window the screen's work area.
    pub maximized: bool,
    /// The run's data and browser profile, apart from the user's.
    pub apart: Apart,
}

/// What one run reported.
#[derive(Default)]
pub struct Run {
    pub launch_ms: f64,
    pub since_main_ms: f64,
    /// Where the launch went, from `main()` on; `None` for a build whose page marks nothing.
    pub launch_parts: Option<LaunchParts>,
    /// The shell's own moments of the launch and the page's, each in ms since `main()`, in the
    /// order they were noted; empty for a build that notes none.
    pub moments: Vec<(String, f64)>,
    pub tiles: u64,
    pub cold_open_ms: Vec<f64>,
    pub switch_ms: Vec<f64>,
    /// Where the switches' time goes (bench.ts's diagnostic loop): React's render and commit, then
    /// style and layout, into a session and out of it.
    pub switch_in_render_ms: Vec<f64>,
    pub switch_in_layout_ms: Vec<f64>,
    pub switch_out_render_ms: Vec<f64>,
    pub switch_out_layout_ms: Vec<f64>,
    pub drag_frame_ms: Vec<f64>,
    /// Frame times while a drag held the view panning at its edge, at the smallest zoom.
    pub edge_frame_ms: Vec<f64>,
    /// Frame times while a session was dragged in the busiest project's Focus view, and how many
    /// sessions it showed.
    pub focus_drag_frame_ms: Vec<f64>,
    pub focus_sessions: u64,
    /// The window's inner size in CSS pixels.
    pub window: Option<(u64, u64)>,
    /// Transcripts parsed and processes started during the switches (the live tick is paused).
    pub opened_during_switches: u64,
    pub started_during_switches: u64,
    /// Cold opens whose newest row never showed.
    pub tail_missed: u64,
    /// Sessions whose history was still being read when the memory was (7b.55); `None` from a
    /// build before it, which read memory-ten without waiting for them.
    pub histories_unread: Option<u64>,
    /// Whether the row in view stayed in place when earlier rows came; `None` when no session
    /// had an earlier page to load.
    pub anchor_kept: Option<bool>,
    pub anchor_shift_px: Option<f64>,
    /// Why the check failed, as the bench script says.
    pub anchor_why: Option<String>,
    /// Memory with the cold-opened sessions open, and again with the largest read whole.
    pub memory_ten_mb: f64,
    /// The app process's own share (the rest is WebView2's).
    pub memory_ten_host_mb: f64,
    pub memory_largest_mb: Option<f64>,
    /// Every process each reading counted: its program's name and MB, largest first.
    pub memory_ten_each: Vec<(String, f64)>,
    pub memory_largest_each: Vec<(String, f64)>,
    /// Each reading split by the part its processes play; `None` for a build that names no parts.
    pub memory_ten_parts: Option<Parts>,
    pub memory_largest_parts: Option<Parts>,
    /// Each renderer of the memory-ten reading, in MB, largest first (7b.44): the page's share
    /// read about 103 or about 128 MB run to run, and the sum alone could not say whether one
    /// renderer grew or a second one was there.
    pub renderers_ten: Vec<f64>,
    /// V8's heap as reserved at memory-ten, in MB: what is in use says nothing of a heap that
    /// grew and was not handed back.
    pub js_heap_total_ten_mb: Option<f64>,
    /// V8's heap in use beside each reading, and the document's nodes.
    pub js_heap_ten_mb: Option<f64>,
    pub js_heap_largest_mb: Option<f64>,
    pub nodes_ten: Option<u64>,
    pub nodes_largest: Option<u64>,
    /// What the store's fields would take as JSON at the end of the run, in millions of
    /// characters, largest first.
    pub store_sizes: Vec<(String, f64)>,
    pub largest_open_ms: Option<f64>,
    /// Whether one of the largest sessions was among the projects shown (a hidden one is not
    /// opened), and which.
    pub largest_shown: bool,
    pub largest_id: Option<String>,
}

/// The launch from `main()` to the painted hive, in ms, by what was going on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaunchParts {
    /// `main()` to the page's navigation beginning: the shell's setup and WebView2's start.
    pub shell: f64,
    /// Then to the page's script loaded and its modules run.
    pub load: f64,
    /// Then to the store's start: React's first render and mount.
    pub mount: f64,
    /// Then to the shell having answered every event listener the store registers.
    pub listen: f64,
    /// Then to the first overview in the store: the question, core's answer and its reading.
    pub overview: f64,
    /// Then to the hive's painted frame.
    pub paint: f64,
}

/// The parts of a launch from the page's marks (ms on its own clock) and the shell's stamp of
/// the line that carried them; `None` when a mark is missing or they are out of order.
pub fn launch_parts(marks: &Value, since_main_ms: f64) -> Option<LaunchParts> {
    let at = |name: &str| marks[name].as_f64();
    let (script, start, listening, overview, painted, sent) = (
        at("script")?,
        at("start")?,
        at("listening")?,
        at("overview")?,
        at("painted")?,
        at("sent")?,
    );
    let parts = LaunchParts {
        shell: since_main_ms - sent,
        load: script,
        mount: start - script,
        listen: listening - start,
        overview: overview - listening,
        paint: painted - overview,
    };
    [
        parts.shell,
        parts.load,
        parts.mount,
        parts.listen,
        parts.overview,
        parts.paint,
    ]
    .iter()
    .all(|part| *part >= 0.0)
    .then_some(parts)
}

/// The moments of a launch on one clock, ms since `main()`: the shell's own (`shellMs`) and the
/// page's marks, which are on the page's clock and are placed by the line's two stamps.
pub fn moments(line: &Value, since_main_ms: f64) -> Vec<(String, f64)> {
    let mut all: Vec<(String, f64)> = line["shellMs"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, at)| Some((name.clone(), at.as_f64()?)))
        .collect();
    if let Some(sent) = line["marks"]["sent"].as_f64() {
        let origin = since_main_ms - sent;
        all.push(("pageBegan".to_owned(), origin));
        for name in ["script", "start", "listening", "overview", "painted"] {
            if let Some(at) = line["marks"][name].as_f64() {
                all.push((format!("page-{name}"), origin + at));
            }
        }
    }
    all.sort_by(|a, b| a.1.total_cmp(&b.1));
    all
}

/// One memory reading, in MB, by the part each process plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parts {
    /// The app process: Rust's share, with Tauri and the webview's loader.
    pub host: f64,
    /// The renderers: the page's V8 heap, its document, layout and images.
    pub page: f64,
    pub gpu: f64,
    /// WebView2's browser and utility processes.
    pub rest: f64,
}

pub struct Summary {
    pub p50: f64,
    pub p90: f64,
    pub max: f64,
}

/// Nearest-rank percentiles, as the bench reports them.
pub fn summarize(samples: &[f64]) -> Summary {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let rank = |pct: f64| {
        let i = ((pct / 100.0) * sorted.len() as f64).ceil() as usize;
        sorted[i.clamp(1, sorted.len()) - 1]
    };
    Summary {
        p50: rank(50.0),
        p90: rank(90.0),
        max: sorted[sorted.len() - 1],
    }
}

/// Reads one line the app printed into `run`, `launch_ms` after it was started; returns whether
/// the run is finished. Lines that are not the bench's events are skipped. A run whose hive was
/// not styled, or whose drags did not engage, is an error: its numbers would describe a page
/// that did nothing.
pub fn take(run: &mut Run, line: &str, launch_ms: f64) -> Result<bool, String> {
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return Ok(false);
    };
    match value["event"].as_str() {
        Some("interactive") => {
            if value["styled"] != true {
                return Err("the hive was drawn without its stylesheet".into());
            }
            run.launch_ms = launch_ms;
            run.since_main_ms = value["sinceMainMs"].as_f64().unwrap_or(0.0);
            run.launch_parts = launch_parts(&value["marks"], run.since_main_ms);
            run.moments = moments(&value, run.since_main_ms);
            run.tiles = value["tiles"].as_u64().unwrap_or(0);
            run.window = value["window"]["width"]
                .as_u64()
                .zip(value["window"]["height"].as_u64());
            Ok(false)
        }
        Some("done") => {
            if value["dragEngaged"] != true {
                return Err("the drag across the hive did not engage".into());
            }
            if value["edgeEngaged"] != true {
                return Err("the drag at the edge did not pan the view".into());
            }
            if value["focusDragEngaged"] != true {
                return Err("the drag in the Focus view did not engage".into());
            }
            let numbers = |key: &str| -> Vec<f64> {
                let list = value[key].as_array().map(Vec::as_slice).unwrap_or(&[]);
                list.iter().filter_map(Value::as_f64).collect()
            };
            run.cold_open_ms = numbers("coldOpenMs");
            run.switch_ms = numbers("switchMs");
            let part = |key: &str| -> Vec<f64> {
                let list = value["switchParts"][key]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                list.iter().filter_map(Value::as_f64).collect()
            };
            run.switch_in_render_ms = part("inRender");
            run.switch_in_layout_ms = part("inLayout");
            run.switch_out_render_ms = part("outRender");
            run.switch_out_layout_ms = part("outLayout");
            run.drag_frame_ms = numbers("dragFrameMs");
            run.edge_frame_ms = numbers("edgeFrameMs");
            run.focus_drag_frame_ms = numbers("focusDragFrameMs");
            run.focus_sessions = value["focusSessions"].as_u64().unwrap_or(0);
            let delta = |key: &str| {
                let after = value["after"][key].as_u64().unwrap_or(0);
                let before = value["before"][key].as_u64().unwrap_or(0);
                after.saturating_sub(before)
            };
            run.opened_during_switches = delta("opened");
            run.started_during_switches = delta("started");
            run.tail_missed = value["tailMissed"].as_u64().unwrap_or(0);
            run.histories_unread = value["historiesUnread"].as_u64();
            run.anchor_kept = value["anchorKept"].as_bool();
            run.anchor_shift_px = value["anchorShiftPx"].as_f64();
            run.anchor_why = value["anchorWhy"].as_str().map(str::to_owned);
            let mb = |memory: &Value| memory["bytes"].as_f64().map(|b| b / (1024.0 * 1024.0));
            run.memory_ten_mb = mb(&value["memoryTen"])
                .ok_or("the run reported no memory reading with its sessions open")?;
            run.memory_ten_host_mb = value["memoryTen"]["rootBytes"]
                .as_f64()
                .map_or(0.0, |b| b / (1024.0 * 1024.0));
            run.memory_largest_mb = mb(&value["memoryLargest"]);
            run.memory_ten_each = each(&value["memoryTen"]);
            run.memory_largest_each = each(&value["memoryLargest"]);
            run.memory_ten_parts = parts(&value["memoryTen"]);
            run.memory_largest_parts = parts(&value["memoryLargest"]);
            run.renderers_ten = renderers(&value["memoryTen"]);
            run.js_heap_total_ten_mb = value["pageTen"]["jsHeapTotal"]
                .as_f64()
                .map(|b| b / (1024.0 * 1024.0));
            let heap = |page: &Value| page["jsHeapUsed"].as_f64().map(|b| b / (1024.0 * 1024.0));
            run.js_heap_ten_mb = heap(&value["pageTen"]);
            run.js_heap_largest_mb = heap(&value["pageLargest"]);
            run.nodes_ten = value["pageTen"]["nodes"].as_u64();
            run.nodes_largest = value["pageLargest"]["nodes"].as_u64();
            run.store_sizes = value["storeSizes"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[])
                .iter()
                .filter_map(|f| Some((f["field"].as_str()?.to_owned(), f["chars"].as_f64()? / 1e6)))
                .collect();
            run.largest_open_ms = value["largestOpenMs"].as_f64();
            run.largest_shown = value["largestShown"] == true;
            run.largest_id = value["largest"].as_str().map(str::to_owned);
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Every process a memory reading counted, as its program's name and MB, largest first.
fn each(memory: &Value) -> Vec<(String, f64)> {
    let mut each: Vec<(String, f64)> = memory["each"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .filter_map(|p| {
            let bytes = p["bytes"].as_f64()?;
            let name = p["name"].as_str().unwrap_or("?").to_owned();
            Some((name, bytes / (1024.0 * 1024.0)))
        })
        .collect();
    each.sort_by(|a, b| b.1.total_cmp(&a.1));
    each
}

/// A reading by the part each process plays: everything under the app that is neither a renderer
/// nor the GPU process is the rest. `None` when the build names no parts, as one before 7b.13 does.
fn parts(memory: &Value) -> Option<Parts> {
    let mb = |b: f64| b / (1024.0 * 1024.0);
    let list = memory["each"].as_array()?;
    let sum = |part: &str| -> Option<f64> {
        let mut bytes = 0.0;
        for process in list {
            if process["part"].as_str()? == part {
                bytes += process["bytes"].as_f64()?;
            }
        }
        Some(bytes)
    };
    let page = sum("renderer")?;
    let gpu = sum("gpu-process")?;
    let total = memory["bytes"].as_f64()?;
    let host = memory["rootBytes"].as_f64()?;
    Some(Parts {
        host: mb(host),
        page: mb(page),
        gpu: mb(gpu),
        rest: mb(total - host - page - gpu),
    })
}

/// Each renderer a reading counted, in MB, largest first; none for a build that names no parts.
fn renderers(memory: &Value) -> Vec<f64> {
    let mut found: Vec<f64> = memory["each"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .filter(|p| p["part"].as_str() == Some("renderer"))
        .filter_map(|p| p["bytes"].as_f64())
        .map(|bytes| bytes / (1024.0 * 1024.0))
        .collect();
    found.sort_by(|a, b| b.total_cmp(a));
    found
}

/// Every run's renderers at memory-ten as one line, `103 | 102 + 25 | ...`, or `None` when no
/// run named any. A run that says V8's heap adds it in brackets, in use of reserved, beside the
/// largest renderer, which is the page's own: `103 (15 of 22) + 25`.
pub fn renderers_line(runs: &[Run]) -> Option<String> {
    if runs.iter().all(|r| r.renderers_ten.is_empty()) {
        return None;
    }
    let each: Vec<String> = runs
        .iter()
        .map(|r| {
            let mut one: Vec<String> = r
                .renderers_ten
                .iter()
                .map(|mb| format!("{mb:.0}"))
                .collect();
            let heap = match (r.js_heap_ten_mb, r.js_heap_total_ten_mb) {
                (Some(used), Some(total)) => format!(" ({used:.0} of {total:.0})"),
                _ => String::new(),
            };
            match one.first_mut() {
                Some(page) => page.push_str(&heap),
                None => one.push(format!("-{heap}")),
            }
            one.join(" + ")
        })
        .collect();
    Some(each.join(" | "))
}

/// One memory reading of a run, with the processes it counted.
type Reading = fn(&Run) -> Option<(f64, &[(String, f64)])>;

/// The memory readings at least [`OUTLIER_FACTOR`] times their runs' median, each with every
/// process it counted (deferred from Phase 6: one run read 7 GB and nothing said why).
pub fn outliers(runs: &[Run]) -> Vec<String> {
    let readings: [(&str, Reading); 2] = [
        ("memory-ten", |r| {
            Some((r.memory_ten_mb, r.memory_ten_each.as_slice()))
        }),
        ("memory-largest", |r| {
            r.memory_largest_mb
                .map(|mb| (mb, r.memory_largest_each.as_slice()))
        }),
    ];
    let mut found = Vec::new();
    for (name, reading) in readings {
        let values: Vec<f64> = runs
            .iter()
            .filter_map(|r| reading(r).map(|(mb, _)| mb))
            .collect();
        if values.is_empty() {
            continue;
        }
        let median = summarize(&values).p50;
        for (i, run) in runs.iter().enumerate() {
            let Some((mb, each)) = reading(run) else {
                continue;
            };
            if mb >= median * OUTLIER_FACTOR {
                let list: Vec<String> = each
                    .iter()
                    .map(|(process, mb)| format!("{process} {mb:.1}"))
                    .collect();
                found.push(format!(
                    "run {} {name} {mb:.1} MB against a median of {median:.1} MB: {}",
                    i + 1,
                    list.join(", ")
                ));
            }
        }
    }
    found
}

/// What the runs got wrong apart from the budgets: a switch that parsed a transcript or started a
/// process (pillar 2), a cold open whose newest row never showed, a row that moved when earlier
/// rows came, a memory reading taken while histories were still being read, and a largest session
/// that was shown and not opened.
pub fn problems(runs: &[Run]) -> Vec<String> {
    let opened: u64 = runs.iter().map(|r| r.opened_during_switches).sum();
    let started: u64 = runs.iter().map(|r| r.started_during_switches).sum();
    let mut found = Vec::new();
    let missed: u64 = runs.iter().map(|r| r.tail_missed).sum();
    if missed > 0 {
        found.push(format!("{missed} cold opens never showed their newest row"));
    }
    let unread: u64 = runs.iter().filter_map(|r| r.histories_unread).sum();
    if unread > 0 {
        found.push(format!(
            "the memory was read with {unread} sessions' histories still being read, so it reads low"
        ));
    }
    if runs.iter().any(|r| r.histories_unread.is_none()) {
        found.push(
            "this build does not wait for the histories (before 7b.55), so memory-ten can read low"
                .to_owned(),
        );
    }
    let moved: Vec<String> = runs
        .iter()
        .filter(|r| r.anchor_kept == Some(false))
        .map(|r| match (r.anchor_shift_px, &r.anchor_why) {
            (Some(px), _) => format!("{px:.1} px"),
            (None, Some(why)) => why.clone(),
            (None, None) => "lost".to_owned(),
        })
        .collect();
    if !moved.is_empty() {
        found.push(format!(
            "the row in view moved when earlier rows came, in {} runs ({})",
            moved.len(),
            moved.join(", ")
        ));
    }
    // A largest session in a hidden project is not shown, so not opened: that is the user's
    // layout, not a failure (main says so beside the report).
    if let Some(r) = runs
        .iter()
        .find(|r| r.largest_shown && r.largest_open_ms.is_none())
    {
        found.push(format!(
            "the largest session ({}) was shown but its newest row never showed in every run",
            r.largest_id.as_deref().unwrap_or("unnamed")
        ));
    }
    if opened > 0 {
        found.push(format!(
            "the switches parsed {opened} transcripts again (pillar 2)"
        ));
    }
    if started > 0 {
        found.push(format!(
            "the switches started {started} processes (pillar 2)"
        ));
    }
    found
}

/// The session the runs timed as the worst case: the largest one shown, which a run names.
pub fn measured_largest(runs: &[Run]) -> Option<&str> {
    runs.iter()
        .find(|r| r.largest_open_ms.is_some())
        .and_then(|r| r.largest_id.as_deref())
}

/// Runs the app `runs + 1` times; the first run warms up and is dropped.
pub fn run(args: &Args) -> Result<Vec<Run>, String> {
    if !args.exe.is_file() {
        return Err(format!(
            "{} is missing; build it with `npm run tauri -- build --no-bundle` in ui/",
            args.exe.display()
        ));
    }
    let mut runs = Vec::new();
    for i in 0..=args.runs {
        let run = one(args)?;
        if i > 0 {
            runs.push(run);
        }
    }
    Ok(runs)
}

/// The app as one run starts it.
fn app_command(args: &Args) -> Command {
    let mut command = Command::new(&args.exe);
    command.env("HIVE_BENCH", "1");
    args.apart.apply(&mut command);
    if args.maximized {
        command.env("HIVE_BENCH_MAXIMIZED", "1");
    }
    if !args.largest.is_empty() {
        command.env("HIVE_BENCH_LARGEST", args.largest.join(","));
    }
    command
}

fn one(args: &Args) -> Result<Run, String> {
    let started = Instant::now();
    let mut child = app_command(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", args.exe.display()))?;
    let stdout = child.stdout.take().expect("piped above");
    let (tx, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send((Instant::now(), line)).is_err() {
                return;
            }
        }
    });
    let mut run = Run::default();
    let result = (|| -> Result<(), String> {
        loop {
            let left = RUN_TIMEOUT.saturating_sub(started.elapsed());
            let (at, line) = lines
                .recv_timeout(left)
                .map_err(|_| "the app reported nothing more before the timeout".to_owned())?;
            let launch_ms = at.duration_since(started).as_secs_f64() * 1000.0;
            if take(&mut run, &line, launch_ms)? {
                return Ok(());
            }
        }
    })();
    if result.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    result?;
    if run.launch_ms == 0.0 || run.switch_ms.is_empty() {
        return Err("the app ended without reporting a launch and its switches".into());
    }
    Ok(run)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_rank_over_ten_samples() {
        let samples: Vec<f64> = (1..=10).map(f64::from).collect();
        let s = summarize(&samples);
        assert_eq!((s.p50, s.p90, s.max), (5.0, 9.0, 10.0));
        let one = summarize(&[7.0]);
        assert_eq!((one.p50, one.p90, one.max), (7.0, 7.0, 7.0));
    }

    const INTERACTIVE: &str =
        r#"{"event":"interactive","tiles":60,"styled":true,"sinceMainMs":500.0}"#;
    const DONE: &str = r#"{"event":"done","coldOpenMs":[30.0],"tailMissed":0,"historiesUnread":0,"anchorKept":true,"anchorShiftPx":0.0,"memoryTen":{"bytes":209715200,"processes":6,"gone":0},"largest":"big","largestShown":true,"largestOpenMs":90.0,"memoryLargest":{"bytes":314572800,"processes":6,"gone":0},"switchMs":[33.0],"dragFrameMs":[16.7],"dragEngaged":true,"edgeFrameMs":[16.7],"edgeEngaged":true,"focusDragFrameMs":[16.8],"focusDragEngaged":true,"focusSessions":12,"before":{"opened":10,"started":4},"after":{"opened":10,"started":4}}"#;

    /// F10 and F15: a run counts only when its hive was styled, both drags engaged, and its
    /// switches parsed and started nothing.
    #[test]
    fn f10_f15_a_run_counts_only_when_it_rendered_dragged_and_started_nothing() {
        let mut run = Run::default();
        assert!(!take(&mut run, INTERACTIVE, 550.0).unwrap());
        assert!(take(&mut run, DONE, 0.0).unwrap());
        assert_eq!((run.launch_ms, run.tiles), (550.0, 60));
        assert_eq!(run.edge_frame_ms, [16.7]);
        assert_eq!(run.focus_drag_frame_ms, [16.8]);
        assert_eq!(run.focus_sessions, 12);
        assert_eq!(
            (run.memory_ten_mb, run.memory_largest_mb),
            (200.0, Some(300.0))
        );
        assert_eq!(run.largest_open_ms, Some(90.0));
        assert!(problems(&[run]).is_empty());

        let unstyled = INTERACTIVE.replace(r#""styled":true"#, r#""styled":false"#);
        let error = take(&mut Run::default(), &unstyled, 1.0).unwrap_err();
        assert!(error.contains("stylesheet"), "{error}");
        for (field, word) in [
            ("dragEngaged", "drag"),
            ("edgeEngaged", "edge"),
            ("focusDragEngaged", "Focus"),
        ] {
            let idle = DONE.replace(
                &format!(r#""{field}":true"#),
                &format!(r#""{field}":false"#),
            );
            let error = take(&mut Run::default(), &idle, 0.0).unwrap_err();
            assert!(error.contains(word), "{field}: {error}");
        }

        let spawned = DONE.replace(
            r#""after":{"opened":10,"started":4}"#,
            r#""after":{"opened":10,"started":5}"#,
        );
        let mut run = Run::default();
        take(&mut run, INTERACTIVE, 1.0).unwrap();
        take(&mut run, &spawned, 0.0).unwrap();
        let found = problems(&[run]);
        assert!(found.iter().any(|p| p.contains("started")), "{found:?}");
    }

    /// Phase 5a: a run counts its cold opens only when the newest row showed, and is a problem
    /// when the row in view moved as earlier rows came or the largest session was not opened.
    #[test]
    fn a_missed_tail_a_moved_row_and_an_unopened_largest_session_are_problems() {
        let read = |done: &str| {
            let mut run = Run::default();
            take(&mut run, INTERACTIVE, 1.0).unwrap();
            take(&mut run, done, 0.0).unwrap();
            run
        };
        let missed = read(&DONE.replace(r#""tailMissed":0"#, r#""tailMissed":2"#));
        let moved = read(&DONE.replace(
            r#""anchorKept":true,"anchorShiftPx":0.0"#,
            r#""anchorKept":false,"anchorShiftPx":-412.5,"anchorWhy":"the row moved""#,
        ));
        // A real hidden run opens nothing: no tile holds the session, so its open time is null.
        let hidden = read(&DONE.replace(
            r#""largest":"big","largestShown":true,"largestOpenMs":90.0"#,
            r#""largest":null,"largestShown":false,"largestOpenMs":null"#,
        ));
        assert!(problems(&[missed])[0].contains("2 cold opens"));
        // 7b.55: memory read before the histories were in read 80 MB low, and nothing said so.
        let early = read(&DONE.replace(r#""historiesUnread":0"#, r#""historiesUnread":3"#));
        assert!(problems(&[early])[0].contains("3 sessions' histories"));
        let older = read(&DONE.replace(r#""historiesUnread":0,"#, ""));
        assert!(problems(&[older])[0].contains("does not wait"));
        assert!(problems(&[moved])[0].contains("-412.5 px"));
        assert!(
            problems(std::slice::from_ref(&hidden)).is_empty(),
            "R12: a largest session in a hidden project is skipped, not a failure"
        );
        let unopened = read(&DONE.replace(r#""largestOpenMs":90.0"#, r#""largestOpenMs":null"#));
        assert!(problems(&[unopened])[0].contains("big"));
        let none = read(&DONE.replace(r#""anchorKept":true"#, r#""anchorKept":null"#));
        assert!(
            problems(&[none]).is_empty(),
            "no session to check is not a failure"
        );
        // T4 (third round): the report names the session the runs timed, not the first
        // candidate.
        let second = read(&DONE.replace(r#""largest":"big""#, r#""largest":"second""#));
        let named_not_timed =
            read(&DONE.replace(r#""largestOpenMs":90.0"#, r#""largestOpenMs":null"#));
        assert_eq!(
            measured_largest(&[hidden, named_not_timed, second]),
            Some("second")
        );
        let no_memory = DONE.replace(
            r#""memoryTen":{"bytes":209715200,"processes":6,"gone":0},"#,
            "",
        );
        let mut run = Run::default();
        assert!(
            take(&mut run, &no_memory, 0.0)
                .unwrap_err()
                .contains("memory")
        );
    }

    #[test]
    fn the_window_size_and_each_process_are_read() {
        let mut run = Run::default();
        let sized = INTERACTIVE.replace(
            r#""sinceMainMs":500.0"#,
            r#""sinceMainMs":500.0,"window":{"width":1920,"height":1009}"#,
        );
        take(&mut run, &sized, 1.0).unwrap();
        let listed = DONE.replace(
            r#""memoryTen":{"bytes":209715200,"processes":6,"gone":0}"#,
            r#""memoryTen":{"bytes":209715200,"processes":2,"gone":0,"each":[{"pid":4,"name":"hive-app.exe","bytes":41943040},{"pid":8,"name":"msedgewebview2.exe","bytes":167772160}]}"#,
        );
        take(&mut run, &listed, 0.0).unwrap();
        assert_eq!(run.window, Some((1920, 1009)));
        assert_eq!(
            run.memory_ten_each,
            [
                ("msedgewebview2.exe".to_owned(), 160.0),
                ("hive-app.exe".to_owned(), 40.0)
            ]
        );
    }

    /// 7b.13, item 104: a reading splits by the part each process plays, and a build that names
    /// no parts reports none, rather than a page of nothing.
    #[test]
    fn a_memory_reading_splits_by_the_part_each_process_plays() {
        let named = DONE.replace(
            r#""memoryTen":{"bytes":209715200,"processes":6,"gone":0}"#,
            r#""memoryTen":{"bytes":209715200,"rootBytes":41943040,"processes":5,"gone":0,"each":[{"pid":4,"name":"hive-app.exe","bytes":41943040,"part":""},{"pid":8,"name":"msedgewebview2.exe","bytes":83886080,"part":"renderer"},{"pid":9,"name":"msedgewebview2.exe","bytes":20971520,"part":"renderer"},{"pid":10,"name":"msedgewebview2.exe","bytes":41943040,"part":"gpu-process"},{"pid":11,"name":"msedgewebview2.exe","bytes":20971520,"part":"utility"}],"unused":0},"pageTen":{"jsHeapUsed":52428800,"nodes":900}"#,
        );
        let mut run = Run::default();
        take(&mut run, &named, 0.0).unwrap();
        assert_eq!(
            run.memory_ten_parts,
            Some(Parts {
                host: 40.0,
                page: 100.0,
                gpu: 40.0,
                rest: 20.0
            })
        );
        assert_eq!(run.js_heap_ten_mb, Some(50.0));
        assert_eq!(run.nodes_ten, Some(900));
        // DONE's largest reading lists no processes.
        assert_eq!(run.memory_largest_parts, None);

        // A build from before the split lists its processes with no parts.
        let older = DONE.replace(
            r#""memoryTen":{"bytes":209715200,"processes":6,"gone":0}"#,
            r#""memoryTen":{"bytes":209715200,"rootBytes":41943040,"processes":1,"gone":0,"each":[{"pid":4,"name":"hive-app.exe","bytes":41943040}]}"#,
        );
        let mut run = Run::default();
        take(&mut run, &older, 0.0).unwrap();
        assert_eq!(run.memory_ten_parts, None);
    }

    /// 7b.44: each run's renderers are listed one by one, so a second renderer shows apart from
    /// a larger one.
    #[test]
    fn each_runs_renderers_are_listed_one_by_one() {
        let two = DONE.replace(
            r#""memoryTen":{"bytes":209715200,"processes":6,"gone":0}"#,
            r#""memoryTen":{"bytes":209715200,"rootBytes":41943040,"processes":3,"gone":0,"each":[{"pid":4,"name":"hive-app.exe","bytes":41943040,"part":"host"},{"pid":8,"name":"msedgewebview2.exe","bytes":26214400,"part":"renderer"},{"pid":9,"name":"msedgewebview2.exe","bytes":107374182,"part":"renderer"}]}"#,
        );
        let mut with_two = Run::default();
        take(&mut with_two, &two, 0.0).unwrap();
        assert_eq!(with_two.renderers_ten.len(), 2);
        let mut unnamed = Run::default();
        take(&mut unnamed, DONE, 0.0).unwrap();
        assert!(unnamed.renderers_ten.is_empty());
        assert_eq!(
            renderers_line(&[unnamed, with_two]).as_deref(),
            Some("- | 102 + 25")
        );
        let heap_run = || Run {
            renderers_ten: vec![103.0],
            js_heap_ten_mb: Some(15.3),
            js_heap_total_ten_mb: Some(22.0),
            ..Run::default()
        };
        let heap = heap_run();
        let unnamed_heap = Run {
            renderers_ten: Vec::new(),
            ..heap_run()
        };
        let two = Run {
            renderers_ten: vec![103.0, 25.0],
            ..heap_run()
        };
        assert_eq!(
            renderers_line(&[heap, unnamed_heap, two]).as_deref(),
            Some("103 (15 of 22) | - (15 of 22) | 103 (15 of 22) + 25")
        );
        assert_eq!(renderers_line(&[Run::default()]), None);
    }

    /// Deferred from Phase 6: a reading far above the median is printed with its processes, and
    /// one under the bar is not.
    #[test]
    fn a_memory_reading_far_above_the_median_names_its_processes() {
        let run = |ten: f64, largest: Option<f64>| Run {
            memory_ten_mb: ten,
            memory_ten_each: vec![
                ("big.exe".to_owned(), ten - 40.0),
                ("hive-app.exe".to_owned(), 40.0),
            ],
            memory_largest_mb: largest,
            ..Run::default()
        };
        let runs = [
            run(228.0, Some(300.0)),
            run(230.0, Some(305.0)),
            run(7265.0, Some(310.0)),
            run(229.0, None),
        ];

        let found = outliers(&runs);

        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].starts_with("run 3 memory-ten 7265.0 MB against a median of 229.0 MB"),
            "{}",
            found[0]
        );
        assert!(
            found[0].contains("big.exe 7225.0, hive-app.exe 40.0"),
            "{}",
            found[0]
        );
        // The median of 200, 299 and 440 is 299; 440 is under 1.5 x 299 = 448.5.
        let under = [run(200.0, None), run(299.0, None), run(440.0, None)];
        assert_eq!(outliers(&under), Vec::<String>::new());
        assert!(outliers(&[]).is_empty());
    }

    fn args() -> Args {
        Args {
            exe: PathBuf::from("no-such-hive.exe"),
            runs: 1,
            largest: Vec::new(),
            maximized: false,
            apart: Apart {
                data: PathBuf::from("the copy"),
                profile: PathBuf::from("the profile"),
            },
        }
    }

    #[test]
    fn a_missing_app_says_how_to_build_it() {
        let error = run(&args()).err().unwrap();
        assert!(error.contains("tauri -- build"), "{error}");
    }

    #[test]
    fn a_run_keeps_apart_from_the_users_hive() {
        let command = app_command(&args());
        let envs: Vec<_> = command.get_envs().collect();
        assert!(envs.contains(&(crate::beside::DATA_VAR.as_ref(), Some("the copy".as_ref()))));
        assert!(envs.contains(&(
            crate::beside::PROFILE_VAR.as_ref(),
            Some("the profile".as_ref())
        )));
    }

    #[test]
    fn a_launchs_parts_come_from_the_pages_marks_and_the_shells_stamp() {
        let marks = serde_json::json!({"script": 120.0, "start": 150.0, "listening": 250.0,
            "overview": 300.0, "painted": 420.0, "sent": 421.0});
        let parts = launch_parts(&marks, 721.0).unwrap();
        assert_eq!(
            parts,
            LaunchParts {
                shell: 300.0,
                load: 120.0,
                mount: 30.0,
                listen: 100.0,
                overview: 50.0,
                paint: 120.0
            }
        );
        // A build whose page marks nothing, or marks out of order, gives no parts.
        assert_eq!(launch_parts(&Value::Null, 721.0), None);
        let late = serde_json::json!({"script": 320.0, "start": 150.0, "listening": 250.0,
            "overview": 300.0, "painted": 420.0, "sent": 421.0});
        assert_eq!(launch_parts(&late, 721.0), None);
        // And the line that carries them still reads as a launch.
        let mut run = Run::default();
        let line = serde_json::json!({"event": "interactive", "styled": true, "tiles": 3,
            "sinceMainMs": 721.0, "marks": marks})
        .to_string();
        assert!(!take(&mut run, &line, 740.0).unwrap());
        assert_eq!(run.launch_parts, Some(parts));
    }
}
