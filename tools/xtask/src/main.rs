//! `cargo xtask`: Hive's repository tasks.
//!
//! - `gates`: the pillar gates (see [`gates`]). Exit 0 clean, 1 on a violation, 2 when any gate
//!   could not run.
//! - `synth`: a synthetic Claude data root for the bench (see [`synth`]).
//! - `record-fixtures`: re-record the CLI fixtures from the real CLI (see [`record`]).
//! - `smoke`: the real-CLI smoke script, through Hive's own driver (see [`smoke`]).
//! - `ts`: regenerate the UI's TypeScript types from hive-core (`ui/src/generated/core.ts`).
//! - `no-write`: the pillar 1 check and corpus check on a copy of real data (see [`no_write`]).
//! - `launch-bench`: the release app's launch, switch, cold-open, memory and drag timings on
//!   real data (see [`launch_bench`]).
//! - `live-bench`: the scripted run of the real app's live chat on fake-claude and of a project's
//!   terminal on the real shell (see [`live_bench`]).
//! - `promote`: put the release build in the folder the user runs Hive from (see [`beside`]).
//! - `try`: start the release build in a window of its own beside the user's Hive, for a hand
//!   check (see [`beside`]).

mod beside;
mod gates;
mod launch_bench;
mod layout;
mod live_bench;
mod no_write;
mod record;
mod rng;
mod smoke;
mod synth;
#[cfg(test)]
mod testing;
mod time;
mod walk;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "cargo xtask", about = "Hive repository tasks")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the pillar gates over Hive's shipped code.
    Gates {
        /// Repository root to scan; defaults to this workspace.
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// Write THIRD-PARTY-NOTICES.md from the licence files of what ships.
    Notices,
    /// Write a synthetic Claude data root: <out>/projects/... and <out>/synth.json.
    Synth {
        /// Output folder; it becomes the bench's --root.
        #[arg(long)]
        out: PathBuf,
        /// "measured" (the kickoff distribution, about 1.75 GB) or "small".
        #[arg(long, default_value = "measured")]
        profile: String,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Replace a previous synth output (only one carrying synth.json).
        #[arg(long)]
        force: bool,
    },
    /// Re-record fixtures/cli-<version> from the real CLI (needs its login; spends Haiku turns).
    RecordFixtures {
        /// Record only these probes (comma-separated); needs --dest.
        #[arg(long, value_delimiter = ',')]
        only: Option<Vec<String>>,
        /// Record these new probes (comma-separated) and add them to the version's fixtures,
        /// leaving the probes already recorded there untouched.
        #[arg(long, value_delimiter = ',', conflicts_with = "only")]
        add: Option<Vec<String>>,
        /// Sandbox project the probes run in; defaults to Hive-sandbox beside the repository.
        #[arg(long)]
        sandbox: Option<PathBuf>,
        /// Fixture folder to write; defaults to fixtures/cli-<version>.
        #[arg(long)]
        dest: Option<PathBuf>,
        /// The CLI to record.
        #[arg(long, default_value = "claude")]
        program: String,
        /// The local server the probes marked `"local": true` run on (7b.31), by its id in Hive's
        /// settings: they run in the environment a Hive session on it gets, its key read from
        /// Hive's Credential Manager entry. A local probe is refused without it.
        #[arg(long)]
        local: Option<String>,
    },
    /// Record `agy acp` probes into fixtures/agy-<version> (needs Antigravity's sign-in; each
    /// prompt spends the Antigravity plan).
    RecordAgy {
        /// Record only these probes (comma-separated).
        #[arg(long, value_delimiter = ',')]
        only: Option<Vec<String>>,
        /// Folder the probes run in; defaults to Hive-agy-sandbox beside the repository.
        #[arg(long)]
        sandbox: Option<PathBuf>,
        /// Fixture folder to write; defaults to fixtures/agy-<version>.
        #[arg(long)]
        dest: Option<PathBuf>,
        /// The Antigravity CLI to record.
        #[arg(long, default_value = "agy")]
        program: String,
    },
    /// Record `codex app-server` probes into fixtures/codex-<version> (needs Codex's login;
    /// each turn spends the ChatGPT plan's limits).
    RecordCodex {
        /// Record only these probes (comma-separated).
        #[arg(long, value_delimiter = ',')]
        only: Option<Vec<String>>,
        /// Folder the probes run in; defaults to Hive-codex-sandbox beside the repository.
        #[arg(long)]
        sandbox: Option<PathBuf>,
        /// Fixture folder to write; defaults to fixtures/codex-<version>.
        #[arg(long)]
        dest: Option<PathBuf>,
        /// The Codex CLI to record.
        #[arg(long, default_value = "codex")]
        program: String,
    },
    /// Smoke-test the real CLI through Hive's driver (needs its login; spends Haiku turns).
    Smoke {
        /// Sandbox project the checks run in; defaults to Hive-sandbox beside the repository.
        #[arg(long)]
        sandbox: Option<PathBuf>,
        /// The CLI to test.
        #[arg(long, default_value = "claude")]
        program: String,
        /// Run the checks on a CLI version Hive was not tested on.
        #[arg(long)]
        allow_untested: bool,
        /// Run the checks against fake-claude (build it first) replaying the committed
        /// fixtures of the newest tested version: no login, no tokens.
        #[arg(long)]
        dry_run: bool,
    },
    /// Regenerate ui/src/generated/core.ts from hive-core's types.
    Ts,
    /// Run the release app's live chat on fake-claude and a scratch root, then a project's
    /// terminal on the real shell (local only).
    LiveBench {
        /// The app to run; defaults to the workspace's release build.
        #[arg(long)]
        exe: Option<PathBuf>,
        /// The fake-claude to run; defaults to the workspace's debug build.
        #[arg(long)]
        fake: Option<PathBuf>,
        /// Fail on any step not done, any notice, a wrong decision, streaming or terminal frames
        /// over budget, or a CSP refusal other than xterm's known scrollbar style.
        #[arg(long)]
        check: bool,
    },
    /// Time the release app's launch, view switches and a drag on the real data (local only).
    LaunchBench {
        /// The app to run; defaults to the workspace's release build.
        #[arg(long)]
        exe: Option<PathBuf>,
        /// Runs counted, after one uncounted warm-up run.
        #[arg(long, default_value_t = 20)]
        runs: usize,
        /// Fail when a budgeted p90 (launch, switch, cold open, memory) is over its budget, or a
        /// check fails.
        #[arg(long)]
        check: bool,
        /// Give the window the screen's work area (the default is 1280 x 800).
        #[arg(long)]
        maximized: bool,
    },
    /// Put the release build in the folder the user runs Hive from; a Hive running there carries on
    /// with the old build until it is restarted.
    Promote {
        /// The build to put there; defaults to the workspace's release build.
        #[arg(long)]
        exe: Option<PathBuf>,
    },
    /// Start the release build beside the user's Hive, for a hand check: an ordinary window with
    /// its own WebView2 profile and a copy of their layout, settings and notes.
    Try {
        /// The app to run; defaults to the workspace's release build.
        #[arg(long)]
        exe: Option<PathBuf>,
        /// Take a new copy of the user's files first; otherwise the last check's copy is kept.
        #[arg(long)]
        fresh: bool,
    },
    /// Run hive-core over a read-only copy of a Claude data root and check nothing changed.
    NoWrite {
        /// The Claude data root to copy; defaults to the current user's.
        #[arg(long)]
        source: Option<PathBuf>,
        /// Where to put the copy (an unused folder); defaults to one in the temp folder.
        #[arg(long)]
        copy: Option<PathBuf>,
        /// Keep the copy afterwards.
        #[arg(long)]
        keep: bool,
    },
}

