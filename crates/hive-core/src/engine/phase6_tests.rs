//! Phase 6: a background subagent's permission card outlives its parent's turn (deferred review
//! R4, reproduced by probe p27 on CLI 2.1.305).

use std::time::Instant;

use hive_protocol::parse;
use serde_json::json;

use super::Choice;
use super::session::LiveSession;

pub(super) fn agent_started(task: &str, background: bool) -> hive_protocol::Event {
    parse(
        &json!({"type": "system", "subtype": "task_started", "task_id": task,
                "tool_use_id": format!("toolu_{task}"), "task_type": "local_agent",
                "is_backgrounded": background, "description": task})
        .to_string(),
    )
}

fn task_ended(task: &str, status: &str) -> hive_protocol::Event {
    parse(
        &json!({"type": "system", "subtype": "task_notification", "task_id": task,
                "tool_use_id": format!("toolu_{task}"), "status": status})
        .to_string(),
    )
}

/// A `can_use_tool` request as p27 recorded it: a subagent's carries its `agent_id`, the
/// session's own carries none.
fn asks(request: &str, agent: Option<&str>) -> hive_protocol::Event {
    let mut ask = json!({"subtype": "can_use_tool", "tool_name": "Bash",
                         "input": {"command": "touch hive-probe-bg-agent.txt"},
                         "tool_use_id": format!("toolu_{request}")});
    if let Some(agent) = agent {
        ask["agent_id"] = json!(agent);
    }
    parse(&json!({"type": "control_request", "request_id": request, "request": ask}).to_string())
}

pub(super) fn turn_starts() -> hive_protocol::Event {
    parse(r#"{"type":"system","subtype":"init","session_id":"s"}"#)
}

pub(super) fn turn_ends() -> hive_protocol::Event {
    parse(r#"{"type":"result","subtype":"success"}"#)
}

fn cards(s: &LiveSession) -> Vec<&str> {
    s.state
        .cards
        .iter()
        .map(|c| c.request_id.as_str())
        .collect()
}

/// R4: p27's order. The parent launches a background agent and its turn ends; the agent asks
/// after that, between turns. A turn that ends while the agent still waits (the user's next
/// message, or an unprompted turn from another job ending) must leave its card, and the answer
/// must still reach the CLI.
#[test]
fn r4_a_background_agents_card_outlives_the_next_turns_end() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(turn_starts(), now);
    s.on_event(agent_started("bg", true), now);
    s.on_event(turn_ends(), now);
    s.on_event(asks("r-bg", Some("bg")), now);
    assert_eq!(cards(&s), ["r-bg"]);
    // The user's next message runs a turn to its end while the agent waits.
    s.on_event(turn_starts(), now);
    s.on_event(turn_ends(), now);
    assert_eq!(cards(&s), ["r-bg"], "the background agent still waits");
    assert!(s.state.needs_you());
    let sent = s.answer("r-bg", Choice::Allow, now);
    assert!(
        sent.is_ok_and(|effects| effects.len() == 1),
        "the answer goes to the CLI"
    );
    assert!(cards(&s).is_empty());
}

/// R4: the session's own card, and a card from an agent run in the foreground, go when their
/// turn ends, as before: the CLI no longer waits on them.
#[test]
fn r4_cards_of_the_turn_itself_still_go_when_it_ends() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(turn_starts(), now);
    s.on_event(agent_started("fg", false), now);
    s.on_event(asks("r-main", None), now);
    s.on_event(asks("r-fg", Some("fg")), now);
    assert_eq!(cards(&s), ["r-main", "r-fg"]);
    s.on_event(turn_ends(), now);
    assert!(cards(&s).is_empty(), "{:?}", cards(&s));
    assert!(s.answer("r-main", Choice::Allow, now).is_err());
}

/// R4: once the background agent's task ends, the CLI waits on none of its requests, so its
/// card goes then, turn or no turn.
#[test]
fn r4_a_background_agents_card_goes_when_its_task_ends() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    s.on_event(agent_started("bg", true), now);
    s.on_event(asks("r-bg", Some("bg")), now);
    s.on_event(task_ended("bg", "stopped"), now);
    assert!(cards(&s).is_empty(), "{:?}", cards(&s));
    assert!(s.answer("r-bg", Choice::Allow, now).is_err());
}

/// 2.1.305 marks the tasks a subagent starts itself (`owned_by_subagent`, `parent_task_id`;
/// p27). They are the subagent's side jobs, not the session's: the session's ring and the
/// history (which holds only the session's own calls) leave them out.
#[test]
fn a_subagents_own_tasks_are_not_the_sessions_side_jobs() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    let task = |id: &str, kind: &str, owned: bool| {
        let mut task = json!({"type": "system", "subtype": "task_started", "task_id": id,
                              "tool_use_id": format!("toolu_{id}"), "task_type": kind,
                              "is_backgrounded": true, "description": id});
        if owned {
            task["owned_by_subagent"] = json!(true);
            task["parent_task_id"] = json!("bg");
        }
        parse(&task.to_string())
    };
    s.on_event(task("bg", "local_agent", false), now);
    s.on_event(task("watch", "local_bash", true), now);
    s.on_event(task("nested", "local_agent", true), now);
    s.on_event(task("tests", "local_bash", false), now);
    let jobs: Vec<&str> = s.state.jobs.iter().map(|j| j.task_id.as_str()).collect();
    assert_eq!(jobs, ["bg", "tests"]);
}

/// The warm pool never stops a process whose side job still runs: stopping it kills the job
/// (decided by the user 2026-10-21, Phase 6). The session's slot says so while a job runs, and
/// not once every job has ended.
#[test]
fn a_running_side_job_keeps_the_process() {
    let now = Instant::now();
    let mut s = LiveSession::new("s", now);
    assert!(!s.slot().jobs);
    s.on_event(agent_started("bg", true), now);
    s.on_event(turn_ends(), now);
    let slot = s.slot();
    assert!(slot.jobs && !slot.working && !slot.blocked, "{slot:?}");
    s.on_event(task_ended("bg", "completed"), now);
    assert!(!s.slot().jobs);
}
