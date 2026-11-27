//! fake-agy: stands in for Google's Antigravity CLI (`agy acp`) by replaying a recorded fixture
//! (`fixtures/agy-<version>/stream/<probe>.jsonl`), so Hive's tests never run the real CLI
//! (Phase 7b.38). The replay is fake-codex's ([`fake_codex::replay`]): ACP is JSON-RPC too.
//!
//! Configured through the environment, as Hive spawns it as it would spawn `agy`:
//!
//! - `FAKE_AGY_FIXTURE` (required): the stream fixture to replay.
//! - `FAKE_AGY_PROC`: which recorded process to replay; default `main`.
//!
//! `fake-agy --version` prints the fixture folder's version as the CLI does (`1.5.18`, from
//! `index.json` beside `stream/`) and exits 0. Otherwise its first argument must be `acp`, and
//! `--disable-telemetry` must be among the rest (the spec's amendment of 2026-11-27), so a Hive
//! that started `agy` without it fails its tests.

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use fake_codex::{load, replay, version};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fixture = match std::env::var_os("FAKE_AGY_FIXTURE") {
        Some(f) => PathBuf::from(f),
        None => return fail(2, "FAKE_AGY_FIXTURE is not set"),
    };
    if args.first().map(String::as_str) == Some("--version") {
        return match version(&fixture) {
            Ok(v) => {
                println!("{v}");
                ExitCode::SUCCESS
            }
            Err(e) => fail(2, &e),
        };
    }
    if args.first().map(String::as_str) != Some("acp") {
        return fail(2, &format!("fake-agy runs as acp, not {args:?}"));
    }
    if !args.iter().any(|a| a == "--disable-telemetry") {
        return fail(2, "agy was started without --disable-telemetry");
    }
    let proc_name = std::env::var("FAKE_AGY_PROC").unwrap_or_else(|_| "main".into());
    let rows = match load(&fixture, &proc_name) {
        Ok(rows) => rows,
        Err(e) => return fail(2, &e),
    };
    match replay(&rows, io::stdin().lock(), io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, why)) => fail(code, &why),
    }
}

fn fail(code: u8, why: &str) -> ExitCode {
    eprintln!("fake-agy: {why}");
    ExitCode::from(code)
}
