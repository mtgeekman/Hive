//! `cargo xtask live-bench`: the scripted run of the real app that the chat verifier names
//! (decided at the Phase 5 open): the release app in its bench mode's live scenario, against
//! fake-claude and a scratch Claude root, so no tokens are spent and none of the user's Claude
//! data is read or touched. The app's bench script drives two new sessions through the real
//! window (a long reply streaming, stopped with Esc, then another message; a permission card
//! answered with a click; from Phase 7, the project's terminal: Ctrl+` starts the real shell in
//! the project's folder, a pasted command prints thousands of lines, End ends it) and reports
//! each step, the frame times while the reply streamed and while the terminal printed, any notice
//! shown, and anything the page's CSP refused. This covers the shell's glue between the UI and the
//! session engine and the terminal, which no CI test reaches. The app's window opens without the
//! focus, cannot be activated and stays below the other windows (`src-tauri/src/bench.rs`). Local
//! only: CI runners have no desktop session.
//!
//! The scratch root is `%LOCALAPPDATA%\Hive\bench-live`, Hive's own cache folder (pillar 1),
//! made afresh on every run. The app has the benches' WebView2 profile, so it runs beside any Hive
//! the user has open (see [`crate::beside`]).

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::beside;
use crate::launch_bench::{Summary, summarize};
use crate::layout::folder_name;

/// A frame while the reply streams, at p90: three 60 Hz frames.
pub const STREAM_FRAME_BUDGET_MS: f64 = 50.0;
/// A frame while the terminal prints, at p90: the same three frames.
pub const TERMINAL_FRAME_BUDGET_MS: f64 = 50.0;
const RUN_TIMEOUT: Duration = Duration::from_secs(150);

/// The steps the scenario reports, each true once it happened.
pub const STEPS: &[(&str, &str)] = &[
    ("sentA", "the first message was sent"),
    ("streamed", "the reply streamed into the window"),
    ("stopped", "Esc stopped the turn and its rows landed"),
    ("stayedInChat", "Esc stayed in the chat while a turn ran"),
    ("sentAfter", "the next message was sent"),
    ("after", "the next reply landed"),
    ("sentB", "the second session's message was sent"),
    ("cardShown", "the permission card showed"),
    ("answered", "Allow once answered it and the turn ended"),
    ("terminalStarted", "Ctrl+` started the project's terminal"),
    ("terminalDrawn", "the terminal drew with WebGL"),
    (
        "terminalPrinted",
        "a pasted command's output reached the screen",
    ),
    ("terminalEnded", "End ended the terminal"),
];

pub struct Args {
    pub exe: PathBuf,
    pub fake: PathBuf,
    pub repo: PathBuf,
}

