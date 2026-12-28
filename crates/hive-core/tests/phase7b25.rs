//! Phase 7b.25 in core.
//!
//! Item 252 (decided with the user 2026-11-10): Hive's spend bars count the CLI's `cost-state`
//! lines, which a process writes as it exits on a closed stdin. Hive's own exit killed its
//! processes through the Job Object first, so a session's spend since its last line was lost (3
//! of the 52 sessions run only in Hive since Nov 1 on the user's machine). As Hive closes, the
//! engine now ends every process as Stop does and waits for each.
//!
//! Item 256 (decided with the user 2026-11-10): a message sent while a turn runs can be withdrawn
//! (Cancel, and Edit, which then gives it back to the box) or sent now, on probes p49 and p50
//! (2.1.322).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hive_core::engine::{
    Engine, EngineConfig, LiveState, Outgoing, Process, Start, Target, Turn, Update,
};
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
        local: None,
        local_env: Default::default(),
        tools: None,
        agent_of: None,
        chat: false,
        recorded_model: None,
        engine: None,
    }
}

/// An engine whose processes replay p10 as 2.1.322 recorded it.
fn start_engine() -> (Engine, mpsc::UnboundedReceiver<Update>) {
    start_on("p10")
}

/// An engine whose processes replay `probe` as 2.1.322 recorded it.
fn start_on(probe: &str) -> (Engine, mpsc::UnboundedReceiver<Update>) {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../fixtures/cli-2.1.322/stream/{probe}.jsonl"));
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

fn message(uuid: &str, text: &str) -> Outgoing {
    Outgoing {
        uuid: uuid.into(),
        text: text.into(),
        attachments: Vec::new(),
    }
}

/// The session's state once `done` holds for it.
async fn until(
    updates: &mut mpsc::UnboundedReceiver<Update>,
    session: &str,
    done: impl Fn(&LiveState) -> bool,
) -> LiveState {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let update = tokio::time::timeout_at(deadline, updates.recv())
            .await
            .expect("timed out")
            .expect("the engine runs");
        if let Update::State(state) = update
            && state.session == session
            && done(&state)
        {
            return *state;
        }
    }
}

/// A Bash call runs, then a second message waits behind it: p49's and p50's start.
async fn a_message_waits(
    engine: &Engine,
    updates: &mut mpsc::UnboundedReceiver<Update>,
    cwd: &Path,
    command: &str,
    waiting: Outgoing,
) {
    engine.warm(target("s1", cwd)).await.unwrap();
    until(updates, "s1", |s| matches!(s.process, Process::Live { .. })).await;
    let first = format!("Use the Bash tool to run exactly: {command}  Then reply with its output.");
    engine
        .send(target("s1", cwd), message("first-0000", &first))
        .await
        .unwrap();
    until(updates, "s1", |s| {
        !s.foreground.is_empty() || !s.jobs.is_empty()
    })
    .await;
    let uuid = waiting.uuid.clone();
    engine.send(target("s1", cwd), waiting).await.unwrap();
    until(updates, "s1", |s| s.sent.iter().any(|m| m.uuid == uuid)).await;
}

/// Item 256, p49: a waiting message withdrawn never runs: the answer says so once the state shows
/// it gone from the waiting rows, and the turn ends at its own result. (That it owes no result is
/// the session's unit test's.)
#[tokio::test(flavor = "multi_thread")]
async fn a_waiting_message_withdrawn_leaves_the_waiting_rows() {
    let tmp = tempfile::tempdir().unwrap();
    let (engine, mut updates) = start_on("p49-cancel-queued");
    let waiting = message("queued-0000", "Reply with exactly: second");
    a_message_waits(
        &engine,
        &mut updates,
        tmp.path(),
        "sleep 8 && echo first",
        waiting,
    )
    .await;
    assert_eq!(engine.cancel_queued("s1", "queued-0000").await, Ok(true));
    assert!(
        !engine
            .state("s1")
            .unwrap()
            .sent
            .iter()
            .any(|m| m.uuid == "queued-0000")
    );
    // The first turn's result ends the turn: nothing is owed for the withdrawn message.
    let idle = until(&mut updates, "s1", |s| s.turn == Turn::Idle).await;
    assert!(idle.notice.is_none(), "{:?}", idle.notice);
    // Gone, it is no longer waiting to withdraw.
    assert!(engine.cancel_queued("s1", "queued-0000").await.is_err());
    engine.stop("s1").await.unwrap();
}

/// Item 256, p50: Send now on a waiting message asks the CLI as p50 did; the process takes it,
/// stops the Bash call and answers the message in a turn of its own.
#[tokio::test(flavor = "multi_thread")]
async fn send_now_on_a_waiting_message_is_taken_and_answered() {
    let tmp = tempfile::tempdir().unwrap();
    let (engine, mut updates) = start_on("p50-send-now");
    let waiting = message("urgent-0000", "Reply with exactly: urgent");
    a_message_waits(
        &engine,
        &mut updates,
        tmp.path(),
        "sleep 20 && echo finished",
        waiting,
    )
    .await;
    // A message not waiting has no Send now.
    assert!(engine.send_now("s1", "no-such-message").await.is_err());
    engine.send_now("s1", "urgent-0000").await.unwrap();
    // Its own turn ends with its answer; the process took every line Hive sent (a request the
    // recording lacks would have ended it).
    let done = until(&mut updates, "s1", |s| {
        s.turn == Turn::Idle && s.sent.is_empty() && s.turns >= 2
    })
    .await;
    assert!(
        matches!(done.process, Process::Live { .. }),
        "{:?}",
        done.process
    );
    assert!(done.notice.is_none(), "{:?}", done.notice);
    engine.stop("s1").await.unwrap();
}
