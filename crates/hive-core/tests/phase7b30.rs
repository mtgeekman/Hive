//! Phase 7b.30: Hive's tools in a Codex session, on fake-codex replaying probe c13 (0.167.2). The
//! resumed thread's turn calls `hive-preview`'s `list_tabs`: the call reaches the shell as a
//! Claude session's preview call does, and its result goes back to Codex as the answer to its
//! `item/tool/call`, so the replay, which takes lines by kind, runs to the turn's end.

use std::time::Duration;

use hive_core::engine::{Engine, EngineConfig, LiveState, Outgoing, Start, Target, Turn, Update};
use hive_core::index::Engine as Cli;
use hive_core::preview_tools::{Outcome, PreviewTool};
use tokio::sync::mpsc::UnboundedReceiver;

const THREAD: &str = "01a1d1c3-68b2-7322-9e48-25935028e878";

fn engine(host_tools: bool) -> (Engine, UnboundedReceiver<Update>) {
    let deps = std::env::current_exe().unwrap();
    let dir = deps.parent().unwrap().parent().unwrap();
    let fake = dir.join(format!("fake-codex{}", std::env::consts::EXE_SUFFIX));
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.167.2/stream/c13-dynamic-tools.jsonl");
    let mut config = EngineConfig::new("claude-is-not-run".into());
    config.codex_program = fake.into_os_string();
    config.host_tools = host_tools;
    config
        .env
        .push(("FAKE_CODEX_FIXTURE".into(), fixture.into_os_string()));
    Engine::start(config)
}

