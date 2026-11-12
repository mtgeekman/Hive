//! Phase 7b.28: Codex sessions in Hive (plan-local-models-and-codex, row 7b.28).

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::codex_paths::CodexRoot;
use hive_core::index::Engine;
use hive_core::state::{State, Window};
use serde_json::json;

const FOLDER: &str = "E--rig";
const THREAD: &str = "01a1d04b-f7dd-7913-81b3-7030f6da6ff3";

fn root() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("claude").join("projects").join(FOLDER)).unwrap();
    fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    tmp
}

fn open(tmp: &tempfile::TempDir) -> State {
    State::open_with(
        ClaudeRoot::at(tmp.path().join("claude")),
        Some(CodexRoot::at(tmp.path().join("codex"))),
        &tmp.path().join("Hive"),
    )
}

/// A Claude transcript in the project folder whose last cost line puts `usd` on Opus.
fn claude_session(tmp: &tempfile::TempDir, session: &str, usd: f64) {
    let lines = [
        json!({"type": "user", "uuid": format!("p-{session}"), "parentUuid": null, "isSidechain": false,
               "cwd": "E:\\rig", "timestamp": "2026-11-12T10:00:00.000Z",
               "message": {"role": "user", "content": format!("hi from {session}")}}),
        json!({"type": "cost-state", "sessionId": session, "totalCostUSD": usd,
               "modelUsage": {"claude-opus-5-5": {"inputTokens": 10, "outputTokens": 5, "costUSD": usd}}}),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    fs::write(
        tmp.path()
            .join("claude")
            .join("projects")
            .join(FOLDER)
            .join(format!("{session}.jsonl")),
        text,
    )
    .unwrap();
}

/// A Codex rollout in the same folder. `extra` lines follow its first prompt.
fn codex_session(tmp: &tempfile::TempDir, extra: &[serde_json::Value]) {
    let day = tmp
        .path()
        .join("codex")
        .join("sessions")
        .join("2026")
        .join("11")
        .join("12");
    fs::create_dir_all(&day).unwrap();
    let mut lines = vec![
        json!({"timestamp": "2026-11-12T08:06:42.000Z", "type": "session_meta",
               "payload": {"id": THREAD, "cwd": "E:\\rig", "cli_version": "0.167.2", "originator": "hive"}}),
        json!({"timestamp": "2026-11-12T08:06:43.000Z", "type": "event_msg",
               "payload": {"type": "item_completed", "thread_id": THREAD, "turn_id": "t1",
                           "item": {"type": "UserMessage", "id": "u1", "content": [{"type": "text", "text": "a codex prompt"}]}}}),
    ];
    lines.extend(extra.iter().cloned());
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    fs::write(
        day.join(format!("rollout-2026-11-12T08-06-42-{THREAD}.jsonl")),
        text,
    )
    .unwrap();
}

/// A Codex session shows in the Hive view under the project of its folder, beside the Claude
/// sessions there, marked as Codex's.
#[test]
fn a_codex_session_shows_under_its_folders_project() {
    let tmp = root();
    claude_session(&tmp, "c1", 1.0);
    codex_session(&tmp, &[]);
    let state = open(&tmp);
    let overview = state.overview();
    let tile = overview
        .tiles
        .iter()
        .find(|t| t.path.as_deref() == Some("E:\\rig"))
        .expect("the project's tile");
    let engines: Vec<(&str, Option<Engine>)> = tile
        .sessions
        .iter()
        .map(|s| (s.id.as_str(), s.engine))
        .collect();
    assert!(engines.contains(&("c1", None)), "{engines:?}");
    assert!(
        engines.contains(&(THREAD, Some(Engine::Codex))),
        "{engines:?}"
    );
    let codex = tile.sessions.iter().find(|s| s.id == THREAD).unwrap();
    assert_eq!(codex.title.as_deref(), Some("a codex prompt"));
}

/// Decision 7 of 7b.28: Codex sessions stay out of spend until how they are priced is decided.
/// The rollout here carries a Claude cost line, which a real one never does, so a Codex session
/// read for spend would count it.
#[test]
fn a_codex_session_is_left_out_of_spend() {
    let tmp = root();
    claude_session(&tmp, "c1", 1.0);
    codex_session(
        &tmp,
        &[
            json!({"type": "cost-state", "sessionId": THREAD, "totalCostUSD": 5.0,
                 "modelUsage": {"claude-opus-5-5": {"inputTokens": 10, "outputTokens": 5, "costUSD": 5.0}}}),
        ],
    );
    let window = Window::new(open(&tmp));
    let key = window.with(|s| s.project_key_at("E:\\rig"));
    let project = window.project_spend(&key);
    assert_eq!(project.spend.micros, 1_000_000, "{project:?}");
    let period = window.spend_since(0);
    let micros: u64 = period.points.iter().map(|p| p.micros).sum();
    assert_eq!(micros, 1_000_000, "{period:?}");
}

/// Codex's data directory holds its login (`auth.json`): once the state lists Codex's threads, no
/// session's preview tools open a file there, as for the Claude data directory.
#[test]
fn codexs_data_directory_is_closed_to_the_preview() {
    let tmp = root();
    let codex = tmp.path().join("codex");
    fs::create_dir_all(&codex).unwrap();
    fs::write(codex.join("auth.json"), "{}").unwrap();
    fs::write(tmp.path().join("page.html"), "x").unwrap();
    let address = |p: &std::path::Path| url::Url::from_file_path(p).unwrap().to_string();
    let _state = open(&tmp);
    assert!(hive_core::preview_tools::is_closed(&address(
        &codex.join("auth.json")
    )));
    assert!(!hive_core::preview_tools::is_closed(&address(
        &tmp.path().join("page.html")
    )));
}

/// A Codex session opens in the chat from its rollout: no process starts (pillar 2), and its
/// rows are the rollout's items.
#[test]
fn a_codex_session_opens_from_its_rollout() {
    let tmp = root();
    codex_session(
        &tmp,
        &[
            json!({"timestamp": "2026-11-12T08:06:44.000Z", "type": "event_msg",
                 "payload": {"type": "item_completed", "thread_id": THREAD, "turn_id": "t1",
                             "item": {"type": "AgentMessage", "id": "m1", "content": [{"type": "Text", "text": "a codex reply"}], "phase": "final_answer"}}}),
        ],
    );
    let window = Window::new(open(&tmp));
    let (page, shared) = window.open_session(THREAD).unwrap();
    let ids: Vec<&str> = page.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["codex:u1", "codex:m1"]);
    assert_eq!(
        shared.lock().model().facts().last_reply.as_deref(),
        Some("a codex reply")
    );
    assert_eq!(
        window.with(|s| s.counters()).started,
        0,
        "no process started"
    );
}

