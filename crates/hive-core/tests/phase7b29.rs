//! Phase 7b.29: an asleep Codex session's facts name the model and preset its newest turn ran
//! on, read from its rollout, so the composer shows them and a resume starts on them.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::codex_paths::CodexRoot;
use hive_core::state::{State, Window};
use serde_json::{Value, json};

const THREAD: &str = "01a1d147-56e3-7ec3-b3f8-e44dfdbbebcc";

fn turn_context(turn: &str, model: &str, approval: &str, sandbox: &str) -> Value {
    json!({"timestamp": "2026-11-12T12:41:16.000Z", "type": "turn_context",
           "payload": {"turn_id": turn, "cwd": "E:\\rig", "approval_policy": approval,
                       "sandbox_policy": {"type": sandbox}, "model": model, "effort": "low"}})
}

fn facts_of(contexts: &[Value]) -> hive_core::render::SessionFacts {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
    fs::create_dir_all(tmp.path().join("Hive")).unwrap();
    let day = tmp
        .path()
        .join("codex")
        .join("sessions")
        .join("2026")
        .join("11")
        .join("12");
    fs::create_dir_all(&day).unwrap();
    let mut lines = vec![
        json!({"timestamp": "2026-11-12T12:41:15.000Z", "type": "session_meta",
               "payload": {"id": THREAD, "cwd": "E:\\rig", "cli_version": "0.167.2", "originator": "hive"}}),
        json!({"timestamp": "2026-11-12T12:41:15.500Z", "type": "event_msg",
               "payload": {"type": "item_completed", "thread_id": THREAD, "turn_id": "t1",
                           "item": {"type": "UserMessage", "id": "u1", "content": [{"type": "text", "text": "a codex prompt"}]}}}),
    ];
    lines.extend(contexts.iter().cloned());
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    fs::write(
        day.join(format!("rollout-2026-11-12T12-41-15-{THREAD}.jsonl")),
        text,
    )
    .unwrap();
    let state = State::open_with(
        ClaudeRoot::at(tmp.path().join("claude")),
        Some(CodexRoot::at(tmp.path().join("codex"))),
        &tmp.path().join("Hive"),
    );
    let window = Window::new(state);
    let (_, shared) = window.open_session(THREAD).unwrap();
    shared.lock().model().facts().clone()
}

/// The newest turn's preset is the session's mode; an older turn's never replaces it.
#[test]
fn the_newest_turns_model_and_preset_are_the_sessions() {
    let facts = facts_of(&[
        turn_context("t1", "gpt-5.6-luna", "on-request", "read-only"),
        turn_context("t2", "gpt-5.6-terra", "never", "danger-full-access"),
    ]);
    assert_eq!(facts.model.as_deref(), Some("gpt-5.6-terra"));
    assert_eq!(facts.mode.as_deref(), Some("full-access"));
}

/// A turn on a setup that is none of the three presets (Codex's own untrusted approval) names
/// no mode, so a resume starts on the default preset rather than on a guess.
#[test]
fn a_turn_on_no_preset_names_no_mode() {
    let facts = facts_of(&[turn_context("t1", "gpt-5.6-luna", "untrusted", "read-only")]);
    assert_eq!(facts.model.as_deref(), Some("gpt-5.6-luna"));
    assert_eq!(facts.mode, None);
}
