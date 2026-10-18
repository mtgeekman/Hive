//! bench: times the spec's performance targets against a Claude data root, either the user's
//! real one or a `cargo xtask synth` tree.
//!
//! ```text
//! bench --root <dir> [--runs N] [--json <file>] [--check]
//! ```
//!
//! `<dir>` holds `projects/<folder>/<session>.jsonl`, as `~/.claude` does. Each scenario runs N
//! times and reports p50, p90 and max next to its budget; `--check` exits 1 when a scenario's
//! p90 or max is over budget (the CI rule). Exit 2 means the bench could not run.
//!
//! Phase 1 has no Hive code to time, so its scenarios measure the file I/O each target cannot
//! go below: the session index reads every project folder and each session's first 16 KiB
//! (where `cwd` lives), and a cold open reads at least the last MiB of the transcript. Later
//! phases replace them with `hive-core`'s index and open, then add memory and the frontend's
//! switch-to-paint marks.
//!
//! The bench only reads. Files are opened with Rust's default sharing, so a `claude` process
//! writing a transcript is never blocked.

mod scenarios;
mod stats;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use serde_json::json;

use scenarios::Scenario;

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
        "{:<20} {:>9} {:>9} {:>9} {:>9}  result",
        "scenario", "p50 ms", "p90 ms", "max ms", "budget"
    );
    for r in &results {
        println!(
            "{:<20} {:>9.2} {:>9.2} {:>9.2} {:>9.0}  {}",
            r.name,
            r.summary.p50,
            r.summary.p90,
            r.summary.max,
            r.budget_ms,
            if r.within_budget() {
                "ok"
            } else {
                "OVER BUDGET"
            }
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
    budget_ms: f64,
    samples_ms: Vec<f64>,
    summary: stats::Summary,
}

impl Outcome {
    fn within_budget(&self) -> bool {
        self.summary.p90 <= self.budget_ms && self.summary.max <= self.budget_ms
    }

    fn to_json(&self) -> serde_json::Value {
        json!({
            "name": self.name,
            "what": self.what,
            "budget_ms": self.budget_ms,
            "p50_ms": self.summary.p50,
            "p90_ms": self.summary.p90,
            "max_ms": self.summary.max,
            "within_budget": self.within_budget(),
            "samples_ms": self.samples_ms,
        })
    }
}

fn run(mut scenario: Scenario, runs: usize) -> Result<Outcome, String> {
    let mut samples = Vec::with_capacity(runs);
    let mut what = String::new();
    for _ in 0..runs {
        let started = std::time::Instant::now();
        let detail = (scenario.run)().map_err(|e| format!("{}: {e}", scenario.name))?;
        samples.push(started.elapsed().as_secs_f64() * 1000.0);
        what = format!("{} ({detail})", scenario.what);
    }
    Ok(Outcome {
        name: scenario.name,
        what,
        budget_ms: scenario.budget_ms,
        summary: stats::summarize(&samples),
        samples_ms: samples,
    })
}
