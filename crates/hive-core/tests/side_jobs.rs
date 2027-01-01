//! The side jobs a session's facts list (Phase 6): subagents, background shells (Monitor among
//! them) and skills, each with its state and when it started and ended. The Focus view's ring
//! and the right panel draw these.

use std::fs;
use std::path::{Path, PathBuf};

use hive_core::render::{LAST_REPLY_BYTES, SessionFacts, SideJob, Skill};
use hive_core::transcript::open::OpenTranscript;
use serde_json::{Value, json};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The facts of the one transcript a recorded probe left in `version`'s fixtures.
fn probe(version: &str, name: &str) -> SessionFacts {
    let folder = repo().join(format!("fixtures/cli-{version}/transcripts/{name}"));
    let file = fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .unwrap();
    OpenTranscript::open(&file).unwrap().model().facts()
}

/// The one side job a probe's transcript holds, on every tested version.
fn each_version(name: &str, check: impl Fn(&str, &SideJob)) {
    for version in hive_protocol::TESTED {
        let version = version.to_string();
        let facts = probe(&version, name);
        assert_eq!(facts.jobs.len(), 1, "{version}: {:?}", facts.jobs);
        check(&version, &facts.jobs[0]);
    }
}

#[test]
fn a_subagent_ends_with_its_result() {
    each_version("p16-subagent", |version, job| {
        assert_eq!(
            (job.kind.as_str(), job.name.as_str(), job.state.as_str()),
            ("agent", "general-purpose", "done"),
            "{version}"
        );
        assert!(
            job.started.is_some() && job.started < job.ended,
            "{version}: {job:?}"
        );
    });
}

#[test]
fn a_background_shell_ends_with_its_notification() {
    each_version("p18-background-shell", |version, job| {
        assert_eq!(
            (job.kind.as_str(), job.name.as_str(), job.state.as_str()),
            ("shell", "sleep 8 && echo bg-finished", "done"),
            "{version}"
        );
        assert!(
            job.started.is_some() && job.started < job.ended,
            "{version}: {job:?}"
        );
        // Its task, whose output file its sheet reads (Phase 7b.1).
        let task = match version {
            "2.1.296" => "b8wp1bh2d",
            "2.1.305" => "bg7sovfgs",
            "2.1.311" => "btbt4k25w",
            "2.1.316" => "brl23bwyj",
            "2.1.318" => "bel3daknf",
            "2.1.321" => "buznpyf4e",
            "2.1.322" => "b40e7p2m1",
            "2.1.325" => "baqatcxu3",
            "2.1.332" => "bafx2jkwf",
            "2.1.346" => "bapfm82ja",
            "2.1.353" => "ba4f54i1u",
            "2.1.356" => "b2viufp6s",
            _ => "b8bs6mana",
        };
        assert_eq!(job.task.as_deref(), Some(task), "{version}");
    });
}

/// p19b: a Monitor is a background shell. Its result carries `taskId`, not
/// `backgroundTaskId`, so before Phase 6 the rows read it as a call that had ended.
#[test]
fn a_monitor_is_a_background_shell() {
    each_version("p19b-monitor", |version, job| {
        assert_eq!(
            (job.kind.as_str(), job.name.as_str()),
            ("shell", "for i in 1 2 3; do echo tick-$i; sleep 2; done"),
            "{version}"
        );
        assert_eq!(
            job.state, "done",
            "{version}: ended by its last notification"
        );
        assert!(
            job.started.is_some() && job.started < job.ended,
            "{version}: {job:?}"
        );
        let task = match version {
            "2.1.296" => "binbkzugr",
            "2.1.305" => "bfq2so03m",
            "2.1.311" => "bt3qlt3js",
            "2.1.316" => "b0rj1havy",
            "2.1.318" => "b7dm38v59",
            "2.1.321" => "bvkqg93r3",
            "2.1.322" => "bro9waswn",
            "2.1.325" => "b4wc5gu93",
            "2.1.332" => "bdxp1nye9",
            "2.1.346" => "bejkbe4pm",
            "2.1.353" => "b0gsvl13j",
            "2.1.356" => "bsjd1e1om",
            _ => "bh57duegc",
        };
        assert_eq!(job.task.as_deref(), Some(task), "{version}");
    });
}

