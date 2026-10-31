//! Phase 7b.12 in core: a skill's instructions found through an index (item 97), and a `blob:`
//! page on a closed site (item 93).

use std::fs;

use hive_core::preview_tabs::{may_replace, may_wake};
use hive_core::preview_tools::Hosts;
use hive_core::render::Skill;
use hive_core::transcript::open::OpenTranscript;
use serde_json::{Value, json};

fn base(kind: &str, uuid: &str, parent: Option<&str>) -> Value {
    json!({"type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
           "timestamp": "2026-10-31T10:00:00.000Z", "cwd": "E:/p", "sessionId": "s1"})
}

fn with(mut line: Value, more: Value) -> Value {
    for (key, value) in more.as_object().unwrap() {
        line[key] = value.clone();
    }
    line
}

fn prompt(uuid: &str, parent: Option<&str>, text: &str) -> Value {
    with(
        base("user", uuid, parent),
        json!({"message": {"role": "user", "content": text}}),
    )
}

/// A reply calling skill `id`, and its result.
fn skill_call(id: &str, reply: &str, result: &str, parent: &str) -> [Value; 2] {
    [
        with(
            base("assistant", reply, Some(parent)),
            json!({"message": {"id": format!("m-{reply}"), "role": "assistant", "content": [
                {"type": "tool_use", "id": id, "name": "Skill", "input": {"skill": "review"}}]}}),
        ),
        with(
            base("user", result, Some(reply)),
            json!({"message": {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": id, "content": "Launching skill: review"}]},
                "sourceToolAssistantUUID": reply}),
        ),
    ]
}

/// The hidden line holding the instructions Skill call `id` loaded.
fn instructions(uuid: &str, parent: &str, id: &str, text: &str) -> Value {
    with(
        base("user", uuid, Some(parent)),
        json!({"isMeta": true, "sourceToolUseID": id,
               "message": {"role": "user", "content": [{"type": "text", "text": text}]}}),
    )
}

fn write(lines: &[Value]) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s1.jsonl");
    let text: Vec<String> = lines
        .iter()
        .map(|l| serde_json::to_string(l).unwrap())
        .collect();
    fs::write(&path, text.join("\n") + "\n").unwrap();
    (dir, path)
}

fn read_all(open: &mut OpenTranscript) {
    while !open.history_done() {
        open.read_history().unwrap();
    }
}

