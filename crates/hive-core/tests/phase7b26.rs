//! Phase 7b.26 in core: local model servers (items 258 and 260, decided with the user
//! 2026-11-11). A server is kept in Settings without its key; a session started on one gets the
//! server's model and environment and is recorded to it, so it resumes there, and a session Hive
//! has no record of is placed by the model its transcript names.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::engine::{Start, Target};
use hive_core::local::LocalServer;
use hive_core::state::State;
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

#[test]
fn a_server_is_kept_without_its_key_and_removed_keeping_its_sessions_records() {
    let tmp = root();
    let mut state = open(&tmp);
    let saved = state.save_local_server(qwen()).unwrap();
    assert_eq!(saved.local_servers.len(), 1);
    assert_eq!(saved.local_servers[0].url, "https://llama.example");
    // Saved again under the same id: replaced, not added.
    let mut renamed = qwen();
    renamed.name = "Qwen".into();
    assert_eq!(
        state
            .save_local_server(renamed)
            .unwrap()
            .local_servers
            .len(),
        1
    );
    let mut bad = qwen();
    bad.url = "llama.example".into();
    assert!(state.save_local_server(bad).is_err());
    state
        .place_local(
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
    let mut state = open(&tmp);
    assert_eq!(state.settings().local_servers[0].name, "Qwen");
    assert_eq!(
        state
            .settings()
            .local_sessions
            .get("s1")
            .map(String::as_str),
        Some("qwen")
    );
    let left = state.remove_local_server("qwen").unwrap();
    assert!(left.local_servers.is_empty());
    // Review finding 2: its sessions' records stay, so such a session is refused rather than
    // resumed on the user's login, and runs there again if the server is added back.
    assert_eq!(
        left.local_sessions.get("s1").map(String::as_str),
        Some("qwen")
    );
    let err = state
        .place_local(target("s1", Start::Resume), key)
        .unwrap_err();
    assert!(err.contains("no longer has"), "{err}");
    state.save_local_server(qwen()).unwrap();
    let back = state.place_local(target("s1", Start::Resume), key).unwrap();
    assert_eq!(back.local.as_deref(), Some("qwen"));
}

#[test]
fn a_session_started_on_a_server_gets_its_model_and_env_and_resumes_there() {
    let tmp = root();
    let mut state = open(&tmp);
    state.save_local_server(qwen()).unwrap();
    let mut new = target("s1", Start::New);
    new.local = Some("qwen".into());
    new.model = Some("opus".into());
    let placed = state.place_local(new, key).unwrap();
    assert_eq!(placed.model.as_deref(), Some("qwen3-coder"));
    assert_eq!(
        var(&placed, "ANTHROPIC_BASE_URL"),
        Some("https://llama.example")
    );
    assert_eq!(var(&placed, "ANTHROPIC_API_KEY"), Some("the-key"));

    // Resumed with no server named: Hive's record places it.
    let resumed = state.place_local(target("s1", Start::Resume), key).unwrap();
    assert_eq!(resumed.local.as_deref(), Some("qwen"));
    assert_eq!(resumed.model.as_deref(), Some("qwen3-coder"));

    // A fork of it runs on the same server, and is recorded under its own id.
    let fork = target("s2", Start::Fork { from: "s1".into() });
    let forked = state.place_local(fork, key).unwrap();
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
    let mut state = open(&tmp);
    state.save_local_server(qwen()).unwrap();
    let never = |_: &str| -> std::io::Result<Option<String>> { panic!("no key is read") };
    let plain = state.place_local(target("s9", Start::New), never).unwrap();
    assert_eq!(plain.local, None);
    assert!(plain.local_env.is_empty());
    assert_eq!(plain.model, None);
    assert!(state.settings().local_sessions.is_empty());

    let mut gone = target("s9", Start::New);
    gone.local = Some("gone".into());
    let err = state.place_local(gone, never).unwrap_err();
    assert!(err.contains("gone"), "{err}");

    // A key that cannot be read stops the start rather than running without it.
    let mut on = target("s9", Start::New);
    on.local = Some("qwen".into());
    let broken =
        |_: &str| -> std::io::Result<Option<String>> { Err(std::io::Error::other("store locked")) };
    let err = state.place_local(on, broken).unwrap_err();
    assert!(err.contains("store locked"), "{err}");
    assert!(state.settings().local_sessions.is_empty());
}

#[test]
fn a_session_hive_has_no_record_of_is_placed_by_its_transcripts_model() {
    let tmp = root();
    transcript(&tmp, "w1", "qwen3-coder");
    transcript(&tmp, "c1", "claude-opus-5-5");
    let mut state = open(&tmp);
    state.save_local_server(qwen()).unwrap();
    state.open_session("w1").unwrap();
    state.open_session("c1").unwrap();
    let placed = state.place_local(target("w1", Start::Resume), key).unwrap();
    assert_eq!(placed.local.as_deref(), Some("qwen"));
    assert_eq!(
        state
            .settings()
            .local_sessions
            .get("w1")
            .map(String::as_str),
        Some("qwen")
    );
    let claude = state.place_local(target("c1", Start::Resume), key).unwrap();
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
    window.with(|s| s.remove_local_server("qwen")).unwrap();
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