/// p17: the skill the model loaded in the session's last turn is still running as far as the
/// history says; the one the user typed (`/hive-probe`) is a command, not a side job.
#[test]
fn a_skill_in_the_last_turn_has_not_ended() {
    each_version("p17-skill", |version, job| {
        assert_eq!(
            (job.kind.as_str(), job.name.as_str(), job.state.as_str()),
            ("skill", "hive-probe", "started"),
            "{version}"
        );
        assert!(job.started.is_some(), "{version}");
        assert_eq!(job.ended, None, "{version}");
    });
}

struct Lines {
    lines: Vec<Value>,
    second: u32,
}

impl Lines {
    fn line(&mut self, kind: &str, uuid: &str, parent: Option<&str>) -> Value {
        self.second += 1;
        json!({"type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
               "timestamp": format!("2026-10-21T10:00:{:02}.000Z", self.second),
               "sessionId": "s"})
    }

    fn prompt(&mut self, uuid: &str, parent: Option<&str>, text: &str) {
        let mut line = self.line("user", uuid, parent);
        line["message"] = json!({"role": "user", "content": text});
        self.lines.push(line);
    }

    fn reply(&mut self, uuid: &str, parent: &str, content: Value) {
        let mut line = self.line("assistant", uuid, Some(parent));
        line["message"] = json!({"id": format!("m-{uuid}"), "role": "assistant",
                                 "model": "claude-opus-5-5", "content": content,
                                 "usage": {"input_tokens": 1}});
        self.lines.push(line);
    }

    /// A reply loading skill `skill` as tool call `t<n>`, and its result `r<n>`.
    fn skill(&mut self, n: u32, parent: &str, skill: &str, failed: bool) {
        let a = format!("a{n}");
        self.reply(
            &a,
            parent,
            json!([{"type": "tool_use", "id": format!("t{n}"), "name": "Skill",
                    "input": {"skill": skill}}]),
        );
        let mut line = self.line("user", &format!("r{n}"), Some(&a));
        line["message"] = json!({"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": format!("t{n}"),
             "content": format!("Launching skill: {skill}"), "is_error": failed}]});
        line["sourceToolAssistantUUID"] = json!(a);
        line["toolUseResult"] = if failed {
            json!(format!("Error: Unknown skill: {skill}"))
        } else {
            json!({"success": true, "commandName": skill})
        };
        self.lines.push(line);
    }

    fn queued(&mut self, uuid: &str, parent: &str, text: &str) {
        let mut line = self.line("attachment", uuid, Some(parent));
        line["attachment"] =
            json!({"type": "queued_command", "prompt": text, "commandMode": "prompt"});
        self.lines.push(line);
    }

    fn write(&self, dir: &Path) -> PathBuf {
        let path = dir.join("s.jsonl");
        let text: String = self
            .lines
            .iter()
            .map(|l| serde_json::to_string(l).unwrap() + "\n")
            .collect();
        fs::write(&path, text).unwrap();
        path
    }
}

fn facts(lines: &Lines) -> SessionFacts {
    let tmp = tempfile::tempdir().unwrap();
    let path = lines.write(tmp.path());
    OpenTranscript::open(&path).unwrap().model().facts()
}

fn states(facts: &SessionFacts) -> Vec<(&str, &str)> {
    facts
        .jobs
        .iter()
        .map(|j| (j.name.as_str(), j.state.as_str()))
        .collect()
}

/// A skill runs in the session itself, so it ends with the turn that loaded it: a message the
/// user queued during that turn joins it (p23), and the next prompt shows it has ended.
#[test]
fn a_skill_ends_with_its_turn() {
    let mut s = Lines {
        lines: Vec::new(),
        second: 0,
    };
    s.prompt("p1", None, "review the diff");
    s.skill(1, "p1", "code-review", false);
    s.queued("q1", "r1", "and the tests");
    s.reply("a2", "q1", json!([{"type": "text", "text": "Reviewed."}]));
    assert_eq!(states(&facts(&s)), [("code-review", "started")]);

    s.prompt("p2", Some("a2"), "fix the first one");
    s.skill(3, "p2", "bug-fx", true);
    let read = facts(&s);
    assert_eq!(
        states(&read),
        [("bug-fx", "failed"), ("code-review", "done")],
        "the newest first"
    );
    assert!(
        read.jobs.iter().all(|j| j.ended.is_none()),
        "a skill has no end of its own"
    );
    assert_eq!(
        read.last_reply.as_deref(),
        Some("Reviewed."),
        "the newest reply with text"
    );
}

