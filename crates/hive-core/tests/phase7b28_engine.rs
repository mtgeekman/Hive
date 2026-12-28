//! Phase 7b.28: Codex sessions in the engine, on fake-codex replaying the 0.167.2 recordings.
//! Since 7b.29 a new session's thread starts with the draft's first message, and the draft's
//! session is renamed to the thread Codex names (`start`).
//! fake-codex takes Hive's lines by their method, so a test fails (its process exits 3) when Hive
//! sends what the recording did not take, or in another order.

use std::collections::BTreeMap;
use std::time::Duration;

use hive_core::engine::{
    Choice, Engine, EngineConfig, LiveState, Outgoing, Process, Start, Target, Turn, Update,
};
use hive_core::index::Engine as Cli;
use tokio::sync::mpsc::UnboundedReceiver;

fn fixture(probe: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.167.2/stream")
        .join(format!("{probe}.jsonl"))
}

fn engine(probe: &str) -> (Engine, UnboundedReceiver<Update>) {
    let deps = std::env::current_exe().unwrap();
    let dir = deps.parent().unwrap().parent().unwrap();
    let fake = dir.join(format!("fake-codex{}", std::env::consts::EXE_SUFFIX));
    let mut config = EngineConfig::new("claude-is-not-run".into());
    config.codex_program = fake.into_os_string();
    config
        .env
        .push(("FAKE_CODEX_FIXTURE".into(), fixture(probe).into_os_string()));
    Engine::start(config)
}

fn target(session: &str, start: Start) -> Target {
    Target {
        session: session.into(),
        cwd: std::env::temp_dir().to_string_lossy().into_owned(),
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
        engine: Some(Cli::Codex),
    }
}

