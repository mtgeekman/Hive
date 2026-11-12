//! Phase 7b.28: Codex sessions in the engine, on fake-codex replaying the 0.167.2 recordings.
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

/// Option 1 of 2026-11-12: a new Codex session's thread starts on the click, with no turn, and
/// its id is the session's; a message then runs a turn whose reply streams.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_codex_thread_starts_and_a_message_runs_a_turn() {
    let (engine, mut updates) = engine("c01-text");
    let thread = engine
        .start_codex(target("ignored", Start::New))
        .await
        .unwrap();
    assert_eq!(thread, C01_THREAD, "Codex named it");
    let (ready, before) = until(&mut updates, &thread, |s| {
        matches!(s.process, Process::Live { .. })
    })
    .await;
    assert!(
        before
            .iter()
            .all(|u| !matches!(u, Update::State(s) if s.session.starts_with("codex-new-"))),
        "the provisional key is never published"
    );
    assert_eq!(ready.model.as_deref(), Some("gpt-5.6-luna"));
    engine
        .send(target(&thread, Start::Resume), message("ok"))
        .await
        .unwrap();
    let (done, during) = until(&mut updates, &thread, |s| s.turns == 1).await;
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
    let thread = engine
        .start_codex(target("ignored", Start::New))
        .await
        .unwrap();
    engine
        .send(target(&thread, Start::Resume), message("count"))
        .await
        .unwrap();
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
    let thread = engine
        .start_codex(target("ignored", Start::New))
        .await
        .unwrap();
    engine
        .send(target(&thread, Start::Resume), message("echo"))
        .await
        .unwrap();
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
    let thread = engine
        .start_codex(target("ignored", Start::New))
        .await
        .unwrap();
    engine
        .send(target(&thread, Start::Resume), message("write"))
        .await
        .unwrap();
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
    let thread = engine
        .start_codex(target("ignored", Start::New))
        .await
        .unwrap();
    engine
        .send(target(&thread, Start::Resume), message("ask"))
        .await
        .unwrap();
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

/// What a Codex session does not take yet says so, and a message with an image is refused.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_codex_session_does_not_take_says_so() {
    let (engine, mut updates) = engine("c01-text");
    let thread = engine
        .start_codex(target("ignored", Start::New))
        .await
        .unwrap();
    until(&mut updates, &thread, |s| {
        matches!(s.process, Process::Live { .. })
    })
    .await;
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
