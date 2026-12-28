//! The session engine end to end on fake-claude (the chat verifier, decided at the Phase 5 open):
//! send, stream, permission allow / deny / always, Stop mid-turn, resume, fork, attachments, a
//! message that joins a running turn, and a resume refused. Every row checked here is read from
//! the transcript fake-claude writes as it replays, the way Hive reads the CLI's (file is truth);
//! the stream adds the streaming text, the cards and the live state.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use hive_core::claude_paths::ClaudeRoot;
use hive_core::engine::{
    Choice, ContextBreakdown, Engine, EngineConfig, LiveState, Outgoing, OutgoingAttachment,
    PlanUsage, PreviewCall, Process, ProposalCard, Proposed, Start, Target, TextDelta, Turn,
    Update,
};
use hive_core::notes::{self, ProjectNotes};
use hive_core::preview_tools::{Outcome, PreviewTool};
use hive_core::render::{Change, Item, ItemBody, Prompt, ReplyBlock, ToolCall, ToolDetail};
use hive_core::state::{State, Window};
use parking_lot::Mutex;
use tokio::sync::mpsc;

const WAIT: Duration = Duration::from_secs(20);
/// The real CLI wrote lines 28 to 165 ms after their stream line; the tests write each 30 ms
/// late, so a row lands after its stream line here too.
const LAG_MS: &str = "30";
const FOLDER: &str = "E--rig";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fixtures() -> PathBuf {
    repo().join("fixtures/cli-2.1.296")
}

/// fake-claude from the same build. `cargo test --workspace` builds it before any test runs.
fn fake_claude() -> PathBuf {
    let deps = std::env::current_exe().unwrap();
    let dir = deps.parent().unwrap().parent().unwrap();
    let exe = dir.join(format!("fake-claude{}", std::env::consts::EXE_SUFFIX));
    assert!(
        exe.is_file(),
        "{} is missing; run `cargo test --workspace` so it is built",
        exe.display()
    );
    exe
}

/// One process the engine will start: which recording fake-claude replays, and which recorded
/// transcript it copies into the session's file.
struct Replay {
    /// The fixtures folder: `cli-2.1.296` unless a probe was recorded on a later version.
    version: &'static str,
    probe: &'static str,
    proc_name: &'static str,
    transcript: &'static str,
}

fn replay(probe: &'static str, proc_name: &'static str, transcript: &'static str) -> Replay {
    Replay {
        version: "cli-2.1.296",
        probe,
        proc_name,
        transcript,
    }
}

/// A probe recorded on 2.1.305 only.
fn replay_305(probe: &'static str, transcript: &'static str) -> Replay {
    Replay {
        version: "cli-2.1.305",
        probe,
        proc_name: "main",
        transcript,
    }
}

/// A probe recorded on 2.1.311 only.
fn replay_311(probe: &'static str, transcript: &'static str) -> Replay {
    Replay {
        version: "cli-2.1.311",
        probe,
        proc_name: "main",
        transcript,
    }
}

struct Rig {
    _tmp: tempfile::TempDir,
    project: PathBuf,
    cwd: PathBuf,
    agents: PathBuf,
    window: Arc<Window>,
    engine: Engine,
    updates: mpsc::UnboundedReceiver<Update>,
    /// Each session's rows, by id, as read from its transcript.
    rows: HashMap<String, BTreeMap<String, Item>>,
    states: HashMap<String, LiveState>,
    texts: Vec<TextDelta>,
    /// The plan's usage limits as each process reported them (Phase 7b.3).
    usage: Vec<PlanUsage>,
    /// Each context breakdown a process answered with (Phase 7b.3).
    contexts: Vec<ContextBreakdown>,
    /// Each preview tool call a process made (Phase 7b.6), for the test to answer.
    previews: Vec<PreviewCall>,
    /// Each project's notes as an accepted proposal left them (Phase 7b.7).
    notes: Vec<(String, ProjectNotes)>,
    /// The environment each process started with, in order (Phase 7b.10).
    started_with: Arc<Mutex<Vec<ChildEnv>>>,
    /// How each process started: new, a resume or a fork (7b.47, t659).
    starts: Arc<Mutex<Vec<Start>>>,
    /// Each process's arguments, in order (7b.47, t635).
    args: Arc<Mutex<Vec<Vec<String>>>>,
}

/// A child's environment as the engine set it.
type ChildEnv = Vec<(OsString, OsString)>;

impl Rig {
    /// An engine whose processes replay `plan` in the order they start. `agents` is what
    /// `claude agents --json` lists; `None` makes the command fail (live status unknown).
    fn new(plan: Vec<Replay>, agents: Option<&str>) -> Self {
        Self::build(plan, agents, false)
    }

    /// As [`Rig::new`], with the preview tools served to each process (Phase 7b.6).
    fn hosted(plan: Vec<Replay>) -> Self {
        Self::build(plan, Some("[]"), true)
    }

    fn build(plan: Vec<Replay>, agents: Option<&str>, host_tools: bool) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = ClaudeRoot::at(tmp.path().join("claude"));
        let project = root.projects().join(FOLDER);
        fs::create_dir_all(&project).unwrap();
        let cwd = tmp.path().join("work");
        fs::create_dir_all(&cwd).unwrap();
        let agents_file = tmp.path().join("agents.json");
        if let Some(text) = agents {
            fs::write(&agents_file, text).unwrap();
        }
        let window = Arc::new(Window::new(State::open(root, &tmp.path().join("Hive"))));

