//! `cargo xtask`: Hive's repository tasks.
//!
//! - `gates`: the pillar gates (see [`gates`]). Exit 0 clean, 1 on a violation, 2 when any gate
//!   could not run.
//! - `synth`: a synthetic Claude data root for the bench (see [`synth`]).
//! - `record-fixtures`: re-record the CLI fixtures from the real CLI (see [`record`]).

mod gates;
mod layout;
mod record;
mod rng;
mod synth;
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
        /// Sandbox project the probes run in; defaults to Hive-sandbox beside the repository.
        #[arg(long)]
        sandbox: Option<PathBuf>,
        /// Fixture folder to write; defaults to fixtures/cli-<version>.
        #[arg(long)]
        dest: Option<PathBuf>,
        /// The CLI to record.
        #[arg(long, default_value = "claude")]
        program: String,
    },
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Command::Gates { root } => run_gates(root.unwrap_or_else(workspace_root)),
        Command::Synth {
            out,
            profile,
            seed,
            force,
        } => run_synth(out, &profile, seed, force),
        Command::RecordFixtures {
            only,
            sandbox,
            dest,
            program,
        } => {
            let repo = workspace_root();
            let sandbox = sandbox.unwrap_or_else(|| repo.join("../Hive-sandbox"));
            let args = record::Args {
                probes_dir: repo.join("tools/probes"),
                repo,
                only,
                sandbox,
                dest,
                program,
            };
            match record::run(&args) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("record-fixtures: {e}");
                    ExitCode::FAILURE
                }
            }
        }
    }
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
