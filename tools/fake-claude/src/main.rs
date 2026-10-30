//! fake-claude: stands in for the `claude` CLI by replaying a recorded stream fixture.
//!
//! Hive's process driver spawns it exactly as it would spawn `claude`, with the real CLI
//! flags, so it is configured through the environment instead of its arguments:
//!
//! - `FAKE_CLAUDE_FIXTURE` (required): path to `fixtures/cli-<version>/stream/<probe>.jsonl`.
//! - `FAKE_CLAUDE_PROC`: which recorded process to replay (`main`, `b`, `c`); default `main`.
//! - `FAKE_CLAUDE_SPEED`: 0 (default) writes output as fast as possible; a positive number
//!   replays the recorded gaps divided by it (1 is real time).
//! - `FAKE_CLAUDE_CHECK_ARGS=1`: also require the arguments to equal the ones the recorded
//!   process ran with, from the fixture folder's `index.json`.
//!
//! `fake-claude --version` prints the fixture folder's CLI version the way the CLI does
//! (`2.1.296 (Claude Code)`, from `index.json`) and exits 0. `fake-claude agents --json`
//! prints the file `FAKE_CLAUDE_AGENTS` names, as it is, and exits 0; without the variable it
//! fails with exit code 2, which is how tests make the command fail. `fake-claude auth status`
//! does the same with the file `FAKE_CLAUDE_AUTH` names.
//!
//! It writes nothing but stdout and stderr, unless `FAKE_CLAUDE_TRANSCRIPT` and
//! `FAKE_CLAUDE_TRANSCRIPT_FROM` ask it to write the session's transcript in step with the
//! replay (`FAKE_CLAUDE_TRANSCRIPT_LAG_MS` delays each write); see [`transcript`], or
//! `FAKE_CLAUDE_TAKEN` names a file to add a line to for each line of stdin the recording
//! accepted.
//!
//! Exit codes: 0 the recording finished and stdin closed; 2 bad configuration; 3 the caller
//! strayed from the recording (wrong input, extra input, or wrong arguments); 4 stdin closed
//! while the recording still expected input; 5 an I/O error.

mod replay;
mod script;
mod transcript;

use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use std::collections::HashSet;

use serde_json::Value;

use replay::ReplayError;
use script::Dir;
use transcript::Transcript;

const EXIT_CONFIG: u8 = 2;
const EXIT_MISMATCH: u8 = 3;
const EXIT_EARLY_EOF: u8 = 4;
const EXIT_IO: u8 = 5;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, message)) => {
            eprintln!("fake-claude: {message}");
            ExitCode::from(code)
        }
    }
}

fn run() -> Result<(), (u8, String)> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["agents", "--json"] {
        return print_named_file("FAKE_CLAUDE_AGENTS");
    }
    if args == ["auth", "status"] {
        return print_named_file("FAKE_CLAUDE_AUTH");
    }
    let config = Config::from_env().map_err(|m| (EXIT_CONFIG, m))?;
    if std::env::args().nth(1).as_deref() == Some("--version") {
        let index = read_index(&config.fixture)?;
        let version = index["cli_version"]
            .as_str()
            .ok_or_else(|| (EXIT_CONFIG, "index.json records no cli_version".to_owned()))?;
        println!("{version} (Claude Code)");
        return Ok(());
    }
    let text = std::fs::read_to_string(&config.fixture).map_err(|e| {
        let shown = config.fixture.display();
        (EXIT_CONFIG, format!("cannot read fixture {shown}: {e}"))
    })?;
    let steps = script::load(&text, &config.proc_name).map_err(|m| (EXIT_CONFIG, m))?;
    if config.check_args {
        let args: Vec<String> = std::env::args().skip(1).collect();
        check_args(&config.fixture, &config.proc_name, &args)?;
    }
    let mut transcript = match transcript::Config::from_env().map_err(|m| (EXIT_CONFIG, m))? {
        None => None,
        Some(config) => {
            let stream: HashSet<String> = steps
                .iter()
                .filter(|s| s.dir == Dir::Out)
                .filter_map(|s| s.msg["uuid"].as_str().map(str::to_owned))
                .collect();
            Some(Transcript::open(&config, &stream).map_err(|m| (EXIT_CONFIG, m))?)
        }
    };
    let stdin = BufReader::new(io::stdin().lock());
    let stdout = io::stdout().lock();
    let taken = std::env::var_os("FAKE_CLAUDE_TAKEN").map(PathBuf::from);
    replay::replay(
        &steps,
        stdin,
        stdout,
        config.speed,
        transcript.as_mut(),
        taken.as_deref(),
    )
    .map_err(|e| {
        let code = match e {
            ReplayError::Mismatch { .. } | ReplayError::Unexpected { .. } => EXIT_MISMATCH,
            ReplayError::EarlyEof { .. } => EXIT_EARLY_EOF,
            ReplayError::Io(_) => EXIT_IO,
        };
        (code, e.to_string())
    })?;
    match transcript {
        Some(t) => t
            .finish()
            .map_err(|e| (EXIT_IO, format!("writing the transcript failed: {e}"))),
        None => Ok(()),
    }
}