/// What the scenario reported.
pub struct Report {
    pub steps: Vec<(&'static str, bool)>,
    pub frames: Summary,
    pub frame_count: usize,
    pub terminal_frames: Summary,
    pub terminal_frame_count: usize,
    pub decision: Option<String>,
    pub notices: Vec<String>,
    /// What the page's CSP refused, each as its directive and what was blocked.
    pub refused: Vec<String>,
    /// How many times the CSP refused xterm.js's scrollbar theme `<style>`: known and harmless
    /// (terminal.css carries those colours), so reported, not a problem.
    pub scrollbar_styles: u64,
}

/// Why the run fails: a step that did not happen, a notice, a wrong decision, streaming or
/// terminal frames over budget, or anything the CSP refused.
pub fn problems(report: &Report) -> Vec<String> {
    let mut out: Vec<String> = report
        .steps
        .iter()
        .filter(|(_, done)| !done)
        .map(|(name, _)| {
            let what = STEPS
                .iter()
                .find(|(n, _)| n == name)
                .map_or(*name, |(_, w)| w);
            format!("not done: {what}")
        })
        .collect();
    out.extend(report.notices.iter().map(|n| format!("notice: {n}")));
    out.extend(
        report
            .refused
            .iter()
            .map(|r| format!("the CSP refused: {r}")),
    );
    if report.decision.as_deref() != Some("allowed") {
        out.push(format!(
            "the card's decision was {:?}, not allowed",
            report.decision
        ));
    }
    if report.frame_count == 0 {
        out.push("no frames were timed while the reply streamed".into());
    } else if report.frames.p90 > STREAM_FRAME_BUDGET_MS {
        out.push(format!(
            "streaming frames p90 {:.1} ms, over {STREAM_FRAME_BUDGET_MS} ms",
            report.frames.p90
        ));
    }
    if report.terminal_frame_count == 0 {
        out.push("no frames were timed while the terminal printed".into());
    } else if report.terminal_frames.p90 > TERMINAL_FRAME_BUDGET_MS {
        out.push(format!(
            "terminal frames p90 {:.1} ms, over {TERMINAL_FRAME_BUDGET_MS} ms",
            report.terminal_frames.p90
        ));
    }
    out
}

/// The frame times under `key`, summarized, and how many there were.
fn frame_times(line: &Value, key: &str) -> (Summary, usize) {
    let frames: Vec<f64> = line[key]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    let summary = if frames.is_empty() {
        Summary {
            p50: 0.0,
            p90: 0.0,
            max: 0.0,
        }
    } else {
        summarize(&frames)
    };
    (summary, frames.len())
}

fn strings(line: &Value, key: &str) -> Vec<String> {
    line[key]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Reads the scenario's `live` line.
pub fn read(line: &Value) -> Result<Report, String> {
    if line["event"] != "live" {
        return Err(format!("not the live line: {line}"));
    }
    let steps = STEPS
        .iter()
        .map(|(name, _)| (*name, line[*name] == true))
        .collect();
    let (frames, frame_count) = frame_times(line, "frameMs");
    let (terminal_frames, terminal_frame_count) = frame_times(line, "terminalFrameMs");
    Ok(Report {
        steps,
        frames,
        frame_count,
        terminal_frames,
        terminal_frame_count,
        decision: line["decision"].as_str().map(str::to_owned),
        notices: strings(line, "notices"),
        refused: strings(line, "refused"),
        scrollbar_styles: line["scrollbarStyles"].as_u64().unwrap_or(0),
    })
}

/// Runs the scenario once.
pub fn run(args: &Args) -> Result<Report, String> {
    for (what, path) in [("the app", &args.exe), ("fake-claude", &args.fake)] {
        if !path.is_file() {
            return Err(format!(
                "{what} is missing at {}; build the app with `npm run tauri -- build --no-bundle` in ui/ \
                 and fake-claude with `cargo build -p fake-claude`",
                path.display()
            ));
        }
    }
    let scratch = Scratch::make(&scratch_base())?;
    let fixtures = args.repo.join("fixtures").join("cli-2.1.296");
    let replay = |probe: &str| -> Result<String, String> {
        let stream = fixtures.join("stream").join(format!("{probe}.jsonl"));
        let transcript = only_transcript(&fixtures.join("transcripts").join(probe))?;
        Ok(format!("{}>{}", stream.display(), transcript.display()))
    };
    let replays = [replay("p15b")?, replay("p11-permission-allow")?].join(";");

    let started = Instant::now();
    let mut child = app_command(
        args,
        &scratch,
        &replays,
        &fixtures,
        &beside::bench_profile(),
    )
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .spawn()
    .map_err(|e| format!("cannot start {}: {e}", args.exe.display()))?;
    let stdout = child.stdout.take().expect("piped above");
    let (tx, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                return;
            }
        }
    });
    let result = (|| -> Result<Report, String> {
        loop {
            let left = RUN_TIMEOUT.saturating_sub(started.elapsed());
            let line = lines
                .recv_timeout(left)
                .map_err(|_| "the app reported no live result before the timeout".to_owned())?;
            let Ok(value) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if value["event"] == "live" {
                return read(&value);
            }
        }
    })();
    if result.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    result
}

