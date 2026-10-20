//! Phase 5b code review: the session engine's findings that need a process (fake-claude).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
        mode: None,
        resume_unknown: false,
    }
}

/// An engine whose processes replay p10, with `agents` as the live listing (`None`: the listing
/// fails); it records each process's permission mode.
fn engine(
    dir: &Path,
    agents: Option<&str>,
) -> (
    Engine,
    mpsc::UnboundedReceiver<Update>,
    Arc<Mutex<Vec<(Option<String>, Option<String>)>>>,
) {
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
    let (engine, mut updates, modes) = engine(tmp.path(), Some("[]"));
    engine.warm(target("s1", tmp.path())).await.unwrap();
    // The check before a resume is still running: the process has not started.
    assert_eq!(
        engine.state("s1").map(|s| s.process),
        Some(Process::Starting)
    );
    engine.set_mode("s1", "plan").await.unwrap();
    engine.set_model("s1", "haiku").await.unwrap();
    until(&mut updates, |s| matches!(s.process, Process::Live { .. })).await;
    assert_eq!(
        *modes.lock().unwrap(),
        [(Some("plan".to_owned()), Some("haiku".to_owned()))]
    );
    engine.stop("s1").await.unwrap();
}
