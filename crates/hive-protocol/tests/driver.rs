//! The driver against fake-claude: every recorded process replayed end to end through
//! spawn, the encoder, the stdin writer, the stdout reader, control correlation and exit; plus
//! kills, shutdowns, stderr and the automatic answer to an unsupported CLI request.
//!
//! fake-claude runs with `FAKE_CLAUDE_CHECK_ARGS=1`, so the driver's arguments must equal the
//! recorded ones, and it exits non-zero the moment Hive's stdin strays from the recording.

mod common;

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hive_protocol::auth::{self, Login};
use hive_protocol::driver::{self, ChildEventKind, run_cli};
use hive_protocol::event::System;
use hive_protocol::version::detect;
use hive_protocol::{
    Answer, CliRequest, CliRequestKind, Driver, Event, Exit, Outbound, PermissionAnswer, Reply,
    Request, Requests, Resolved, SessionStart, SpawnOptions, Support, Version,
};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use common::{answer_from, fixture_dirs, repo, request_from, user_input_from};

/// fake-claude from the same build. `cargo test --workspace` builds it before any test runs.
fn fake_claude() -> PathBuf {
    let deps = std::env::current_exe().unwrap();
    let dir = deps.parent().unwrap().parent().unwrap();
    let exe = dir.join(format!("fake-claude{}", std::env::consts::EXE_SUFFIX));
    assert!(
        exe.is_file(),
        "{} is missing; run `cargo test --workspace` so it is built",
        exe.display()
    );
    exe
}

/// The fixture folder of the CLI version tested at kickoff, which the probe-specific tests use.
fn kickoff() -> PathBuf {
    repo().join("fixtures/cli-2.1.296")
}