fn target() -> Target {
    Target {
        session: THREAD.into(),
        cwd: std::env::temp_dir().to_string_lossy().into_owned(),
        start: Start::Resume,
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

fn message() -> Outgoing {
    Outgoing {
        uuid: "hive-c13".into(),
        text: "Call the list_tabs tool again.".into(),
        attachments: Vec::new(),
    }
}

async fn next(updates: &mut UnboundedReceiver<Update>) -> Update {
    tokio::time::timeout(Duration::from_secs(30), updates.recv())
        .await
        .expect("timed out")
        .expect("the engine runs")
}

/// The session's state once its turn, which a call waited in, has ended.
async fn turn_ends(updates: &mut UnboundedReceiver<Update>) -> LiveState {
    loop {
        if let Update::State(state) = next(updates).await
            && state.session == THREAD
            && state.turn == Turn::Idle
        {
            return *state;
        }
    }
}

/// The acceptance's call, end to end: Codex's `item/tool/call` is the shell's preview call, and
/// the shell's result answers Codex, whose turn then ends with no notice.
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_tool_call_runs_in_the_preview_and_its_result_answers_codex() {
    let (engine, mut updates) = engine(true);
    engine.send(target(), message()).await.unwrap();
    let call = loop {
        if let Update::Preview(call) = next(&mut updates).await {
            break call;
        }
    };
    assert_eq!(call.session, THREAD);
    assert_eq!(call.tool, PreviewTool::ListTabs);
    engine
        .preview_done(
            THREAD,
            &call.request_id,
            Outcome::Text("Tab 1 (shown): Hive docs".into()),
        )
        .await
        .unwrap();
    let state = turn_ends(&mut updates).await;
    assert_eq!(state.notice, None, "the answer reached Codex as its own");
    // Answered once: a second result for the call is refused, as a Claude session's is.
    let again = engine
        .preview_done(THREAD, &call.request_id, Outcome::Text("again".into()))
        .await;
    assert!(again.is_err(), "{again:?}");
}

/// With Hive's tools off (`host_tools`, as a Claude session's), a call on them is refused at once
/// in Codex's terms, so the turn still ends, and no preview call is made.
#[tokio::test(flavor = "multi_thread")]
async fn without_hives_tools_a_call_is_refused_and_the_turn_ends() {
    let (engine, mut updates) = engine(false);
    engine.send(target(), message()).await.unwrap();
    let mut worked = false;
    loop {
        match next(&mut updates).await {
            Update::Preview(_) => panic!("no tools were served"),
            Update::State(state) if state.session == THREAD => {
                worked |= matches!(state.turn, Turn::Working { .. });
                if worked && state.turn == Turn::Idle {
                    break;
                }
            }
            _ => {}
        }
    }
}

/// c13's rollout opened as a session: each call on Hive's tool is a tool row under the name a
/// Claude session's call shows (`mcp__hive-preview__list_tabs`), with its answer as the result.
#[test]
fn a_codex_call_on_hives_tool_reads_as_a_claude_sessions_does() {
    use hive_core::render::{ItemBody, ReplyBlock};
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
    std::fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let day = tmp
        .path()
        .join("codex")
        .join("sessions")
        .join("2026")
        .join("11")
        .join("12");
    std::fs::create_dir_all(&day).unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.167.2/rollout/c13-dynamic-tools");
    for file in std::fs::read_dir(dir).unwrap() {
        let file = file.unwrap().path();
        std::fs::copy(&file, day.join(file.file_name().unwrap())).unwrap();
    }
    let state = hive_core::state::State::open_with(
        hive_core::claude_paths::ClaudeRoot::at(tmp.path().join("claude")),
        Some(hive_core::codex_paths::CodexRoot::at(
            tmp.path().join("codex"),
        )),
        &tmp.path().join("Hive"),
    );
    let window = hive_core::state::Window::new(state);
    let (_, shared) = window.open_session(THREAD).unwrap();
    let items = shared.lock().model().items().to_vec();
    let calls: Vec<_> = items
        .iter()
        .filter_map(|i| match &i.body {
            ItemBody::Reply(r) => Some(r.blocks.iter().filter_map(|b| match b {
                ReplyBlock::Tool(call) if call.name == "mcp__hive-preview__list_tabs" => {
                    Some(call.clone())
                }
                _ => None,
            })),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(calls.len(), 2, "one call in each turn: {items:?}");
    // The model's `exec` call that made each is shown by its typed item: no "not shown" notice.
    assert!(
        !items.iter().any(
            |i| matches!(&i.body, ItemBody::Notice(n) if n.subtype == "codex_calls_not_shown")
        ),
        "{items:?}"
    );
    for call in calls {
        let result = call.result.expect("answered");
        assert!(!result.is_error);
        assert!(result.text.text.contains("Hive docs"), "{:?}", result.text);
    }
}

/// Whether Codex is on this machine is found as a start would find it, nothing started: a bare
/// name in a folder on the `PATH` (the platform's executable suffix added), or a path to a file.
#[test]
fn codex_is_installed_when_its_program_is_found() {
    use hive_core::engine::installed;
    use std::ffi::OsStr;
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp
        .path()
        .join(format!("codex{}", std::env::consts::EXE_SUFFIX));
    let path = std::env::join_paths([tmp.path()]).unwrap();
    assert!(
        !installed(OsStr::new("codex"), Some(&path)),
        "not there yet"
    );
    std::fs::write(&file, b"").unwrap();
    assert!(installed(OsStr::new("codex"), Some(&path)));
    assert!(!installed(OsStr::new("codex"), None), "no PATH, no program");
    assert!(installed(file.as_os_str(), None), "a path to the file");
    assert!(!installed(tmp.path().join("gone").as_os_str(), Some(&path)));
    // A folder of that name is not a program.
    let other = tempfile::tempdir().unwrap();
    std::fs::create_dir(
        other
            .path()
            .join(format!("codex{}", std::env::consts::EXE_SUFFIX)),
    )
    .unwrap();
    let path = std::env::join_paths([other.path()]).unwrap();
    assert!(!installed(OsStr::new("codex"), Some(&path)));
}

/// Codex's limits are kept in Hive's settings for the next run's top bar, beside Claude's.
#[test]
fn codexs_usage_is_kept_for_the_next_run() {
    use hive_core::engine::{CodexUsage, CodexWindow};
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
    let open = || {
        hive_core::state::State::open_with(
            hive_core::claude_paths::ClaudeRoot::at(tmp.path().join("claude")),
            None,
            &tmp.path().join("Hive"),
        )
    };
    let usage = CodexUsage {
        primary: Some(CodexWindow {
            used: 0.02,
            minutes: Some(43_200),
            resets_at: Some(1_797_038_548),
        }),
        secondary: None,
        plan: Some("free".into()),
        seen_ms: 1_794_520_615_000,
    };
    open().set_codex_usage(usage.clone()).unwrap();
    assert_eq!(open().settings().codex_usage, Some(usage));
}

/// The messages a transcript read finds taken into a running turn: p23's second message, sent
/// while its turn ran a tool, by the id Hive sent it with; none of p43's, each of which had a
/// turn of its own (7b.30, the user's report of a wait that never ended).
#[test]
fn a_read_names_the_messages_a_running_turn_took() {
    fn joined_in(probe: &str) -> Vec<String> {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("claude").join("projects").join("E--rig");
        std::fs::create_dir_all(&folder).unwrap();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../fixtures/cli-2.1.322/transcripts/{probe}"));
        let mut id = String::new();
        for file in std::fs::read_dir(dir).unwrap() {
            let file = file.unwrap().path();
            if file.extension().is_some_and(|e| e == "jsonl") {
                id = file.file_stem().unwrap().to_string_lossy().into_owned();
                std::fs::copy(&file, folder.join(file.file_name().unwrap())).unwrap();
            }
        }
        let state = hive_core::state::State::open_with(
            hive_core::claude_paths::ClaudeRoot::at(tmp.path().join("claude")),
            None,
            &tmp.path().join("Hive"),
        );
        let window = hive_core::state::Window::new(state);
        let grown = window.follow(&id).unwrap();
        assert!(grown.opened.is_some(), "the first read opens it");
        grown.joined()
    }
    assert_eq!(
        joined_in("p23-queued"),
        vec!["41177dbd-a953-4cfd-8f0f-3bbc2092ec2a".to_owned()]
    );
    assert!(joined_in("p43-results-owed").is_empty());
}

/// A Claude session in `cwd`, in its project folder under `claude`.
fn claude_in(claude: &std::path::Path, cwd: &str, session: &str) {
    let folder = claude
        .join("projects")
        .join(cwd.replace([':', '\\', '/'], "-"));
    std::fs::create_dir_all(&folder).unwrap();
    let line = serde_json::json!({"type": "user", "uuid": format!("p-{session}"), "parentUuid": null,
        "isSidechain": false, "cwd": cwd, "timestamp": "2026-11-12T10:00:00.000Z",
        "message": {"role": "user", "content": "hi"}});
    std::fs::write(folder.join(format!("{session}.jsonl")), format!("{line}\n")).unwrap();
}

fn parent_of(state: &hive_core::state::State, key: &str) -> Option<String> {
    let overview = state.overview();
    let tile = overview.tiles.iter().find(|t| t.key == key);
    tile.unwrap_or_else(|| panic!("no tile {key}: {:?}", overview.tiles))
        .parent
        .clone()
}

/// `path` with the platform's own separator: the CLI records a session's cwd so, and a project is
/// keyed by it. On Windows, where Hive ships, it is the path as written; elsewhere (CI's
/// check:rust on Linux) its backslashes are slashes, so the keys compare as they would there.
fn native(path: &str) -> String {
    path.replace('\\', std::path::MAIN_SEPARATOR_STR)
}

/// The user's report (2026-11-12): an agent run in a folder inside its parent's became a
/// project of its own on the Hive view and the rail. Its folder's project now shows inside the
/// parent's, whether its first session is already there or comes later; a folder the layout
/// already puts inside a project stays there.
#[test]
fn an_agents_folder_inside_its_parents_shows_as_a_sub_project() {
    let tmp = tempfile::tempdir().unwrap();
    let claude = tmp.path().join("claude");
    claude_in(&claude, &native("E:\\rig"), "s-parent");
    claude_in(&claude, &native("E:\\other"), "s-other");
    let open = || {
        hive_core::state::State::open_with(
            hive_core::claude_paths::ClaudeRoot::at(tmp.path().join("claude")),
            None,
            &tmp.path().join("Hive"),
        )
    };
    let mut state = open();
    // The agent's folder has no session yet, and is named with forward slashes.
    assert!(
        state
            .agent_folder("E:/rig/sim", &native("E:\\rig"))
            .unwrap()
            .is_some()
    );
    claude_in(&claude, &native("E:\\rig\\sim"), "s-agent");
    let state = open();
    assert_eq!(
        parent_of(&state, &native("E:\\rig\\sim")).as_deref(),
        Some(native("E:\\rig").as_str()),
        "kept until it came"
    );
    // A folder already a project of its own, as the user's was, keeps its place (review
    // finding 4, option A: the user sets it in the project dialog), and so does one already
    // inside another project.
    claude_in(&claude, &native("E:\\rig\\flight"), "s-flight");
    let mut fresh = open();
    assert_eq!(
        fresh
            .agent_folder(&native("E:\\rig\\flight"), &native("E:\\rig"))
            .unwrap(),
        None
    );
    assert_eq!(parent_of(&fresh, &native("E:\\rig\\flight")), None);
    fresh
        .set_parent(
            &native("E:\\rig\\flight"),
            Some(native("E:\\other").as_str()),
        )
        .unwrap();
    assert_eq!(
        fresh
            .agent_folder(&native("E:\\rig\\flight"), &native("E:\\rig"))
            .unwrap(),
        None
    );
    assert_eq!(
        parent_of(&fresh, &native("E:\\rig\\flight")).as_deref(),
        Some(native("E:\\other").as_str())
    );
    // An agent of a sub-project's session goes inside the sub-project's parent: one level.
    let mut again = open();
    again
        .agent_folder(&native("E:\\rig\\sim\\deeper"), &native("E:\\rig\\sim"))
        .unwrap();
    claude_in(&claude, &native("E:\\rig\\sim\\deeper"), "s-deeper");
    let again = open();
    assert_eq!(
        parent_of(&again, &native("E:\\rig\\sim\\deeper")).as_deref(),
        Some(native("E:\\rig").as_str())
    );
    // The parent's own folder is never put inside itself.
    assert_eq!(
        fresh
            .agent_folder(&native("E:\\rig"), &native("E:\\rig"))
            .unwrap(),
        None
    );
}