fn said(open: &OpenTranscript, id: &str) -> Option<String> {
    match open.model().skill(id, None) {
        Some(Skill::Turn(turn)) => turn.instructions.map(|i| i.text),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_skills_instructions_are_found_in_a_long_session_and_each_keeps_its_own() {
    let mut lines = vec![prompt("p1", None, "go")];
    lines.extend(skill_call("s1", "a1", "r1", "p1"));
    lines.push(instructions("i1", "r1", "s1", "Read every page."));
    lines.extend(skill_call("s2", "a2", "r2", "i1"));
    let mut parent = "r2".to_owned();
    for n in 0..5000 {
        let uuid = format!("f{n}");
        lines.push(prompt(&uuid, Some(&parent), "more"));
        parent = uuid;
    }
    lines.push(instructions("i2", &parent, "s2", "Check the tests."));
    let (_dir, path) = write(&lines);
    let mut open = OpenTranscript::open(&path).unwrap();
    read_all(&mut open);
    assert_eq!(said(&open, "s1").as_deref(), Some("Read every page."));
    assert_eq!(said(&open, "s2").as_deref(), Some("Check the tests."));
}

#[test]
fn a_skill_with_no_instructions_read_says_so_until_they_come() {
    let mut lines = vec![prompt("p1", None, "go")];
    lines.extend(skill_call("s1", "a1", "r1", "p1"));
    let (_dir, path) = write(&lines);
    let mut open = OpenTranscript::open(&path).unwrap();
    assert_eq!(said(&open, "s1"), None);
    let more = serde_json::to_string(&instructions("i1", "r1", "s1", "Now here.")).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text + &more + "\n").unwrap();
    open.read_growth().unwrap();
    assert_eq!(said(&open, "s1").as_deref(), Some("Now here."));
}

/// Filler enough that a small tail holds only what comes after it.
fn filler(lines: &mut Vec<Value>, parent: &str) -> String {
    let mut parent = parent.to_owned();
    for n in 0..200 {
        let uuid = format!("f{n}");
        lines.push(prompt(
            &uuid,
            Some(&parent),
            "more of the same, to push the tail along",
        ));
        parent = uuid;
    }
    parent
}

#[test]
fn the_earliest_copy_read_is_the_one_kept_whichever_was_read_first() {
    let mut lines = vec![prompt("p1", None, "go")];
    lines.extend(skill_call("s1", "a1", "r1", "p1"));
    lines.push(instructions("early", "r1", "s1", "The first load."));
    let parent = filler(&mut lines, "early");
    lines.push(instructions("late", &parent, "s1", "A later load."));
    let (_dir, path) = write(&lines);
    let mut open = OpenTranscript::open_with(&path, 256, 1, 256).unwrap();
    assert!(!open.history_done(), "the tail holds only the later copy");
    read_all(&mut open);
    assert_eq!(said(&open, "s1").as_deref(), Some("The first load."));
}

#[test]
fn a_later_copy_of_the_same_line_gives_way_to_the_earlier() {
    let mut lines = vec![prompt("p1", None, "go")];
    lines.extend(skill_call("s1", "a1", "r1", "p1"));
    lines.push(instructions("same", "r1", "s1", "The earlier copy."));
    let parent = filler(&mut lines, "same");
    lines.push(instructions("same", &parent, "s1", "The later copy."));
    let (_dir, path) = write(&lines);
    let mut open = OpenTranscript::open_with(&path, 256, 1, 256).unwrap();
    assert!(!open.history_done());
    read_all(&mut open);
    assert_eq!(said(&open, "s1").as_deref(), Some("The earlier copy."));
}

/// A copy retired for an earlier line that holds no instructions leaves the next that does.
#[test]
fn a_retired_copy_leaves_the_earliest_still_read() {
    let mut lines = vec![prompt("p1", None, "go")];
    lines.extend(skill_call("s1", "a1", "r1", "p1"));
    lines.push(prompt("same", Some("r1"), "not instructions at all"));
    let parent = filler(&mut lines, "same");
    lines.push(instructions("same", &parent, "s1", "Retired."));
    lines.push(instructions("other", "same", "s1", "The one left."));
    let (_dir, path) = write(&lines);
    let mut open = OpenTranscript::open_with(&path, 256, 1, 256).unwrap();
    assert!(!open.history_done());
    read_all(&mut open);
    assert_eq!(said(&open, "s1").as_deref(), Some("The one left."));
}

#[test]
fn a_retired_copy_with_no_other_leaves_none() {
    let mut lines = vec![prompt("p1", None, "go")];
    lines.extend(skill_call("s1", "a1", "r1", "p1"));
    lines.push(prompt("same", Some("r1"), "not instructions at all"));
    let parent = filler(&mut lines, "same");
    lines.push(instructions("same", &parent, "s1", "Retired."));
    let (_dir, path) = write(&lines);
    let mut open = OpenTranscript::open_with(&path, 256, 1, 256).unwrap();
    assert!(!open.history_done());
    read_all(&mut open);
    assert_eq!(said(&open, "s1"), None);
    // Nothing of the copy retired stands in the way of a later one.
    let more = serde_json::to_string(&instructions("new", "same", "s1", "Loaded again.")).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text + &more + "\n").unwrap();
    open.read_growth().unwrap();
    assert_eq!(said(&open, "s1").as_deref(), Some("Loaded again."));
}

/// Item 93: a `blob:` page's tab is the site's that made it, so no call takes it from the user.
#[test]
fn a_blob_page_on_a_closed_site_is_left_as_its_site_is() {
    let refused = may_replace("blob:https://claude.ai/0f3a").unwrap_err();
    assert!(refused.contains("claude.ai"), "{refused}");
    assert!(may_replace("blob:https://console.anthropic.com/0f3a").is_err());
    assert!(may_replace("https://claude.ai/chat").is_err(), "as it was");
    for free in [
        "blob:https://docs.example/0f3a",
        "blob:http://localhost:5173/0f3a",
        "blob:null/0f3a",
        "about:blank",
        "https://docs.example/",
    ] {
        assert_eq!(may_replace(free), Ok(()), "{free}");
    }
}

/// Review 1: the shell's own check reads a `blob:` address as the site that made it, as the page's
/// gate does, so neither layer rests on the other.
#[test]
fn the_shells_check_of_a_blob_page_goes_by_the_site_that_made_it() {
    let none = Hosts::Only(Default::default());
    assert_eq!(
        Hosts::Any.refuses("blob:https://claude.ai/0f3a").as_deref(),
        Some("claude.ai")
    );
    assert_eq!(
        none.refuses("blob:https://docs.example/0f3a").as_deref(),
        Some("docs.example")
    );
    assert_eq!(none.refuses("blob:http://localhost:5173/0f3a"), None);
    assert_eq!(Hosts::Any.refuses("blob:https://docs.example/0f3a"), None);
    let allowed = Hosts::Only(["docs.example".to_owned()].into_iter().collect());
    assert_eq!(allowed.refuses("blob:https://docs.example/0f3a"), None);
    for no_site in ["blob:null/0f3a", "about:blank"] {
        assert_eq!(none.refuses(no_site), None, "{no_site}");
    }
    assert!(may_wake("blob:https://claude.ai/0f3a", &Hosts::Any).is_err());
}
