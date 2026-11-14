//! Phase 7b.3 in core: Hive's settings through the window state (decided 2026-10-24: what the UI
//! asks Hive to remember across restarts lives in `settings.json` beside the layout), and a
//! skill's sheet (a forked skill's transcript, an in-session skill's turn), and the images in a
//! tool's result, and the plan's usage limits kept for the next run.

use std::fs;

use hive_core::claude_paths::ClaudeRoot;
use hive_core::engine::{PlanUsage, UsageWindow};
use hive_core::render::ItemBody;
use hive_core::state::{SkillView, State, Window};
use hive_core::transcript::open::{OpenTranscript, Payload};
use serde_json::json;

#[test]
fn the_timeline_zoom_is_remembered_across_a_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let root = ClaudeRoot::at(tmp.path().join("claude"));
    fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
    let dir = tmp.path().join("Hive");
    let mut state = State::open(root.clone(), &dir);
    assert_eq!(state.settings().timeline_zoom, None);
    assert_eq!(state.set_timeline_zoom(50).unwrap().timeline_zoom, Some(50));
    assert!(dir.join("settings.json").is_file());
    let again = State::open(root, &dir);
    assert_eq!(again.settings().timeline_zoom, Some(50));
}

#[test]
fn a_zoom_the_timeline_cannot_draw_is_refused_and_not_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let root = ClaudeRoot::at(tmp.path().join("claude"));
    fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
    let mut state = State::open(root, &tmp.path().join("Hive"));
    assert!(state.set_timeline_zoom(0).is_err());
    assert!(state.set_timeline_zoom(1001).is_err());
    assert_eq!(state.settings().timeline_zoom, None);
    assert_eq!(
        state.set_timeline_zoom(1000).unwrap().timeline_zoom,
        Some(1000)
    );
}

/// A session with a skill run in the session and one run in a fork, the fork's transcript beside
/// it under the id the call's result names (its meta file names no call, as the CLI writes it).
fn skills(dir: &std::path::Path, fork: &str) -> (Window, String) {
    let line = |v: serde_json::Value| serde_json::to_string(&v).unwrap();
    let base = |kind: &str, uuid: &str, parent: Option<&str>| {
        json!({"type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
               "timestamp": "2026-10-24T10:00:00.000Z", "cwd": "E:/p", "sessionId": "s1"})
    };
    let with = |mut v: serde_json::Value, more: serde_json::Value| {
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let skill = |id: &str, name: &str| json!({"type": "tool_use", "id": id, "name": "Skill", "input": {"skill": name}});
    let result = |uuid: &str, parent: &str, id: &str, text: &str| {
        with(
            base("user", uuid, Some(parent)),
            json!({"message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": text}]},
                   "sourceToolAssistantUUID": parent}),
        )
    };
    let session = [
        with(
            base("user", "p1", None),
            json!({"message": {"role": "user", "content": "go"}}),
        ),
        with(
            base("assistant", "a1", Some("p1")),
            json!({"message": {"id": "m1", "role": "assistant", "content": [skill("s1", "review")]}}),
        ),
        with(
            result("r1", "a1", "s1", "Nothing found."),
            json!({"toolUseResult": {"success": true, "commandName": "review", "status": "forked",
                                     "agentId": fork, "result": "Nothing found."}}),
        ),
        with(
            base("assistant", "a2", Some("r1")),
            json!({"message": {"id": "m2", "role": "assistant", "content": [skill("s2", "doc-reconcile")]}}),
        ),
        result("r2", "a2", "s2", "Launching skill: doc-reconcile"),
        with(
            base("user", "i2", Some("r2")),
            json!({"isMeta": true, "sourceToolUseID": "s2",
                   "message": {"role": "user", "content": [{"type": "text", "text": "Read every page."}]}}),
        ),
    ];
    let project = dir.join("claude/projects/E--p");
    let agents = project.join("s1/subagents");
    fs::create_dir_all(&agents).unwrap();
    let text: Vec<String> = session.into_iter().map(line).collect();
    fs::write(project.join("s1.jsonl"), text.join("\n") + "\n").unwrap();
    let forked = [
        with(
            base("user", "f1", None),
            json!({"message": {"role": "user", "content": "Review the change."}}),
        ),
        with(
            base("assistant", "f2", Some("f1")),
            json!({"message": {"id": "fm1", "role": "assistant", "content": [{"type": "text", "text": "Nothing found."}]}}),
        ),
    ];
    let text: Vec<String> = forked.into_iter().map(line).collect();
    fs::write(agents.join("agent-ag9.jsonl"), text.join("\n") + "\n").unwrap();
    fs::write(
        agents.join("agent-ag9.meta.json"),
        r#"{"agentType":"general-purpose"}"#,
    )
    .unwrap();
    let window = Window::new(State::open(
        ClaudeRoot::at(dir.join("claude")),
        &dir.join("Hive"),
    ));
    window.open_session("s1").unwrap();
    (window, "s1".into())
}

