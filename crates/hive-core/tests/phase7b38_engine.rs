//! Phase 7b.38: Antigravity sessions in the engine, on fake-agy replaying agy 1.5.21's recordings.
//! fake-agy takes Hive's lines by their method, so a test fails (its process exits 3) when Hive
//! sends what the recording did not take, or in another order; and it refuses an agy started
//! without --disable-telemetry.

use std::time::Duration;

use hive_core::agy::{Entry, Logs};
use hive_core::engine::{
    Choice, Engine, EngineConfig, LiveState, Outgoing, Start, Target, Turn, Update,
};
use hive_core::index::Engine as Cli;
use hive_core::render::ItemBody;
use hive_core::transcript::open::OpenTranscript;
use tokio::sync::mpsc::UnboundedReceiver;

fn fixture(probe: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/agy-1.5.24/stream")
        .join(format!("{probe}.jsonl"))
}

fn engine(probe: &str, logs: &Logs) -> (Engine, UnboundedReceiver<Update>) {
    let deps = std::env::current_exe().unwrap();
    let dir = deps.parent().unwrap().parent().unwrap();
    let fake = dir.join(format!("fake-agy{}", std::env::consts::EXE_SUFFIX));
    let mut config = EngineConfig::new("claude-is-not-run".into());
    config.agy_program = fake.into_os_string();
    config.agy_logs = logs.clone();
    config
        .env
        .push(("FAKE_AGY_FIXTURE".into(), fixture(probe).into_os_string()));
    Engine::start(config)
}

/// A new Antigravity draft, on the model and thinking level the probes asked for, so Hive sends
/// the probes' own requests.
fn draft(session: &str) -> Target {
    Target {
        session: session.into(),
        cwd: std::env::temp_dir().to_string_lossy().into_owned(),
        start: Start::New,
        model: Some("gemini-3.8-flash".into()),
        effort: Some("low".into()),
        mode: None,
        resume_unknown: false,
        project: None,
        local: None,
        local_env: Default::default(),
        tools: None,
        agent_of: None,
        chat: false,
        recorded_model: None,
        engine: Some(Cli::Antigravity),
    }
}

async fn until(
    updates: &mut UnboundedReceiver<Update>,
    done: impl Fn(&Update) -> bool,
) -> Vec<Update> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut seen = Vec::new();
    loop {
        let update = tokio::time::timeout_at(deadline, updates.recv())
            .await
            .expect("timed out")
            .expect("the engine runs");
        let stop = done(&update);
        seen.push(update);
        if stop {
            return seen;
        }
    }
}

fn state_of<'a>(update: &'a Update, session: &str) -> Option<&'a LiveState> {
    match update {
        Update::State(state) if state.session == session => Some(state),
        _ => None,
    }
}

/// a03 end to end: the draft's first message opens a session, which takes agy's id; the
/// command's permission is a card; Allow runs it; the turn ends idle; the session's rows open
/// from its log in memory: the prompt, the call with its output, the reply.
#[tokio::test(flavor = "multi_thread")]
async fn a_drafts_message_runs_a_turn_with_a_permission_card() {
    let logs = Logs::default();
    let (engine, mut updates) = engine("a03-permission-allow", &logs);
    engine
        .send(
            draft("draft-1"),
            Outgoing {
                uuid: "hive-u1".into(),
                text: "Run echo hive".into(),
                attachments: Vec::new(),
            },
        )
        .await
        .unwrap();
    let seen = until(&mut updates, |u| matches!(u, Update::Renamed { .. })).await;
    let session = match seen.last() {
        Some(Update::Renamed { from, to }) => {
            assert_eq!(from, "draft-1");
            to.clone()
        }
        _ => unreachable!(),
    };
    let seen = until(&mut updates, |u| {
        state_of(u, &session).is_some_and(|s| !s.cards.is_empty())
    })
    .await;
    let card = state_of(seen.last().unwrap(), &session).unwrap().cards[0].clone();
    assert_eq!(card.tool, "run_command");
    assert_eq!(card.rule, None, "agy offers no always option");
    engine
        .answer(&session, &card.request_id, Choice::Allow)
        .await
        .unwrap();
    until(&mut updates, |u| {
        state_of(u, &session).is_some_and(|s| s.turn == Turn::Idle && s.turns == 1)
    })
    .await;
    let log = logs
        .get(&session)
        .expect("the session's log, under agy's id");
    let entries: Vec<Entry> = log
        .from(0)
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_slice(l).unwrap())
        .collect();
    assert!(matches!(&entries[0], Entry::Prompt { id, .. } if id == "hive-u1"));
    let open = OpenTranscript::open_agy(log, &session);
    let items = open.model().items();
    assert!(matches!(items[0].body, ItemBody::Prompt(_)));
    assert!(items.iter().any(|i| i.id.starts_with("agy:call_")));
    assert!(matches!(items.last().unwrap().body, ItemBody::Reply(_)));
}

