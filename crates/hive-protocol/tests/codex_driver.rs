//! Phase 7b.27's acceptance: fake-codex replays the Codex sessions recorded on 0.167.2 through
//! Hive's own driver (`Driver::spawn_codex`), each line read as a `codex::Message`, Hive answering
//! the server's approval request and stopping a turn as it will.

use std::path::{Path, PathBuf};
use std::time::Duration;

use hive_protocol::codex::{
    Message, Notification, Outbound, ServerRequest, ThreadItem, TurnSettings,
};
use hive_protocol::driver::{ChildEvent, ChildEventKind, CodexSpawn, Driver};
use serde_json::json;
use tokio::sync::mpsc;

fn fake_codex() -> PathBuf {
    let deps = std::env::current_exe().unwrap();
    let dir = deps.parent().unwrap().parent().unwrap();
    let exe = dir.join(format!("fake-codex{}", std::env::consts::EXE_SUFFIX));
    assert!(
        exe.is_file(),
        "{} is missing; run `cargo test --workspace` so it is built",
        exe.display()
    );
    exe
}

fn fixture(probe: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.167.2/stream")
        .join(format!("{probe}.jsonl"))
}

struct Run {
    child: hive_protocol::Child,
    events: mpsc::Receiver<ChildEvent>,
    _driver: Driver,
}

fn start(probe: &str) -> Run {
    let (mut driver, events) = Driver::new();
    let mut spawn = CodexSpawn::new(fake_codex(), std::env::temp_dir());
    spawn
        .env
        .push(("FAKE_CODEX_FIXTURE".into(), fixture(probe).into_os_string()));
    let child = driver.spawn_codex(&spawn).expect("fake-codex starts");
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
        match self.next().await {
            ChildEventKind::Codex(message) => message,
            other => panic!("a Codex line, not {other:?}"),
        }
    }

    fn send(&self, line: Outbound) {
        self.child.send_codex(&line).unwrap();
    }

    /// `initialize`, its answer, `initialized`, then `thread/start` and its thread's id.
    async fn thread(&mut self) -> String {
        // Ids other than the recording's (1, 2, 3...), which fake-codex maps.
        self.send(Outbound::initialize(11, "test"));
        loop {
            if let Message::Response {
                id,
                result: Some(_),
                ..
            } = self.message().await
            {
                assert_eq!(id, json!(11));
                break;
            }
        }
        self.send(Outbound::initialized());
        self.send(Outbound::Request {
            id: 12,
            method: "thread/start",
            params: json!({"approvalPolicy": "untrusted", "sandbox": "read-only"}),
        });
        loop {
            if let Message::Response {
                id,
                result: Some(result),
                ..
            } = self.message().await
            {
                assert_eq!(id, json!(12));
                return result["thread"]["id"].as_str().unwrap().to_owned();
            }
        }
    }

    /// Reads to the turn's end, answering a command approval with `accept`.
    async fn read_turn(&mut self) -> (Vec<Message>, String) {
        let mut all = Vec::new();
        loop {
            let message = self.message().await;
            if let Message::Request {
                id,
                request: ServerRequest::CommandApproval(_),
            } = &message
            {
                self.send(Outbound::Answer {
                    id: id.clone(),
                    result: json!({"decision": "accept"}),
                });
            }
            if let Message::Notification(Notification::TurnCompleted { turn, .. }) = &message {
                let status = turn.status.clone().unwrap_or_default();
                all.push(message);
                return (all, status);
            }
            all.push(message);
        }
    }

    async fn ends_cleanly(mut self) {
        self.child.close_stdin();
        loop {
            if let ChildEventKind::Exited(exit) = self.next().await {
                assert_eq!(
                    exit.code,
                    Some(0),
                    "fake-codex took every line: {}",
                    exit.stderr_tail
                );
                return;
            }
        }
    }
}