/// A slash command the user runs after a skill's turn (here `/compact`) is a turn of its own.
#[test]
fn a_command_after_a_skill_ends_its_turn() {
    let mut s = Lines {
        lines: Vec::new(),
        second: 0,
    };
    s.prompt("p1", None, "reconcile the docs");
    s.skill(1, "p1", "doc-reconcile", false);
    assert_eq!(states(&facts(&s)), [("doc-reconcile", "started")]);
    s.prompt(
        "c1",
        Some("r1"),
        "<command-name>/compact</command-name>\n<command-message>compact</command-message>\n<command-args></command-args>",
    );
    assert_eq!(states(&facts(&s)), [("doc-reconcile", "done")]);
}

/// What the CLI writes when a background job ends.
const NOTICE: &str = "<task-notification>\n<task-id>b1</task-id>\n<tool-use-id>t9</tool-use-id>\n<status>completed</status>\n<summary>The build finished</summary>\n</task-notification>";

fn skill_turn(lines: &Lines) -> (Vec<String>, bool) {
    let tmp = tempfile::tempdir().unwrap();
    let path = lines.write(tmp.path());
    let open = OpenTranscript::open(&path).unwrap();
    let Some(Skill::Turn(turn)) = open.model().skill("t1", None) else {
        panic!("the session's skill shows its turn");
    };
    (
        turn.items.iter().map(|i| i.id.clone()).collect(),
        turn.ended,
    )
}

/// Item 88: a background job's notice written as a line of the user's starts a turn of its own, so
/// the skill before it has ended, in the facts and on its sheet alike.
#[test]
fn a_notice_that_starts_a_turn_ends_the_skill_before_it() {
    let mut s = Lines {
        lines: Vec::new(),
        second: 0,
    };
    s.prompt("p1", None, "review the diff");
    s.skill(1, "p1", "code-review", false);
    s.reply(
        "a2",
        "r1",
        json!([{"type": "text", "text": "Waiting on the build."}]),
    );
    assert_eq!(states(&facts(&s)), [("code-review", "started")]);
    assert!(!skill_turn(&s).1);

    s.prompt("n1", Some("a2"), NOTICE);
    s.reply("a3", "n1", json!([{"type": "text", "text": "It passed."}]));
    assert_eq!(states(&facts(&s)), [("code-review", "done")]);
    let (items, ended) = skill_turn(&s);
    assert!(ended);
    assert!(
        !items.iter().any(|id| id.contains("m-a3")),
        "the new turn is not the skill's: {items:?}"
    );
}

/// Item 88: one queued while the session was busy joins the turn that runs (p23's rule for a
/// message), so the skill goes on.
#[test]
fn a_notice_queued_while_the_session_works_joins_its_turn() {
    let mut s = Lines {
        lines: Vec::new(),
        second: 0,
    };
    s.prompt("p1", None, "review the diff");
    s.skill(1, "p1", "code-review", false);
    s.queued("q1", "r1", NOTICE);
    s.reply("a2", "q1", json!([{"type": "text", "text": "Reviewed."}]));
    assert_eq!(states(&facts(&s)), [("code-review", "started")]);
    let (items, ended) = skill_turn(&s);
    assert!(!ended);
    assert!(items.iter().any(|id| id.contains("m-a2")), "{items:?}");
}

/// Item 88: a skill loaded in the turn a notice started runs until that turn ends.
#[test]
fn a_skill_in_the_turn_a_notice_started_is_running() {
    let mut s = Lines {
        lines: Vec::new(),
        second: 0,
    };
    s.prompt("p1", None, "watch the build");
    s.reply("a0", "p1", json!([{"type": "text", "text": "Watching."}]));
    s.prompt("n1", Some("a0"), NOTICE);
    s.skill(1, "n1", "doc-reconcile", false);
    assert_eq!(states(&facts(&s)), [("doc-reconcile", "started")]);
}

/// The last message is the newest reply's text, cut at a character boundary.
#[test]
fn the_last_reply_is_cut_to_its_bound() {
    let mut s = Lines {
        lines: Vec::new(),
        second: 0,
    };
    s.prompt("p1", None, "write a lot");
    let long = "\u{e9}".repeat(LAST_REPLY_BYTES);
    s.reply("a1", "p1", json!([{"type": "text", "text": long}]));
    let last = facts(&s).last_reply.unwrap();
    assert_eq!(last.len(), LAST_REPLY_BYTES);
    assert!(long.starts_with(&last));
}
