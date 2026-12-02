//! Phase 7b.38: fake-agy replays agy 1.5.21's recordings through Hive's own driver
//! (`Driver::spawn_agy`), each line read as an `acp::Message`, Hive answering the permission the
//! agent asks for and stopping a turn as it will.

use std::path::{Path, PathBuf};
use std::time::Duration;

use hive_protocol::acp::{AgentRequest, Message, Notification, Outbound, PromptBlock, Update};
use hive_protocol::driver::{AgySpawn, ChildEvent, ChildEventKind, Driver};
use tokio::sync::mpsc;

fn fake_agy() -> PathBuf {
    let deps = std::env::current_exe().unwrap();
    let dir = deps.parent().unwrap().parent().unwrap();
    let exe = dir.join(format!("fake-agy{}", std::env::consts::EXE_SUFFIX));
    assert!(
        exe.is_file(),
        "{} is missing; run `cargo test --workspace` so it is built",
        exe.display()
    );
    exe
}

fn fixture(probe: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/agy-1.5.21/stream")
        .join(format!("{probe}.jsonl"))
}

struct Run {
    child: hive_protocol::Child,
    events: mpsc::Receiver<ChildEvent>,
    _driver: Driver,
}

fn start(probe: &str) -> Run {
    let (mut driver, events) = Driver::new();
    let mut spawn = AgySpawn::new(fake_agy(), std::env::temp_dir());
    spawn
        .env
        .push(("FAKE_AGY_FIXTURE".into(), fixture(probe).into_os_string()));
    let child = driver.spawn_agy(&spawn).expect("fake-agy starts");
    Run {
        child,
        events,
        _driver: driver,
    }
}

impl Run {
    async fn next(&mut self) -> ChildEventKind {
        tokio::time::timeout(Duration::from_secs(20), self.events.recv())
            .await
            .expect("timed out")
            .expect("the driver runs")
            .kind
    }

    async fn message(&mut self) -> Message {
        loop {
            match self.next().await {
                ChildEventKind::Acp(message) => return message,
                ChildEventKind::Exited(exit) => panic!("fake-agy ended: {exit:?}"),
                _ => {}
            }
        }
    }

    fn send(&self, line: Outbound) {
        self.child.send_acp(&line).unwrap();
    }

    /// Waits for the answer to request `id`, keeping what came before.
    async fn answer_to(&mut self, id: u64, seen: &mut Vec<Message>) -> Message {
        loop {
            let m = self.message().await;
            if matches!(&m, Message::Response { id: got, .. } if *got == serde_json::json!(id)) {
                return m;
            }
            seen.push(m);
        }
    }
}

/// a03: the handshake, a session, the model and thinking level set, a prompt whose command asks
/// permission; Hive allows it once and the command's output streams before the turn ends.
#[tokio::test]
async fn a_permission_is_answered_and_the_turn_ends() {
    let mut run = start("a03-permission-allow");
    let mut seen = Vec::new();
    run.send(Outbound::initialize(1, "test"));
    run.answer_to(1, &mut seen).await;
    run.send(Outbound::session_new(2, "E:/sandbox", &[]));
    let Message::Response {
        result: Some(new), ..
    } = run.answer_to(2, &mut seen).await
    else {
        panic!("session/new answers");
    };
    let session = new["sessionId"].as_str().unwrap().to_owned();
    run.send(Outbound::set_option(
        3,
        &session,
        "model",
        "gemini-4-hydrogen",
    ));
    run.answer_to(3, &mut seen).await;
    run.send(Outbound::set_option(4, &session, "thought_level", "low"));
    run.answer_to(4, &mut seen).await;
    run.send(Outbound::prompt(
        5,
        &session,
        &[PromptBlock::Text("Run echo hive".into())],
    ));
    loop {
        match run.message().await {
            Message::Request {
                id,
                request: AgentRequest::Permission { options, .. },
            } => {
                let allow = options.iter().find(|o| o.kind == "allow_once").unwrap();
                run.send(Outbound::permission(id, Some(&allow.option_id)));
            }
            Message::Response { id, result, .. } if id == serde_json::json!(5) => {
                assert_eq!(result.unwrap()["stopReason"], "end_turn");
                break;
            }
            other => seen.push(other),
        }
    }
    let output: Vec<String> = seen
        .iter()
        .filter_map(|m| match m {
            Message::Notification(Notification::Update {
                update: Update::ToolCall { call, .. },
                ..
            }) => call.output.clone(),
            _ => None,
        })
        .collect();
    assert!(
        output.iter().any(|o| o.contains("hive")),
        "the command's output: {output:?}"
    );
}

/// a05: Stop. The prompt is cancelled once its reply streams, and answers `cancelled`.
#[tokio::test]
async fn a_cancel_ends_the_turn_cancelled() {
    let mut run = start("a05-cancel");
    let mut seen = Vec::new();
    run.send(Outbound::initialize(1, "test"));
    run.answer_to(1, &mut seen).await;
    run.send(Outbound::session_new(2, "E:/sandbox", &[]));
    let Message::Response {
        result: Some(new), ..
    } = run.answer_to(2, &mut seen).await
    else {
        panic!("session/new answers");
    };
    let session = new["sessionId"].as_str().unwrap().to_owned();
    run.send(Outbound::set_option(
        3,
        &session,
        "model",
        "gemini-3.8-flash",
    ));
    run.answer_to(3, &mut seen).await;
    run.send(Outbound::set_option(4, &session, "thought_level", "low"));
    run.answer_to(4, &mut seen).await;
    run.send(Outbound::prompt(
        5,
        &session,
        &[PromptBlock::Text("count".into())],
    ));
    loop {
        if let Message::Notification(Notification::Update {
            update: Update::AgentMessage(_),
            ..
        }) = run.message().await
        {
            break;
        }
    }
    run.send(Outbound::cancel(&session));
    let Message::Response {
        result: Some(end), ..
    } = run.answer_to(5, &mut seen).await
    else {
        panic!("session/prompt answers");
    };
    assert_eq!(end["stopReason"], "cancelled");
}