fn texts(messages: &[Message]) -> Vec<String> {
    messages
        .iter()
        .filter_map(|m| match m {
            Message::Notification(Notification::ItemCompleted {
                item: ThreadItem::AgentMessage { text, .. },
                ..
            }) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn c01_a_text_turn_streams_and_completes() {
    let mut run = start("c01-text");
    let thread = run.thread().await;
    run.send(Outbound::turn_start(
        13,
        &thread,
        "Reply with the single word ok.",
        &TurnSettings::default(),
    ));
    let (messages, status) = run.read_turn().await;
    assert_eq!(status, "completed");
    assert_eq!(texts(&messages), ["ok"]);
    let deltas = messages
        .iter()
        .filter(|m| {
            matches!(
                m,
                Message::Notification(Notification::AgentMessageDelta { .. })
            )
        })
        .count();
    assert!(deltas > 0, "the reply streamed");
    assert!(
        messages
            .iter()
            .any(|m| matches!(m, Message::Notification(Notification::TokenUsage { .. })))
    );
    run.ends_cleanly().await;
}

#[tokio::test]
async fn c02_a_command_waits_on_its_approval_and_runs_once_accepted() {
    let mut run = start("c02-command-approval");
    let thread = run.thread().await;
    run.send(Outbound::turn_start(
        13,
        &thread,
        "Run echo hive.",
        &TurnSettings::default(),
    ));
    let (messages, status) = run.read_turn().await;
    assert_eq!(status, "completed");
    let asked = messages
        .iter()
        .find_map(|m| match m {
            Message::Request {
                request: ServerRequest::CommandApproval(a),
                ..
            } => Some(a.clone()),
            _ => None,
        })
        .expect("an approval request");
    assert!(
        asked
            .command
            .as_deref()
            .unwrap_or_default()
            .contains("echo hive")
    );
    let ran = messages.iter().find_map(|m| match m {
        Message::Notification(Notification::ItemCompleted {
            item:
                ThreadItem::CommandExecution {
                    id,
                    output,
                    exit_code,
                    ..
                },
            ..
        }) => Some((id.clone(), output.clone(), *exit_code)),
        _ => None,
    });
    let (id, output, code) = ran.expect("the command ran");
    assert_eq!(id, asked.item_id, "the approval names the command's item");
    assert_eq!(
        (output.as_deref().map(str::trim), code),
        (Some("hive"), Some(0))
    );
    let reply = texts(&messages).last().cloned().unwrap_or_default();
    assert!(
        reply.contains("hive"),
        "the reply says what it printed: {reply}"
    );
    run.ends_cleanly().await;
}

#[tokio::test]
async fn c03_stop_interrupts_a_turn_once_its_reply_streams() {
    let mut run = start("c03-interrupt");
    let thread = run.thread().await;
    run.send(Outbound::turn_start(
        13,
        &thread,
        "Write the numbers from 1 to 400.",
        &TurnSettings::default(),
    ));
    let turn = loop {
        if let Message::Response {
            id,
            result: Some(result),
            ..
        } = run.message().await
            && id == json!(13)
        {
            break result["turn"]["id"].as_str().unwrap().to_owned();
        }
    };
    loop {
        if let Message::Notification(Notification::AgentMessageDelta { .. }) = run.message().await {
            break;
        }
    }
    run.send(Outbound::turn_interrupt(14, &thread, &turn));
    let (_, status) = run.read_turn().await;
    assert_eq!(status, "interrupted");
    run.ends_cleanly().await;
}

#[tokio::test]
async fn c09_the_models_come_from_a_short_lived_app_server() {
    let fixture = fixture("c09-model-list");
    let env = vec![("FAKE_CODEX_FIXTURE".into(), fixture.into_os_string())];
    let read = hive_protocol::driver::codex_models(
        fake_codex().as_os_str(),
        &env,
        &std::env::temp_dir(),
        Duration::from_secs(20),
    )
    .await
    .expect("the models read");
    let ids: Vec<&str> = read.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["gpt-6-luna", "gpt-5.6-terra", "gpt-5.6-luna"]);
    assert_eq!(read.unread, 0);
    assert_eq!(read.sandbox.as_deref(), Some("notConfigured"));
    let default: Vec<&str> = read
        .models
        .iter()
        .filter(|m| m.is_default)
        .map(|m| m.id.as_str())
        .collect();
    assert_eq!(default, ["gpt-6-luna"]);
    let terra = &read.models[1];
    assert_eq!(terra.display_name, "GPT-5.6-Terra");
    assert_eq!(terra.default_reasoning_effort.as_deref(), Some("medium"));
    let efforts: Vec<&str> = terra
        .supported_reasoning_efforts
        .iter()
        .map(|e| e.reasoning_effort.as_str())
        .collect();
    assert_eq!(efforts, ["low", "medium", "high", "xhigh", "max", "ultra"]);
}

#[tokio::test]
async fn a_codex_that_will_not_start_says_so() {
    let read = hive_protocol::driver::codex_models(
        std::ffi::OsStr::new("hive-no-such-codex"),
        &[],
        &std::env::temp_dir(),
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(
        read,
        Err("Codex is not installed (no codex on PATH).".into())
    );
}

#[tokio::test]
async fn a_codex_that_strays_from_the_list_ends_with_its_reason() {
    // c01 answers initialize, then expects thread/start: model/list is input it never took, so
    // fake-codex ends (exit 3) and the read says Codex ended before it answered.
    let env = vec![(
        "FAKE_CODEX_FIXTURE".into(),
        fixture("c01-text").into_os_string(),
    )];
    let read = hive_protocol::driver::codex_models(
        fake_codex().as_os_str(),
        &env,
        &std::env::temp_dir(),
        Duration::from_secs(20),
    )
    .await;
    assert_eq!(
        read,
        Err("Codex did not list its models: codex ended before it answered.".into())
    );
}