fn index(dir: &Path) -> Value {
    let text = fs::read_to_string(dir.join("index.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// Options that make the driver produce exactly the recorded `args`, run against `fixture`.
fn options_for(fixture: &Path, proc_name: &str, args: &[String]) -> SpawnOptions {
    let mut rest: VecDeque<String> = args.iter().skip(9).cloned().collect();
    let mut options = SpawnOptions::new(repo(), None);
    let mut extra = Vec::new();
    while let Some(arg) = rest.pop_front() {
        match arg.as_str() {
            "--model" => options.model = rest.pop_front(),
            "--effort" => options.effort = rest.pop_front(),
            "--permission-mode" => options.permission_mode = rest.pop_front(),
            "--session-id" => options.session = Some(SessionStart::New(rest.pop_front().unwrap())),
            "--resume" => {
                let id = rest.pop_front().unwrap();
                options.session = Some(
                    if rest.front().map(String::as_str) == Some("--fork-session") {
                        rest.pop_front();
                        SessionStart::Fork(id)
                    } else {
                        SessionStart::Resume(id)
                    },
                );
            }
            _ => extra.push(arg),
        }
    }
    options.extra_args = extra;
    options.program = fake_claude().into();
    options.env = vec![
        ("FAKE_CLAUDE_FIXTURE".into(), fixture.as_os_str().to_owned()),
        ("FAKE_CLAUDE_PROC".into(), proc_name.into()),
        ("FAKE_CLAUDE_CHECK_ARGS".into(), "1".into()),
    ];
    assert_eq!(options.args(), args, "options rebuilt from {args:?}");
    options
}

/// The in lines of one recorded process, in order.
fn in_lines(fixture: &Path, proc_name: &str) -> VecDeque<Value> {
    fs::read_to_string(fixture)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|r| r["proc"] == proc_name && r["dir"] == "in")
        .map(|mut r| r["msg"].take())
        .collect()
}

/// What one replay saw.
struct Outcome {
    exit: Exit,
    events: Vec<Event>,
    resolved: Vec<Resolved>,
    /// "allow", "always" or "deny", per permission answer sent; "mcp" per host server reply.
    answers: Vec<&'static str>,
}

const STEP: Duration = Duration::from_secs(30);

/// Plays Hive's side of one recorded process: each in line is sent as soon as it can be
/// built (a permission answer waits for its request), and stdin closes after the last one.
async fn replay(options: &SpawnOptions, mut script: VecDeque<Value>) -> Outcome {
    let (mut driver, mut events) = Driver::new();
    let mut child = driver.spawn(options).unwrap();
    let mut requests = Requests::default();
    let mut asked: VecDeque<CliRequest> = VecDeque::new();
    let (mut seen, mut resolved, mut answers) = (Vec::new(), Vec::new(), Vec::new());
    let exit = loop {
        while let Some(msg) = script.front() {
            let outbound = match msg["type"].as_str().unwrap() {
                "control_request" => requests.send(request_from(msg).unwrap()).1,
                "control_response" => {
                    let Some(request) = asked.pop_front() else {
                        break;
                    };
                    // A host tool server's reply goes back as it was given (p36).
                    if let CliRequestKind::McpMessage { .. } = request.kind {
                        answers.push("mcp");
                        let reply = msg["response"]["response"]["mcp_response"].clone();
                        child
                            .send(&Outbound::Answer(Answer::mcp(&request.request_id, reply)))
                            .unwrap();
                        script.pop_front();
                        continue;
                    }
                    // An MCP server's question gets the answer recorded (p54, 7b.35).
                    if let CliRequestKind::Elicitation(_) = request.kind {
                        answers.push("elicitation");
                        let answer = common::elicit_answer_from(msg);
                        child
                            .send(&Outbound::Answer(Answer::elicitation(
                                &request.request_id,
                                answer,
                            )))
                            .unwrap();
                        script.pop_front();
                        continue;
                    }
                    let answer = answer_from(msg, &request);
                    answers.push(match answer {
                        PermissionAnswer::Allow { .. } => "allow",
                        PermissionAnswer::AllowAlways { .. } => "always",
                        PermissionAnswer::Deny { .. } => "deny",
                    });
                    Outbound::Answer(Answer::permission(&request, answer))
                }
                "user" => Outbound::User(user_input_from(msg)),
                other => panic!("unrecorded in line {other}"),
            };
            child.send(&outbound).unwrap();
            script.pop_front();
        }
        if script.is_empty() {
            child.close_stdin();
        }
        let event = tokio::time::timeout(STEP, events.recv())
            .await
            .expect("no event for 30 s")
            .expect("the event channel closed before the child exited");
        assert_eq!(event.child, child.id());
        match event.kind {
            ChildEventKind::Event(Event::ControlRequest(request)) => {
                assert!(matches!(
                    request.kind,
                    CliRequestKind::CanUseTool(_)
                        | CliRequestKind::McpMessage { .. }
                        | CliRequestKind::Elicitation(_)
                ));
                asked.push_back(request);
            }
            // Answered on the other device (p44): no answer is owed.
            ChildEventKind::Event(Event::ControlCancel { request_id }) => {
                asked.retain(|request| request.request_id != request_id);
            }
            ChildEventKind::Event(Event::ControlResponse(response)) => {
                let reply = requests
                    .resolve(response)
                    .expect("a reply to a request Hive sent");
                resolved.push(reply);
            }
            ChildEventKind::Event(event) => {
                assert!(event.is_fully_known(), "{event:?}");
                seen.push(event);
            }
            ChildEventKind::Exited(exit) => break exit,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(requests.pending(), 0, "every request was answered");
    assert!(asked.is_empty(), "every permission request was answered");
    drop(driver);
    drop(child);
    assert!(
        tokio::time::timeout(STEP, events.recv())
            .await
            .unwrap()
            .is_none(),
        "Exited is the child's last event"
    );
    Outcome {
        exit,
        events: seen,
        resolved,
        answers,
    }
}

fn assert_clean(outcome: &Outcome, what: &str) {
    let exit = &outcome.exit;
    assert_eq!(
        (exit.code, exit.killed, exit.problems.as_slice()),
        (Some(0), false, &[][..]),
        "{what}: {}",
        exit.stderr_tail
    );
}

/// Every process of every probe in every `fixtures/cli-*` folder.
#[tokio::test]
async fn every_recorded_process_round_trips() {
    for dir in fixture_dirs() {
        let index = index(&dir);
        let version = index["cli_version"].as_str().unwrap();
        let folder = dir.file_name().unwrap().to_string_lossy().into_owned();
        let mut replayed = 0;
        for (probe, entry) in index["probes"].as_object().unwrap() {
            let fixture = dir.join("stream").join(format!("{probe}.jsonl"));
            for (proc_name, args) in entry["args"].as_object().unwrap() {
                let what = format!("{folder}/{probe}/{proc_name}");
                let args: Vec<String> = serde_json::from_value(args.clone()).unwrap();
                let script = in_lines(&fixture, proc_name);
                if script
                    .iter()
                    .any(|m| m["type"] == "control_request" && request_from(m).is_none())
                {
                    // p03's no_such_subtype: covered by p03_without_its_unsupported_request.
                    continue;
                }
                let outcome = replay(&options_for(&fixture, proc_name, &args), script).await;
                assert_clean(&outcome, &what);
                for resolved in &outcome.resolved {
                    if let Ok(Reply::Initialize(info)) = &resolved.reply {
                        assert_eq!(info.claude_code_version.as_deref(), Some(version));
                    }
                    assert!(
                        !matches!(resolved.reply, Ok(Reply::BadShape { .. })),
                        "{what}: {resolved:?}"
                    );
                }
                let expected: &[&str] = match probe.as_str() {
                    "p11-permission-allow" => &["allow"],
                    "p12-permission-deny" => &["deny"],
                    "p13-permission-always" => &["always"],
                    _ => &outcome.answers,
                };
                assert_eq!(outcome.answers, expected, "{what}");
                replayed += 1;
            }
        }
        assert!(replayed >= 19, "{folder}: replayed {replayed} processes");
    }
}

fn terminal_reasons(outcome: &Outcome) -> Vec<String> {
    outcome
        .events
        .iter()
        .filter_map(|e| match e {
            Event::Result(r) => r.terminal_reason.clone(),
            _ => None,
        })
        .collect()
}

async fn replay_probe(probe: &str) -> Outcome {
    let fixture = kickoff().join(format!("stream/{probe}.jsonl"));
    let args: Vec<String> =
        serde_json::from_value(index(&kickoff())["probes"][probe]["args"]["main"].clone()).unwrap();
    let outcome = replay(
        &options_for(&fixture, "main", &args),
        in_lines(&fixture, "main"),
    )
    .await;
    assert_clean(&outcome, probe);
    outcome
}

#[tokio::test]
async fn interrupt_during_a_tool_and_during_text() {
    for (probe, reason) in [("p14b", "aborted_tools"), ("p15b", "aborted_streaming")] {
        let outcome = replay_probe(probe).await;
        let interrupt = outcome
            .resolved
            .iter()
            .find(|r| r.request == Request::Interrupt)
            .expect("the interrupt was answered");
        assert!(matches!(interrupt.reply, Ok(Reply::Interrupt { .. })));
        assert!(
            terminal_reasons(&outcome).contains(&reason.to_owned()),
            "{probe}: {:?}",
            terminal_reasons(&outcome)
        );
    }
}

#[tokio::test]
async fn background_tasks_arrive_as_typed_task_lines() {
    let outcome = replay_probe("p18-background-shell").await;
    let started = outcome.events.iter().find_map(|e| match e {
        Event::System(System::TaskStarted(t)) => Some(t),
        _ => None,
    });
    let started = started.expect("a task started");
    assert_eq!(started.task_type.as_deref(), Some("local_bash"));
    assert_eq!(started.is_backgrounded, Some(true));
}

/// A copy of fixture `probe` in a temp folder, without the rows `drop` picks, with the index.
fn trimmed_fixture(probe: &str, drop: impl Fn(&Value) -> bool) -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("stream")).unwrap();
    fs::copy(kickoff().join("index.json"), tmp.path().join("index.json")).unwrap();
    let source = kickoff().join(format!("stream/{probe}.jsonl"));
    let kept: Vec<String> = fs::read_to_string(&source)
        .unwrap()
        .lines()
        .filter(|l| !drop(&serde_json::from_str::<Value>(l).unwrap()))
        .map(str::to_owned)
        .collect();
    let path = tmp.path().join(format!("stream/{probe}.jsonl"));
    fs::write(&path, kept.join("\n") + "\n").unwrap();
    (tmp, path)
}

#[tokio::test]
async fn p03_without_its_unsupported_request() {
    // p03 also probed the CLI's answer to a subtype nobody sends (request r7); Hive cannot
    // send one, so that request and its error reply are left out.
    let (_tmp, fixture) = trimmed_fixture("p03", |row| {
        row["msg"]["request"]["subtype"] == "no_such_subtype"
            || row["msg"]["response"]["request_id"] == "r7"
    });
    let args: Vec<String> =
        serde_json::from_value(index(&kickoff())["probes"]["p03"]["args"]["main"].clone()).unwrap();
    let outcome = replay(
        &options_for(&fixture, "main", &args),
        in_lines(&fixture, "main"),
    )
    .await;
    assert_clean(&outcome, "p03");
    let replies: Vec<(&str, bool)> = outcome
        .resolved
        .iter()
        .map(|r| (r.request.subtype(), r.reply.is_ok()))
        .collect();
    assert_eq!(
        replies,
        [
            ("initialize", true),
            ("set_permission_mode", true),
            ("set_permission_mode", true),
            ("set_permission_mode", false),
            ("set_model", true),
            ("interrupt", true),
            ("get_settings", true),
            ("get_context_usage", true),
        ]
    );
    let invalid = outcome.resolved[3].reply.as_ref().unwrap_err();
    assert_eq!(invalid.code.as_deref(), Some("invalid_mode"));
}

/// Writes a fixture of `rows` (`(t_ms, dir, msg)`) for process `main`.
fn synthetic_fixture(rows: &[(u64, &str, Value)]) -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("synthetic.jsonl");
    let text: String = rows
        .iter()
        .map(|(t_ms, dir, msg)| {
            json!({"t_ms": t_ms, "proc": "main", "dir": dir, "msg": msg}).to_string() + "\n"
        })
        .collect();
    fs::write(&path, text).unwrap();
    (tmp, path)
}

fn plain_options(fixture: &Path, speed: &str) -> SpawnOptions {
    let mut options = SpawnOptions::new(repo(), None);
    options.program = fake_claude().into();
    options.env = vec![
        ("FAKE_CLAUDE_FIXTURE".into(), fixture.as_os_str().to_owned()),
        ("FAKE_CLAUDE_SPEED".into(), speed.into()),
    ];
    options
}

async fn next_kind(events: &mut mpsc::Receiver<hive_protocol::ChildEvent>) -> ChildEventKind {
    tokio::time::timeout(STEP, events.recv())
        .await
        .expect("no event for 30 s")
        .expect("channel closed")
        .kind
}

async fn exit_of(events: &mut mpsc::Receiver<hive_protocol::ChildEvent>) -> Exit {
    loop {
        if let ChildEventKind::Exited(exit) = next_kind(events).await {
            return exit;
        }
    }
}

#[tokio::test]
async fn the_driver_answers_unsupported_cli_requests_itself() {
    let (_tmp, fixture) = synthetic_fixture(&[
        (
            0,
            "out",
            json!({"type": "control_request", "request_id": "cli-1",
                   "request": {"subtype": "hive_test_unsupported"}}),
        ),
        (
            1,
            "in",
            json!({"type": "control_response",
                   "response": {"subtype": "error", "request_id": "cli-1", "error": "x"}}),
        ),
        (2, "out", json!({"type": "result", "subtype": "success"})),
    ]);
    let (mut driver, mut events) = Driver::new();
    let mut child = driver.spawn(&plain_options(&fixture, "0")).unwrap();
    let ChildEventKind::Event(Event::ControlRequest(request)) = next_kind(&mut events).await else {
        panic!()
    };
    assert!(matches!(request.kind, CliRequestKind::Unsupported { .. }));
    // fake-claude writes the result only once the error answer matched.
    let ChildEventKind::Event(Event::Result(_)) = next_kind(&mut events).await else {
        panic!()
    };
    child.close_stdin();
    let exit = exit_of(&mut events).await;
    assert_eq!(exit.code, Some(0), "{}", exit.stderr_tail);
}

#[tokio::test]
async fn kill_ends_a_waiting_child() {
    let fixture = kickoff().join("stream/p00.jsonl");
    let (mut driver, mut events) = Driver::new();
    let child = driver.spawn(&plain_options(&fixture, "0")).unwrap();
    // p00 waits for initialize before writing anything.
    child.kill();
    let exit = exit_of(&mut events).await;
    assert!(exit.killed);
    assert_ne!(exit.code, Some(0));
    assert!(exit.problems.is_empty(), "{:?}", exit.problems);
}

#[tokio::test]
async fn shutdown_closes_stdin_first() {
    let fixture = kickoff().join("stream/p10.jsonl");
    let (mut driver, mut events) = Driver::new();
    let mut child = driver.spawn(&plain_options(&fixture, "0")).unwrap();
    let started = Instant::now();
    child.shutdown(Duration::from_secs(20));
    let exit = exit_of(&mut events).await;
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(!exit.killed);
    // fake-claude's code for stdin closing while the recording still expected input.
    assert_eq!(exit.code, Some(4));
    assert!(
        exit.stderr_tail.contains("stdin closed while fixture step"),
        "{}",
        exit.stderr_tail
    );
}

#[tokio::test]
async fn shutdown_kills_a_child_that_outlives_the_grace() {
    // At real speed fake-claude sleeps a minute before its second line and does not read
    // stdin meanwhile, so it ignores stdin closing.
    let (_tmp, fixture) = synthetic_fixture(&[
        (
            0,
            "out",
            json!({"type": "system", "subtype": "status", "status": null}),
        ),
        (60_000, "out", json!({"type": "result"})),
    ]);
    let (mut driver, mut events) = Driver::new();
    let mut child = driver.spawn(&plain_options(&fixture, "1")).unwrap();
    let ChildEventKind::Event(Event::System(System::Status(_))) = next_kind(&mut events).await
    else {
        panic!()
    };
    let started = Instant::now();
    child.shutdown(Duration::from_millis(300));
    let exit = exit_of(&mut events).await;
    assert!(exit.killed);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[tokio::test]
async fn exit_carries_the_code_and_stderr() {
    let (mut driver, mut events) = Driver::new();
    let mut options = plain_options(Path::new("no-such-fixture.jsonl"), "0");
    options
        .env
        .push(("FAKE_CLAUDE_PROC".into(), OsString::from("main")));
    let _child = driver.spawn(&options).unwrap();
    let exit = exit_of(&mut events).await;
    assert_eq!(exit.code, Some(2));
    assert!(
        exit.stderr_tail.contains("cannot read fixture"),
        "{}",
        exit.stderr_tail
    );
    assert!(!exit.stderr_truncated);
}

#[tokio::test]
async fn a_missing_program_fails_to_spawn() {
    let (mut driver, _events) = Driver::new();
    let mut options = SpawnOptions::new(repo(), Some(SessionStart::new_session()));
    options.program = repo().join("no-such-program.exe").into();
    assert!(driver.spawn(&options).is_err());
}

fn fixture_env(fixture: &Path) -> Vec<(OsString, OsString)> {
    vec![("FAKE_CLAUDE_FIXTURE".into(), fixture.as_os_str().to_owned())]
}

#[tokio::test]
async fn detect_reads_the_version_and_checks_the_tested_set() {
    let fake = fake_claude();
    let p00 = kickoff().join("stream/p00.jsonl");
    assert_eq!(
        detect(fake.as_os_str(), &fixture_env(&p00)).await,
        Support::Tested(Version::new(2, 1, 296))
    );

    // A fixture folder recorded on a newer CLI.
    let (tmp, newer) = trimmed_fixture("p00", |_| false);
    let mut index: Value =
        serde_json::from_str(&fs::read_to_string(tmp.path().join("index.json")).unwrap()).unwrap();
    index["cli_version"] = json!("2.1.300");
    fs::write(tmp.path().join("index.json"), index.to_string()).unwrap();
    assert_eq!(
        detect(fake.as_os_str(), &fixture_env(&newer)).await,
        Support::Untested(Version::new(2, 1, 300))
    );
}

#[tokio::test]
async fn detect_reports_what_went_wrong() {
    let missing = repo().join("no-such-program.exe");
    let Support::Unavailable(why) = detect(missing.as_os_str(), &[]).await else {
        panic!()
    };
    assert!(why.contains("cannot run"), "{why}");

    // fake-claude without a fixture exits 2.
    let Support::Unavailable(why) = detect(fake_claude().as_os_str(), &[]).await else {
        panic!()
    };
    assert!(why.contains("FAKE_CLAUDE_FIXTURE"), "{why}");
}

fn auth_env(dir: &Path, text: &str) -> Vec<(OsString, OsString)> {
    let file = dir.join("auth.json");
    fs::write(&file, text).unwrap();
    vec![("FAKE_CLAUDE_AUTH".into(), file.into())]
}

#[tokio::test]
async fn auth_status_reads_logged_in_and_out() {
    let tmp = tempfile::tempdir().unwrap();
    let fake = fake_claude();
    let observed = r#"{"loggedIn": true, "authMethod": "claude.ai", "apiProvider": "firstParty"}"#;
    let env = auth_env(tmp.path(), observed);
    let account = auth::Account {
        method: Some("claude.ai".into()),
        ..auth::Account::default()
    };
    assert_eq!(
        auth::status(fake.as_os_str(), &env).await,
        Login::LoggedIn(account)
    );
    let env = auth_env(tmp.path(), r#"{"loggedIn": false}"#);
    assert_eq!(auth::status(fake.as_os_str(), &env).await, Login::LoggedOut);
}

#[tokio::test]
async fn auth_status_reports_what_went_wrong() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = repo().join("no-such-program.exe");
    let Login::Unavailable(why) = auth::status(missing.as_os_str(), &[]).await else {
        panic!()
    };
    assert!(why.contains("cannot run"), "{why}");
    // fake-claude without FAKE_CLAUDE_AUTH exits 2.
    let Login::Unavailable(why) = auth::status(fake_claude().as_os_str(), &[]).await else {
        panic!()
    };
    assert!(
        why.contains("failed") && why.contains("FAKE_CLAUDE_AUTH"),
        "{why}"
    );
    let env = auth_env(tmp.path(), "Usage: claude auth");
    let Login::Unavailable(why) = auth::status(fake_claude().as_os_str(), &env).await else {
        panic!()
    };
    assert!(why.contains("did not print JSON"), "{why}");
}

#[tokio::test]
async fn every_started_process_is_counted() {
    let before = driver::started();
    let tmp = tempfile::tempdir().unwrap();
    auth::status(fake_claude().as_os_str(), &auth_env(tmp.path(), "{}")).await;
    let missing = repo().join("no-such-program.exe");
    auth::status(missing.as_os_str(), &[]).await;
    // Other tests in this binary start processes too, so only a lower bound holds here.
    assert!(driver::started() > before);
}

#[tokio::test]
async fn run_cli_kills_a_command_that_outlives_its_timeout() {
    // At real speed fake-claude sleeps a minute before its second line.
    let (_tmp, fixture) = synthetic_fixture(&[
        (0, "out", json!({"type": "result"})),
        (60_000, "out", json!({"type": "result"})),
    ]);
    let mut env = fixture_env(&fixture);
    env.push(("FAKE_CLAUDE_SPEED".into(), "1".into()));
    let started = Instant::now();
    let err = run_cli(
        fake_claude().as_os_str(),
        &[],
        &env,
        Duration::from_millis(500),
    )
    .await
    .unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(10));
}

/// Review finding F1: a reader that reached EOF but is waiting for room in the event channel
/// is not stdout "staying open", and its lines must not be dropped.
#[tokio::test]
async fn f1_a_slow_owner_still_gets_every_line_before_exited() {
    let rows: Vec<(u64, &str, Value)> = (0..1100)
        .map(|i| {
            (
                0,
                "out",
                json!({"type": "system", "subtype": "status", "status": i}),
            )
        })
        .collect();
    let (_tmp, fixture) = synthetic_fixture(&rows);
    let (mut driver, mut events) = Driver::new();
    let mut child = driver.spawn(&plain_options(&fixture, "0")).unwrap();
    // fake-claude writes everything, then exits once stdin closes.
    child.close_stdin();
    // Longer than the supervisor's 5 s wait for stdout to close; the channel holds 1,024.
    tokio::time::sleep(Duration::from_secs(6)).await;
    let mut lines = 0;
    let exit = loop {
        match next_kind(&mut events).await {
            ChildEventKind::Event(_) => lines += 1,
            ChildEventKind::Exited(exit) => break exit,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(lines, 1100);
    assert!(exit.problems.is_empty(), "{:?}", exit.problems);
    assert_eq!(exit.code, Some(0), "{}", exit.stderr_tail);
}
