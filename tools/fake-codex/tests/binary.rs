//! Runs the fake-codex binary itself. Being an integration test, this file is also what makes
//! `cargo test --workspace` build the binary, which hive-protocol's and hive-core's Codex tests
//! start: with only unit tests in `src/main.rs` it was never built on a fresh runner, and CI's
//! check:rust and check:windows failed on it (pipeline 827, 2026-11-12).

use std::path::Path;
use std::process::Command;

#[test]
fn the_binary_says_its_fixtures_version_as_the_cli_does() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.167.2/stream/c01-text.jsonl");
    let out = Command::new(env!("CARGO_BIN_EXE_fake-codex"))
        .arg("--version")
        .env("FAKE_CODEX_FIXTURE", &fixture)
        .output()
        .expect("fake-codex runs");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "codex-cli 0.167.2"
    );
}

#[test]
fn without_a_fixture_it_refuses_with_exit_2() {
    let out = Command::new(env!("CARGO_BIN_EXE_fake-codex"))
        .arg("app-server")
        .env_remove("FAKE_CODEX_FIXTURE")
        .output()
        .expect("fake-codex runs");
    assert_eq!(out.status.code(), Some(2));
}

/// 7b.38: fake-agy says its fixtures' version as `agy --version` does, and refuses an `agy`
/// started without telemetry off.
#[test]
fn fake_agy_says_its_version_and_wants_telemetry_off() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/agy-1.5.18/stream/a01-handshake.jsonl");
    let out = Command::new(env!("CARGO_BIN_EXE_fake-agy"))
        .arg("--version")
        .env("FAKE_AGY_FIXTURE", &fixture)
        .output()
        .expect("fake-agy runs");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1.5.18");
    let out = Command::new(env!("CARGO_BIN_EXE_fake-agy"))
        .arg("acp")
        .env("FAKE_AGY_FIXTURE", &fixture)
        .output()
        .expect("fake-agy runs");
    assert_eq!(out.status.code(), Some(2), "{out:?}");
}