        let plan = Arc::new(Mutex::new(VecDeque::from(plan)));
        let dest = project.clone();
        let taken = tmp.path().join("taken");
        let started_with = Arc::new(Mutex::new(Vec::new()));
        let seen = started_with.clone();
        let starts = Arc::new(Mutex::new(Vec::new()));
        let started = starts.clone();
        let args = Arc::new(Mutex::new(Vec::new()));
        let argued = args.clone();
        let mut config = EngineConfig::new(fake_claude().into());
        config.host_tools = host_tools;
        config.env = vec![(
            OsString::from("FAKE_CLAUDE_AGENTS"),
            agents_file.clone().into_os_string(),
        )];
        config.customize = Some(Arc::new(move |target: &Target, options| {
            seen.lock().push(options.env.clone());
            started.lock().push(target.start.clone());
            argued.lock().push(options.args());
            let next = plan.lock().pop_front().expect("a replay for every start");
            let recorded = repo().join("fixtures").join(next.version);
            let stream = recorded.join(format!("stream/{}.jsonl", next.probe));
            let from = recorded.join(format!(
                "transcripts/{}/{}.jsonl",
                next.probe, next.transcript
            ));
            let file = dest.join(format!("{}.jsonl", target.session));
            options.env.extend([
                ("FAKE_CLAUDE_FIXTURE".into(), stream.into_os_string()),
                ("FAKE_CLAUDE_PROC".into(), next.proc_name.into()),
                ("FAKE_CLAUDE_TRANSCRIPT".into(), file.into_os_string()),
                ("FAKE_CLAUDE_TRANSCRIPT_FROM".into(), from.into_os_string()),
                ("FAKE_CLAUDE_TRANSCRIPT_LAG_MS".into(), LAG_MS.into()),
                ("FAKE_CLAUDE_TAKEN".into(), taken.clone().into_os_string()),
            ]);
        }));
        let (engine, updates) = Engine::start(config);
        Self {
            _tmp: tmp,
            project,
            cwd,
            agents: agents_file,
            window,
            engine,
            updates,
            rows: HashMap::new(),
            states: HashMap::new(),
            texts: Vec::new(),
            usage: Vec::new(),
            contexts: Vec::new(),
            previews: Vec::new(),
            notes: Vec::new(),
            started_with,
            starts,
            args,
        }
    }

    fn target(&self, session: &str, start: Start) -> Target {
        Target {
            session: session.into(),
            cwd: self.cwd.to_string_lossy().into_owned(),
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

    /// Waits until fake-claude has taken every line `probe` recorded before its first message:
    /// it takes stdin in the recorded order, where the host servers' handshakes ended before
    /// the message was sent. The real CLI waits for its host servers itself.
    async fn until_handshakes_end(&self, probe: &str) {
        let recording =
            fs::read_to_string(repo().join(format!("fixtures/cli-2.1.311/stream/{probe}.jsonl")))
                .unwrap();
        let before_message = recording
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .filter(|row| row["dir"] == "in")
            .take_while(|row| row["msg"]["type"] != "user")
            .count();
        let taken = self._tmp.path().join("taken");
        let deadline = tokio::time::Instant::now() + WAIT;
        while fs::read_to_string(&taken).map_or(0, |t| t.lines().count()) < before_message {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for {probe}'s handshakes"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Takes updates, reading each session's transcript when the engine says it grew, until
    /// `done` holds.
    async fn until(&mut self, what: &str, done: impl Fn(&Rig) -> bool) {
        let deadline = tokio::time::Instant::now() + WAIT;
        while !done(self) {
            let update = tokio::time::timeout_at(deadline, self.updates.recv())
                .await
                .unwrap_or_else(|_| {
                    panic!("timed out waiting for {what}; states: {:#?}", self.states)
                })
                .expect("the engine is running");
            match update {
                Update::State(state) => {
                    self.states.insert(state.session.clone(), *state);
                }
                Update::Text(delta) => self.texts.push(delta),
                Update::Usage(usage) => self.usage.push(usage),
                Update::Context(breakdown) => self.contexts.push(*breakdown),
                Update::Preview(call) => self.previews.push(*call),
                Update::Notes { project, notes } => self.notes.push((project, notes)),
                Update::ClaudeMdEdit { .. }
                | Update::SkillEdit { .. }
                | Update::AgentEdit { .. }
                | Update::InstructionsSaved { .. }
                | Update::Renamed { .. }
                | Update::LocalSession { .. }
                | Update::AgentStarted { .. }
                | Update::AutoCompacted { .. }
                | Update::Tasks { .. }
                | Update::LimitsAsked { .. }
                | Update::LimitsDue(_)
                | Update::Inbox(_)
                | Update::CodexUsage(_)
                | Update::CodexModels(_)
                | Update::AgentFolder { .. }
                | Update::AgySession { .. }
                | Update::BridgeReply { .. }
                | Update::AgyChoices(_)
                | Update::AgyLog { .. } => {}
                Update::Grew { session } => {
                    let window = self.window.clone();
                    let id = session.clone();
                    let grown = tokio::task::spawn_blocking(move || window.follow(&id))
                        .await
                        .unwrap()
                        .unwrap();
                    let rows = self.rows.entry(session).or_default();
                    for item in grown.opened.into_iter().flat_map(|page| page.items) {
                        rows.insert(item.id.clone(), item);
                    }
                    for change in grown.changes {
                        match change {
                            Change::Upsert { item } => {
                                rows.insert(item.id.clone(), item);
                            }
                            Change::Remove { id } => {
                                rows.remove(&id);
                            }
                        }
                    }
                }
            }
        }
    }

    fn state(&self, session: &str) -> LiveState {
        self.states
            .get(session)
            .cloned()
            .unwrap_or_else(|| panic!("no state for {session}"))
    }

    fn items(&self, session: &str) -> Vec<&Item> {
        let mut items: Vec<&Item> = self
            .rows
            .get(session)
            .map(|r| r.values().collect())
            .unwrap_or_default();
        items.sort_by_key(|i| i.pos);
        items
    }

    fn replies(&self, session: &str) -> Vec<String> {
        self.items(session)
            .into_iter()
            .filter_map(|i| match &i.body {
                ItemBody::Reply(r) => Some(
                    r.blocks
                        .iter()
                        .filter_map(|b| match b {
                            ReplyBlock::Text { text } => Some(text.as_str()),
                            _ => None,
                        })
                        .collect::<String>(),
                ),
                _ => None,
            })
            .filter(|t| !t.is_empty())
            .collect()
    }

    fn prompts(&self, session: &str) -> Vec<Prompt> {
        self.items(session)
            .into_iter()
            .filter_map(|i| match &i.body {
                ItemBody::Prompt(p) => Some(p.clone()),
                _ => None,
            })
            .collect()
    }

    fn tool_calls(&self, session: &str) -> Vec<ToolCall> {
        self.items(session)
            .into_iter()
            .filter_map(|i| match &i.body {
                ItemBody::Reply(r) => Some(r.blocks.clone()),
                _ => None,
            })
            .flatten()
            .filter_map(|b| match b {
                ReplyBlock::Tool(call) => Some(*call),
                _ => None,
            })
            .collect()
    }

    fn turns(&self, session: &str) -> u32 {
        self.states.get(session).map_or(0, |s| s.turns)
    }

    fn says(&self, session: &str, text: &str) -> bool {
        self.replies(session).iter().any(|r| r.contains(text))
    }

    /// Waits until every process Hive started has exited: a process Hive is ending still runs,
    /// and still counts as Hive's, until then.
    async fn exited(&self) {
        let deadline = tokio::time::Instant::now() + WAIT;
        while !self.engine.started_pids().is_empty() {
            assert!(
                tokio::time::Instant::now() < deadline,
                "a process never exited"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Stops the session's process and waits until it is asleep.
    async fn stop(&mut self, session: &str) {
        self.engine.stop(session).await.unwrap();
        let id = session.to_owned();
        self.until("the process to stop", |r| {
            r.states
                .get(&id)
                .is_some_and(|s| s.process == Process::Asleep)
        })
        .await;
    }
}

fn message(text: &str) -> Outgoing {
    Outgoing {
        uuid: uuid(),
        text: text.into(),
        attachments: Vec::new(),
    }
}

fn uuid() -> String {
    // A v4-shaped id unique within the run, without a uuid dependency in the tests.
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!(
        "00000000-0000-4000-8000-{:012x}",
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

const P10: &str = "ffdfa87c-87e0-4642-9686-e4988082a7a7";

#[tokio::test(flavor = "multi_thread")]
async fn a_message_streams_and_its_rows_come_from_the_transcript() {
    let mut rig = Rig::new(vec![replay("p10", "main", P10)], Some("[]"));
    let target = rig.target(P10, Start::New);

    // Composer focus starts the process before anything is sent (pre-warm).
    rig.engine.warm(target.clone()).await.unwrap();
    rig.until("initialize", |r| {
        r.states.get(P10).is_some_and(|s| s.info.is_some())
    })
    .await;
    assert!(matches!(rig.state(P10).process, Process::Live { .. }));
    assert_eq!(rig.engine.started_pids().len(), 1);
    assert!(rig.items(P10).is_empty(), "nothing sent, nothing written");

    let first = message("Reply with exactly: ok");
    rig.engine
        .send(target.clone(), first.clone())
        .await
        .unwrap();
    // The prompt is shown at once, before its line lands.
    rig.until("the sent prompt", |r| {
        r.states
            .get(P10)
            .is_some_and(|s| s.sent.iter().any(|p| p.uuid == first.uuid))
    })
    .await;
    rig.until("the reply from the transcript", |r| {
        r.turns(P10) == 1 && r.says(P10, "ok")
    })
    .await;
    assert!(
        rig.texts
            .iter()
            .any(|d| d.session == P10 && d.kind == "text" && d.text.contains("ok")),
        "the reply streamed"
    );
    // The turn's rate limit line told the plan's usage (p10: 18% of five hours, 2% of seven days).
    let usage = rig.usage.last().expect("the plan's usage was handed on");
    assert_eq!(
        (usage.five_hour.unwrap().used, usage.seven_day.unwrap().used),
        (0.18, 0.02)
    );
    assert_eq!(usage.seven_day.unwrap().resets_at, Some(1792764000));
    assert!(usage.seen_ms > 1_700_000_000_000, "{}", usage.seen_ms);
    // The transcript's prompt line carries the id Hive gave the message.
    assert!(
        rig.prompts(P10)
            .iter()
            .any(|p| p.source.as_deref() == Some(first.uuid.as_str()))
    );
    assert_eq!(rig.state(P10).turn, Turn::Idle);

    rig.engine
        .send(target.clone(), message("Reply with exactly: two"))
        .await
        .unwrap();
    rig.until("the second reply", |r| {
        r.turns(P10) == 2 && r.says(P10, "two")
    })
    .await;
    let state = rig.state(P10);
    assert!(state.spend_usd > 0.0, "{}", state.spend_usd);
    assert_eq!(
        state.notice, None,
        "fake-claude saw exactly the recorded input"
    );

    rig.stop(P10).await;
    rig.exited().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn allow_once_runs_the_tool() {
    let session = "b131e4ec-a78a-46c7-a275-e87d44e5780f";
    let mut rig = Rig::new(
        vec![replay("p11-permission-allow", "main", session)],
        Some("[]"),
    );
    let target = rig.target(session, Start::New);
    rig.engine
        .send(
            target,
            message("Use the Bash tool to run: touch hive-probe-allow.txt"),
        )
        .await
        .unwrap();
    rig.until("the permission card", |r| {
        r.states.get(session).is_some_and(|s| !s.cards.is_empty())
    })
    .await;
    let state = rig.state(session);
    assert!(state.needs_you());
    assert_eq!(rig.engine.needing_you(), 1);
    let card = &state.cards[0];
    assert_eq!(card.tool, "Bash");
    assert!(
        card.input.contains("hive-probe-allow.txt"),
        "{}",
        card.input
    );
    assert_eq!(
        card.rule.as_deref(),
        Some("Bash(touch hive-probe-allow.txt)")
    );
    assert!(card.tool_use_id.is_some());
    rig.engine
        .answer(session, &card.request_id, Choice::Allow)
        .await
        .unwrap();
    rig.until("the turn's end", |r| {
        r.turns(session) == 1 && r.says(session, "done")
    })
    .await;
    let state = rig.state(session);
    assert!(state.cards.is_empty());
    assert_eq!(rig.engine.needing_you(), 0);
    assert_eq!(state.decisions[0].choice, "allowed");
    let calls = rig.tool_calls(session);
    let bash = calls.iter().find(|c| c.name == "Bash").unwrap();
    assert!(!bash.result.as_ref().unwrap().is_error);
    assert_eq!(state.notice, None);
    // A request already answered cannot be answered again.
    let again = rig
        .engine
        .answer(session, &card.request_id, Choice::Allow)
        .await;
    assert!(again.is_err());
}

/// p29's first question, as the probe sent it.
const P29_ASK: &str = "Use the AskUserQuestion tool once, with exactly these two questions and no others. Question 1: question 'Pick a color', header 'Color', options 'Red' (description 'Warm') and 'Blue' (description 'Cool'), multiSelect false. Question 2: question 'Pick sizes', header 'Sizes', options 'Small' (description 'S') and 'Large' (description 'L'), multiSelect true. Then reply with one line that quotes exactly the answers you received for each question.";

#[tokio::test(flavor = "multi_thread")]
async fn a_question_card_is_answered_with_the_users_answers() {
    let session = "6ad771b7-4406-4e23-8883-29bedaf06b92";
    let mut rig = Rig::new(vec![replay_305("p29-ask-question", session)], Some("[]"));
    let mut target = rig.target(session, Start::New);
    target.mode = Some("auto".into());
    rig.engine.send(target, message(P29_ASK)).await.unwrap();
    rig.until("the question card", |r| {
        r.states.get(session).is_some_and(|s| !s.cards.is_empty())
    })
    .await;
    // Asked in auto mode, and asking the user, not for permission: it needs the user all the
    // same.
    let state = rig.state(session);
    assert!(state.needs_you());
    let card = state.cards[0].clone();
    assert_eq!(card.tool, "AskUserQuestion");
    let asked: Vec<(&str, Option<&str>, bool, usize)> = card
        .questions
        .iter()
        .map(|q| {
            (
                q.question.as_str(),
                q.header.as_deref(),
                q.multi_select,
                q.options.len(),
            )
        })
        .collect();
    assert_eq!(
        asked,
        [
            ("Pick a color", Some("Color"), false, 2),
            ("Pick sizes", Some("Sizes"), true, 2)
        ]
    );
    assert_eq!(card.questions[0].options[1].label, "Blue");
    assert_eq!(
        card.questions[0].options[1].description.as_deref(),
        Some("Cool")
    );

    // Allowed without its answers, the question would reach the model unanswered.
    let allowed = rig
        .engine
        .answer(session, &card.request_id, Choice::Allow)
        .await;
    assert!(allowed.is_err());
    let answers = BTreeMap::from([
        ("Pick a color".to_owned(), "Blue".to_owned()),
        ("Pick sizes".to_owned(), "Small, Large".to_owned()),
    ]);
    rig.engine
        .answer(
            session,
            &card.request_id,
            Choice::Answers {
                answers,
                notes: BTreeMap::new(),
            },
        )
        .await
        .unwrap();
    rig.until("the turn's end", |r| {
        r.turns(session) == 1 && r.says(session, "Blue")
    })
    .await;
    let state = rig.state(session);
    assert!(state.cards.is_empty());
    assert_eq!(state.decisions[0].choice, "answered");
    // fake-claude checks each line's shape against the recording (an allow whose input changed),
    // not its text; the session's tests pin the answers' text.
    assert_eq!(state.notice, None);
    let calls = rig.tool_calls(session);
    let asked = calls.iter().find(|c| c.name == "AskUserQuestion").unwrap();
    assert_eq!(asked.subject.as_deref(), Some("Pick a color"));
    let Some(ToolDetail::Answers { answers }) = &asked.result.as_ref().unwrap().detail else {
        panic!("{:?}", asked.result)
    };
    let shown: Vec<(&str, &str)> = answers
        .iter()
        .map(|a| (a.question.as_str(), a.answer.as_str()))
        .collect();
    assert_eq!(
        shown,
        [("Pick a color", "Blue"), ("Pick sizes", "Small, Large")]
    );
}

/// p30's order: started with `--effort high`, read; set to low, which reads back; a turn; a typed
/// `/effort medium`, read when its turn ends. fake-claude fails on a request out of that order.
#[tokio::test(flavor = "multi_thread")]
async fn the_effort_is_set_and_read_as_p30_recorded() {
    let session = "81b843de-5c1c-4c60-8680-481a0b6054b0";
    let mut rig = Rig::new(vec![replay_305("p30-effort", session)], Some("[]"));
    let mut target = rig.target(session, Start::New);
    target.effort = Some("high".into());
    rig.engine.warm(target.clone()).await.unwrap();
    rig.until("the process", |r| {
        r.states
            .get(session)
            .is_some_and(|s| matches!(s.process, Process::Live { .. }) && s.info.is_some())
    })
    .await;
    assert_eq!(rig.state(session).effort.as_deref(), Some("high"));
    let levels = &rig.state(session).info.unwrap().models[0].efforts;
    assert_eq!(levels, &["low", "medium", "high", "xhigh", "max"]);

    rig.engine.read_effort(session).await.unwrap();
    rig.engine.set_effort(session, "low").await.unwrap();
    rig.until("the level read back", |r| {
        r.states.get(session).and_then(|s| s.effort.as_deref()) == Some("low")
    })
    .await;
    rig.engine
        .send(target.clone(), message("Reply with the word: ok"))
        .await
        .unwrap();
    rig.until("the first turn", |r| r.turns(session) == 1).await;
    rig.engine
        .send(target, message("/effort medium"))
        .await
        .unwrap();
    rig.until("the typed level read", |r| {
        r.turns(session) == 2
            && r.states.get(session).and_then(|s| s.effort.as_deref()) == Some("medium")
    })
    .await;
    assert_eq!(
        rig.state(session).notice,
        None,
        "fake-claude saw the recorded order"
    );
}

/// p34's order (Phase 7b.3): the breakdown asked for on a live process before its first turn, a
/// turn, and asked again as the turn ended. A session with no process is refused and none is
/// started for it.
#[tokio::test(flavor = "multi_thread")]
async fn the_context_is_read_as_p34_recorded_and_never_starts_a_process() {
    let session = "3114a0ce-296e-4812-8068-f3c35470d3d7";
    let mut rig = Rig::new(vec![replay_305("p34-context-usage", session)], Some("[]"));
    let refused = rig.engine.read_context(session).await.unwrap_err();
    assert!(refused.to_lowercase().contains("no process"), "{refused}");
    assert!(
        rig.engine.started_pids().is_empty(),
        "reading started nothing"
    );

    let target = rig.target(session, Start::New);
    rig.engine.warm(target.clone()).await.unwrap();
    rig.until("the process", |r| {
        r.states.get(session).is_some_and(|s| s.info.is_some())
    })
    .await;
    rig.engine.read_context(session).await.unwrap();
    rig.until("the first breakdown", |r| !r.contexts.is_empty())
        .await;
    let first = &rig.contexts[0];
    assert_eq!(
        (first.session.as_str(), first.total, first.max),
        (session, 20432, 1000000)
    );
    let part = |b: &ContextBreakdown, name: &str| {
        b.parts.iter().find(|p| p.name == name).map(|p| p.tokens)
    };
    assert_eq!(part(first, "System prompt"), Some(3276));
    assert_eq!(part(first, "Messages"), Some(10));
    assert_eq!(first.skills.len(), 15);

    rig.engine
        .send(target, message("Reply with the word: ok"))
        .await
        .unwrap();
    rig.until("the turn", |r| r.turns(session) == 1).await;
    rig.engine.read_context(session).await.unwrap();
    rig.until("the second breakdown", |r| r.contexts.len() == 2)
        .await;
    assert_eq!(part(&rig.contexts[1], "Messages"), Some(3949));
    assert_eq!(
        rig.state(session).notice,
        None,
        "fake-claude saw the recorded order"
    );
}

/// p35's order (Phase 7b.4): Remote Control turned on for a live process, a turn started from the
/// other device (its message never on stdout, read from the transcript), and turned off. A
/// session with no process is refused and none is started for it.
#[tokio::test(flavor = "multi_thread")]
async fn remote_control_runs_as_p35_recorded_and_never_starts_a_process() {
    let session = "1cfc4138-a94a-41cc-90ae-0aa10869a9be";
    let mut rig = Rig::new(vec![replay_305("p35-remote-control", session)], Some("[]"));
    let refused = rig
        .engine
        .set_remote_control(session, true, None)
        .await
        .unwrap_err();
    assert!(refused.to_lowercase().contains("no process"), "{refused}");
    assert!(
        rig.engine.started_pids().is_empty(),
        "turning it on started nothing"
    );

    let target = rig.target(session, Start::New);
    rig.engine.warm(target).await.unwrap();
    rig.until("the process", |r| {
        r.states.get(session).is_some_and(|s| s.info.is_some())
    })
    .await;
    rig.engine
        .set_remote_control(session, true, Some("work: the probe".into()))
        .await
        .unwrap();
    rig.until("the remote turn", |r| {
        r.turns(session) == 1 && r.prompts(session).iter().any(|p| p.text == "Ok")
    })
    .await;
    let remote = rig.state(session).remote.expect("on");
    assert_eq!(
        remote.url.as_deref(),
        Some("https://example.invalid/remote-control")
    );
    assert_eq!(remote.state, "connected");
    assert!(rig.engine.remote(), "a quit would end it");
    assert!(rig.says(session, "Nothing in your message asks for a change"));

    rig.engine
        .set_remote_control(session, false, None)
        .await
        .unwrap();
    rig.until("Remote Control off", |r| {
        r.states.get(session).is_some_and(|s| s.remote.is_none())
    })
    .await;
    assert!(!rig.engine.remote());
    assert_eq!(
        rig.state(session).notice,
        None,
        "fake-claude saw the recorded order"
    );
}

/// p40 (Phase 7b.13, item 116): a `/model` typed while a turn runs is run after that turn's result,
/// and Hive's reads come in the order the recording's did; fake-claude ends on any other.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_typed_during_a_turn_is_read_back_as_p40_recorded() {
    let session = "675b7440-a34f-40da-897c-17fa901aec6f";
    let mut rig = Rig::new(vec![replay_311("p40-model-mid-turn", session)], Some("[]"));
    let target = rig.target(session, Start::New);
    rig.engine
        .send(
            target.clone(),
            message("Count from 1 to 40, one number per line, with nothing else."),
        )
        .await
        .unwrap();
    rig.until("the turn to run", |r| {
        r.states.get(session).is_some_and(|s| s.turn != Turn::Idle)
    })
    .await;
    rig.engine
        .send(target.clone(), message("/model claude-haiku-4-5-20251001"))
        .await
        .unwrap();
    rig.until("the model read back", |r| {
        r.states
            .get(session)
            .is_some_and(|s| s.typed_model.is_some())
    })
    .await;
    assert_eq!(
        rig.state(session).typed_model.as_deref(),
        Some("claude-haiku-4-5-20251001")
    );
    assert_eq!(
        rig.state(session).notice,
        None,
        "fake-claude saw the recorded order"
    );
}

/// p41 (Phase 7b.13, item 116): the context asked for while a turn streams answers within it, and
/// the turn ends as it would have.
#[tokio::test(flavor = "multi_thread")]
async fn the_context_read_during_a_turn_answers_as_p41_recorded() {
    let session = "7ddae124-09b9-4a1a-a18e-8e8c7715099f";
    let mut rig = Rig::new(
        vec![replay_311("p41-context-mid-turn", session)],
        Some("[]"),
    );
    let target = rig.target(session, Start::New);
    rig.engine
        .send(
            target,
            message("Count from 1 to 300, one number per line, with nothing else."),
        )
        .await
        .unwrap();
    rig.until("the turn to run", |r| {
        r.states.get(session).is_some_and(|s| s.turn != Turn::Idle)
    })
    .await;
    rig.engine.read_context(session).await.unwrap();
    rig.until("the breakdown", |r| !r.contexts.is_empty()).await;
    rig.until("the turn's end", |r| r.turns(session) == 1).await;
    assert_eq!(rig.state(session).notice, None);
}

/// p38 (Phase 7b.9, item 55): a typed `/model` ends a turn of its own, Hive asks `get_settings`
/// as the recording did, and the session on says which model it moved to.
#[tokio::test(flavor = "multi_thread")]
async fn a_typed_model_is_read_back_as_p38_recorded() {
    let session = "3a901d1f-ba0e-48bf-8ca1-0b0cae09c0c0";
    let mut rig = Rig::new(vec![replay_311("p38-model-typed", session)], Some("[]"));
    let target = rig.target(session, Start::New);
    rig.engine
        .send(target.clone(), message("/model claude-haiku-4-5-20251001"))
        .await
        .unwrap();
    rig.until("the model read back", |r| {
        r.states
            .get(session)
            .is_some_and(|s| s.typed_model.is_some())
    })
    .await;
    assert_eq!(
        rig.state(session).typed_model.as_deref(),
        Some("claude-haiku-4-5-20251001")
    );
    rig.engine
        .send(target, message("Reply with the word: ok"))
        .await
        .unwrap();
    rig.until("the next turn", |r| r.turns(session) == 2).await;
    assert_eq!(
        rig.state(session).notice,
        None,
        "fake-claude saw the recorded order"
    );
}

/// p36's order (Phase 7b.6, item 34): Hive's preview tools' server. Its handshake is answered as
/// the process starts, the CLI's asks for its tools are allowed with no card, and each call
/// reaches the shell's side here, where its outcome is given back and reaches the model.
#[tokio::test(flavor = "multi_thread")]
async fn the_preview_tools_run_as_p36_recorded() {
    let session = "fdd932e6-902a-47a5-a7e9-e6f16b912e97";
    let mut rig = Rig::hosted(vec![replay_311("p36-host-mcp", session)]);
    let target = rig.target(session, Start::New);
    rig.engine.warm(target.clone()).await.unwrap();
    rig.until("the process", |r| {
        r.states.get(session).is_some_and(|s| s.info.is_some())
    })
    .await;
    rig.until_handshakes_end("p36-host-mcp").await;
    rig.engine
        .send(
            target,
            message("Use the hive-preview server's tools: navigate, then screenshot."),
        )
        .await
        .unwrap();
    rig.until("navigate", |r| r.previews.len() == 1).await;
    let navigate = rig.previews[0].clone();
    assert_eq!(navigate.session, session);
    assert_eq!(navigate.cwd, rig.cwd.to_string_lossy());
    assert_eq!(
        navigate.tool,
        PreviewTool::Navigate {
            url: "http://localhost:5173/".into()
        }
    );
    rig.engine
        .preview_done(
            session,
            &navigate.request_id,
            Outcome::Text("Loaded http://localhost:5173/ (title: Marigold)".into()),
        )
        .await
        .unwrap();
    rig.until("screenshot", |r| r.previews.len() == 2).await;
    let shot = rig.previews[1].clone();
    assert_eq!(shot.tool, PreviewTool::Screenshot);
    let png = base64::engine::general_purpose::STANDARD
        .encode(fs::read(repo().join("tools/probes/assets/red-16.png")).unwrap());
    rig.engine
        .preview_done(
            session,
            &shot.request_id,
            Outcome::Image {
                png_base64: png,
                text: "The page at http://localhost:5173/, 16 x 16.".into(),
            },
        )
        .await
        .unwrap();
    rig.until("the reply", |r| {
        r.turns(session) == 1 && r.says(session, "Marigold")
    })
    .await;
    let state = rig.state(session);
    assert!(
        state.cards.is_empty() && state.decisions.is_empty(),
        "no card asked"
    );
    assert_eq!(state.notice, None, "fake-claude saw the recorded order");
    let refused = rig
        .engine
        .preview_done(session, &shot.request_id, Outcome::Text("again".into()))
        .await
        .unwrap_err();
    assert!(refused.contains("no longer waited on"), "{refused}");
}

/// p37's session, its process and its notes.
const P37: &str = "0667db4e-23ac-4667-904a-2b54935207e8";
/// The notes p37's read answered with; Haiku proposed them back with a line added.
const P37_NOTES: &str = "# Marigold\nStart the dev server with npm run dev.";

/// p37 (Phase 7b.7, item 43) up to its proposal: the window state's notes store given to the
/// engine as the shell gives it, with notes for the rig's project; the process started with the
/// project's key; its message sent. Hive answers both servers' handshakes and the read from the
/// store, and the proposal waits on a card: the card, and the store.
async fn p37_proposes(rig: &mut Rig) -> (ProposalCard, notes::Shared) {
    let key = rig.cwd.to_string_lossy().into_owned();
    let store = rig.window.with(|state| state.notes_store());
    store
        .lock()
        .keep(&key, P37_NOTES.into(), "https://wiki.example.com/marigold")
        .unwrap();
    let copies = rig.window.with(|state| state.for_engine());
    assert_eq!(copies.give(&rig.engine).await, Vec::<String>::new());
    let mut target = rig.target(P37, Start::New);
    target.project = Some(key);
    rig.engine.warm(target.clone()).await.unwrap();
    rig.until("the process", |r| {
        r.states.get(P37).is_some_and(|s| s.info.is_some())
    })
    .await;
    rig.until_handshakes_end("p37-two-host-servers").await;
    rig.engine
        .send(
            target,
            message("Use the hive-project server's tools: read_notes, then propose_notes."),
        )
        .await
        .unwrap();
    rig.until("the proposal", |r| {
        r.states.get(P37).is_some_and(|s| !s.proposals.is_empty())
    })
    .await;
    let card = rig.state(P37).proposals[0].clone();
    assert_eq!(card.project, rig.cwd.to_string_lossy());
    assert_eq!(
        card.change,
        Proposed::Notes {
            before: P37_NOTES.into(),
            after: "# Marigold\nStart the dev server with npm run dev.\n\nWiki link: \
                    https://wiki.example.com/marigold\nChecked by p37."
                .into()
        }
    );
    let state = rig.state(P37);
    assert!(
        state.needs_you() && state.cards.is_empty(),
        "no permission card asked"
    );
    (card, store)
}

/// The turn after the proposal's answer reached the model: its reply names the wiki link.
async fn p37_answered(rig: &mut Rig) {
    rig.until("the reply", |r| {
        r.turns(P37) == 1 && r.says(P37, "wiki.example.com/marigold")
    })
    .await;
    let state = rig.state(P37);
    assert!(state.proposals.is_empty());
    assert_eq!(state.notice, None, "fake-claude saw the recorded order");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_declined_proposal_tells_the_model_and_writes_nothing() {
    let mut rig = Rig::hosted(vec![replay_311("p37-two-host-servers", P37)]);
    let (card, store) = p37_proposes(&mut rig).await;
    rig.engine
        .answer_proposal(P37, &card.request_id, false, false)
        .await
        .unwrap();
    p37_answered(&mut rig).await;
    assert_eq!(store.lock().get(&card.project).text, P37_NOTES);
    assert!(rig.notes.is_empty());
    let again = rig
        .engine
        .answer_proposal(P37, &card.request_id, true, false)
        .await
        .unwrap_err();
    assert!(again.contains("already answered"), "{again}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_accepted_proposal_is_written_and_the_shell_is_told() {
    let mut rig = Rig::hosted(vec![replay_311("p37-two-host-servers", P37)]);
    let (card, store) = p37_proposes(&mut rig).await;
    rig.engine
        .answer_proposal(P37, &card.request_id, true, false)
        .await
        .unwrap();
    p37_answered(&mut rig).await;
    let Proposed::Notes { after, .. } = &card.change else {
        panic!("{card:?}")
    };
    let saved = store.lock().get(&card.project);
    assert_eq!(&saved.text, after);
    assert_eq!(
        saved.link.as_deref(),
        Some("https://wiki.example.com/marigold")
    );
    assert_eq!(rig.notes, [(card.project.clone(), saved)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn accept_after_the_user_edited_the_notes_writes_nothing_and_says_so() {
    let mut rig = Rig::hosted(vec![replay_311("p37-two-host-servers", P37)]);
    let (card, store) = p37_proposes(&mut rig).await;
    // The notes panel writes through the same store.
    store
        .lock()
        .keep(&card.project, "# Mine".into(), "")
        .unwrap();
    let refused = rig
        .engine
        .answer_proposal(P37, &card.request_id, true, false)
        .await
        .unwrap_err();
    assert!(refused.contains("nothing was written"), "{refused}");
    p37_answered(&mut rig).await;
    assert_eq!(store.lock().get(&card.project).text, "# Mine");
    assert!(rig.notes.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn deny_tells_the_model() {
    let session = "7f14d6e2-d9ac-45bd-b05c-70398dce9d8c";
    let mut rig = Rig::new(
        vec![replay("p12-permission-deny", "main", session)],
        Some("[]"),
    );
    rig.engine
        .send(
            rig.target(session, Start::New),
            message("Use the Bash tool to run: touch hive-probe-deny.txt"),
        )
        .await
        .unwrap();
    rig.until("the permission card", |r| {
        r.states.get(session).is_some_and(|s| !s.cards.is_empty())
    })
    .await;
    let request = rig.state(session).cards[0].request_id.clone();
    rig.engine
        .answer(session, &request, Choice::Deny { message: None })
        .await
        .unwrap();
    rig.until("the reply to the denial", |r| {
        r.turns(session) == 1 && r.says(session, "refused")
    })
    .await;
    assert_eq!(rig.state(session).decisions[0].choice, "denied");
    let calls = rig.tool_calls(session);
    assert!(
        calls
            .iter()
            .find(|c| c.name == "Bash")
            .unwrap()
            .result
            .as_ref()
            .unwrap()
            .is_error
    );
    assert_eq!(rig.state(session).notice, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn always_allow_saves_the_rule_and_the_next_call_runs_unasked() {
    let session = "2cade521-ba72-45b8-951d-3953a2ead448";
    let mut rig = Rig::new(
        vec![replay("p13-permission-always", "main", session)],
        Some("[]"),
    );
    let target = rig.target(session, Start::New);
    rig.engine
        .send(target.clone(), message("touch hive-probe-always.txt"))
        .await
        .unwrap();
    rig.until("the permission card", |r| {
        r.states.get(session).is_some_and(|s| !s.cards.is_empty())
    })
    .await;
    let card = rig.state(session).cards[0].clone();
    rig.engine
        .answer(session, &card.request_id, Choice::Always)
        .await
        .unwrap();
    rig.until("the first turn", |r| r.turns(session) == 1).await;
    let decision = &rig.state(session).decisions[0];
    assert_eq!(decision.choice, "always");
    assert_eq!(
        decision.rule.as_deref(),
        Some("Bash(touch hive-probe-always.txt)")
    );
    rig.engine
        .send(target, message("touch hive-probe-always.txt again"))
        .await
        .unwrap();
    rig.until("the second turn, with no card", |r| {
        r.turns(session) == 2 && r.says(session, "again")
    })
    .await;
    assert!(rig.state(session).cards.is_empty());
    assert_eq!(rig.state(session).notice, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_during_a_tool_ends_the_turn_and_the_process_takes_the_next() {
    let session = "5ce3edbf-3c5b-4466-8711-7ab9c53177f4";
    let mut rig = Rig::new(vec![replay("p14b", "main", session)], Some("[]"));
    let target = rig.target(session, Start::New);
    rig.engine
        .send(target.clone(), message("sleep 20 && echo finished"))
        .await
        .unwrap();
    // The tool's row comes from the transcript and the working turn from the stream's init line,
    // so either may land first (seen on a loaded CI runner, 2026-11-15): wait for both.
    rig.until("the tool to start in a working turn", |r| {
        r.tool_calls(session).iter().any(|c| c.name == "Bash")
            && r.states
                .get(session)
                .is_some_and(|s| matches!(s.turn, Turn::Working { .. }))
    })
    .await;
    rig.engine.interrupt(session).await.unwrap();
    rig.until("the stopped turn", |r| r.turns(session) == 1)
        .await;
    // The CLI writes the stop as a line of its own; it reads as a notice.
    rig.until("the stop notice", |r| {
        r.items(session)
            .iter()
            .any(|i| matches!(&i.body, ItemBody::Notice(n) if n.subtype == "interrupt"))
    })
    .await;
    assert!(
        rig.engine.interrupt(session).await.is_err(),
        "nothing runs now"
    );
    rig.engine
        .send(target, message("Reply with exactly: after"))
        .await
        .unwrap();
    rig.until("the next turn", |r| {
        r.turns(session) == 2 && r.says(session, "after")
    })
    .await;
    assert_eq!(rig.state(session).notice, None);
}

/// 7b.51: a hard stop of the user's, reached while a turn runs, ends the turn as Stop does; the
/// process stays, the chat says why, and the user's Send anyway goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_hard_stop_reached_ends_the_turn_and_send_anyway_goes_on() {
    use hive_core::usage_limits::Readings;
    use hive_core::wind_down::{EngineLimit, UsageLimits, WindowLimit};
    let session = "5ce3edbf-3c5b-4466-8711-7ab9c53177f4";
    let mut rig = Rig::new(vec![replay("p14b", "main", session)], Some("[]"));
    let target = rig.target(session, Start::New);
    rig.engine
        .send(target.clone(), message("sleep 20 && echo finished"))
        .await
        .unwrap();
    rig.until("the tool to start in a working turn", |r| {
        r.tool_calls(session).iter().any(|c| c.name == "Bash")
            && r.states
                .get(session)
                .is_some_and(|s| matches!(s.turn, Turn::Working { .. }))
    })
    .await;
    let limits = UsageLimits {
        claude: EngineLimit {
            week: WindowLimit {
                wind_down: Some(80),
                hard_stop: Some(90),
            },
            ..EngineLimit::default()
        },
        ..UsageLimits::default()
    };
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let readings = Readings {
        claude: Some(hive_core::engine::PlanUsage {
            seven_day: Some(hive_core::engine::UsageWindow {
                used: 0.93,
                resets_at: Some(now_ms / 1000 + 86_400),
            }),
            // Newer than any the recording reports.
            seen_ms: now_ms + 600_000,
            ..Default::default()
        }),
        ..Readings::default()
    };
    rig.engine.usage_readings(readings).await.unwrap();
    rig.engine.usage_limits(limits).await.unwrap();
    rig.until("the stopped turn", |r| r.turns(session) == 1)
        .await;
    let state = rig.state(session);
    let notice = state.notice.clone().unwrap_or_default();
    assert!(notice.contains("past your hard stop at 90%"), "{notice}");
    assert!(matches!(state.process, Process::Live { .. }));
    let after = || message("Reply with exactly: after");
    let refused = rig.engine.send(target.clone(), after()).await.unwrap_err();
    assert!(refused.starts_with("Not sent."), "{refused}");
    let why = rig.engine.past_limit(target.clone()).await.unwrap();
    assert!(why.is_some());
    rig.engine.allow_past_limit(target.clone()).await.unwrap();
    assert_eq!(rig.engine.past_limit(target.clone()).await.unwrap(), None);
    rig.engine.send(target, after()).await.unwrap();
    rig.until("the next turn", |r| {
        r.turns(session) == 2 && r.says(session, "after")
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_while_text_streams() {
    let session = "b2f13092-cd0b-4a3f-a2c8-a8bb314cc178";
    let mut rig = Rig::new(vec![replay("p15b", "main", session)], Some("[]"));
    let target = rig.target(session, Start::New);
    rig.engine
        .send(target.clone(), message("Write a long story."))
        .await
        .unwrap();
    rig.until("streaming text", |r| {
        r.texts
            .iter()
            .any(|d| d.session == session && !d.text.is_empty())
    })
    .await;
    rig.engine.interrupt(session).await.unwrap();
    rig.until("the stopped turn", |r| r.turns(session) == 1)
        .await;
    rig.engine
        .send(target, message("Reply with exactly: after"))
        .await
        .unwrap();
    rig.until("the next turn", |r| {
        r.turns(session) == 2 && r.says(session, "after")
    })
    .await;
    assert_eq!(rig.state(session).notice, None);
}

/// 7b.14, item 131: a UI that reloads in the middle of a stream reads the state from here, and went on
/// from the last publish, so all the text since it was missing until the row landed.
#[tokio::test(flavor = "multi_thread")]
async fn the_state_a_reload_reads_holds_the_text_streamed_so_far() {
    let session = "b2f13092-cd0b-4a3f-a2c8-a8bb314cc178";
    let mut rig = Rig::new(vec![replay("p15b", "main", session)], Some("[]"));
    let target = rig.target(session, Start::New);
    rig.engine
        .send(target, message("Write a long story."))
        .await
        .unwrap();
    rig.until("several deltas", |r| {
        r.texts
            .iter()
            .filter(|d| d.session == session && !d.text.is_empty())
            .count()
            >= 3
    })
    .await;
    let heard: String = rig
        .texts
        .iter()
        .filter(|d| d.session == session && d.kind == "text")
        .map(|d| d.text.as_str())
        .collect();
    let read = rig
        .engine
        .states()
        .into_iter()
        .find(|s| s.session == session)
        .expect("its state");
    let overlay = read.overlay.expect("a reply being written");
    let text: String = overlay
        .blocks
        .iter()
        .filter(|b| b.kind == "text")
        .map(|b| b.text.as_str())
        .collect();
    assert!(
        text.starts_with(&heard),
        "read {text:?}, and {heard:?} had been streamed"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn images_text_files_and_pdfs_go_as_attachments() {
    let session = "2e7218f8-38d9-4661-900e-293067fac44a";
    let mut rig = Rig::new(vec![replay("p20-attachments", "main", session)], Some("[]"));
    let target = rig.target(session, Start::New);
    let png = fs::read(repo().join("tools/probes/assets/red-16.png")).unwrap();
    let mut image = message("What single color fills this image? One word.");
    image.attachments = vec![OutgoingAttachment::Image {
        media_type: "image/png".into(),
        data: base64::engine::general_purpose::STANDARD.encode(png),
    }];
    rig.engine.send(target.clone(), image).await.unwrap();
    rig.until("the image's answer", |r| {
        r.turns(session) == 1 && r.says(session, "Red")
    })
    .await;
    let mut note = message("What is the secret word in the attached document? One word.");
    note.attachments = vec![OutgoingAttachment::Text {
        title: Some("note.txt".into()),
        text: "The secret word is heliotrope.".into(),
    }];
    rig.engine.send(target, note).await.unwrap();
    rig.until("the document's answer", |r| {
        r.turns(session) == 2 && r.says(session, "Heliotrope")
    })
    .await;
    let prompts = rig.prompts(session);
    let kinds: Vec<Vec<&str>> = prompts
        .iter()
        .map(|p| p.attachments.iter().map(|a| a.kind.as_str()).collect())
        .collect();
    assert_eq!(kinds, [vec!["image"], vec!["document"]]);
    assert_eq!(rig.state(session).notice, None);

    let session = "5f5d6b0a-0000-4000-8000-0000000000f1";
    let recorded = fs::read_dir(fixtures().join("transcripts/p25-pdf"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .unwrap();
    let recorded: &'static str = Box::leak(
        recorded
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .into_owned()
            .into_boxed_str(),
    );
    let mut rig = Rig::new(vec![replay("p25-pdf", "main", recorded)], Some("[]"));
    let pdf = fs::read(repo().join("tools/probes/assets/marigold.pdf")).unwrap();
    let mut message = message("What is the secret word in the attached PDF? One word.");
    message.attachments = vec![OutgoingAttachment::Pdf {
        title: Some("note.pdf".into()),
        data: base64::engine::general_purpose::STANDARD.encode(pdf),
    }];
    rig.engine
        .send(rig.target(session, Start::New), message)
        .await
        .unwrap();
    rig.until("the PDF's answer", |r| {
        r.turns(session) == 1 && r.says(session, "marigold")
    })
    .await;
    assert_eq!(rig.state(session).notice, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_resumes_and_forks_under_the_id_hive_chose() {
    let original = "e3237d8e-a848-4f97-b264-69515f6a5e6d";
    let fork = "0f0f0f0f-0000-4000-8000-00000000f0f0";
    let mut rig = Rig::new(
        vec![
            replay("p21-resume-fork", "main", original),
            replay("p21-resume-fork", "b", original),
            replay(
                "p21-resume-fork",
                "c",
                "0053cbac-07ca-4d0a-9317-7744c9150bb1",
            ),
        ],
        Some("[]"),
    );
    rig.engine
        .send(
            rig.target(original, Start::New),
            message("Remember the word quince. Reply with exactly: ok"),
        )
        .await
        .unwrap();
    rig.until("the first turn", |r| {
        r.turns(original) == 1 && r.says(original, "ok")
    })
    .await;
    rig.stop(original).await;

    // The next message resumes the session in a new process, after checking it is not live
    // elsewhere.
    rig.engine
        .send(
            rig.target(original, Start::Resume),
            message("What word did I ask you to remember? One word."),
        )
        .await
        .unwrap();
    rig.until("the resumed turn", |r| {
        r.states
            .get(original)
            .is_some_and(|s| s.turns >= 1 && s.process != Process::Asleep)
            && r.says(original, "quince")
    })
    .await;
    rig.stop(original).await;

    // A fork copies the conversation into a session under a new id.
    let fork_file = rig.project.join(format!("{fork}.jsonl"));
    let recorded = fs::read_to_string(
        fixtures().join("transcripts/p21-resume-fork/0053cbac-07ca-4d0a-9317-7744c9150bb1.jsonl"),
    )
    .unwrap();
    let copied: String = recorded
        .lines()
        .take(21)
        .map(|l| format!("{l}\n"))
        .collect();
    fs::write(&fork_file, copied).unwrap();
    rig.engine
        .send(
            rig.target(
                fork,
                Start::Fork {
                    from: original.into(),
                },
            ),
            message("Same question: what word? One word."),
        )
        .await
        .unwrap();
    // The copied conversation's two replies, then the fork's own.
    rig.until("the fork's own reply", |r| {
        r.turns(fork) == 1 && r.replies(fork) == ["ok", "quince", "quince"]
    })
    .await;
    for session in [original, fork] {
        assert_eq!(rig.state(session).notice, None, "{session}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_live_elsewhere_is_not_resumed() {
    let session = P10;
    let elsewhere = format!(
        r#"[{{"pid": 999999, "sessionId": "{session}", "status": "busy", "kind": "interactive"}}]"#
    );
    let mut rig = Rig::new(Vec::new(), Some(&elsewhere));
    rig.engine
        .send(rig.target(session, Start::Resume), message("hi"))
        .await
        .unwrap();
    rig.until("the refusal", |r| {
        r.states
            .get(session)
            .is_some_and(|s| s.process == Process::Asleep && s.notice.is_some())
    })
    .await;
    let state = rig.state(session);
    assert!(
        state
            .notice
            .as_deref()
            .unwrap()
            .contains("live in another window"),
        "{state:?}"
    );
    assert!(state.sent.is_empty(), "the message was not sent");
    assert!(rig.engine.started_pids().is_empty());

    // With live status unknown, a resume needs the user's go-ahead.
    fs::remove_file(&rig.agents).unwrap();
    rig.engine
        .warm(rig.target(session, Start::Resume))
        .await
        .unwrap();
    rig.until("the second refusal", |r| {
        r.states.get(session).is_some_and(|s| {
            s.process == Process::Asleep
                && s.notice.as_deref().is_some_and(|n| n.contains("unknown"))
        })
    })
    .await;
    assert!(rig.engine.started_pids().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_resume_goes_ahead_when_the_user_says_so_with_live_status_unknown() {
    let mut rig = Rig::new(vec![replay("p10", "main", P10)], None);
    let mut target = rig.target(P10, Start::Resume);
    target.resume_unknown = true;
    rig.engine
        .send(target, message("Reply with exactly: ok"))
        .await
        .unwrap();
    rig.until("the reply", |r| r.turns(P10) == 1 && r.says(P10, "ok"))
        .await;
    assert_eq!(rig.state(P10).notice, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_sent_mid_turn_joins_it() {
    let session = "449deccc-1988-4227-b259-ed947ede6cf6";
    let mut rig = Rig::new(vec![replay("p23-queued", "main", session)], Some("[]"));
    let target = rig.target(session, Start::New);
    rig.engine
        .send(target.clone(), message("sleep 8 && echo first"))
        .await
        .unwrap();
    rig.until("the tool to start", |r| {
        r.tool_calls(session).iter().any(|c| c.name == "Bash")
    })
    .await;
    // The transcript's tool call can be read before the engine has taken the CLI's init from
    // stdout (pipeline #967, 2026-12-04, on a loaded runner): what the message joins is the
    // engine's own working turn, so the test waits for it.
    rig.until("the engine's turn to be working", |r| {
        r.states
            .get(session)
            .is_some_and(|s| matches!(s.turn, Turn::Working { .. }))
    })
    .await;
    let second = message("Reply with exactly: second");
    rig.engine
        .send(target.clone(), second.clone())
        .await
        .unwrap();
    let sent = rig
        .state(session)
        .sent
        .into_iter()
        .find(|p| p.uuid == second.uuid);
    // The state may not have been published yet; wait for it.
    if sent.is_none() {
        rig.until("the second message's row", |r| {
            r.states
                .get(session)
                .is_some_and(|s| s.sent.iter().any(|p| p.uuid == second.uuid))
        })
        .await;
    }
    let row = rig
        .state(session)
        .sent
        .into_iter()
        .find(|p| p.uuid == second.uuid)
        .unwrap();
    assert!(row.joined_turn);
    rig.until("the turn it joined", |r| {
        r.turns(session) == 1 && r.says(session, "second")
    })
    .await;
    // The transcript records it as a queued message carrying the id Hive gave it.
    rig.until("the queued message's row", |r| {
        r.prompts(session)
            .iter()
            .any(|p| p.queued && p.source.as_deref() == Some(second.uuid.as_str()))
    })
    .await;
    rig.engine
        .send(target, message("Reply with exactly: third"))
        .await
        .unwrap();
    rig.until("the next turn", |r| {
        r.turns(session) == 2 && r.says(session, "third")
    })
    .await;
    assert_eq!(rig.state(session).notice, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_leaves_a_waiting_message_to_run_as_its_own_turn() {
    let session = "d0d0d0d0-0000-4000-8000-0000000000d0";
    let recorded: &'static str = {
        let path = fs::read_dir(fixtures().join("transcripts/p24-queued-stop"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().is_some_and(|e| e == "jsonl"))
            .unwrap();
        Box::leak(
            path.file_stem()
                .unwrap()
                .to_string_lossy()
                .into_owned()
                .into_boxed_str(),
        )
    };
    let mut rig = Rig::new(
        vec![replay("p24-queued-stop", "main", recorded)],
        Some("[]"),
    );
    let target = rig.target(session, Start::New);
    rig.engine
        .send(target.clone(), message("sleep 20 && echo finished"))
        .await
        .unwrap();
    rig.until("the tool to start", |r| {
        r.tool_calls(session).iter().any(|c| c.name == "Bash")
    })
    .await;
    rig.engine
        .send(target.clone(), message("Reply with exactly: queued"))
        .await
        .unwrap();
    rig.engine.interrupt(session).await.unwrap();
    rig.until("the stopped turn and the waiting message's turn", |r| {
        r.turns(session) == 2 && r.says(session, "queued")
    })
    .await;
    rig.engine
        .send(target, message("Reply with exactly: after"))
        .await
        .unwrap();
    rig.until("the last turn", |r| {
        r.turns(session) == 3 && r.says(session, "after")
    })
    .await;
    assert_eq!(rig.state(session).notice, None);
}

/// Phase 7b.10: whether a process started with the variable that turns on the CLI's Artifact tools,
/// after the switch was given each of `switches`, and the rig, still running that process.
async fn started_after(switches: &[bool]) -> (Rig, bool) {
    let mut rig = Rig::new(vec![replay("p10", "main", P10)], Some("[]"));
    for &on in switches {
        rig.engine.artifacts(on).await.unwrap();
    }
    rig.engine.warm(rig.target(P10, Start::New)).await.unwrap();
    rig.until("initialize", |r| {
        r.states.get(P10).is_some_and(|s| s.info.is_some())
    })
    .await;
    let has = rig
        .started_with
        .lock()
        .last()
        .expect("a start")
        .iter()
        .any(|(name, value)| name == hive_protocol::child_env::ARTIFACTS && value == "1");
    (rig, has)
}

/// 7b.7 review F8, item 149: what the settings hold reaches the engine by what the shell's start
/// gives it, before a process starts. (The notes go the same way: `p37_proposes`.)
#[tokio::test(flavor = "multi_thread")]
async fn the_state_gives_the_engine_its_copy_of_the_artifacts_switch() {
    let mut rig = Rig::new(vec![replay("p10", "main", P10)], Some("[]"));
    rig.window.with(|state| state.set_artifacts(true)).unwrap();
    let copies = rig.window.with(|state| state.for_engine());
    assert_eq!(copies.give(&rig.engine).await, Vec::<String>::new());
    rig.engine.warm(rig.target(P10, Start::New)).await.unwrap();
    rig.until("initialize", |r| {
        r.states.get(P10).is_some_and(|s| s.info.is_some())
    })
    .await;
    let has = rig
        .started_with
        .lock()
        .last()
        .expect("a start")
        .iter()
        .any(|(name, value)| name == hive_protocol::child_env::ARTIFACTS && value == "1");
    assert!(has);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_artifacts_switch_goes_with_a_process_at_its_start() {
    assert!(!started_after(&[]).await.1, "off until it is turned on");
    assert!(started_after(&[true]).await.1);
    assert!(!started_after(&[true, false]).await.1);
}

/// Item 164: what a process is started with, given the login and the switch.
async fn variables_after(subscription: Option<bool>, artifacts: bool) -> Vec<(String, String)> {
    let mut rig = Rig::new(vec![replay("p10", "main", P10)], Some("[]"));
    if let Some(yes) = subscription {
        rig.engine.subscription(yes).await.unwrap();
    }
    rig.engine.artifacts(artifacts).await.unwrap();
    rig.engine.warm(rig.target(P10, Start::New)).await.unwrap();
    rig.until("initialize", |r| {
        r.states.get(P10).is_some_and(|s| s.info.is_some())
    })
    .await;
    let started = rig.started_with.lock();
    let vars = started.last().expect("a start");
    vars.iter()
        .filter(|(name, _)| {
            name == hive_protocol::child_env::ENTRYPOINT
                || name == hive_protocol::child_env::ARTIFACTS
        })
        .map(|(name, value)| {
            (
                name.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_process_on_the_claude_ai_login_is_named_hive_and_says_the_switch() {
    let named = |value: &str| {
        vec![
            ("CLAUDE_CODE_ENTRYPOINT".to_owned(), "hive".to_owned()),
            ("CLAUDE_CODE_ARTIFACT".to_owned(), value.to_owned()),
        ]
    };
    assert_eq!(variables_after(Some(true), false).await, named("0"));
    assert_eq!(variables_after(Some(true), true).await, named("1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_process_on_any_other_login_or_before_it_is_read_keeps_the_clis_name() {
    assert_eq!(variables_after(None, false).await, []);
    assert_eq!(variables_after(Some(false), false).await, []);
    assert_eq!(
        variables_after(Some(false), true).await,
        [("CLAUDE_CODE_ARTIFACT".to_owned(), "1".to_owned())]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_artifacts_switch_leaves_a_running_process_alone() {
    let (rig, has) = started_after(&[]).await;
    assert!(!has);
    let pids = rig.engine.started_pids();
    rig.engine.artifacts(true).await.unwrap();
    assert_eq!(
        rig.engine.started_pids(),
        pids,
        "nothing stopped or started"
    );
    assert_eq!(rig.started_with.lock().len(), 1);
}

/// p55's session (2.1.346, 7b.47).
const P55: &str = "3ffc5126-3232-4f2f-ab02-9078cce2e221";

/// 7b.47 (t635, the user's item of 2026-12-05, choices of 2026-12-12): with the Settings switch on,
/// a process starts with `--prompt-suggestions`, and the suggestion after each turn (p55) is the
/// session's, for the composer, until the next message is sent.
#[tokio::test(flavor = "multi_thread")]
async fn t635_each_turns_suggestion_is_kept_until_the_next_message() {
    let mut rig = Rig::new(
        vec![Replay {
            version: "cli-2.1.346",
            probe: "p55-prompt-suggestions",
            proc_name: "main",
            transcript: P55,
        }],
        Some("[]"),
    );
    rig.engine.prompt_suggestions(true).await.unwrap();
    let target = rig.target(P55, Start::New);
    rig.engine
        .send(
            target.clone(),
            message("I want to add a dark mode to my small web app. Give me a three-step plan, briefly, and ask which step I want to start with."),
        )
        .await
        .unwrap();
    rig.until("the first suggestion", |r| {
        r.states
            .get(P55)
            .is_some_and(|s| s.suggestion.as_deref() == Some("start with step 1"))
    })
    .await;
    let args = rig.args.lock()[0].clone();
    assert!(
        args.windows(2)
            .any(|w| w[0] == "--prompt-suggestions" && w[1] == "true"),
        "{args:?}"
    );
    rig.engine
        .send(
            target,
            message(
                "Start with step 1: describe it in two sentences, then ask what I want to do next.",
            ),
        )
        .await
        .unwrap();
    rig.until("the message clears it", |r| {
        r.state(P55).suggestion.is_none()
    })
    .await;
    rig.until("the second suggestion", |r| {
        r.state(P55).suggestion.as_deref() == Some("look at the current styles")
    })
    .await;
}

/// 7b.47 (t659, the user's item of 2026-12-05): Restart session ends the process and starts a new
/// one only once the old has exited, never two at once on one transcript; a session that has run a
/// turn resumes, whatever its target says.
#[tokio::test(flavor = "multi_thread")]
async fn t659_a_restart_starts_the_new_process_after_the_old_one_exits_and_resumes() {
    let mut rig = Rig::new(
        vec![replay("p10", "main", P10), replay("p10", "main", P10)],
        Some("[]"),
    );
    let target = rig.target(P10, Start::New);
    rig.engine
        .send(target.clone(), message("Reply with exactly: ok"))
        .await
        .unwrap();
    rig.until("the first turn's end", |r| {
        r.turns(P10) == 1 && r.says(P10, "ok") && r.state(P10).turn == Turn::Idle
    })
    .await;
    let Process::Live { pid: old, .. } = rig.state(P10).process else {
        panic!("the first process is live");
    };

    rig.engine.restart(target.clone()).await.unwrap();
    // Never two processes at once while the old one ends and the new one starts.
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        assert!(
            rig.engine.started_pids().len() <= 1,
            "two processes on one session"
        );
        if matches!(rig.states.get(P10).map(|s| s.process), Some(Process::Live { pid, .. }) if pid != old)
        {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for the new process"
        );
        if let Ok(Some(update)) =
            tokio::time::timeout(Duration::from_millis(20), rig.updates.recv()).await
            && let Update::State(state) = update
        {
            rig.states.insert(state.session.clone(), *state);
        }
    }
    assert_eq!(rig.engine.started_pids().len(), 1);
    assert_eq!(
        *rig.starts.lock(),
        vec![Start::New, Start::Resume],
        "the second start resumes"
    );
}

/// 7b.47 (t659): a restart is refused while a turn runs, and a session with no process just starts
/// one (the user's choice, 2026-12-08).
#[tokio::test(flavor = "multi_thread")]
async fn t659_a_restart_is_refused_mid_turn_and_starts_an_asleep_session() {
    let mut rig = Rig::new(vec![replay("p10", "main", P10)], Some("[]"));
    let target = rig.target(P10, Start::New);
    rig.engine.restart(target.clone()).await.unwrap();
    rig.until("the process starts", |r| {
        r.states
            .get(P10)
            .is_some_and(|s| matches!(s.process, Process::Live { .. }))
    })
    .await;
    assert_eq!(rig.engine.started_pids().len(), 1);
    rig.engine
        .send(target.clone(), message("Reply with exactly: ok"))
        .await
        .unwrap();
    let refused = rig.engine.restart(target.clone()).await.unwrap_err();
    assert!(refused.contains("A turn is running"), "{refused}");
    rig.until("the turn", |r| r.turns(P10) == 1).await;
    assert_eq!(rig.starts.lock().len(), 1, "nothing restarted");
}
