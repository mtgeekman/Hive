//! Phase 7b.50: a local model explains a command (`local::explain_command`), with a batch file in
//! place of `claude`, so the tests run on Windows only; elsewhere they have nothing to run. That a
//! batch file takes the arguments is itself the check that npm's `claude.cmd` does.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use hive_core::local::{CANCELLED, LocalServer, explain_command};
use hive_core::settings::SettingsStore;

fn server() -> LocalServer {
    LocalServer {
        id: "qwen".into(),
        name: "Qwen".into(),
        url: "http://127.0.0.1:9".into(),
        model: "qwen3".into(),
        context: 65_536,
        sessions: None,
    }
}

/// A stand-in for `claude` that runs `lines`; none off Windows.
fn stand_in(dir: &Path, lines: &str) -> Option<PathBuf> {
    if std::env::consts::OS != "windows" {
        return None;
    }
    let program = dir.join("claude.cmd");
    fs::write(&program, format!("@echo off\r\n{lines}\r\n")).unwrap();
    Some(program)
}

#[test]
fn the_command_goes_in_whole_on_stdin_and_thinking_is_off() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(program) = stand_in(
        tmp.path(),
        "findstr \"^\" > \"%~dp0in.txt\"\r\nset > \"%~dp0env.txt\"\r\ntype \"%~dp0out.json\"",
    ) else {
        return;
    };
    fs::write(
        tmp.path().join("out.json"),
        r#"{"type":"result","is_error":false,"result":"Lists files.\n- one\nChanges: nothing, it only reads."}"#,
    )
    .unwrap();
    let command = "ls -la \"%PATH%\" | grep 'x' && echo <done>\nrm -rf ./out";
    let said = explain_command(
        program.as_os_str(),
        &server(),
        Some("the-key".into()),
        Some("Bash"),
        command,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(
        said,
        "Lists files.\n- one\nChanges: nothing, it only reads."
    );
    let sent = fs::read_to_string(tmp.path().join("in.txt")).unwrap();
    let sent = sent.replace("\r\n", "\n");
    assert_eq!(
        sent.trim_end(),
        format!("Shell: Bash\n<command>\n{command}\n</command>")
    );
    let env = fs::read_to_string(tmp.path().join("env.txt")).unwrap();
    assert!(env.contains("MAX_THINKING_TOKENS=0"), "{env}");
    assert!(env.contains(r#"{"enable_thinking":false}"#));
    assert!(env.contains("ANTHROPIC_API_KEY=the-key"));
}

#[test]
fn cancelling_ends_the_run_at_once() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(program) = stand_in(tmp.path(), "ping -n 30 127.0.0.1 > nul") else {
        return;
    };
    let cancelled = Arc::new(AtomicBool::new(false));
    let later = cancelled.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        later.store(true, Ordering::Relaxed);
    });
    let started = Instant::now();
    let why =
        explain_command(program.as_os_str(), &server(), None, None, "ls", &cancelled).unwrap_err();
    assert_eq!(why, CANCELLED);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
}

/// Off by default, so a Hive already in use asks nothing of any server.
#[test]
fn a_version_37_file_has_no_server_picked() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("settings.json"), r#"{"version": 37}"#).unwrap();
    let (store, notice) = SettingsStore::load(tmp.path());
    assert_eq!(notice, None);
    assert_eq!(store.settings().explain_server, None);
}
