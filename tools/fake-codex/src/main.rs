//! fake-codex: stands in for `codex app-server` by replaying a recorded fixture
//! (`fixtures/codex-<version>/stream/<probe>.jsonl`), so Hive's tests never run the real Codex CLI
//! (Phase 7b.27). The replay is the library's ([`fake_codex::replay`]), shared with fake-agy.
//!
//! Hive spawns it as it would spawn `codex`, so it is configured through the environment:
//!
//! - `FAKE_CODEX_FIXTURE` (required): the stream fixture to replay.
//! - `FAKE_CODEX_PROC`: which recorded process to replay; default `main`.
//!
//! `fake-codex --version` prints the fixture folder's version as the CLI does (`codex-cli
//! 0.167.2`, from `index.json` beside `stream/`) and exits 0. Otherwise its first argument must be
//! `app-server`.

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use fake_codex::{load, replay, version};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fixture = match std::env::var_os("FAKE_CODEX_FIXTURE") {
        Some(f) => PathBuf::from(f),
        None => return fail(2, "FAKE_CODEX_FIXTURE is not set"),
    };
    if args.first().map(String::as_str) == Some("--version") {
        return match version(&fixture) {
            Ok(v) => {
                println!("codex-cli {v}");
                ExitCode::SUCCESS
            }
            Err(e) => fail(2, &e),
        };
    }
    if args.first().map(String::as_str) != Some("app-server") {
        return fail(2, &format!("fake-codex runs as app-server, not {args:?}"));
    }
    let proc_name = std::env::var("FAKE_CODEX_PROC").unwrap_or_else(|_| "main".into());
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
    eprintln!("fake-codex: {why}");
    ExitCode::from(code)
}