/// A new Codex thread has no rollout until its first turn: following it opens nothing, and once
/// its file appears the next follow lists and opens it (the UI's tab stops being a draft then).
#[test]
fn a_new_threads_rollout_is_found_once_it_appears() {
    let tmp = root();
    let window = Window::new(open(&tmp));
    let before = window.follow(THREAD).unwrap();
    assert!(before.opened.is_none());
    codex_session(&tmp, &[]);
    let after = window.follow(THREAD).unwrap();
    let opened = after.opened.expect("listed and opened");
    assert_eq!(opened.items.len(), 1);
    assert!(after.overview.is_some(), "the Hive view hears of it");
}

/// A Codex subagent opens from its parent's call, read from the child's own rollout (c07).
#[test]
fn a_codex_subagent_opens_from_its_call() {
    let tmp = root();
    let day = tmp
        .path()
        .join("codex")
        .join("sessions")
        .join("2026")
        .join("11")
        .join("12");
    fs::create_dir_all(&day).unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.167.2/rollout/c07-subagent");
    for file in fs::read_dir(dir).unwrap() {
        let file = file.unwrap().path();
        fs::copy(&file, day.join(file.file_name().unwrap())).unwrap();
    }
    let window = Window::new(open(&tmp));
    let page = window
        .open_agent(
            "01a1d04e-66af-70a0-a52e-fb19f76ed5d1",
            "exec-8b427275-f06b-489c-93f8-e8222e9f4b69",
        )
        .unwrap();
    assert_eq!(page.session, "agent:01a1d04e-80c0-7cb0-b930-2a48181f8ec9");
    assert!(
        page.items.iter().any(|i| matches!(&i.body,
            hive_core::render::ItemBody::Reply(r) if matches!(&r.blocks[0], hive_core::render::ReplyBlock::Text { text } if text == "ok"))),
        "{:?}",
        page.items
    );
    let refused = window
        .open_agent("01a1d04e-66af-70a0-a52e-fb19f76ed5d1", "exec-nope")
        .unwrap_err();
    // Review finding 10: one sentence, no run of spaces from a lost line continuation.
    assert!(
        refused.contains("Codex may not have written it yet"),
        "{refused}"
    );
}

/// Item 266 (the user's request, 2026-11-12): the handoff's prompt is kept in Settings, as the
/// Optimize prompt is: a blank one goes back to the default, a long one is refused, and it is
/// saved for the next start.
#[test]
fn the_handoff_prompt_is_kept_and_blank_is_the_default() {
    let tmp = root();
    let mut state = open(&tmp);
    assert_eq!(state.settings().handoff_prompt, None);
    let saved = state
        .set_handoff_prompt(Some("Write a short handoff.".into()))
        .unwrap();
    assert_eq!(
        saved.handoff_prompt.as_deref(),
        Some("Write a short handoff.")
    );
    let again = open(&tmp);
    assert_eq!(
        again.settings().handoff_prompt.as_deref(),
        Some("Write a short handoff."),
        "saved"
    );
    assert_eq!(
        again.settings().version,
        hive_core::settings::SETTINGS_VERSION
    );
    let blank = state.set_handoff_prompt(Some("  \n".into())).unwrap();
    assert_eq!(blank.handoff_prompt, None);
    let long = "x".repeat(hive_core::settings::HANDOFF_PROMPT_MAX + 1);
    assert!(state.set_handoff_prompt(Some(long)).is_err());
    assert_eq!(
        state.settings().handoff_prompt,
        None,
        "a refused one changes nothing"
    );
}

/// 7b.28 review finding 6's twin: Codex lists no live threads and Claude's listing never names
/// one, so a Codex session is not live elsewhere and its state is never unknown for want of a
/// listing (the engine checks nothing before resuming one either).
#[test]
fn a_codex_session_is_never_live_elsewhere_or_unknown() {
    let tmp = root();
    codex_session(&tmp, &[]);
    let state = open(&tmp);
    assert_eq!(
        state.whereabouts(THREAD, &Default::default()),
        hive_core::live::Whereabouts::NotLive
    );
    let overview = state.overview();
    let live = overview
        .tiles
        .iter()
        .flat_map(|t| &t.sessions)
        .find(|s| s.id == THREAD)
        .map(|s| s.live);
    assert_eq!(live, Some(hive_core::overview::SessionLive::NotLive));
}
