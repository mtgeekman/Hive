//! Phase 7b.26 in core: local model servers (items 258 and 260, decided with the user
//! 2026-11-11). A server is kept in Settings without its key; a session started on one gets the
//! server's model and environment and is recorded to it, so it resumes there, and a session Hive
//! has no record of is placed by the model its transcript names.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::engine::{Start, Target};
use hive_core::local::LocalServer;
use hive_core::state::{State, Window};
use serde_json::json;

const FOLDER: &str = "E--rig";

fn root() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("claude").join("projects").join(FOLDER)).unwrap();
    fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    tmp
}

fn open(tmp: &tempfile::TempDir) -> State {
    State::open(
        ClaudeRoot::at(tmp.path().join("claude")),
        &tmp.path().join("Hive"),
    )
}

fn qwen() -> LocalServer {
    LocalServer {
        id: "qwen".into(),
        name: "Qwen on llama".into(),
        url: "https://llama.example/".into(),
        model: "qwen3-coder".into(),
        context: 262_144,
        sessions: None,
    }
}

fn target(session: &str, start: Start) -> Target {
    Target {
        session: session.into(),
        cwd: "E:/rig".into(),
        start,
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

fn var<'a>(target: &'a Target, name: &str) -> Option<&'a str> {
    target
        .local_env
        .vars()
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

fn key(id: &str) -> std::io::Result<Option<String>> {
    assert_eq!(id, "qwen", "the key read is the placed server's");
    Ok(Some("the-key".into()))
}

/// A transcript in the project folder whose assistant reply names `model`.
fn transcript(tmp: &tempfile::TempDir, session: &str, model: &str) {
    let lines = [
        json!({"type": "user", "uuid": format!("p-{session}"), "parentUuid": null, "isSidechain": false,
               "cwd": "E:\\rig", "timestamp": "2026-11-11T10:00:00.000Z",
               "message": {"role": "user", "content": format!("hi from {session}")}}),
        json!({"type": "assistant", "uuid": "a", "parentUuid": format!("p-{session}"), "isSidechain": false,
               "timestamp": "2026-11-11T10:00:01.000Z",
               "message": {"id": "m", "role": "assistant", "model": model,
                           "content": [{"type": "text", "text": "hello"}],
                           "usage": {"input_tokens": 1}}}),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let path = tmp
        .path()
        .join("claude")
        .join("projects")
        .join(FOLDER)
        .join(format!("{session}.jsonl"));
    fs::write(path, text).unwrap();
}

/// The window as the shell drives it: a target placed, then recorded once the engine took it.
struct W(Window);

impl W {
    fn place(
        &self,
        target: Target,
        key: impl FnOnce(&str) -> std::io::Result<Option<String>>,
    ) -> Result<Target, String> {
        let placed = self.0.place_local(target, key)?;
        self.0.record_local(&placed)?;
        Ok(placed)
    }

    fn save(&self, server: LocalServer) -> Result<hive_core::settings::Settings, String> {
        self.0.with(|s| s.save_local_server(server))
    }

    fn remove(&self, id: &str) -> Result<hive_core::settings::Settings, String> {
        self.0.with(|s| s.remove_local_server(id))
    }

    fn settings(&self) -> hive_core::settings::Settings {
        self.0.with(|s| s.settings())
    }

    fn open_session(&self, id: &str) -> Result<(), String> {
        self.0.open_session(id).map(drop)
    }
}

#[test]
fn a_server_is_kept_without_its_key_and_removed_keeping_its_sessions_records() {
    let tmp = root();
    let state = W(Window::new(open(&tmp)));
    let saved = state.save(qwen()).unwrap();
    assert_eq!(saved.local_servers.len(), 1);
    assert_eq!(saved.local_servers[0].url, "https://llama.example");
    // Saved again under the same id: replaced, not added.
    let mut renamed = qwen();
    renamed.name = "Qwen".into();
    assert_eq!(state.save(renamed).unwrap().local_servers.len(), 1);
    let mut bad = qwen();
    bad.url = "llama.example".into();
    assert!(state.save(bad).is_err());
    state
        .place(
            {
                let mut t = target("s1", Start::New);
                t.local = Some("qwen".into());
                t
            },
            key,
        )
        .unwrap();
    drop(state);

    let file = fs::read_to_string(tmp.path().join("Hive").join("settings.json")).unwrap();
    assert!(file.contains("Qwen"), "{file}");
    assert!(
        !file.contains("the-key"),
        "a key is never in Hive's files: {file}"
    );
    let state = W(Window::new(open(&tmp)));
    assert_eq!(state.settings().local_servers[0].name, "Qwen");
    assert_eq!(
        state
            .settings()
            .local_sessions
            .get("s1")
            .map(String::as_str),
        Some("qwen")
    );
    let left = state.remove("qwen").unwrap();
    assert!(left.local_servers.is_empty());
    // Review finding 2: its sessions' records stay, so such a session is refused rather than
    // resumed on the user's login, and runs there again if a server is saved under that id (Settings gives none out).
    assert_eq!(
        left.local_sessions.get("s1").map(String::as_str),
        Some("qwen")
    );
    let err = state.place(target("s1", Start::Resume), key).unwrap_err();
    assert!(err.contains("no longer has"), "{err}");
    state.save(qwen()).unwrap();
    let back = state.place(target("s1", Start::Resume), key).unwrap();
    assert_eq!(back.local.as_deref(), Some("qwen"));
}

#[test]
fn a_session_started_on_a_server_gets_its_model_and_env_and_resumes_there() {
    let tmp = root();
    let state = W(Window::new(open(&tmp)));
    state.save(qwen()).unwrap();
    let mut new = target("s1", Start::New);
    new.local = Some("qwen".into());
    new.model = Some("opus".into());
    let placed = state.place(new, key).unwrap();
    assert_eq!(placed.model.as_deref(), Some("qwen3-coder"));
    assert_eq!(
        var(&placed, "ANTHROPIC_BASE_URL"),
        Some("https://llama.example")
    );
    assert_eq!(var(&placed, "ANTHROPIC_API_KEY"), Some("the-key"));

    // Resumed with no server named: Hive's record places it.
    let resumed = state.place(target("s1", Start::Resume), key).unwrap();
    assert_eq!(resumed.local.as_deref(), Some("qwen"));
    assert_eq!(resumed.model.as_deref(), Some("qwen3-coder"));

    // A fork of it runs on the same server, and is recorded under its own id.
    let fork = target("s2", Start::Fork { from: "s1".into() });
    let forked = state.place(fork, key).unwrap();
    assert_eq!(forked.local.as_deref(), Some("qwen"));
    assert_eq!(
        state
            .settings()
            .local_sessions
            .get("s2")
            .map(String::as_str),
        Some("qwen")
    );
}

#[test]
fn a_session_on_the_login_is_left_alone_and_a_missing_server_is_an_error() {
    let tmp = root();
    let state = W(Window::new(open(&tmp)));
    state.save(qwen()).unwrap();
    let never = |_: &str| -> std::io::Result<Option<String>> { panic!("no key is read") };
    // Review finding 1: placing records nothing; the shell records once the engine took the target.
    let mut picked = target("s8", Start::New);
    picked.local = Some("qwen".into());
    state.0.place_local(picked, key).unwrap();
    assert!(state.settings().local_sessions.is_empty());
    let plain = state.place(target("s9", Start::New), never).unwrap();
    assert_eq!(plain.local, None);
    assert!(plain.local_env.is_empty());
    assert_eq!(plain.model, None);
    assert!(state.settings().local_sessions.is_empty());

    let mut gone = target("s9", Start::New);
    gone.local = Some("gone".into());
    let err = state.place(gone, never).unwrap_err();
    assert!(err.contains("gone"), "{err}");

    // A key that cannot be read stops the start rather than running without it.
    let mut on = target("s9", Start::New);
    on.local = Some("qwen".into());
    let broken =
        |_: &str| -> std::io::Result<Option<String>> { Err(std::io::Error::other("store locked")) };
    let err = state.place(on, broken).unwrap_err();
    assert!(err.contains("store locked"), "{err}");
    assert!(state.settings().local_sessions.is_empty());
}

#[test]
fn a_session_hive_has_no_record_of_is_placed_by_its_transcripts_model() {
    let tmp = root();
    transcript(&tmp, "w1", "qwen3-coder");
    transcript(&tmp, "c1", "claude-opus-5-5");
    let state = W(Window::new(open(&tmp)));
    state.save(qwen()).unwrap();
    state.open_session("w1").unwrap();
    state.open_session("c1").unwrap();
    let placed = state.place(target("w1", Start::Resume), key).unwrap();
    assert_eq!(placed.local.as_deref(), Some("qwen"));
    assert_eq!(
        state
            .settings()
            .local_sessions
            .get("w1")
            .map(String::as_str),
        Some("qwen")
    );
    let claude = state.place(target("c1", Start::Resume), key).unwrap();
    assert_eq!(claude.local, None);
}

/// A transcript in the project folder whose last cost line puts `usd` on `model`.
fn costed(tmp: &tempfile::TempDir, session: &str, model: &str, usd: f64) {
    transcript(tmp, session, model);
    let path = tmp
        .path()
        .join("claude")
        .join("projects")
        .join(FOLDER)
        .join(format!("{session}.jsonl"));
    let mut text = fs::read_to_string(&path).unwrap();
    let cost = json!({"type": "cost-state", "sessionId": session, "totalCostUSD": usd,
        "modelUsage": {model: {"inputTokens": 10, "outputTokens": 5, "costUSD": usd}}});
    text.push_str(&format!("{cost}\n"));
    fs::write(path, text).unwrap();
}

/// Item 261 (decided 2026-11-11): local sessions show tokens, no dollars, so neither the project's
/// spend nor the spend limits count them: one Hive recorded to a server, and, while a server is
/// kept, one whose cost line names only servers' models.
#[test]
fn local_sessions_are_left_out_of_the_projects_spend_and_the_limits() {
    let tmp = root();
    costed(&tmp, "c1", "claude-opus-5-5", 1.0);
    costed(&tmp, "w1", "qwen3-coder", 2.0);
    costed(&tmp, "s1", "claude-haiku-5-5", 4.0);
    let mut state = open(&tmp);
    state.save_local_server(qwen()).unwrap();
    state.remember_local_session("s1", "qwen").unwrap();
    let window = hive_core::state::Window::new(state);
    let key = window.with(|s| s.project_key_at("E:\\rig"));

    let project = window.project_spend(&key);
    assert_eq!(project.spend.micros, 1_000_000, "{project:?}");
    assert_eq!(project.spend.counted, 1);
    assert_eq!(
        project
            .spend
            .models
            .iter()
            .map(|m| m.model.as_str())
            .collect::<Vec<_>>(),
        ["claude-opus-5-5"]
    );
    let period = window.spend_since(0);
    let micros: u64 = period.points.iter().map(|p| p.micros).sum();
    assert_eq!(micros, 1_000_000, "{period:?}");
    assert!(!period.last_totals.contains_key("w1"));

    // With the server gone a session is placed by its record only: the one recorded is still
    // left out, and the one its model named is counted as any other.
    // 7b.50: only a server kept here explains commands, and its removal takes the pick with it.
    assert!(
        window
            .with(|s| s.set_explain_server(Some("gone".into())))
            .is_err()
    );
    let picked = window.with(|s| s.set_explain_server(Some("qwen".into())));
    assert_eq!(picked.unwrap().explain_server.as_deref(), Some("qwen"));
    let left = window.with(|s| s.remove_local_server("qwen")).unwrap();
    assert_eq!(left.explain_server, None);
    let after = window.project_spend(&key);
    assert_eq!(after.spend.micros, 3_000_000, "{after:?}");
}

/// Item 261: a live session on a server says so, so the UI adds none of what it reports.
#[tokio::test(flavor = "multi_thread")]
async fn a_live_session_on_a_server_says_which() {
    use hive_core::engine::{Engine, EngineConfig, Process, Update};
    let deps = std::env::current_exe().unwrap();
    let dir = deps.parent().unwrap().parent().unwrap();
    let fake = dir.join(format!("fake-claude{}", std::env::consts::EXE_SUFFIX));
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/cli-2.1.322/stream/p10.jsonl");
    let mut config = EngineConfig::new(fake.into());
    config.customize = Some(std::sync::Arc::new(move |_: &Target, options| {
        options.env.push((
            "FAKE_CLAUDE_FIXTURE".into(),
            fixture.clone().into_os_string(),
        ));
    }));
    let (engine, mut updates) = Engine::start(config);
    let tmp = tempfile::tempdir().unwrap();
    let mut on = target("local-1", Start::New);
    on.cwd = tmp.path().to_string_lossy().into_owned();
    on.local = Some("qwen".into());
    on.local_env = hive_core::local::LocalEnv::for_server(&qwen(), None);
    let mut plain = on.clone();
    plain.session = "plain-1".into();
    plain.local = None;
    plain.local_env = Default::default();
    engine.warm(on).await.unwrap();
    engine.warm(plain).await.unwrap();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut seen = std::collections::HashMap::new();
    while seen.len() < 2 {
        let update = tokio::time::timeout_at(deadline, updates.recv())
            .await
            .expect("timed out")
            .expect("the engine runs");
        if let Update::State(state) = update
            && matches!(state.process, Process::Live { .. })
        {
            seen.insert(state.session.clone(), state.local.clone());
        }
    }
    assert_eq!(seen["local-1"].as_deref(), Some("qwen"));
    assert_eq!(seen["plain-1"], None);
    engine.end_all().await;
}

fn fake_engine() -> (
    hive_core::engine::Engine,
    tokio::sync::mpsc::UnboundedReceiver<hive_core::engine::Update>,
) {
    use hive_core::engine::{Engine, EngineConfig};
    let deps = std::env::current_exe().unwrap();
    let dir = deps.parent().unwrap().parent().unwrap();
    let fake = dir.join(format!("fake-claude{}", std::env::consts::EXE_SUFFIX));
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/cli-2.1.322/stream/p10.jsonl");
    let mut config = EngineConfig::new(fake.into());
    config.customize = Some(std::sync::Arc::new(move |_: &Target, options| {
        options.env.push((
            "FAKE_CLAUDE_FIXTURE".into(),
            fixture.clone().into_os_string(),
        ));
    }));
    Engine::start(config)
}

async fn until(
    updates: &mut tokio::sync::mpsc::UnboundedReceiver<hive_core::engine::Update>,
    session: &str,
    done: impl Fn(&hive_core::engine::LiveState) -> bool,
) -> hive_core::engine::LiveState {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let update = tokio::time::timeout_at(deadline, updates.recv())
            .await
            .expect("timed out")
            .expect("the engine runs");
        if let hive_core::engine::Update::State(state) = update
            && state.session == session
            && done(&state)
        {
            return *state;
        }
    }
}

/// Review findings 1 and 4: a server picked after the session's process started (the composer's
/// focus warms it on the login) starts it again on the server before any turn, so the session never
/// runs on one while recorded to another; after a turn the change is refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_picked_after_the_process_started_restarts_it_before_a_turn() {
    use hive_core::engine::{Outgoing, Process};
    let (engine, mut updates) = fake_engine();
    let tmp = tempfile::tempdir().unwrap();
    let mut plain = target("n1", Start::New);
    plain.cwd = tmp.path().to_string_lossy().into_owned();
    let mut on = plain.clone();
    on.local = Some("qwen".into());
    on.local_env = hive_core::local::LocalEnv::for_server(&qwen(), None);

    engine.warm(plain.clone()).await.unwrap();
    let first = until(&mut updates, "n1", |s| {
        matches!(s.process, Process::Live { .. })
    })
    .await;
    assert_eq!(first.local, None);
    engine.warm(on.clone()).await.unwrap();
    let again = until(&mut updates, "n1", |s| {
        matches!(s.process, Process::Live { .. }) && s.local.is_some()
    })
    .await;
    assert_eq!(again.local.as_deref(), Some("qwen"));
    assert_ne!(again.process, first.process, "a new process");

    // Back to the login before a turn: started again too.
    engine.warm(plain.clone()).await.unwrap();
    until(&mut updates, "n1", |s| {
        matches!(s.process, Process::Live { .. }) && s.local.is_none()
    })
    .await;

    // After a turn the session's server is its own.
    let message = Outgoing {
        uuid: "m1".into(),
        text: "hello".into(),
        attachments: Vec::new(),
    };
    engine.send(plain.clone(), message).await.unwrap();
    until(&mut updates, "n1", |s| s.turns > 0).await;
    let err = engine.warm(on).await.unwrap_err();
    assert!(err.contains("Continue on another model"), "{err}");
    engine.end_all().await;
}