fn run_no_write(source: Option<PathBuf>, copy: Option<PathBuf>, keep: bool) -> ExitCode {
    let Some(source) = source.or_else(|| {
        hive_core::claude_paths::ClaudeRoot::for_current_user().map(|r| r.dir().to_owned())
    }) else {
        eprintln!("no-write: no home directory; pass --source");
        return ExitCode::from(2);
    };
    let copy = copy.unwrap_or_else(|| {
        std::env::temp_dir().join(format!("hive-no-write-{}", std::process::id()))
    });
    let started = Instant::now();
    let report = match no_write::run(&source, &copy, keep) {
        Ok(report) => report,
        Err(e) => {
            eprintln!("no-write: {e}");
            return ExitCode::from(2);
        }
    };
    println!(
        "no-write: {} files, {} projects, {} sessions, {} items, {} payloads fetched, {} patches read, {} sessions through core's state, {:.1} s",
        report.files,
        report.projects,
        report.sessions,
        report.items,
        report.payloads,
        report.patches,
        report.state_sessions,
        started.elapsed().as_secs_f64()
    );
    for line in changed_shape_lines(&hive_protocol::json::changed_shapes()) {
        println!("no-write: {line}");
    }
    for (version, count) in &report.by_version {
        println!(
            "no-write: CLI {version}: {} sessions, {} with lines Hive could not fully read",
            count.sessions, count.not_fully_read
        );
    }
    for line in &report.corpus {
        println!("corpus: {line}");
    }
    for line in report.writes.iter().chain(&report.failures) {
        eprintln!("no-write: {line}");
    }
    if report.passed() {
        println!(
            "no-write: clean ({} sessions with lines Hive could not fully read)",
            report.corpus.len()
        );
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Sessions launch-bench hands the app as worst-case candidates, largest first.
const LARGEST_CANDIDATES: usize = 5;

fn run_live_bench(args: &live_bench::Args, check: bool) -> ExitCode {
    let report = match live_bench::run(args) {
        Ok(report) => report,
        Err(e) => {
            eprintln!("live-bench: {e}");
            return ExitCode::FAILURE;
        }
    };
    for (name, done) in &report.steps {
        println!("{:<16} {}", name, if *done { "done" } else { "NOT DONE" });
    }
    println!(
        "streaming frames: {} timed, p50 {:.1} ms, p90 {:.1} ms, max {:.1} ms (budget p90 {} ms)",
        report.frame_count,
        report.frames.p50,
        report.frames.p90,
        report.frames.max,
        live_bench::STREAM_FRAME_BUDGET_MS
    );
    println!(
        "terminal frames: {} timed, p50 {:.1} ms, p90 {:.1} ms, max {:.1} ms (budget p90 {} ms)",
        report.terminal_frame_count,
        report.terminal_frames.p50,
        report.terminal_frames.p90,
        report.terminal_frames.max,
        live_bench::TERMINAL_FRAME_BUDGET_MS
    );
    println!(
        "card decision: {}",
        report.decision.as_deref().unwrap_or("none")
    );
    println!(
        "xterm scrollbar styles the CSP refused: {} (known; terminal.css carries their colours)",
        report.scrollbar_styles
    );
    let problems = live_bench::problems(&report);
    for problem in &problems {
        println!("problem: {problem}");
    }
    if check && !problems.is_empty() {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run_launch_bench(exe: PathBuf, runs: usize, check: bool, maximized: bool) -> ExitCode {
    use launch_bench::{
        COLD_OPEN_BUDGET_MS, LAUNCH_BUDGET_MS, MEMORY_BUDGET_MB, MEMORY_LARGEST_BUDGET_MB,
        SWITCH_BUDGET_MS, summarize,
    };
    // The worst case for a cold open: the largest top-level sessions on disk, largest first; the
    // bench opens the first one shown, so a hidden project does not lose the measurement.
    let largest: Vec<(String, u64)> = hive_core::claude_paths::ClaudeRoot::for_current_user()
        .map(|root| {
            let index = hive_core::index::Index::scan(&root);
            let mut sessions: Vec<(String, u64)> = index
                .projects
                .iter()
                .flat_map(|p| &p.sessions)
                .map(|s| (s.id.clone(), s.size))
                .collect();
            sessions.sort_by_key(|(_, size)| std::cmp::Reverse(*size));
            sessions.truncate(LARGEST_CANDIDATES);
            sessions
        })
        .unwrap_or_default();
    let mb = |size: u64| size as f64 / (1024.0 * 1024.0);
    if !largest.is_empty() {
        let named: Vec<String> = largest
            .iter()
            .map(|(id, size)| format!("{id} ({:.1} MB)", mb(*size)))
            .collect();
        println!(
            "worst-case candidates, largest first (the first one shown is timed): {}",
            named.join(", ")
        );
    }
    let sizes: std::collections::HashMap<String, u64> = largest.iter().cloned().collect();
    let apart = match beside::for_launch_bench() {
        Ok(apart) => apart,
        Err(e) => {
            eprintln!("launch-bench: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "on a copy of your layout, settings and notes in {}, with the WebView2 profile in {}",
        apart.data.display(),
        apart.profile.display()
    );
    let args = launch_bench::Args {
        exe,
        runs: runs.max(1),
        largest: largest.into_iter().map(|(id, _)| id).collect(),
        maximized,
        apart,
    };
    let runs = match launch_bench::run(&args) {
        Ok(runs) => runs,
        Err(e) => {
            eprintln!("launch-bench: {e}");
            return ExitCode::from(2);
        }
    };
    let flat = |pick: fn(&launch_bench::Run) -> &Vec<f64>| -> Vec<f64> {
        runs.iter().flat_map(|r| pick(r).iter().copied()).collect()
    };
    let launch: Vec<f64> = runs.iter().map(|r| r.launch_ms).collect();
    let since_main: Vec<f64> = runs.iter().map(|r| r.since_main_ms).collect();
    let part = |pick: fn(&launch_bench::LaunchParts) -> f64| -> Vec<f64> {
        runs.iter()
            .filter_map(|r| r.launch_parts.as_ref().map(pick))
            .collect()
    };
    let rows = [
        (
            "launch",
            launch,
            Some(LAUNCH_BUDGET_MS),
            "process start to the populated hive's first painted frame",
        ),
        (
            "launch-from-main",
            since_main,
            None,
            "the same from Rust's main()",
        ),
        (
            "launch-shell",
            part(|p| p.shell),
            None,
            "of that: main() to the page's navigation beginning (the shell's setup, WebView2's start)",
        ),
        (
            "launch-load",
            part(|p| p.load),
            None,
            "then to the page's script loaded and its modules run",
        ),
        (
            "launch-mount",
            part(|p| p.mount),
            None,
            "then to the store's start (React's first render and mount)",
        ),
        (
            "launch-listen",
            part(|p| p.listen),
            None,
            "then to the shell having answered every event listener the store registers",
        ),
        (
            "launch-overview",
            part(|p| p.overview),
            None,
            "then to the first overview in the store (the question, core's answer, its reading)",
        ),
        (
            "launch-paint",
            part(|p| p.paint),
            None,
            "then to the hive's painted frame",
        ),
        (
            "switch",
            flat(|r| &r.switch_ms),
            Some(SWITCH_BUDGET_MS),
            "into an open session and back, to the next painted frame",
        ),
        (
            "switch-in",
            runs.iter()
                .flat_map(|r| r.switch_ms.iter().step_by(2).copied())
                .collect(),
            None,
            "the switch's first half: the hive to the open session (bench.ts times them in turn)",
        ),
        (
            "switch-out",
            runs.iter()
                .flat_map(|r| r.switch_ms.iter().skip(1).step_by(2).copied())
                .collect(),
            None,
            "its second half: the session back to the hive",
        ),
        (
            "switch-in-render",
            flat(|r| &r.switch_in_render_ms),
            None,
            "into a session: React's render and commit, with the layout its effects force (a diagnostic loop)",
        ),
        (
            "switch-in-layout",
            flat(|r| &r.switch_in_layout_ms),
            None,
            "then the style and layout left for the next frame",
        ),
        (
            "switch-out-render",
            flat(|r| &r.switch_out_render_ms),
            None,
            "back to the hive: render and commit, with the layout they force",
        ),
        (
            "switch-out-layout",
            flat(|r| &r.switch_out_layout_ms),
            None,
            "then the style and layout left",
        ),
        (
            "cold-open",
            flat(|r| &r.cold_open_ms),
            Some(COLD_OPEN_BUDGET_MS),
            "a session's first open, to the painted frame showing its newest row",
        ),
        (
            "cold-open-largest",
            runs.iter().filter_map(|r| r.largest_open_ms).collect(),
            Some(COLD_OPEN_BUDGET_MS),
            "the same for the largest session on disk (the worst case)",
        ),
        (
            "memory-ten",
            runs.iter().map(|r| r.memory_ten_mb).collect(),
            Some(MEMORY_BUDGET_MB),
            "MB, private working set of Hive and its WebView2 processes, 10 sessions open",
        ),
        (
            "memory-ten-host",
            runs.iter().map(|r| r.memory_ten_host_mb).collect(),
            None,
            "MB, the app process's own share of memory-ten (the rest is WebView2's)",
        ),
        (
            "memory-ten-page",
            runs.iter()
                .filter_map(|r| r.memory_ten_parts.map(|p| p.page))
                .collect(),
            None,
            "MB, memory-ten's renderers: the page's heap, its document, layout and images",
        ),
        (
            "memory-ten-gpu",
            runs.iter()
                .filter_map(|r| r.memory_ten_parts.map(|p| p.gpu))
                .collect(),
            None,
            "MB, memory-ten's GPU process",
        ),
        (
            "memory-ten-rest",
            runs.iter()
                .filter_map(|r| r.memory_ten_parts.map(|p| p.rest))
                .collect(),
            None,
            "MB, memory-ten's WebView2 browser and utility processes",
        ),
        (
            "js-heap-ten",
            runs.iter().filter_map(|r| r.js_heap_ten_mb).collect(),
            None,
            "MB, V8's heap in use at memory-ten, as Chromium reports it, rounded",
        ),
        (
            "memory-largest",
            runs.iter().filter_map(|r| r.memory_largest_mb).collect(),
            Some(MEMORY_LARGEST_BUDGET_MB),
            "MB, the same with the largest session also open and read whole",
        ),
        (
            "memory-large-host",
            runs.iter()
                .filter_map(|r| r.memory_largest_parts.map(|p| p.host))
                .collect(),
            None,
            "MB, the app process's share of memory-largest",
        ),
        (
            "memory-large-page",
            runs.iter()
                .filter_map(|r| r.memory_largest_parts.map(|p| p.page))
                .collect(),
            None,
            "MB, memory-largest's renderers",
        ),
        (
            "memory-large-gpu",
            runs.iter()
                .filter_map(|r| r.memory_largest_parts.map(|p| p.gpu))
                .collect(),
            None,
            "MB, memory-largest's GPU process",
        ),
        (
            "memory-large-rest",
            runs.iter()
                .filter_map(|r| r.memory_largest_parts.map(|p| p.rest))
                .collect(),
            None,
            "MB, memory-largest's WebView2 browser and utility processes",
        ),
        (
            "js-heap-largest",
            runs.iter().filter_map(|r| r.js_heap_largest_mb).collect(),
            None,
            "MB, V8's heap in use at memory-largest",
        ),
        (
            "drag-frame",
            flat(|r| &r.drag_frame_ms),
            None,
            "frame times while a tile is dragged across the hive",
        ),
        (
            "edge-frame",
            flat(|r| &r.edge_frame_ms),
            None,
            "frame times while a drag pans the view at its edge, at the smallest zoom",
        ),
        (
            "focus-drag-frame",
            flat(|r| &r.focus_drag_frame_ms),
            None,
            "frame times while a session is dragged in the busiest project's Focus view",
        ),
    ];
    println!(
        "{} runs counted (one warm-up dropped), {} tiles, window {}, {} sessions in the Focus view dragged in",
        runs.len(),
        runs.first().map_or(0, |r| r.tiles),
        runs.first()
            .and_then(|r| r.window)
            .map_or("unknown".to_owned(), |(w, h)| format!("{w} x {h}")),
        runs.first().map_or(0, |r| r.focus_sessions)
    );
    println!(
        "{:<18}{:>9}{:>9}{:>9}{:>9}  result",
        "scenario", "p50 ms", "p90 ms", "max ms", "budget"
    );
    let mut over = false;
    for (name, samples, budget, what) in rows {
        if samples.is_empty() {
            println!("{name:<18}{:>9}  no samples ({what})", "-");
            continue;
        }
        let s = summarize(&samples);
        let result = match budget {
            Some(b) if s.p90 > b => {
                over = true;
                "OVER"
            }
            Some(_) => "ok",
            None => "reported",
        };
        let budget = budget.map_or("-".to_owned(), |b| format!("{b:.0}"));
        println!(
            "{name:<18}{:>9.1}{:>9.1}{:>9.1}{budget:>9}  {result}",
            s.p50, s.p90, s.max
        );
        println!("{:<18}{what}", "");
    }
    // The launch on one clock: each moment's median over the runs, in the order of the last run.
    if let Some(last) = runs.last().filter(|r| !r.moments.is_empty()) {
        let told: Vec<String> = last
            .moments
            .iter()
            .map(|(name, _)| {
                let at: Vec<f64> = runs
                    .iter()
                    .filter_map(|r| r.moments.iter().find(|(n, _)| n == name).map(|(_, at)| *at))
                    .collect();
                format!("{name} {:.0}", summarize(&at).p50)
            })
            .collect();
        println!(
            "the launch's moments, median ms since main(): {}",
            told.join(", ")
        );
    }
    // A slow launch's own moments, beside the medians (7b.45: a tail of slow launches, whose
    // medians said nothing of where they went).
    for (i, run) in runs.iter().enumerate() {
        if run.launch_ms > 800.0 && !run.moments.is_empty() {
            let told: Vec<String> = run
                .moments
                .iter()
                .map(|(name, at)| format!("{name} {at:.0}"))
                .collect();
            println!(
                "a slow launch, run {} ({:.0} ms; since main() {:.0}): {}",
                i + 1,
                run.launch_ms,
                run.since_main_ms,
                told.join(", ")
            );
        }
    }
    if let Some(last) = runs.last().filter(|r| !r.store_sizes.is_empty()) {
        let fields: Vec<String> = last
            .store_sizes
            .iter()
            .take(6)
            .map(|(field, chars)| format!("{field} {chars:.2}"))
            .collect();
        println!(
            "the page in the last run: {} nodes at memory-ten, {} at memory-largest; the store as JSON, in millions of characters: {}",
            last.nodes_ten.unwrap_or(0),
            last.nodes_largest.unwrap_or(0),
            fields.join(", ")
        );
    }
    let opened: u64 = runs.iter().map(|r| r.opened_during_switches).sum();
    let started: u64 = runs.iter().map(|r| r.started_during_switches).sum();
    println!(
        "pillar 2 during the switches (live tick paused): {opened} transcripts parsed, {started} processes started"
    );
    if let Some(id) = launch_bench::measured_largest(&runs) {
        let size = sizes.get(id).map_or(0.0, |s| mb(*s));
        println!("cold-open-largest and memory-largest timed session {id} ({size:.1} MB)");
    }
    if !args.largest.is_empty() && runs.iter().all(|r| !r.largest_shown) {
        println!(
            "the largest sessions are all in hidden projects, so the worst-case cold open was not measured"
        );
    }
    if let Some(line) = launch_bench::renderers_line(&runs) {
        println!("each run's renderers at memory-ten, MB: {line}");
    }
    for outlier in launch_bench::outliers(&runs) {
        println!("far from the median: {outlier}");
    }
    for problem in launch_bench::problems(&runs) {
        eprintln!("launch-bench: {problem}");
        over = true;
    }
    if check && over {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Writes the generated TypeScript; a hive-core test fails until this has run after a change.
fn run_ts() -> ExitCode {
    let path = workspace_root().join(hive_core::typescript::OUTPUT);
    let text = hive_core::typescript::typescript();
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, text));
    match written {
        Ok(()) => {
            println!("wrote {}", path.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("ts: cannot write {}: {e}", path.display());
            ExitCode::FAILURE
        }
    }
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn release_build() -> PathBuf {
    workspace_root().join(format!(
        "target/release/hive-app{}",
        std::env::consts::EXE_SUFFIX
    ))
}

fn run_promote(exe: PathBuf) -> ExitCode {
    let done = beside::program_folder().and_then(|folder| beside::promote(&exe, &folder));
    let done = match done {
        Ok(done) => done,
        Err(e) => {
            eprintln!("promote: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("{} is now this build.", done.path.display());
    if !done.replaced {
        println!("Start Hive from there from now on, and point any shortcut at it.");
    }
    if done.still_running > 0 {
        println!("A Hive that is open keeps the old build until you restart it.");
    }
    ExitCode::SUCCESS
}

fn run_try(exe: PathBuf, fresh: bool) -> ExitCode {
    if !exe.is_file() {
        eprintln!(
            "try: {} is missing; build it with `npm run tauri -- build --no-bundle` in ui/",
            exe.display()
        );
        return ExitCode::FAILURE;
    }
    let apart = match beside::for_try(fresh) {
        Ok(apart) => apart,
        Err(e) => {
            eprintln!("try: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut command = std::process::Command::new(&exe);
    apart.apply(&mut command);
    // Nothing is left attached, so a session that ran this gets its call back at once.
    let started = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Err(e) = started {
        eprintln!("try: cannot start {}: {e}", exe.display());
        return ExitCode::FAILURE;
    }
    println!(
        "Started {} as \"Hive (trying a build)\", on the files in {}.",
        exe.display(),
        apart.data.display()
    );
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Command::Gates { root } => run_gates(root.unwrap_or_else(workspace_root)),
        Command::Notices => match gates::notices::write(&workspace_root()) {
            Ok(said) => {
                println!("{said}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("notices: {e}");
                ExitCode::FAILURE
            }
        },
        Command::Ts => run_ts(),
        Command::LiveBench { exe, fake, check } => {
            let root = workspace_root();
            let exe_suffix = std::env::consts::EXE_SUFFIX;
            let args = live_bench::Args {
                exe: exe.unwrap_or_else(release_build),
                fake: fake
                    .unwrap_or_else(|| root.join(format!("target/debug/fake-claude{exe_suffix}"))),
                repo: root,
            };
            run_live_bench(&args, check)
        }
        Command::LaunchBench {
            exe,
            runs,
            check,
            maximized,
        } => run_launch_bench(exe.unwrap_or_else(release_build), runs, check, maximized),
        Command::Promote { exe } => run_promote(exe.unwrap_or_else(release_build)),
        Command::Try { exe, fresh } => run_try(exe.unwrap_or_else(release_build), fresh),
        Command::NoWrite { source, copy, keep } => run_no_write(source, copy, keep),
        Command::Synth {
            out,
            profile,
            seed,
            force,
        } => run_synth(out, &profile, seed, force),
        Command::RecordAgy {
            only,
            sandbox,
            dest,
            program,
        } => {
            let repo = workspace_root();
            let sandbox = sandbox.unwrap_or_else(|| repo.join("../Hive-agy-sandbox"));
            let args = record::agy::Args {
                probes_dir: repo.join("tools/probes/agy"),
                repo,
                only,
                sandbox,
                dest,
                program,
            };
            match record::agy::run(&args) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("record-agy: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Command::RecordCodex {
            only,
            sandbox,
            dest,
            program,
        } => {
            let repo = workspace_root();
            let sandbox = sandbox.unwrap_or_else(|| repo.join("../Hive-codex-sandbox"));
            let args = record::codex::Args {
                probes_dir: repo.join("tools/probes/codex"),
                repo,
                only,
                sandbox,
                dest,
                program,
            };
            match record::codex::run(&args) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("record-codex: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Command::RecordFixtures {
            only,
            add,
            sandbox,
            dest,
            program,
            local,
        } => {
            let repo = workspace_root();
            let sandbox = sandbox.unwrap_or_else(|| repo.join("../Hive-sandbox"));
            let args = record::Args {
                probes_dir: repo.join("tools/probes"),
                repo,
                only,
                add,
                sandbox,
                dest,
                program,
                local,
            };
            match record::run(&args) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("record-fixtures: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Command::Smoke {
            sandbox,
            program,
            allow_untested,
            dry_run,
        } => {
            let sandbox = sandbox.unwrap_or_else(|| workspace_root().join("../Hive-sandbox"));
            run_smoke(sandbox, program, allow_untested, dry_run)
        }
    }
}

fn run_smoke(sandbox: PathBuf, program: String, allow_untested: bool, dry_run: bool) -> ExitCode {
    let outcomes = (|| -> Result<_, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("cannot start a runtime: {e}"))?;
        if dry_run {
            let target = smoke::Target::Fake {
                program: built_fake_claude()?,
                fixtures: workspace_root().join("fixtures").join(format!(
                    "cli-{}",
                    hive_protocol::TESTED
                        .iter()
                        .max()
                        .expect("a tested version")
                )),
            };
            return Ok(runtime.block_on(smoke::run_checks(&target, allow_untested, &|| Ok(()))));
        }
        record::auth_status(&program)?;
        record::prepare_sandbox(&sandbox)?;
        let sandbox = record::plain_absolute(&sandbox)?;
        let target = smoke::Target::Real {
            program: program.into(),
            sandbox: sandbox.clone(),
        };
        let reset = || record::reset_sandbox(&sandbox);
        Ok(runtime.block_on(smoke::run_checks(&target, allow_untested, &reset)))
    })();
    let outcomes = match outcomes {
        Ok(outcomes) => outcomes,
        Err(e) => {
            eprintln!("smoke: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut failed = 0;
    for (name, outcome) in &outcomes {
        match outcome {
            Ok(note) => println!("smoke: PASS {name}: {note}"),
            Err(why) => {
                failed += 1;
                println!("smoke: FAIL {name}: {why}");
            }
        }
    }
    for line in changed_shape_lines(&hive_protocol::json::changed_shapes()) {
        println!("smoke: {line}");
    }
    if failed > 0 {
        eprintln!("smoke: {failed} of {} checks failed", outcomes.len());
        return ExitCode::FAILURE;
    }
    println!("smoke: all {} checks passed", outcomes.len());
    ExitCode::SUCCESS
}

/// What a run says of the fields it read as absent because their shape changed (7b.13, item 115):
/// that none did, or each one's type and how many.
fn changed_shape_lines(changed: &[(&str, u64)]) -> Vec<String> {
    if changed.is_empty() {
        return vec!["no field of a changed shape".to_owned()];
    }
    changed
        .iter()
        .map(|(field, count)| format!("{count} of a changed shape where {field} was expected"))
        .collect()
}

/// fake-claude from the build xtask runs from.
fn built_fake_claude() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find xtask itself: {e}"))?;
    let path = exe.with_file_name(format!("fake-claude{}", std::env::consts::EXE_SUFFIX));
    if !path.is_file() {
        return Err(format!(
            "{} is missing; run `cargo build -p fake-claude` first",
            path.display()
        ));
    }
    Ok(path)
}

fn run_gates(root: PathBuf) -> ExitCode {
    let report = gates::run_all(&root);
    for v in &report.violations {
        println!("{v}");
    }
    for e in &report.errors {
        eprintln!("gate could not run: {e}");
    }
    if !report.errors.is_empty() {
        println!(
            "gates: {} violation(s), {} gate(s) could not run",
            report.violations.len(),
            report.errors.len()
        );
        ExitCode::from(2)
    } else if !report.violations.is_empty() {
        println!("gates: {} violation(s)", report.violations.len());
        ExitCode::from(1)
    } else {
        println!("gates: clean ({} gates)", gates::GATE_COUNT);
        ExitCode::SUCCESS
    }
}

fn run_synth(out: PathBuf, profile: &str, seed: u64, force: bool) -> ExitCode {
    let Some(p) = synth::profile(profile) else {
        eprintln!("synth: unknown profile {profile:?}; use measured or small");
        return ExitCode::from(2);
    };
    let started = Instant::now();
    match synth::run(&out, &p, seed, force) {
        Err(e) => {
            eprintln!("synth: {e}");
            ExitCode::FAILURE
        }
        Ok(s) => {
            let mb = |b: u64| b as f64 / 1e6;
            println!(
                "synth: {} projects, {} sessions, {} subagent files, {:.1} MB in {:.1} s",
                s.projects,
                s.sessions,
                s.subagent_files,
                mb(s.total_bytes),
                started.elapsed().as_secs_f64()
            );
            println!(
                "synth: top-level sizes p50 {:.2} MB, p90 {:.2} MB, p99 {:.2} MB, max {:.2} MB",
                mb(synth::percentile(&s.sizes, 50.0)),
                mb(synth::percentile(&s.sizes, 90.0)),
                mb(synth::percentile(&s.sizes, 99.0)),
                mb(*s.sizes.last().unwrap_or(&0))
            );
            println!(
                "synth: projects tree at {}",
                synth::projects_dir(&out).display()
            );
            ExitCode::SUCCESS
        }
    }
}

#[cfg(test)]
mod changed_shapes {
    use super::changed_shape_lines;

    #[test]
    fn a_run_says_that_none_did_or_which_and_how_many() {
        assert_eq!(
            changed_shape_lines(&[]),
            ["no field of a changed shape".to_owned()]
        );
        assert_eq!(
            changed_shape_lines(&[("alloc::string::String", 2), ("u64", 1)]),
            [
                "2 of a changed shape where alloc::string::String was expected".to_owned(),
                "1 of a changed shape where u64 was expected".to_owned(),
            ]
        );
    }
}
