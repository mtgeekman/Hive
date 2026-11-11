//! Phase 7b.25 in core.
//!
//! Item 252 (decided with the user 2026-11-10): Hive's spend bars count the CLI's `cost-state`
//! lines, which a process writes as it exits on a closed stdin. Hive's own exit killed its
//! processes through the Job Object first, so a session's spend since its last line was lost (3
//! of the 52 sessions run only in Hive since Nov 1 on the user's machine). As Hive closes, the
//! engine now ends every process as Stop does and waits for each.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hive_core::engine::{Engine, EngineConfig, LiveState, Process, Start, Target, Update};
use tokio::sync::mpsc;

fn fake_claude() -> PathBuf {
    let deps = std::env::current_exe().unwrap();
    let dir = deps.parent().unwrap().parent().unwrap();
    let exe = dir.join(format!("fake-claude{}", std::env::consts::EXE_SUFFIX));
    assert!(
        exe.is_file(),
        "{} is missing; run `cargo test --workspace`",
        exe.display()
    );
    exe
}

fn target(session: &str, cwd: &Path) -> Target {
    Target {
        session: session.into(),
        cwd: cwd.to_string_lossy().into_owned(),
        start: Start::New,
        model: None,
        effort: None,
        mode: None,
        resume_unknown: false,
        project: None,
    }
}

/// An engine whose processes replay p10 as 2.1.322 recorded it.
fn start_engine() -> (Engine, mpsc::UnboundedReceiver<Update>) {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/cli-2.1.322/stream/p10.jsonl");
    let mut config = EngineConfig::new(fake_claude().into());
    config.customize = Some(std::sync::Arc::new(move |_: &Target, options| {
        options.env.push((
            "FAKE_CLAUDE_FIXTURE".into(),
            fixture.clone().into_os_string(),
        ));
    }));
    Engine::start(config)
}

/// The states published until `done` holds for every session in `sessions`.
async fn until_all(
    updates: &mut mpsc::UnboundedReceiver<Update>,
    sessions: &[&str],
    done: impl Fn(&LiveState) -> bool,
) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let mut met = std::collections::HashSet::new();
    while met.len() < sessions.len() {
        let update = tokio::time::timeout_at(deadline, updates.recv())
            .await
            .expect("timed out")
            .expect("the engine runs");
        if let Update::State(state) = update
            && sessions.contains(&state.session.as_str())
            && done(&state)
        {
            met.insert(state.session.clone());
        }
    }
}

/// Item 252: ending all closes each process's stdin, as Stop does, and returns once each has
/// exited, well inside the grace after which a straggler would be killed.
#[tokio::test(flavor = "multi_thread")]
async fn ending_all_closes_each_process_and_returns_once_each_has_exited() {
    let tmp = tempfile::tempdir().unwrap();
    let (engine, mut updates) = start_engine();
    engine.warm(target("s1", tmp.path())).await.unwrap();
    engine.warm(target("s2", tmp.path())).await.unwrap();
    until_all(&mut updates, &["s1", "s2"], |s| {
        matches!(s.process, Process::Live { .. })
    })
    .await;
    assert_eq!(engine.started_pids().len(), 2);
    let began = Instant::now();
    engine.end_all().await;
    assert!(engine.started_pids().is_empty(), "every process has exited");
    assert!(
        began.elapsed() < Duration::from_secs(4),
        "ended on its closed stdin, not killed at the grace: {:?}",
        began.elapsed()
    );
    for session in ["s1", "s2"] {
        assert!(
            !matches!(engine.state(session).unwrap().process, Process::Live { .. }),
            "{session}"
        );
    }
}

/// With nothing running, ending all returns at once.
#[tokio::test(flavor = "multi_thread")]
async fn ending_all_with_nothing_running_returns_at_once() {
    let (engine, _updates) = start_engine();
    let began = Instant::now();
    engine.end_all().await;
    assert!(began.elapsed() < Duration::from_secs(1));
}