fn message(text: &str) -> Outgoing {
    Outgoing {
        uuid: format!("hive-{text}"),
        text: text.into(),
        attachments: Vec::new(),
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

const C01_THREAD: &str = "01a1d04b-f7dd-7913-81b3-7030f6da6ff3";

/// The draft's id, before Codex names its thread.
const DRAFT: &str = "draft-1";

/// A new Codex session from a draft (7b.29): its first message starts the thread, and the draft
/// is renamed to the thread Codex named; the thread's id and the updates seen on the way.
async fn start(
    engine: &Engine,
    updates: &mut UnboundedReceiver<Update>,
    draft: Target,
    text: &str,
) -> (String, Vec<Update>) {
    engine.send(draft, message(text)).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut seen = Vec::new();
    loop {
        let update = tokio::time::timeout_at(deadline, updates.recv())
            .await
            .expect("timed out before the rename")
            .expect("the engine runs");
        if let Update::Renamed { from, to } = &update {
            assert_eq!(from, DRAFT);
            return (to.clone(), seen);
        }
        seen.push(update);
    }
}

/// 7b.29 (decided with the user 2026-11-12, replacing 7b.28's start on the click): a draft's
/// first message starts its thread, the draft takes the id Codex names, the message is kept,
/// and its turn's reply streams.
#[tokio::test(flavor = "multi_thread")]
async fn a_drafts_first_message_starts_its_thread_and_runs_a_turn() {
    let (engine, mut updates) = engine("c01-text");
    let (thread, before) = start(&engine, &mut updates, target(DRAFT, Start::New), "ok").await;
    assert_eq!(thread, C01_THREAD, "Codex named it");
    assert!(
        before
            .iter()
            .any(|u| matches!(u, Update::State(s) if s.session == DRAFT && !s.sent.is_empty())),
        "the draft shows its message while the thread starts"
    );
    assert!(engine.state(DRAFT).is_none(), "the draft's state went");
    let (done, during) = until(&mut updates, &thread, |s| s.turns == 1).await;
    assert_eq!(done.model.as_deref(), Some("gpt-5.6-luna"));
    assert_eq!(done.turn, Turn::Idle);
    assert!(done.notice.is_none(), "{:?}", done.notice);
    let streamed: String = during
        .iter()
        .filter_map(|u| match u {
            Update::Text(t) => Some(t.text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(streamed, "ok");
    // The growth is read on the engine's tick, after the turn's end is published.
    let mut grew = during
        .iter()
        .any(|u| matches!(u, Update::Grew { session } if *session == thread));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !grew {
        let update = tokio::time::timeout_at(deadline, updates.recv())
            .await
            .expect("the rollout is read for growth")
            .expect("the engine runs");
        grew = matches!(update, Update::Grew { session } if session == thread);
    }
    engine.end_all().await;
}

/// A session Hive keeps resumes its own thread in a new process (c08).
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_session_resumes_its_thread() {
    let (engine, mut updates) = engine("c08-resume");
    let thread = "01a1d04d-2e76-7d11-8677-0ca95f8c29e7";
    engine
        .send(target(thread, Start::Resume), message("which word"))
        .await
        .unwrap();
    let (done, _) = until(&mut updates, thread, |s| s.turns == 1).await;
    assert!(done.notice.is_none(), "{:?}", done.notice);
    engine.end_all().await;
}

/// Stop before `turn/started` is held (Codex refuses it then, seen 2026-11-11) and sent once the
/// turn starts: the recording takes it there, and the turn ends interrupted (c03).
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_before_the_turn_starts_is_sent_once_it_does() {
    let (engine, mut updates) = engine("c03-interrupt");
    let (thread, _) = start(&engine, &mut updates, target(DRAFT, Start::New), "count").await;
    engine.interrupt(&thread).await.unwrap();
    let (done, _) = until(&mut updates, &thread, |s| s.turns == 1).await;
    assert_eq!(done.turn, Turn::Idle);
    assert!(
        done.notice.is_none(),
        "Codex took the interrupt: {:?}",
        done.notice
    );
    engine.end_all().await;
}

/// A command Codex asks to run is a card; Allow answers it `accept` (c02).
#[tokio::test(flavor = "multi_thread")]
async fn a_command_approval_is_a_card_and_allow_accepts_it() {
    let (engine, mut updates) = engine("c02-command-approval");
    let (thread, _) = start(&engine, &mut updates, target(DRAFT, Start::New), "echo").await;
    let (asking, _) = until(&mut updates, &thread, |s| !s.cards.is_empty()).await;
    let card = &asking.cards[0];
    assert_eq!(card.tool, "Bash");
    assert!(card.input.contains("echo hive"), "{}", card.input);
    assert_eq!(card.rule.as_deref(), Some("for this session"));
    engine
        .answer(&thread, &card.request_id, Choice::Allow)
        .await
        .unwrap();
    let (done, _) = until(&mut updates, &thread, |s| s.turns == 1).await;
    assert!(done.cards.is_empty());
    assert_eq!(
        done.decisions.last().map(|d| d.choice.as_str()),
        Some("allowed")
    );
    assert!(done.notice.is_none(), "{:?}", done.notice);
    engine.end_all().await;
}

/// A file change Codex asks to make is a card naming the file (c05).
#[tokio::test(flavor = "multi_thread")]
async fn a_file_change_approval_is_a_card_with_its_change() {
    let (engine, mut updates) = engine("c05-file-change-approval");
    let (thread, _) = start(&engine, &mut updates, target(DRAFT, Start::New), "write").await;
    let (asking, _) = until(&mut updates, &thread, |s| !s.cards.is_empty()).await;
    let card = &asking.cards[0];
    assert_eq!(card.tool, "Edit");
    assert!(card.input.contains("c05.txt"), "{}", card.input);
    engine
        .answer(&thread, &card.request_id, Choice::Allow)
        .await
        .unwrap();
    let (done, _) = until(&mut updates, &thread, |s| s.turns == 1).await;
    assert!(done.notice.is_none(), "{:?}", done.notice);
    engine.end_all().await;
}

/// Codex's question is a question card, answered by the question's text as a Claude one is
/// (c06; the recorder answered the first option).
#[tokio::test(flavor = "multi_thread")]
async fn a_question_is_a_question_card() {
    let (engine, mut updates) = engine("c06-question");
    let (thread, _) = start(&engine, &mut updates, target(DRAFT, Start::New), "ask").await;
    let (asking, _) = until(&mut updates, &thread, |s| !s.cards.is_empty()).await;
    let card = &asking.cards[0];
    assert_eq!(card.questions.len(), 1);
    let question = &card.questions[0];
    assert!(!question.options.is_empty());
    let answers = BTreeMap::from([(question.question.clone(), question.options[0].label.clone())]);
    engine
        .answer(
            &thread,
            &card.request_id,
            Choice::Answers {
                answers,
                notes: BTreeMap::new(),
            },
        )
        .await
        .unwrap();
    let (done, _) = until(&mut updates, &thread, |s| s.turns == 1).await;
    assert!(done.notice.is_none(), "{:?}", done.notice);
    engine.end_all().await;
}

/// What a Codex session does not take says so: a Claude mode, and a message with an image.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_codex_session_does_not_take_says_so() {
    let (engine, mut updates) = engine("c01-text");
    let (thread, _) = start(&engine, &mut updates, target(DRAFT, Start::New), "ok").await;
    until(&mut updates, &thread, |s| s.turns == 1).await;
    let refused = engine.set_mode(&thread, "plan").await.unwrap_err();
    assert!(refused.contains("Codex"), "{refused}");
    let mut with_image = message("look");
    with_image
        .attachments
        .push(hive_core::engine::OutgoingAttachment::Image {
            media_type: "image/png".into(),
            data: "iVBORw0KGgo=".into(),
        });
    let refused = engine
        .send(target(&thread, Start::Resume), with_image)
        .await
        .unwrap_err();
    assert!(refused.contains("text only"), "{refused}");
    engine.end_all().await;
}

/// The picker's Codex models: from a short-lived app-server's `model/list` in 7b.29 (c09); since
/// 7b.31 from Codex's own cache, so no process starts for them (c09's fixture is never replayed:
/// a process started would end at once on it, and the list would fail).
#[tokio::test(flavor = "multi_thread")]
async fn the_codex_models_are_read_from_codexs_cache() {
    let deps = std::env::current_exe().unwrap();
    let dir = deps.parent().unwrap().parent().unwrap();
    let mut config = EngineConfig::new("claude-is-not-run".into());
    config.codex_program = dir
        .join(format!("fake-codex{}", std::env::consts::EXE_SUFFIX))
        .into_os_string();
    config.env.push((
        "FAKE_CODEX_FIXTURE".into(),
        fixture("c09-model-list").into_os_string(),
    ));
    config.codex_models_cache = Some(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/codex-0.167.2/cache/models_cache.json"),
    );
    let (engine, _updates) = Engine::start(config);
    let models = engine.codex_models().await.unwrap();
    let values: Vec<&str> = models.models.iter().map(|m| m.value.as_str()).collect();
    assert_eq!(values, ["gpt-6-luna", "gpt-5.6-terra", "gpt-5.6-luna"]);
    assert_eq!(models.models[1].label, "GPT-5.6-Terra");
    assert!(models.models[1].efforts.contains(&"ultra".to_owned()));
    // The cache names neither, until a session's process reads them (7b.31).
    assert_eq!(models.default_model, None);
    assert_eq!(models.sandbox_ready, None);
    assert_eq!(engine.codex_models().await.unwrap(), models);
}

/// 7b.29: a draft started on a model, an effort and the Read only preset runs its turn on them
/// (c10: the read-only sandbox kept the file from being written); the state shows them.
#[tokio::test(flavor = "multi_thread")]
async fn a_draft_starts_on_its_model_effort_and_preset() {
    let (engine, mut updates) = engine("c10-turn-overrides");
    let mut draft = target(DRAFT, Start::New);
    draft.model = Some("gpt-5.6-luna".into());
    draft.effort = Some("low".into());
    draft.mode = Some("read-only".into());
    let (thread, _) = start(&engine, &mut updates, draft, "write").await;
    let (done, _) = until(&mut updates, &thread, |s| s.turns == 1).await;
    assert!(done.notice.is_none(), "{:?}", done.notice);
    assert!(done.cards.is_empty(), "nothing asked");
    assert_eq!(done.model.as_deref(), Some("gpt-5.6-luna"));
    assert_eq!(done.effort.as_deref(), Some("low"));
    assert_eq!(done.mode.as_deref(), Some("read-only"));
    engine.end_all().await;
}

/// 7b.29: Full access, picked before the first message, runs a command with no card (c11).
#[tokio::test(flavor = "multi_thread")]
async fn full_access_runs_a_command_without_asking() {
    let (engine, mut updates) = engine("c11-full-access");
    engine.warm(target(DRAFT, Start::New)).await.unwrap();
    engine.set_mode(DRAFT, "full-access").await.unwrap();
    let (thread, _) = start(&engine, &mut updates, target(DRAFT, Start::New), "echo").await;
    let (done, during) = until(&mut updates, &thread, |s| s.turns == 1).await;
    assert!(
        during
            .iter()
            .all(|u| !matches!(u, Update::State(s) if !s.cards.is_empty())),
        "no card"
    );
    assert!(done.notice.is_none(), "{:?}", done.notice);
    assert_eq!(done.mode.as_deref(), Some("full-access"));
    engine.end_all().await;
}

/// 7b.29: a draft's composer warms its process on focus, but no thread starts before its first
/// message (so a tab never used leaves none): the rename comes only with the send.
#[tokio::test(flavor = "multi_thread")]
async fn a_warm_draft_starts_no_thread_until_its_first_message() {
    let (engine, mut updates) = engine("c01-text");
    engine.warm(target(DRAFT, Start::New)).await.unwrap();
    let (warm, before) = until(&mut updates, DRAFT, |s| {
        matches!(s.process, Process::Live { .. })
    })
    .await;
    assert!(warm.sent.is_empty());
    assert!(!before.iter().any(|u| matches!(u, Update::Renamed { .. })));
    // Nothing is named while it sits: c01 would take thread/start, which only a send asks for.
    assert!(
        tokio::time::timeout(Duration::from_millis(500), async {
            loop {
                if let Some(Update::Renamed { .. }) = updates.recv().await {
                    break;
                }
            }
        })
        .await
        .is_err(),
        "no rename before a message"
    );
    let (thread, _) = start(&engine, &mut updates, target(DRAFT, Start::New), "ok").await;
    assert_eq!(thread, C01_THREAD);
    let (done, _) = until(&mut updates, &thread, |s| s.turns == 1).await;
    assert!(done.notice.is_none(), "{:?}", done.notice);
    engine.end_all().await;
}

/// 7b.29: on the default preset, once Codex's Windows sandbox is set up, a draft's turn writes
/// in its folder and runs a command there with no card (c12; c04, recorded before the setup,
/// ran read-only).
#[tokio::test(flavor = "multi_thread")]
async fn the_default_preset_writes_without_asking_once_the_sandbox_is_set_up() {
    let (engine, mut updates) = engine("c12-workspace-write-ready");
    let (thread, _) = start(&engine, &mut updates, target(DRAFT, Start::New), "write").await;
    let (done, during) = until(&mut updates, &thread, |s| s.turns == 1).await;
    assert!(
        during
            .iter()
            .all(|u| !matches!(u, Update::State(s) if !s.cards.is_empty())),
        "no card"
    );
    assert!(done.notice.is_none(), "{:?}", done.notice);
    assert_eq!(done.mode.as_deref(), Some("workspace-write"));
    engine.end_all().await;
}
