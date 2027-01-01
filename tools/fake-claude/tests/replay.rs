//! Runs the fake-claude binary over the committed stream fixtures.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

fn fixtures_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn fixture(name: &str) -> PathBuf {
    fixtures_root()
        .join("cli-2.1.296/stream")
        .join(format!("{name}.jsonl"))
}

struct Run {
    code: i32,
    stdout: Vec<Value>,
    stderr: String,
}

fn run(fixture: &Path, envs: &[(&str, &str)], args: &[&str], input: &str) -> Run {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fake-claude"))
        .args(args)
        .env("FAKE_CLAUDE_FIXTURE", fixture)
        .envs(envs.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn fake-claude");
    // A mismatch makes fake-claude exit before reading everything; that write error is fine.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let out = child.wait_with_output().expect("wait for fake-claude");
    Run {
        code: out.status.code().expect("exit code"),
        stdout: String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap_or_else(|_| Value::String(l.into())))
            .collect(),
        stderr: String::from_utf8(out.stderr).unwrap(),
    }
}

/// The fixture's rows for `proc`, as (dir, msg).
fn rows(fixture: &Path, proc: &str) -> Vec<(String, Value)> {
    std::fs::read_to_string(fixture)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|r| r["proc"] == proc)
        .map(|r| (r["dir"].as_str().unwrap().to_string(), r["msg"].clone()))
        .collect()
}

fn recorded_input(rows: &[(String, Value)]) -> String {
    input_with(rows, |_| {})
}

/// The recorded input lines, each passed through `edit` first.
fn input_with(rows: &[(String, Value)], edit: impl Fn(&mut Value)) -> String {
    rows.iter()
        .filter(|(dir, _)| dir == "in")
        .map(|(_, msg)| {
            let mut msg = msg.clone();
            edit(&mut msg);
            format!("{}\n", serde_json::to_string(&msg).unwrap())
        })
        .collect()
}

fn permission_answer(msg: &mut Value) -> Option<&mut serde_json::Map<String, Value>> {
    msg.pointer_mut("/response/response")
        .and_then(Value::as_object_mut)
}

fn recorded_output(rows: &[(String, Value)]) -> Vec<Value> {
    rows.iter()
        .filter(|(dir, _)| dir == "out")
        .map(|(_, msg)| msg.clone())
        .collect()
}

#[test]
fn every_fixture_process_replays_its_recorded_output() {
    let mut replayed = 0;
    for version_dir in std::fs::read_dir(fixtures_root()).unwrap() {
        let version_dir = version_dir.unwrap().path();
        // Claude Code's recordings only: `codex-*` is fake-codex's (Phase 7b.27).
        if !version_dir
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("cli-"))
        {
            continue;
        }
        let stream_dir = version_dir.join("stream");
        for entry in std::fs::read_dir(&stream_dir).unwrap() {
            let path = entry.unwrap().path();
            for proc in procs_in(&path) {
                let rows = rows(&path, &proc);
                let r = run(
                    &path,
                    &[("FAKE_CLAUDE_PROC", &proc)],
                    &[],
                    &recorded_input(&rows),
                );
                assert_eq!(r.code, 0, "{} {proc}: {}", path.display(), r.stderr);
                assert_eq!(
                    r.stdout,
                    recorded_output(&rows),
                    "{} {proc}",
                    path.display()
                );
                replayed += 1;
            }
        }
    }
    // 2.1.296: 21 fixtures; 2.1.305: those, p27, p28, p29, p30, p33, p34 and p35; 2.1.311: the
    // same 28 as 2.1.305 (re-recorded 2026-10-27), p36 (added 2026-10-28), p37 (added
    // 2026-10-29), p38 and p39 (added 2026-10-30), p40, p41 and p42 (added 2026-10-31); 2.1.316:
    // the same 35 as 2.1.311 (recorded 2026-11-01) , p43, p44 and p45 (added 2026-11-01), p46 (added 2026-11-02); 2.1.318: the
    // same 39 as 2.1.316 (recorded 2026-11-05) p47 (added 2026-11-06) and p48 (added 2026-11-07); 2.1.321: the
    // same 41 as 2.1.318 (recorded 2026-11-09); 2.1.322: the same 41 (recorded 2026-11-10), p49
    // and p50 (added 2026-11-10), p51 and p52 (added 2026-11-13, on a local server), p53 (added
    // 2026-11-14, on Fable); 2.1.325: the same 46 (recorded 2026-11-16) and p54 (added
    // 2026-11-19, an MCP server's elicitation); 2.1.332: the same 47 (recorded 2026-11-26); 2.1.346: the same 47 (recorded 2026-12-11) and p55 (added 2026-12-12, prompt suggestions);
    // 2.1.353: the same 48 (recorded 2026-12-20) and p56 (added 2026-12-20, a local agent's tool); 2.1.356: the
    // same 49 (recorded 2026-12-22); 2.1.358: the same 49 (recorded 2027-01-01). In
    // each, p21 recorded three processes and p22 two.
    assert_eq!(
        replayed,
        24 + 31 + 38 + 42 + 44 + 44 + 49 + 50 + 50 + 51 + 52 + 52 + 52
    );
}

