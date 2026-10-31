//! bench: times the spec's performance targets against a Claude data root, either the user's
//! real one or a `cargo xtask synth` tree.
//!
//! ```text
//! bench --root <dir> [--runs N] [--json <file>] [--check]
//! ```
//!
//! `<dir>` holds `projects/<folder>/<session>.jsonl`, as `~/.claude` does. Each scenario runs N
//! times and reports p50, p90 and max next to its budget, and the peak heap it used; `--check`
//! exits 1 when a scenario's p90 or max is over budget (the CI rule). A scenario with no budget
//! is reported only. Exit 2 means the bench could not run.
//!
//! The scenarios time `hive-core` itself (see [`scenarios`]): the session index and layout,
//! the cold open of the p90 and the largest transcript, the largest transcript's whole
//! history, the live tick's rescan (with nothing changed, and with the newest sessions grown)
//! and the Focus view's first read of a project (the busiest, and the one holding the largest
//! transcript), and what a session's calls sheet, right panel and thumbnails fetch (the largest
//! transcript's calls and facts, the heaviest tool result's images; each reads its session once,
//! untimed, before its runs: `Scenario::warm_up`). The frontend's own marks (launch, switches,
//! drags in the real window) are `cargo xtask launch-bench`.
//!
//! The bench only reads. Files are opened with Rust's default sharing, so a `claude` process
//! writing a transcript is never blocked.

mod alloc;
mod scenarios;
mod stats;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use serde_json::json;

use scenarios::Scenario;

#[global_allocator]
static ALLOC: alloc::Counting = alloc::Counting;

#[derive(Parser)]
#[command(
    name = "bench",
    about = "Time Hive's performance targets on a Claude data root"
)]
struct Cli {
    /// Claude data root: the folder holding projects/ (for real data, ~/.claude).
    #[arg(long)]
    root: PathBuf,
    /// Timed runs per scenario.
    #[arg(long, default_value_t = 10)]
    runs: usize,
    /// Also write the report as JSON to this file.
    #[arg(long)]
    json: Option<PathBuf>,
    /// Exit 1 when any scenario's p90 or max is over its budget.
    #[arg(long)]
    check: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if cli.runs == 0 {
        eprintln!("bench: --runs must be at least 1");
        return ExitCode::from(2);
    }
    let scenarios = match scenarios::all(&cli.root) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("bench: {e}");
            return ExitCode::from(2);
        }
    };
    let mut results = Vec::new();
    for scenario in scenarios {
        match run(scenario, cli.runs) {
            Ok(r) => results.push(r),
            Err(e) => {
                eprintln!("bench: {e}");
                return ExitCode::from(2);
            }
        }
    }

    println!(
        "{:<20} {:>9} {:>9} {:>9} {:>9} {:>9}  result",
        "scenario", "p50 ms", "p90 ms", "max ms", "budget", "peak MB"
    );
    for r in &results {
        let budget = r.budget_ms.map_or("-".to_owned(), |b| format!("{b:.0}"));
        let result = match (r.budget_ms, r.within_budget()) {
            (None, _) => "reported",
            (Some(_), true) => "ok",
            (Some(_), false) => "OVER BUDGET",
        };
        println!(
            "{:<20} {:>9.2} {:>9.2} {:>9.2} {:>9} {:>9.1}  {result}",
            r.name, r.summary.p50, r.summary.p90, r.summary.max, budget, r.peak_heap_mb
        );
        println!("{:<20} {}", "", r.what);
    }

    if let Some(path) = &cli.json {
        let report = json!({
            "root": cli.root.display().to_string(),
            "runs": cli.runs,
            "scenarios": results.iter().map(Outcome::to_json).collect::<Vec<_>>(),
        });
        let text = serde_json::to_string_pretty(&report).expect("report serializes") + "\n";
        if let Err(e) = std::fs::write(path, text) {
            eprintln!("bench: cannot write {}: {e}", path.display());
            return ExitCode::from(2);
        }
    }

    let over: Vec<&str> = results
        .iter()
        .filter(|r| !r.within_budget())
        .map(|r| r.name)
        .collect();
    if cli.check && !over.is_empty() {
        eprintln!("bench: over budget: {}", over.join(", "));
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

struct Outcome {
    name: &'static str,
    what: String,
    budget_ms: Option<f64>,
    samples_ms: Vec<f64>,
    summary: stats::Summary,
    /// The most heap any run held above what was live when it started.
    peak_heap_mb: f64,
}

impl Outcome {
    fn within_budget(&self) -> bool {
        self.budget_ms
            .is_none_or(|b| self.summary.p90 <= b && self.summary.max <= b)
    }

    fn to_json(&self) -> serde_json::Value {
        json!({
            "name": self.name,
            "what": self.what,
            "budget_ms": self.budget_ms,
            "p50_ms": self.summary.p50,
            "p90_ms": self.summary.p90,
            "max_ms": self.summary.max,
            "peak_heap_mb": self.peak_heap_mb,
            "within_budget": self.within_budget(),
            "samples_ms": self.samples_ms,
        })
    }
}

fn run(mut scenario: Scenario, runs: usize) -> Result<Outcome, String> {
    let mut samples = Vec::with_capacity(runs);
    let mut what = String::new();
    let mut peak = 0;
    if scenario.warm_up {
        (scenario.run)().map_err(|e| format!("{}: {e}", scenario.name))?;
    }
    for _ in 0..runs {
        alloc::reset_peak();
        let before = alloc::current();
        let started = std::time::Instant::now();
        let detail = (scenario.run)().map_err(|e| format!("{}: {e}", scenario.name))?;
        samples.push(started.elapsed().as_secs_f64() * 1000.0);
        peak = peak.max(alloc::peak().saturating_sub(before));
        what = format!("{} ({detail})", scenario.what);
    }
    Ok(Outcome {
        name: scenario.name,
        what,
        budget_ms: scenario.budget_ms,
        summary: stats::summarize(&samples),
        samples_ms: samples,
        peak_heap_mb: peak as f64 / 1e6,
    })
}