#[test]
fn a_forked_skill_opens_its_forks_transcript_and_an_in_session_one_its_turn() {
    let dir = tempfile::tempdir().unwrap();
    let (window, session) = skills(dir.path(), "ag9");
    let Ok(SkillView::Forked { page }) = window.open_skill(&session, "s1", None) else {
        panic!("{:?}", window.open_skill(&session, "s1", None))
    };
    assert_eq!(page.session, "agent:ag9");
    assert!(page.complete);
    let prompts: Vec<&str> = page
        .items
        .iter()
        .filter_map(|i| match &i.body {
            ItemBody::Prompt(p) => Some(p.text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(prompts, ["Review the change."]);
    let Ok(SkillView::Turn(turn)) = window.open_skill(&session, "s2", None) else {
        panic!("an in-session skill shows its turn")
    };
    assert_eq!(turn.items.len(), 1);
    assert_eq!(turn.instructions.unwrap().text, "Read every page.");
    assert!(window.open_skill(&session, "s404", None).is_err());
}

#[test]
fn a_fork_named_with_a_path_is_never_looked_for_and_a_missing_one_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let (window, session) = skills(dir.path(), "../../ag9");
    let refused = window.open_skill(&session, "s1", None).unwrap_err();
    assert!(refused.contains("not a subagent id"), "{refused}");
    let dir = tempfile::tempdir().unwrap();
    let (window, session) = skills(dir.path(), "ag404");
    let missing = window.open_skill(&session, "s1", None).unwrap_err();
    assert!(missing.contains("no transcript"), "{missing}");
}

/// A screenshot tool's result: text and two images, each addressed on its own (the tool_result
/// block, then the image's place in it) and read back whole only when asked for.
#[test]
fn a_tool_results_images_are_addressed_one_by_one_and_read_whole_on_demand() {
    let tmp = tempfile::tempdir().unwrap();
    let lines = [
        json!({"type": "user", "uuid": "p1", "parentUuid": null, "timestamp": "2026-10-24T10:00:00.000Z",
               "message": {"role": "user", "content": "take a screenshot"}}),
        json!({"type": "assistant", "uuid": "a1", "parentUuid": "p1", "timestamp": "2026-10-24T10:00:01.000Z",
               "message": {"id": "m1", "role": "assistant", "content": [
                   {"type": "tool_use", "id": "t1", "name": "mcp__browser__screenshot", "input": {}}]}}),
        json!({"type": "user", "uuid": "r1", "parentUuid": "a1", "timestamp": "2026-10-24T10:00:02.000Z",
               "sourceToolAssistantUUID": "a1",
               "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": [
                   {"type": "text", "text": "Took a screenshot."},
                   {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBORw0KGgo="}},
                   {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": "/9j/4AAQ"}}]}]}}),
    ];
    let text: String = lines
        .iter()
        .map(|l| serde_json::to_string(l).unwrap() + "\n")
        .collect();
    let path = tmp.path().join("s1.jsonl");
    fs::write(&path, text).unwrap();
    let open = OpenTranscript::open(&path).unwrap();
    let call = open.model().call("t1").unwrap();
    let result = call.result.unwrap();
    assert_eq!(result.text.text, "Took a screenshot.");
    let found: Vec<(Option<&str>, u32, Option<u32>)> = result
        .images
        .iter()
        .map(|i| (i.media_type.as_deref(), i.source.block, i.source.part))
        .collect();
    assert_eq!(
        found,
        [
            (Some("image/png"), 0, Some(1)),
            (Some("image/jpeg"), 0, Some(2))
        ]
    );
    assert_eq!(
        open.payload(result.images[1].source).unwrap(),
        Payload::Data {
            media_type: Some("image/jpeg".into()),
            base64: "/9j/4AAQ".into()
        }
    );
    // The result's text is still read as its text; a part that is no image is refused.
    assert_eq!(
        open.payload(result.text.source).unwrap(),
        Payload::Text {
            text: "Took a screenshot.".into()
        }
    );
    let mut text_part = result.images[0].source;
    text_part.part = Some(0);
    assert!(open.payload(text_part).is_err());
    text_part.part = Some(9);
    assert!(open.payload(text_part).is_err());
}

#[test]
fn the_plans_usage_last_reported_is_kept_for_the_next_run() {
    let tmp = tempfile::tempdir().unwrap();
    let root = ClaudeRoot::at(tmp.path().join("claude"));
    fs::create_dir_all(tmp.path().join("claude").join("projects")).unwrap();
    let dir = tmp.path().join("Hive");
    let mut state = State::open(root.clone(), &dir);
    assert_eq!(state.settings().plan_usage, None);
    let usage = |used: f64, seen_ms: u64| PlanUsage {
        five_hour: Some(UsageWindow {
            used,
            resets_at: Some(1792635000),
        }),
        seven_day: None,
        fable: None,
        fable_seen_ms: None,
        seen_ms,
    };
    state.set_plan_usage(usage(0.03, 1)).1.unwrap();
    state.set_plan_usage(usage(0.05, 2)).1.unwrap();
    // The zoom set before is kept beside it.
    state.set_timeline_zoom(25).unwrap();
    let again = State::open(root, &dir);
    assert_eq!(again.settings().plan_usage, Some(usage(0.05, 2)));
    assert_eq!(again.settings().timeline_zoom, Some(25));
}

/// Phase 7b.23, item 238: a skill's job says it forked, or ran in the session, as its result says.
#[test]
fn a_skill_job_says_whether_it_forked() {
    let dir = tempfile::tempdir().unwrap();
    let (window, session) = skills(dir.path(), "ag9");
    let jobs = window.facts(&session).unwrap().jobs;
    let forked = |id: &str| jobs.iter().find(|j| j.id == id).map(|j| j.forked);
    assert_eq!(forked("s1"), Some(Some(true)));
    assert_eq!(forked("s2"), Some(Some(false)));
}
