//! `cargo xtask`: Hive's repository tasks.
//!
//! - `gates`: the pillar gates (see [`gates`]). Exit 0 clean, 1 on a violation, 2 when any gate
//!   could not run.

mod gates;
mod walk;

use std::path::PathBuf;
use std::process::ExitCode;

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
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Command::Gates { root } => run_gates(root.unwrap_or_else(workspace_root)),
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
