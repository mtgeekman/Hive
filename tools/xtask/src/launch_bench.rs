//! `cargo xtask launch-bench`: starts the release app in its bench mode (`HIVE_BENCH=1`) on the
//! user's real data, several times, and reports what the spec's targets name: launch to an
//! interactive Hive view (from starting the process to the first painted frame of the populated
//! hive, as the UI reports it), switches between views already in memory (to the next painted
//! frame), plus cold opens and frame times during a drag for reference. `--check` fails when the
//! launch or switch p90 breaks its budget. Local only: CI runners have no desktop session.
//!
//! The first run is not counted: it warms the WebView2 profile and the file cache, as the Phase 0
//! measurement of the empty shell did.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Spec Performance targets.
pub const LAUNCH_BUDGET_MS: f64 = 800.0;
pub const SWITCH_BUDGET_MS: f64 = 50.0;
/// How long one run may take before it is killed.
const RUN_TIMEOUT: Duration = Duration::from_secs(120);

pub struct Args {
    pub exe: PathBuf,
    pub runs: usize,
}

/// What one run reported.
#[derive(Default)]
pub struct Run {
    pub launch_ms: f64,
    pub since_main_ms: f64,
    pub tiles: u64,
    pub cold_open_ms: Vec<f64>,
    pub switch_ms: Vec<f64>,
    pub drag_frame_ms: Vec<f64>,
    /// Frame times while a drag held the view panning at its edge, at the smallest zoom.
    pub edge_frame_ms: Vec<f64>,
    /// Transcripts parsed and processes started during the switches (the live tick is paused).
    pub opened_during_switches: u64,
    pub started_during_switches: u64,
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
            run.tiles = value["tiles"].as_u64().unwrap_or(0);
            Ok(false)
        }
        Some("done") => {
            if value["dragEngaged"] != true {
                return Err("the drag across the hive did not engage".into());
            }
            if value["edgeEngaged"] != true {
                return Err("the drag at the edge did not pan the view".into());
            }
            let numbers = |key: &str| -> Vec<f64> {
                let list = value[key].as_array().map(Vec::as_slice).unwrap_or(&[]);
                list.iter().filter_map(Value::as_f64).collect()
            };
            run.cold_open_ms = numbers("coldOpenMs");
            run.switch_ms = numbers("switchMs");
            run.drag_frame_ms = numbers("dragFrameMs");
            run.edge_frame_ms = numbers("edgeFrameMs");
            let delta = |key: &str| {
                let after = value["after"][key].as_u64().unwrap_or(0);
                let before = value["before"][key].as_u64().unwrap_or(0);
                after.saturating_sub(before)
            };
            run.opened_during_switches = delta("opened");
            run.started_during_switches = delta("started");
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Pillar 2 across the runs: a switch must parse no transcript and start no process.
pub fn problems(runs: &[Run]) -> Vec<String> {
    let opened: u64 = runs.iter().map(|r| r.opened_during_switches).sum();
    let started: u64 = runs.iter().map(|r| r.started_during_switches).sum();
    let mut found = Vec::new();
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

fn one(args: &Args) -> Result<Run, String> {
    let started = Instant::now();
    let mut child = Command::new(&args.exe)
        .env("HIVE_BENCH", "1")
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
    const DONE: &str = r#"{"event":"done","coldOpenMs":[30.0],"switchMs":[33.0],"dragFrameMs":[16.7],"dragEngaged":true,"edgeFrameMs":[16.7],"edgeEngaged":true,"before":{"opened":10,"started":4},"after":{"opened":10,"started":4}}"#;

    /// F10 and F15: a run counts only when its hive was styled, both drags engaged, and its
    /// switches parsed and started nothing.
    #[test]
    fn f10_f15_a_run_counts_only_when_it_rendered_dragged_and_started_nothing() {
        let mut run = Run::default();
        assert!(!take(&mut run, INTERACTIVE, 550.0).unwrap());
        assert!(take(&mut run, DONE, 0.0).unwrap());
        assert_eq!((run.launch_ms, run.tiles), (550.0, 60));
        assert_eq!(run.edge_frame_ms, [16.7]);
        assert!(problems(&[run]).is_empty());

        let unstyled = INTERACTIVE.replace(r#""styled":true"#, r#""styled":false"#);
        let error = take(&mut Run::default(), &unstyled, 1.0).unwrap_err();
        assert!(error.contains("stylesheet"), "{error}");
        for (field, word) in [("dragEngaged", "drag"), ("edgeEngaged", "edge")] {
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

    #[test]
    fn a_missing_app_says_how_to_build_it() {
        let args = Args {
            exe: PathBuf::from("no-such-hive.exe"),
            runs: 1,
        };
        let error = run(&args).err().unwrap();
        assert!(error.contains("tauri -- build"), "{error}");
    }
}