/// a05 end to end: Stop cancels the running prompt, the turn ends idle, and what streamed is a row.
#[tokio::test(flavor = "multi_thread")]
async fn stop_cancels_the_running_prompt() {
    let logs = Logs::default();
    let (engine, mut updates) = engine("a05-cancel", &logs);
    engine
        .send(
            draft("draft-2"),
            Outgoing {
                uuid: "hive-u2".into(),
                text: "count".into(),
                attachments: Vec::new(),
            },
        )
        .await
        .unwrap();
    let seen = until(&mut updates, |u| matches!(u, Update::Renamed { .. })).await;
    let Some(Update::Renamed { to: session, .. }) = seen.last().cloned() else {
        unreachable!()
    };
    until(&mut updates, |u| matches!(u, Update::Text(_))).await;
    engine.interrupt(&session).await.unwrap();
    until(&mut updates, |u| {
        state_of(u, &session).is_some_and(|s| s.turn == Turn::Idle && s.turns == 1)
    })
    .await;
    let open = OpenTranscript::open_agy(logs.get(&session).unwrap(), &session);
    assert!(matches!(
        open.model().items().last().unwrap().body,
        ItemBody::Reply(_)
    ));
}

/// Load conversation (the user's choice of 2026-12-01), a06 end to end: a past session with no
/// copy opens to an empty log (no placeholder row since the review's finding 5); warming the
/// session loads it, and agy's replay is written into it, the prompt and the reply as rows; the
/// shell hears the session to record it.
#[tokio::test(flavor = "multi_thread")]
async fn load_conversation_replays_into_the_sessions_log() {
    let logs = Logs::default();
    let session = "ea322cd7-5f32-4c0f-b49a-cd807cd85cb1";
    let log = hive_core::agy::Log::new();
    logs.insert(session, log.clone());
    let (engine, mut updates) = engine("a06-load", &logs);
    let mut target = draft(session);
    target.start = Start::Resume;
    target.model = None;
    target.effort = None;
    engine.warm(target).await.unwrap();
    let seen = until(&mut updates, |u| matches!(u, Update::AgySession { .. })).await;
    assert!(matches!(
        seen.last(),
        Some(Update::AgySession { session: s, .. }) if s == session
    ));
    let entries: Vec<Entry> = log
        .from(0)
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_slice(l).unwrap())
        .collect();
    assert!(matches!(&entries[0], Entry::Prompt { text, .. } if text.contains("heather")));
    assert!(matches!(&entries[1], Entry::Reply { .. }));
}

/// Review finding 2 (7b.38): stopping the session's process (here Stop from its tab) says its
/// rows settled, so what it wrote reaches Hive's copy, as a turn's end does.
#[tokio::test(flavor = "multi_thread")]
async fn r2_a_stop_says_the_sessions_rows_settled() {
    let logs = Logs::default();
    let (engine, mut updates) = engine("a02-text", &logs);
    let mut target = draft("draft-r2");
    target.model = None;
    target.effort = None;
    engine
        .send(
            target,
            Outgoing {
                uuid: "hive-u1".into(),
                text: "Reply with exactly: ok".into(),
                attachments: Vec::new(),
            },
        )
        .await
        .unwrap();
    let seen = until(&mut updates, |u| matches!(u, Update::AgyLog { .. })).await;
    let Some(Update::AgyLog { session }) = seen.last().cloned() else {
        unreachable!()
    };
    engine.stop(&session).await.unwrap();
    let seen = until(&mut updates, |u| matches!(u, Update::AgyLog { .. })).await;
    assert!(matches!(seen.last(), Some(Update::AgyLog { session: s }) if *s == session));
}

/// 7b.39 (task t514): the engine counts each settle it reports, so a quitting shell can wait until
/// it has saved as many: a turn's end, then the stop.
#[tokio::test(flavor = "multi_thread")]
async fn t514_the_engine_counts_each_settle_it_reports() {
    let logs = Logs::default();
    let (engine, mut updates) = engine("a02-text", &logs);
    let mut target = draft("draft-t514");
    target.model = None;
    target.effort = None;
    assert_eq!(engine.agy_settled(), 0);
    engine
        .send(
            target,
            Outgoing {
                uuid: "hive-u1".into(),
                text: "Reply with exactly: ok".into(),
                attachments: Vec::new(),
            },
        )
        .await
        .unwrap();
    let seen = until(&mut updates, |u| matches!(u, Update::AgyLog { .. })).await;
    let Some(Update::AgyLog { session }) = seen.last().cloned() else {
        unreachable!()
    };
    assert_eq!(engine.agy_settled(), 1);
    engine.stop(&session).await.unwrap();
    until(&mut updates, |u| matches!(u, Update::AgyLog { .. })).await;
    assert_eq!(engine.agy_settled(), 2);
}
