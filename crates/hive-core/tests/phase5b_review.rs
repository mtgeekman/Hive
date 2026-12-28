//! Phase 5b code review: the session engine's findings that need a process (fake-claude).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hive_core::engine::{Engine, EngineConfig, LiveState, Process, Refusal, Start, Target, Update};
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

fn fixture(probe: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../fixtures/cli-2.1.296/stream/{probe}.jsonl"))
}

fn target(session: &str, cwd: &Path) -> Target {
    Target {
        session: session.into(),
        cwd: cwd.to_string_lossy().into_owned(),
        start: Start::Resume,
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

/// Each process's permission mode and model, in the order they started.
type Started = Arc<Mutex<Vec<(Option<String>, Option<String>)>>>;

/// An engine whose processes replay p10, with `agents` as the live listing (`None`: the listing
/// fails); it records each process's permission mode.
fn start_engine(
    dir: &Path,
    agents: Option<&str>,
) -> (Engine, mpsc::UnboundedReceiver<Update>, Started) {
    let file = dir.join("agents.json");
    if let Some(text) = agents {
        std::fs::write(&file, text).unwrap();
    }
    let modes = Arc::new(Mutex::new(Vec::new()));
    let seen = modes.clone();
    let mut config = EngineConfig::new(fake_claude().into());
    config.env = vec![(OsString::from("FAKE_CLAUDE_AGENTS"), file.into_os_string())];
    config.customize = Some(Arc::new(move |_: &Target, options| {
        seen.lock()
            .unwrap()
            .push((options.permission_mode.clone(), options.model.clone()));
        options.env.push((
            "FAKE_CLAUDE_FIXTURE".into(),
            fixture("p10").into_os_string(),
        ));
    }));
    let (engine, updates) = Engine::start(config);
    (engine, updates, modes)
}

async fn until(
    updates: &mut mpsc::UnboundedReceiver<Update>,
    done: impl Fn(&LiveState) -> bool,
) -> LiveState {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let update = tokio::time::timeout_at(deadline, updates.recv())
            .await
            .expect("timed out")
            .expect("the engine runs");
        if let Update::State(state) = update
            && done(&state)
        {
            return *state;
        }
    }
}

/// Review R9: a mode chosen while the process is starting (the resume check runs first) goes
/// with the start; it was dropped, and the process started in the old mode.
#[tokio::test(flavor = "multi_thread")]
async fn r9_a_mode_chosen_while_the_process_starts_goes_with_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (engine, mut updates, modes) = start_engine(tmp.path(), Some("[]"));
    // Sent together, so the engine takes all three before the check before a resume (a process
    // of its own) can answer: the choices arrive while the process is starting.
    let (warmed, moded, modeled) = tokio::join!(
        engine.warm(target("s1", tmp.path())),
        engine.set_mode("s1", "plan"),
        engine.set_model("s1", "haiku"),
    );
    warmed.unwrap();
    moded.unwrap();
    modeled.unwrap();
    // The engine publishes a call's state before it answers.
    assert!(engine.state("s1").is_some());
    until(&mut updates, |s| matches!(s.process, Process::Live { .. })).await;
    assert_eq!(
        *modes.lock().unwrap(),
        [(Some("plan".to_owned()), Some("haiku".to_owned()))]
    );
    engine.stop("s1").await.unwrap();
}

/// Review R7: a refused resume says why as a kind the UI can rely on, not only as text.
#[tokio::test(flavor = "multi_thread")]
async fn r7_a_refused_resume_carries_its_kind() {
    let tmp = tempfile::tempdir().unwrap();
    let listing =
        r#"[{"pid": 999999, "sessionId": "s1", "status": "idle", "kind": "interactive"}]"#;
    let (engine, mut updates, _) = start_engine(tmp.path(), Some(listing));
    engine.warm(target("s1", tmp.path())).await.unwrap();
    let state = until(&mut updates, |s| s.process == Process::Asleep).await;
    assert_eq!(state.refused, Some(Refusal::Elsewhere));

    let tmp = tempfile::tempdir().unwrap();
    let (engine, mut updates, _) = start_engine(tmp.path(), None);
    engine.warm(target("s2", tmp.path())).await.unwrap();
    let state = until(&mut updates, |s| s.process == Process::Asleep).await;
    assert_eq!(state.refused, Some(Refusal::Unknown));
    // Going ahead clears it.
    let mut ahead = target("s2", tmp.path());
    ahead.resume_unknown = true;
    engine.warm(ahead).await.unwrap();
    let state = until(&mut updates, |s| matches!(s.process, Process::Live { .. })).await;
    assert_eq!(state.refused, None);
    engine.stop("s2").await.unwrap();
}

/// Third round, T3: a start that fails after the check before a resume (the folder moved,
/// `claude` missing) said so only in its notice; the composer, which gives a refused message
/// back by the refusal's kind, lost the message.
#[tokio::test(flavor = "multi_thread")]
async fn t3_a_start_that_fails_says_so_as_a_refusal() {
    let tmp = tempfile::tempdir().unwrap();
    let mut config = EngineConfig::new(tmp.path().join("no-such-claude.exe").into_os_string());
    config.check_before_resume = true;
    let (engine, mut updates) = Engine::start(config);
    // The check itself cannot run this program either: live status unknown, resumed anyway.
    let mut ahead = target("s3", tmp.path());
    ahead.resume_unknown = true;
    engine.warm(ahead).await.unwrap();
    let state = until(&mut updates, |s| s.process == Process::Asleep).await;
    assert!(
        state
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("could not start"),
        "{state:?}"
    );
    assert_eq!(state.refused, Some(Refusal::Failed), "{state:?}");
}