fn procs_in(path: &Path) -> Vec<String> {
    let mut procs: Vec<String> = std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|l| {
            serde_json::from_str::<Value>(l).unwrap()["proc"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    procs.sort();
    procs.dedup();
    procs
}

#[test]
fn output_is_byte_identical_to_compact_json_of_the_recording() {
    let path = fixture("p10");
    let rows = rows(&path, "main");
    let child = Command::new(env!("CARGO_BIN_EXE_fake-claude"))
        .env("FAKE_CLAUDE_FIXTURE", &path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_ref()
        .unwrap()
        .write_all(recorded_input(&rows).as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let expected: String = recorded_output(&rows)
        .iter()
        .map(|m| format!("{}\n", serde_json::to_string(m).unwrap()))
        .collect();
    assert_eq!(String::from_utf8(out.stdout).unwrap(), expected);
}

#[test]
fn initialize_response_carries_the_callers_request_id() {
    let path = fixture("p10");
    let input = recorded_input(&rows(&path, "main")).replacen("\"init\"", "\"hive-42\"", 1);
    let r = run(&path, &[], &[], &input);
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert_eq!(r.stdout[0]["type"], "control_response");
    assert_eq!(r.stdout[0]["response"]["request_id"], "hive-42");
}

#[test]
fn deny_against_an_allow_recording_is_a_mismatch() {
    let path = fixture("p11-permission-allow");
    let input = input_with(&rows(&path, "main"), |msg| {
        if let Some(answer) = permission_answer(msg) {
            answer.clear();
            answer.insert("behavior".into(), "deny".into());
            answer.insert("message".into(), "no".into());
        }
    });
    let r = run(&path, &[], &[], &input);
    assert_eq!(r.code, 3, "{}", r.stderr);
    assert!(
        r.stderr.contains("control_response/success/allow"),
        "{}",
        r.stderr
    );
}

#[test]
fn plain_allow_against_an_always_recording_is_a_mismatch() {
    let path = fixture("p13-permission-always");
    let rows = rows(&path, "main");
    let input: String = rows
        .iter()
        .filter(|(dir, _)| dir == "in")
        .map(|(_, msg)| {
            let mut msg = msg.clone();
            if let Some(answer) = msg
                .pointer_mut("/response/response")
                .and_then(Value::as_object_mut)
            {
                answer.remove("updatedPermissions");
            }
            format!("{}\n", serde_json::to_string(&msg).unwrap())
        })
        .collect();
    let r = run(&path, &[], &[], &input);
    assert_eq!(r.code, 3, "{}", r.stderr);
    assert!(r.stderr.contains("updatedPermissions"), "{}", r.stderr);
}

#[test]
fn closing_stdin_mid_recording_exits_4_after_the_output_so_far() {
    let path = fixture("p11-permission-allow");
    let rows = rows(&path, "main");
    // Initialize and the user message, but no answer to the permission request.
    let input: String = recorded_input(&rows)
        .lines()
        .take(2)
        .map(|l| format!("{l}\n"))
        .collect();
    let r = run(&path, &[], &[], &input);
    assert_eq!(r.code, 4, "{}", r.stderr);
    // Everything recorded before the third input, and nothing after it.
    let third_input = rows
        .iter()
        .enumerate()
        .filter(|(_, (dir, _))| dir == "in")
        .nth(2)
        .map(|(i, _)| i)
        .unwrap();
    assert_eq!(r.stdout, recorded_output(&rows[..third_input]));
    assert!(
        r.stdout
            .iter()
            .any(|m| m["request"]["subtype"] == "can_use_tool"),
        "the permission request was written before stdin closed"
    );
}

#[test]
fn extra_input_after_the_recording_exits_3() {
    let path = fixture("p00");
    let input = format!(
        "{}{{\"type\":\"user\"}}\n",
        recorded_input(&rows(&path, "main"))
    );
    let r = run(&path, &[], &[], &input);
    assert_eq!(r.code, 3, "{}", r.stderr);
}

#[test]
fn second_process_of_a_multi_process_fixture_replays_alone() {
    let path = fixture("p21-resume-fork");
    let rows = rows(&path, "b");
    let r = run(
        &path,
        &[("FAKE_CLAUDE_PROC", "b")],
        &[],
        &recorded_input(&rows),
    );
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert_eq!(r.stdout, recorded_output(&rows));
}

fn recorded_args(probe: &str, proc: &str) -> Vec<String> {
    let index: Value = serde_json::from_str(
        &std::fs::read_to_string(fixtures_root().join("cli-2.1.296/index.json")).unwrap(),
    )
    .unwrap();
    index["probes"][probe]["args"][proc]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn argument_check_accepts_the_recorded_flags_and_rejects_others() {
    let path = fixture("p11-permission-allow");
    let input = recorded_input(&rows(&path, "main"));
    let args = recorded_args("p11-permission-allow", "main");
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let check = [("FAKE_CLAUDE_CHECK_ARGS", "1")];

    let r = run(&path, &check, &args, &input);
    assert_eq!(r.code, 0, "{}", r.stderr);

    let without_verbose: Vec<&str> = args.iter().copied().filter(|a| *a != "--verbose").collect();
    let r = run(&path, &check, &without_verbose, &input);
    assert_eq!(r.code, 3, "{}", r.stderr);
    assert!(r.stderr.contains("arguments differ"), "{}", r.stderr);
    assert!(
        r.stdout.is_empty(),
        "no output before the argument check passes"
    );
}

#[test]
fn configuration_errors_exit_2() {
    let path = fixture("p00");
    let unknown_proc = run(&path, &[("FAKE_CLAUDE_PROC", "zzz")], &[], "");
    assert_eq!(unknown_proc.code, 2, "{}", unknown_proc.stderr);

    let bad_speed = run(&path, &[("FAKE_CLAUDE_SPEED", "fast")], &[], "");
    assert_eq!(bad_speed.code, 2, "{}", bad_speed.stderr);

    let missing = run(&fixtures_root().join("no-such-fixture.jsonl"), &[], &[], "");
    assert_eq!(missing.code, 2, "{}", missing.stderr);

    let out = Command::new(env!("CARGO_BIN_EXE_fake-claude"))
        .env_remove("FAKE_CLAUDE_FIXTURE")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("FAKE_CLAUDE_FIXTURE"));
}

#[test]
fn version_prints_the_fixture_folders_cli_version() {
    let r = run(&fixture("p00"), &[], &["--version"], "");
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert_eq!(r.stdout, [Value::String("2.1.296 (Claude Code)".into())]);
}

#[test]
fn agents_prints_the_named_file_or_fails_without_one() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("agents.json");
    std::fs::write(&file, "[{\"pid\":7,\"sessionId\":\"s\"}]").unwrap();
    let listed = file.to_str().unwrap();
    let r = run(
        &fixture("p00"),
        &[("FAKE_CLAUDE_AGENTS", listed)],
        &["agents", "--json"],
        "",
    );
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert_eq!(r.stdout, [json!([{"pid": 7, "sessionId": "s"}])]);
    let r = run(Path::new("unused"), &[], &["agents", "--json"], "");
    assert_eq!(r.code, 2);
    assert!(
        r.stderr.contains("FAKE_CLAUDE_AGENTS is not set"),
        "{}",
        r.stderr
    );
}

#[test]
fn auth_status_prints_the_named_file_or_fails_without_one() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("auth.json");
    std::fs::write(&file, "{\"loggedIn\":false}").unwrap();
    let named = file.to_str().unwrap();
    let r = run(
        Path::new("unused"),
        &[("FAKE_CLAUDE_AUTH", named)],
        &["auth", "status"],
        "",
    );
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert_eq!(r.stdout, [json!({"loggedIn": false})]);
    let r = run(Path::new("unused"), &[], &["auth", "status"], "");
    assert_eq!(r.code, 2);
    assert!(
        r.stderr.contains("FAKE_CLAUDE_AUTH is not set"),
        "{}",
        r.stderr
    );
}

#[test]
fn the_transcript_grows_into_the_recording_and_only_when_asked() {
    let tmp = tempfile::tempdir().unwrap();
    let from = std::fs::read_dir(fixtures_root().join("cli-2.1.296/transcripts/p10"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .unwrap();
    let dest = tmp.path().join("session.jsonl");
    let path = fixture("p10");
    let input = recorded_input(&rows(&path, "main"));
    let (dest_s, from_s) = (dest.to_str().unwrap(), from.to_str().unwrap());
    let r = run(
        &path,
        &[
            ("FAKE_CLAUDE_TRANSCRIPT", dest_s),
            ("FAKE_CLAUDE_TRANSCRIPT_FROM", from_s),
            ("FAKE_CLAUDE_TRANSCRIPT_LAG_MS", "20"),
        ],
        &[],
        &input,
    );
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert_eq!(
        std::fs::read_to_string(&dest).unwrap(),
        std::fs::read_to_string(&from).unwrap()
    );
    // Half a configuration is refused before anything is replayed.
    let r = run(&path, &[("FAKE_CLAUDE_TRANSCRIPT", dest_s)], &[], &input);
    assert_eq!(r.code, 2);
    assert!(r.stderr.contains("together"), "{}", r.stderr);
    assert!(r.stdout.is_empty());
}
