//! Phase 7b.31: the message list's search box (the user's request, 2026-11-12) matches the whole
//! text of the user's messages, not only the first line the list shows, without regard to case.

use std::fs;

use hive_core::transcript::open::OpenTranscript;
use serde_json::json;

fn transcript_line(
    kind: &str,
    uuid: &str,
    parent: Option<&str>,
    fields: serde_json::Value,
) -> String {
    let mut line = json!({
        "type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
        "timestamp": "2026-11-13T10:00:00.000Z", "cwd": "E:/p", "version": "2.1.322",
        "sessionId": "s"
    });
    for (k, v) in fields.as_object().unwrap() {
        line[k] = v.clone();
    }
    format!("{line}\n")
}

fn prompt(uuid: &str, parent: Option<&str>, text: &str) -> String {
    transcript_line(
        "user",
        uuid,
        parent,
        json!({"message": {"role": "user", "content": text}}),
    )
}

fn reply(uuid: &str, parent: &str, text: &str) -> String {
    transcript_line(
        "assistant",
        uuid,
        Some(parent),
        json!({"message": {"id": format!("m-{uuid}"), "model": "claude-opus-5-5", "role": "assistant",
               "content": [{"type": "text", "text": text}]}}),
    )
}

fn session() -> (tempfile::TempDir, OpenTranscript) {
    let mut text = prompt(
        "p1",
        None,
        "Look at the flight model.\nThen check the RUDDER trim.",
    );
    text += &reply("a1", "p1", "The rudder trim is fine.");
    text += &prompt("p2", Some("a1"), "Now the landing gear.");
    text += &reply("a2", "p2", "Done.");
    text += &transcript_line(
        "user",
        "c1",
        Some("a2"),
        json!({"message": {"role": "user", "content": "<command-name>/effort</command-name>\n<command-message>effort</command-message>\n<command-args>rudder</command-args>"}}),
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    fs::write(&path, text).unwrap();
    let mut open = OpenTranscript::open(&path).unwrap();
    while !open.history_done() {
        open.read_history().unwrap();
    }
    (dir, open)
}

#[test]
fn a_search_matches_a_messages_whole_text_without_regard_to_case() {
    let (_dir, open) = session();
    let model = open.model();
    let ids: Vec<String> = model.user_messages().into_iter().map(|m| m.item).collect();
    assert_eq!(ids.len(), 2, "two messages: {ids:?}");
    // Past the first line the list shows, and in another case; not the reply that says it too,
    // nor the slash command whose args do.
    assert_eq!(model.user_messages_matching("rudder"), vec![ids[0].clone()]);
    assert_eq!(
        model.user_messages_matching("LANDING"),
        vec![ids[1].clone()]
    );
    assert_eq!(model.user_messages_matching("the"), ids);
    assert!(model.user_messages_matching("aileron").is_empty());
}

#[test]
fn an_empty_search_matches_every_message() {
    let (_dir, open) = session();
    let model = open.model();
    let ids: Vec<String> = model.user_messages().into_iter().map(|m| m.item).collect();
    assert_eq!(model.user_messages_matching(""), ids);
}

// A local server's sessions at once (7b.31): 1 to SESSIONS_MAX, or no limit; a server kept before
// version 24 has none.

fn server(sessions: Option<u32>) -> hive_core::local::LocalServer {
    hive_core::local::LocalServer {
        id: "qwen".into(),
        name: "Qwen".into(),
        url: "http://localhost:8080".into(),
        model: "qwen3-coder".into(),
        context: 65_536,
        sessions,
    }
}

#[test]
fn a_servers_limit_is_one_to_the_most_or_none() {
    use hive_core::local::{SESSIONS_MAX, check_server};
    for ok in [None, Some(1), Some(3), Some(SESSIONS_MAX)] {
        assert_eq!(check_server(server(ok)).unwrap().sessions, ok);
    }
    for bad in [Some(0), Some(SESSIONS_MAX + 1)] {
        let why = check_server(server(bad)).unwrap_err();
        assert!(why.contains("sessions at once"), "{why}");
    }
}

#[test]
fn a_server_kept_without_a_limit_reads_as_none() {
    let kept: hive_core::local::LocalServer = serde_json::from_value(json!({
        "id": "qwen", "name": "Qwen", "url": "http://localhost:8080",
        "model": "qwen3-coder", "context": 65536
    }))
    .unwrap();
    assert_eq!(kept.sessions, None);
}

// The picker's Codex list (7b.31): a Codex session's process, once initialized, asks model/list
// and windowsSandbox/readiness before its thread (c14), and what it reads is the list from then
// on, with the default and the readiness the cache does not hold.

fn fake_codex_engine(
    probe: &str,
    refresh: bool,
    cache: Option<std::path::PathBuf>,
) -> (
    hive_core::engine::Engine,
    tokio::sync::mpsc::UnboundedReceiver<hive_core::engine::Update>,
) {
    let deps = std::env::current_exe().unwrap();
    let dir = deps.parent().unwrap().parent().unwrap();
    let fake = dir.join(format!("fake-codex{}", std::env::consts::EXE_SUFFIX));
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.167.2/stream")
        .join(format!("{probe}.jsonl"));
    let mut config = hive_core::engine::EngineConfig::new("claude-is-not-run".into());
    config.codex_program = fake.into_os_string();
    config
        .env
        .push(("FAKE_CODEX_FIXTURE".into(), fixture.into_os_string()));
    config.codex_refresh = refresh;
    config.codex_models_cache = cache;
    hive_core::engine::Engine::start(config)
}

fn codex_draft() -> hive_core::engine::Target {
    hive_core::engine::Target {
        session: "draft-1".into(),
        cwd: std::env::temp_dir().to_string_lossy().into_owned(),
        start: hive_core::engine::Start::New,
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
        engine: Some(hive_core::index::Engine::Codex),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_codex_sessions_process_refreshes_the_pickers_list() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("models_cache.json");
    let (engine, mut updates) = fake_codex_engine("c14-session-models", true, Some(cache));
    // No cache here: no list until a session reads one.
    assert!(engine.codex_models().await.is_err());
    engine.warm(codex_draft()).await.unwrap();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
    let models = loop {
        let update = tokio::time::timeout_at(deadline, updates.recv())
            .await
            .expect("timed out before the list")
            .expect("the engine runs");
        if let hive_core::engine::Update::CodexModels(models) = update {
            break models;
        }
    };
    let values: Vec<&str> = models.models.iter().map(|m| m.value.as_str()).collect();
    assert_eq!(values, ["gpt-6-luna", "gpt-5.6-terra", "gpt-5.6-luna"]);
    assert_eq!(models.default_model.as_deref(), Some("gpt-6-luna"));
    assert_eq!(models.sandbox_ready, Some(true), "c14 read ready");
    assert_eq!(engine.codex_models().await.unwrap(), models);
    engine.end_all().await;
}

/// With the refresh off (a test on a probe recorded without it), the process asks neither: c01
/// takes initialize, then thread/start, and a draft's message runs its turn as before.
#[tokio::test(flavor = "multi_thread")]
async fn with_the_refresh_off_a_codex_process_asks_no_list() {
    let (engine, mut updates) = fake_codex_engine("c01-text", false, None);
    engine
        .send(
            codex_draft(),
            hive_core::engine::Outgoing {
                uuid: "hive-ok".into(),
                text: "ok".into(),
                attachments: Vec::new(),
            },
        )
        .await
        .unwrap();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let update = tokio::time::timeout_at(deadline, updates.recv())
            .await
            .expect("timed out before the rename")
            .expect("the engine runs");
        assert!(!matches!(update, hive_core::engine::Update::CodexModels(_)));
        if let hive_core::engine::Update::Renamed { .. } = update {
            break;
        }
    }
    engine.end_all().await;
}