/// `agents --json` and `auth status`: prints the file the variable `name` names, as it is.
fn print_named_file(name: &str) -> Result<(), (u8, String)> {
    let path = std::env::var_os(name).ok_or_else(|| (EXIT_CONFIG, format!("{name} is not set")))?;
    let text = std::fs::read(&path).map_err(|e| {
        let shown = Path::new(&path).display();
        (EXIT_CONFIG, format!("cannot read {shown}: {e}"))
    })?;
    io::Write::write_all(&mut io::stdout().lock(), &text).map_err(|e| (EXIT_IO, e.to_string()))
}

struct Config {
    fixture: PathBuf,
    proc_name: String,
    speed: f64,
    check_args: bool,
}

impl Config {
    fn from_env() -> Result<Self, String> {
        let fixture = std::env::var_os("FAKE_CLAUDE_FIXTURE")
            .map(PathBuf::from)
            .ok_or("FAKE_CLAUDE_FIXTURE is not set")?;
        let proc_name = std::env::var("FAKE_CLAUDE_PROC").unwrap_or_else(|_| "main".into());
        let speed = match std::env::var("FAKE_CLAUDE_SPEED") {
            Err(_) => 0.0,
            Ok(s) => match s.parse::<f64>() {
                Ok(v) if v.is_finite() && v >= 0.0 => v,
                _ => {
                    return Err(format!(
                        "FAKE_CLAUDE_SPEED must be a number >= 0, got {s:?}"
                    ));
                }
            },
        };
        let check_args = match std::env::var("FAKE_CLAUDE_CHECK_ARGS").as_deref() {
            Err(_) | Ok("") | Ok("0") => false,
            Ok("1") => true,
            Ok(other) => {
                return Err(format!(
                    "FAKE_CLAUDE_CHECK_ARGS must be 0 or 1, got {other:?}"
                ));
            }
        };
        Ok(Self {
            fixture,
            proc_name,
            speed,
            check_args,
        })
    }
}

/// Compares `args` with the arguments `index.json` recorded for this probe and process.
fn check_args(fixture: &Path, proc_name: &str, args: &[String]) -> Result<(), (u8, String)> {
    let config_err = |m: String| (EXIT_CONFIG, m);
    let probe = fixture
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| config_err(format!("cannot name the probe from {}", fixture.display())))?;
    let index = read_index(fixture)?;
    let recorded: Vec<&str> = index
        .pointer(&format!("/probes/{probe}/args/{proc_name}"))
        .and_then(Value::as_array)
        .ok_or_else(|| {
            config_err(format!(
                "index.json records no args for {probe}/{proc_name}"
            ))
        })?
        .iter()
        .map(|v| v.as_str().unwrap_or_default())
        .collect();
    if recorded != args {
        return Err((
            EXIT_MISMATCH,
            format!(
                "arguments differ from the recording\n  recorded: {recorded:?}\n  got:      {args:?}"
            ),
        ));
    }
    Ok(())
}

/// The fixture folder's `index.json`: `<folder>/stream/<probe>.jsonl` -> `<folder>/index.json`.
fn read_index(fixture: &Path) -> Result<Value, (u8, String)> {
    let config_err = |m: String| (EXIT_CONFIG, m);
    let index_path = fixture
        .parent()
        .and_then(Path::parent)
        .map(|dir| dir.join("index.json"))
        .ok_or_else(|| config_err(format!("no fixture folder above {}", fixture.display())))?;
    std::fs::read_to_string(&index_path)
        .map_err(|e| e.to_string())
        .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
        .map_err(|e| config_err(format!("cannot read {}: {e}", index_path.display())))
}
