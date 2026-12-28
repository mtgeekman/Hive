//! Codex sessions through Hive's engine on every tested Codex version (`codex::TESTED`; 7b.32,
//! when 0.169.0 joined 0.167.2), on fake-codex replaying each version's recordings. A version's
//! own tests pin its recorded values; here they are read from the recording, so a new version
//! runs the same checks before it is listed.

use std::path::PathBuf;
use std::time::Duration;

use hive_core::engine::{Engine, EngineConfig, LiveState, Outgoing, Start, Target, Turn, Update};
use hive_core::index::Engine as Cli;
use hive_protocol::codex::TESTED;
use tokio::sync::mpsc::UnboundedReceiver;

fn fixture(version: &str, probe: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../fixtures/codex-{version}/stream/{probe}.jsonl"
    ))
}

/// The recording's out rows, as JSON.
fn out_rows(version: &str, probe: &str) -> Vec<serde_json::Value> {
    std::fs::read_to_string(fixture(version, probe))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .filter(|r| r["dir"] == "out")
        .map(|r| r["msg"].clone())
        .collect()
}

/// The thread Codex named for the recording's `thread/start`, and its turn's final answer.
fn recorded(version: &str, probe: &str) -> (String, String) {
    let rows = out_rows(version, probe);
    let thread = rows
        .iter()
        .find_map(|m| m.pointer("/result/thread/id").and_then(|v| v.as_str()))
        .expect("thread/start answered")
        .to_owned();
    let answer = rows
        .iter()
        .rev()
        .filter(|m| m["method"] == "item/completed")
        .find_map(|m| {
            let item = &m["params"]["item"];
            (item["type"] == "agentMessage" && item["phase"] != "commentary")
                .then(|| item["text"].as_str().unwrap_or_default().to_owned())
        })
        .expect("an answer");
    (thread, answer)
}

fn engine(version: &str, probe: &str) -> (Engine, UnboundedReceiver<Update>) {
    let deps = std::env::current_exe().unwrap();
    let dir = deps.parent().unwrap().parent().unwrap();
    let fake = dir.join(format!("fake-codex{}", std::env::consts::EXE_SUFFIX));
    let mut config = EngineConfig::new("claude-is-not-run".into());
    config.codex_program = fake.into_os_string();
    config.env.push((
        "FAKE_CODEX_FIXTURE".into(),
        fixture(version, probe).into_os_string(),
    ));
    Engine::start(config)
}

fn draft() -> Target {
    Target {
        session: "draft-1".into(),
        cwd: std::env::temp_dir().to_string_lossy().into_owned(),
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
        engine: Some(Cli::Codex),
    }
}

/// Every update until `done` holds for `session`'s state; the updates seen on the way.
async fn until(
    updates: &mut UnboundedReceiver<Update>,
    session: &str,
    done: impl Fn(&LiveState) -> bool,
) -> (LiveState, Vec<Update>) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut seen = Vec::new();
    loop {
        let update = tokio::time::timeout_at(deadline, updates.recv())
            .await
            .expect("timed out")
            .expect("the engine runs");
        if let Update::State(state) = &update
            && state.session == session
            && done(state)
        {
            return ((**state).clone(), seen);
        }
        seen.push(update);
    }
}

/// c01 on every version: a draft's first message starts its thread, the draft takes the id Codex
/// names, and the turn's reply streams and ends it.
#[tokio::test(flavor = "multi_thread")]
async fn on_every_version_a_drafts_message_starts_its_thread_and_runs_a_turn() {
    for version in TESTED {
        let (thread, answer) = recorded(version, "c01-text");
        let (engine, mut updates) = engine(version, "c01-text");
        engine
            .send(
                draft(),
                Outgoing {
                    uuid: "hive-ok".into(),
                    text: "ok".into(),
                    attachments: Vec::new(),
                },
            )
            .await
            .unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        loop {
            let update = tokio::time::timeout_at(deadline, updates.recv())
                .await
                .unwrap_or_else(|_| panic!("{version}: timed out before the rename"))
                .expect("the engine runs");
            if let Update::Renamed { from, to } = update {
                assert_eq!(from, "draft-1", "{version}");
                assert_eq!(to, thread, "{version}: Codex named it");
                break;
            }
        }
        let (done, during) = until(&mut updates, &thread, |s| s.turns == 1).await;
        assert_eq!(done.turn, Turn::Idle, "{version}");
        assert!(done.notice.is_none(), "{version}: {:?}", done.notice);
        let streamed: String = during
            .iter()
            .filter_map(|u| match u {
                Update::Text(t) => Some(t.text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(streamed, answer, "{version}");
        engine.end_all().await;
    }
}

/// c14 on every version: a session's process asks Codex's models and its sandbox's readiness
/// before its thread, and the picker's list is what model/list answered (7b.31).
#[tokio::test(flavor = "multi_thread")]
async fn on_every_version_a_sessions_process_refreshes_the_pickers_list() {
    for version in TESTED {
        let listed: Vec<String> = out_rows(version, "c14-session-models")
            .iter()
            .find_map(|m| {
                m.pointer("/result/data")
                    .and_then(|d| d.as_array())
                    .cloned()
            })
            .expect("model/list answered")
            .iter()
            .filter(|m| m["hidden"] != true)
            .map(|m| m["id"].as_str().unwrap().to_owned())
            .collect();
        let deps = std::env::current_exe().unwrap();
        let dir = deps.parent().unwrap().parent().unwrap();
        let mut config = EngineConfig::new("claude-is-not-run".into());
        config.codex_program = dir
            .join(format!("fake-codex{}", std::env::consts::EXE_SUFFIX))
            .into_os_string();
        config.env.push((
            "FAKE_CODEX_FIXTURE".into(),
            fixture(version, "c14-session-models").into_os_string(),
        ));
        config.codex_refresh = true;
        let (engine, mut updates) = Engine::start(config);
        engine.warm(draft()).await.unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        let models = loop {
            let update = tokio::time::timeout_at(deadline, updates.recv())
                .await
                .unwrap_or_else(|_| panic!("{version}: timed out before the list"))
                .expect("the engine runs");
            if let Update::CodexModels(models) = update {
                break models;
            }
        };
        let values: Vec<String> = models.models.iter().map(|m| m.value.clone()).collect();
        assert_eq!(values, listed, "{version}");
        assert!(models.default_model.is_some(), "{version}");
        assert!(models.sandbox_ready.is_some(), "{version}");
        engine.end_all().await;
    }
}