/// The folder made afresh for each run.
pub fn scratch_base() -> PathBuf {
    beside::local_hive().join("bench-live")
}

/// The app as the run starts it.
fn app_command(
    args: &Args,
    scratch: &Scratch,
    replays: &str,
    fixtures: &Path,
    profile: &Path,
) -> Command {
    let mut command = Command::new(&args.exe);
    command
        .env("HIVE_BENCH", "1")
        .env("HIVE_BENCH_SCENARIO", "live")
        .env("HIVE_BENCH_ROOT", &scratch.claude)
        .env("HIVE_BENCH_LAYOUT", &scratch.layout)
        .env("HIVE_BENCH_TRANSCRIPTS", &scratch.project)
        .env("HIVE_BENCH_REPLAYS", replays)
        .env("HIVE_CLAUDE", &args.fake)
        .env(beside::PROFILE_VAR, profile)
        // For `--version`, `agents --json` and `auth status`, which every fake-claude answers.
        .env(
            "FAKE_CLAUDE_FIXTURE",
            fixtures.join("stream").join("p15b.jsonl"),
        )
        .env("FAKE_CLAUDE_AGENTS", &scratch.agents)
        .env("FAKE_CLAUDE_AUTH", &scratch.auth)
        // Real-time pacing, so the reply streams as the CLI streamed it; rows land 100 ms late.
        .env("FAKE_CLAUDE_SPEED", "1")
        .env("FAKE_CLAUDE_TRANSCRIPT_LAG_MS", "100");
    command
}

/// The scratch Claude root: one project, holding one short session, whose folder is where the
/// sessions run.
struct Scratch {
    claude: PathBuf,
    layout: PathBuf,
    project: PathBuf,
    agents: PathBuf,
    auth: PathBuf,
}