/// Re-review RR1: a new session's server is the picker's alone. Warmed on a server (and so
/// recorded) and then moved back to Claude before its first message, it starts on the login.
#[test]
fn a_new_session_moved_back_to_claude_is_not_put_on_its_record() {
    let tmp = root();
    let state = W(Window::new(open(&tmp)));
    state.save(qwen()).unwrap();
    let mut on = target("n2", Start::New);
    on.local = Some("qwen".into());
    state.place(on, key).unwrap();
    let back = state.place(target("n2", Start::New), key).unwrap();
    assert_eq!(back.local, None);
    assert!(back.local_env.is_empty());
    // Third round: its record goes, so once it is a resume it is not put on the server.
    assert!(!state.settings().local_sessions.contains_key("n2"));
    let resumed = state.place(target("n2", Start::Resume), key).unwrap();
    assert_eq!(resumed.local, None);
}

/// Re-review RR2: a message already sent, before its turn has begun, holds the process to its
/// server: a change then is refused, not a restart that loses the message.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_change_with_a_message_on_its_way_is_refused() {
    use hive_core::engine::{Outgoing, Process};
    let (engine, mut updates) = fake_engine();
    let tmp = tempfile::tempdir().unwrap();
    let mut plain = target("n3", Start::New);
    plain.cwd = tmp.path().to_string_lossy().into_owned();
    let mut on = plain.clone();
    on.local = Some("qwen".into());
    on.local_env = hive_core::local::LocalEnv::for_server(&qwen(), None);
    engine.warm(plain.clone()).await.unwrap();
    until(&mut updates, "n3", |s| {
        matches!(s.process, Process::Live { .. })
    })
    .await;
    let message = Outgoing {
        uuid: "m1".into(),
        text: "hello".into(),
        attachments: Vec::new(),
    };
    engine.send(plain, message).await.unwrap();
    let err = engine.warm(on).await.unwrap_err();
    assert!(err.contains("Continue on another model"), "{err}");
    engine.end_all().await;
}