impl Scratch {
    fn make(base: &Path) -> Result<Self, String> {
        let io = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
        if base.exists() {
            std::fs::remove_dir_all(base).map_err(|e| io(base, e))?;
        }
        let work = base.join("work");
        let claude = base.join("claude");
        let layout = base.join("layout");
        let cwd = work.to_string_lossy().into_owned();
        let project = claude.join("projects").join(folder_name(&cwd));
        for dir in [&work, &layout, &project] {
            std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
        }
        let seed = "00000000-0000-4000-8000-00000000be0c";
        let lines = [
            json!({"type": "user", "uuid": "seed-u", "parentUuid": null, "isSidechain": false,
                   "cwd": cwd, "sessionId": seed, "timestamp": "2026-10-20T10:00:00.000Z",
                   "message": {"role": "user", "content": "The live bench's project."}}),
            json!({"type": "assistant", "uuid": "seed-a", "parentUuid": "seed-u", "isSidechain": false,
                   "cwd": cwd, "sessionId": seed, "timestamp": "2026-10-20T10:00:01.000Z",
                   "message": {"id": "msg_seed", "role": "assistant", "model": "claude-haiku-5-5",
                               "content": [{"type": "text", "text": "Ready."}]}}),
        ];
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        let file = project.join(format!("{seed}.jsonl"));
        std::fs::write(&file, text).map_err(|e| io(&file, e))?;
        let agents = base.join("agents.json");
        std::fs::write(&agents, "[]").map_err(|e| io(&agents, e))?;
        let auth = base.join("auth.json");
        std::fs::write(&auth, r#"{"loggedIn": true, "authMethod": "claude.ai"}"#)
            .map_err(|e| io(&auth, e))?;
        Ok(Self {
            claude,
            layout,
            project,
            agents,
            auth,
        })
    }
}

/// The one session transcript a probe recorded.
/// The one recorded transcript in a probe's folder.
pub fn only_transcript(dir: &Path) -> Result<PathBuf, String> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    match found.len() {
        1 => Ok(found.remove(0)),
        n => Err(format!("{} holds {n} transcripts, not one", dir.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_has_the_profile_it_is_given() {
        let dir = tempfile::tempdir().unwrap();
        let scratch = Scratch::make(dir.path()).unwrap();
        let args = Args {
            exe: PathBuf::from("hive"),
            fake: PathBuf::from("fake"),
            repo: PathBuf::from("repo"),
        };
        let command = app_command(
            &args,
            &scratch,
            "",
            Path::new("fixtures"),
            Path::new("the profile"),
        );
        let envs: Vec<_> = command.get_envs().collect();
        assert!(envs.contains(&(beside::PROFILE_VAR.as_ref(), Some("the profile".as_ref()))));
    }

    fn line(patch: Value) -> Value {
        let mut all = json!({"event": "live", "frameMs": [16.7, 16.6, 17.0], "decision": "allowed",
                             "notices": [], "terminalFrameMs": [16.7, 16.8], "refused": []});
        for (name, _) in STEPS {
            all[*name] = json!(true);
        }
        for (k, v) in patch.as_object().unwrap() {
            all[k] = v.clone();
        }
        all
    }

    #[test]
    fn a_run_where_every_step_happened_has_no_problems() {
        let report = read(&line(json!({}))).unwrap();
        assert_eq!(problems(&report), Vec::<String>::new());
        assert_eq!(report.frame_count, 3);
    }

    #[test]
    fn each_failure_is_named() {
        let report = read(&line(json!({
            "cardShown": false, "decision": "denied", "notices": ["The claude process ended"],
            "frameMs": [80.0, 90.0, 100.0]
        })))
        .unwrap();
        let found = problems(&report);
        assert!(
            found
                .iter()
                .any(|p| p == "not done: the permission card showed"),
            "{found:?}"
        );
        assert!(found.iter().any(|p| p.contains("not allowed")), "{found:?}");
        assert!(
            found
                .iter()
                .any(|p| p == "notice: The claude process ended"),
            "{found:?}"
        );
        assert!(found.iter().any(|p| p.contains("over 50")), "{found:?}");
        let silent = read(&line(json!({"frameMs": []}))).unwrap();
        assert!(problems(&silent).iter().any(|p| p.contains("no frames")));
        assert!(read(&json!({"event": "interactive"})).is_err());
    }

    #[test]
    fn the_terminal_steps_frames_and_the_csp_are_checked() {
        let report = read(&line(json!({
            "terminalDrawn": false, "terminalFrameMs": [70.0, 80.0, 90.0],
            "refused": ["style-src-elem inline"]
        })))
        .unwrap();
        let found = problems(&report);
        assert!(
            found
                .iter()
                .any(|p| p == "not done: the terminal drew with WebGL"),
            "{found:?}"
        );
        assert!(
            found.iter().any(|p| p.starts_with("terminal frames p90")),
            "{found:?}"
        );
        assert!(
            found
                .iter()
                .any(|p| p == "the CSP refused: style-src-elem inline"),
            "{found:?}"
        );
        let silent = read(&line(json!({"terminalFrameMs": []}))).unwrap();
        assert!(
            problems(&silent)
                .iter()
                .any(|p| p.contains("while the terminal printed"))
        );
    }

    #[test]
    fn the_scratch_root_holds_one_project_with_one_session() {
        let tmp = tempfile::tempdir().unwrap();
        let scratch = Scratch::make(&tmp.path().join("bench-live")).unwrap();
        let root = hive_core::claude_paths::ClaudeRoot::at(scratch.claude.clone());
        let index = hive_core::index::Index::scan(&root);
        assert_eq!(index.projects.len(), 1);
        let project = &index.projects[0];
        assert_eq!(project.sessions.len(), 1);
        let work = tmp.path().join("bench-live").join("work");
        assert_eq!(
            project.path.as_deref(),
            Some(work.to_string_lossy().as_ref())
        );
        // A second make starts afresh.
        std::fs::write(scratch.project.join("extra.jsonl"), "{}\n").unwrap();
        let again = Scratch::make(&tmp.path().join("bench-live")).unwrap();
        assert_eq!(std::fs::read_dir(&again.project).unwrap().count(), 1);
    }
}
