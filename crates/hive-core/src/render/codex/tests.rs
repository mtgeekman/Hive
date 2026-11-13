use super::*;
use crate::render::{Item, ItemBody, ReplyBlock, ToolDetail};
use crate::transcript::open::{OpenTranscript, Payload};
use std::path::PathBuf;

fn rollout(probe: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.167.2/rollout")
        .join(probe);
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    files.remove(0)
}

fn open_in(path: &std::path::Path, chunk: usize) -> OpenTranscript {
    let mut open = OpenTranscript::open_codex(path, chunk).unwrap();
    while !open.history_done() {
        open.read_history().unwrap();
    }
    open
}

fn open(path: &std::path::Path) -> OpenTranscript {
    open_in(path, 1 << 20)
}

fn tools(items: &[Item]) -> Vec<&ToolCall> {
    items
        .iter()
        .filter_map(|i| match &i.body {
            ItemBody::Reply(r) => Some(&r.blocks),
            _ => None,
        })
        .flatten()
        .filter_map(|b| match b {
            ReplyBlock::Tool(t) => Some(t.as_ref()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_command_turn_reads_as_a_prompt_replies_and_a_shell_call() {
    let open = open(&rollout("c02-command-approval"));
    let items = open.model().items();
    let kinds: Vec<&str> = items
        .iter()
        .map(|i| match &i.body {
            ItemBody::Prompt(_) => "prompt",
            ItemBody::Reply(r) if matches!(r.blocks[0], ReplyBlock::Tool(_)) => "tool",
            ItemBody::Reply(_) => "reply",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["prompt", "reply", "tool", "reply"], "{items:#?}");
    assert!(items.iter().all(|i| i.id.starts_with("codex:")));
    assert_eq!(
        items[3].id, "codex:msg_0870cc31da2df9fc016af5d6097f4887d28f6ac9682b789438",
        "the live stream's item id"
    );
    let shell = tools(&items)[0];
    assert_eq!(shell.name, "Bash");
    assert!(shell.subject.as_deref().unwrap().contains("echo hive"));
    let result = shell.result.as_ref().unwrap();
    assert_eq!(result.text.text, "hive\r\n");
    assert!(!result.is_error);
    assert_eq!(
        open.payload(result.text.source).unwrap(),
        Payload::Text {
            text: "hive\r\n".into()
        }
    );
    let facts = open.model().facts();
    assert_eq!(facts.model.as_deref(), Some("gpt-5.6-luna"));
    assert!(facts.context.is_some_and(|c| c > 0));
    assert_eq!(
        facts.last_reply.as_deref(),
        Some("It printed:\n\n```text\nhive\n```")
    );
    assert_eq!(open.model().messages(), 4);
    assert_eq!(open.model().user_messages().len(), 1);
}

#[test]
fn a_file_change_is_a_write_with_its_patch() {
    let open = open(&rollout("c05-file-change-approval"));
    let items = open.model().items();
    let write = tools(&items)
        .into_iter()
        .find(|t| t.name == "Write")
        .expect("the write");
    assert!(write.subject.as_deref().unwrap().ends_with("c05.txt"));
    let result = write.result.as_ref().unwrap();
    assert_eq!(
        result.detail,
        Some(ToolDetail::Patch {
            added: 1,
            removed: 0,
            created: true,
            head: vec!["+hive".into()],
            more: 0,
        })
    );
    assert_eq!(open.patch(result.text.source).unwrap(), ["+hive"]);
    assert!(matches!(
        open.payload(write.input.source).unwrap(),
        Payload::Text { text } if text.contains("c05.txt")
    ));
}

#[test]
fn a_stopped_turn_says_so_as_a_claude_session_does() {
    let items = open(&rollout("c03-interrupt")).model().items();
    let last = items.last().unwrap();
    assert!(last.id.starts_with("codex-turn:"), "{last:?}");
    assert!(matches!(
        &last.body,
        ItemBody::Notice(n) if n.subtype == "interrupt" && n.text == "Request interrupted by user"
    ));
}

/// Lines come in any order: a cold open reads back from the end in chunks.
#[test]
fn the_items_do_not_depend_on_how_the_file_is_read() {
    for probe in ["c02-command-approval", "c07-subagent", "c08-resume"] {
        let path = rollout(probe);
        let whole = open(&path).model().items();
        for chunk in [600, 4096, 40_000] {
            assert_eq!(
                open_in(&path, chunk).model().items(),
                whole,
                "{probe} in chunks of {chunk}"
            );
        }
    }
}

#[test]
fn a_compressed_rollout_opens_as_the_plain_one_and_its_payloads_read() {
    let path = rollout("c02-command-approval");
    let tmp = tempfile::tempdir().unwrap();
    let packed = tmp.path().join(format!(
        "{}.zst",
        path.file_name().unwrap().to_string_lossy()
    ));
    let plain = std::fs::read(&path).unwrap();
    std::fs::write(
        &packed,
        ruzstd::encoding::compress_to_vec(
            plain.as_slice(),
            ruzstd::encoding::CompressionLevel::Fastest,
        ),
    )
    .unwrap();
    let mut zst = OpenTranscript::open_codex(&packed, 1 << 20).unwrap();
    assert!(zst.history_done(), "read whole");
    assert_eq!(zst.model().items(), open(&path).model().items());
    assert!(
        zst.read_growth().unwrap().is_empty(),
        "a compressed rollout does not grow"
    );
    let items = zst.model().items();
    let shell = tools(&items)[0];
    assert_eq!(
        zst.payload(shell.result.as_ref().unwrap().text.source)
            .unwrap(),
        Payload::Text {
            text: "hive\r\n".into()
        }
    );
}

fn lines(lines: &[serde_json::Value]) -> String {
    lines.iter().map(|l| format!("{l}\n")).collect()
}

fn turn(id: &str) -> serde_json::Value {
    json!({"timestamp": "t", "type": "event_msg", "payload": {"type": "task_started", "turn_id": id}})
}

fn raw_call(name: &str) -> serde_json::Value {
    json!({"timestamp": "t", "type": "response_item", "payload": {"type": "function_call", "name": name, "call_id": "c"}})
}

fn item(item: serde_json::Value) -> serde_json::Value {
    json!({"timestamp": "t", "type": "event_msg", "payload": {"type": "item_completed", "turn_id": "u", "item": item}})
}

fn notices(items: &[Item]) -> Vec<String> {
    items
        .iter()
        .filter_map(|i| match &i.body {
            ItemBody::Notice(n) if n.subtype == "codex_calls_not_shown" => Some(n.text.clone()),
            _ => None,
        })
        .collect()
}

/// Option 1 of 2026-11-12: an older Codex's turn whose calls have no typed item shows one notice
/// row for them; a turn with a typed tool item shows none.
#[test]
fn an_older_codexs_unshown_calls_are_one_notice_a_turn() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("rollout-x.jsonl");
    let text = lines(&[
        json!({"timestamp": "t", "type": "session_meta", "payload": {"id": "x", "cli_version": "0.104.0"}}),
        turn("a"),
        item(
            json!({"type": "UserMessage", "id": "u1", "content": [{"type": "text", "text": "go"}]}),
        ),
        raw_call("shell"),
        raw_call("shell"),
        raw_call("apply_patch"),
        item(
            json!({"type": "AgentMessage", "id": "m1", "content": [{"type": "Text", "text": "done"}]}),
        ),
        turn("b"),
        raw_call("exec"),
        item(
            json!({"type": "CommandExecution", "id": "e1", "command": ["echo", "hi"], "status": "completed", "aggregated_output": "hi", "exit_code": 0}),
        ),
    ]);
    std::fs::write(&path, &text).unwrap();
    let whole = open(&path).model().items();
    assert_eq!(
        notices(&whole),
        ["3 tool calls from Codex 0.104.0 not shown"]
    );
    for chunk in [120, 300, 700] {
        assert_eq!(
            open_in(&path, chunk).model().items(),
            whole,
            "in chunks of {chunk}"
        );
    }
}

#[test]
fn a_reasoning_summary_shows_an_empty_one_does_not_and_the_first_copy_wins() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("rollout-x.jsonl");
    let text = lines(&[
        item(json!({"type": "Reasoning", "id": "r1", "summary_text": [], "raw_content": []})),
        item(json!({"type": "Reasoning", "id": "r2", "summary_text": ["Looking at it"]})),
        item(
            json!({"type": "AgentMessage", "id": "m1", "content": [{"type": "Text", "text": "first"}]}),
        ),
        item(
            json!({"type": "AgentMessage", "id": "m1", "content": [{"type": "Text", "text": "copy"}]}),
        ),
    ]);
    std::fs::write(&path, &text).unwrap();
    for chunk in [1 << 20, 150] {
        let items = open_in(&path, chunk).model().items();
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["codex:r2", "codex:m1"], "in chunks of {chunk}");
        assert!(
            matches!(&items[0].body, ItemBody::Reply(r) if matches!(&r.blocks[0], ReplyBlock::Thinking { text } if text == "Looking at it"))
        );
        assert!(
            matches!(&items[1].body, ItemBody::Reply(r) if matches!(&r.blocks[0], ReplyBlock::Text { text } if text == "first")),
            "in chunks of {chunk}: {items:?}"
        );
    }
}

#[test]
fn a_line_that_does_not_read_is_an_unreadable_row() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("rollout-x.jsonl");
    std::fs::write(&path, "not json\n").unwrap();
    let items = open(&path).model().items();
    assert!(matches!(
        items[..],
        [Item {
            body: ItemBody::Unreadable(_),
            ..
        }]
    ));
}

/// Read back from the end, an older line never replaces a newer fact: the resumed thread's last
/// reply is its second turn's.
#[test]
fn the_newest_reply_and_model_win_whatever_the_order() {
    let path = rollout("c08-resume");
    for chunk in [1 << 20, 900, 5000] {
        let facts = open_in(&path, chunk).model().facts();
        assert_eq!(
            facts.last_reply.as_deref(),
            Some("heather"),
            "in chunks of {chunk}"
        );
        assert_eq!(facts.model.as_deref(), Some("gpt-5.6-luna"));
    }
}

/// An empty reply is no last reply, as in a Claude session's facts.
#[test]
fn an_empty_reply_leaves_the_last_one() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("rollout-x.jsonl");
    let text = lines(&[
        item(
            json!({"type": "AgentMessage", "id": "m1", "content": [{"type": "Text", "text": "said"}]}),
        ),
        item(
            json!({"type": "AgentMessage", "id": "m2", "content": [{"type": "Text", "text": " "}]}),
        ),
    ]);
    std::fs::write(&path, &text).unwrap();
    assert_eq!(
        open(&path).model().facts().last_reply.as_deref(),
        Some("said")
    );
}

/// A subagent is a side job under its spawning call, its state the newest a later call reported
/// (c07: spawned, then a wait that saw it complete), whatever order the lines come in.
#[test]
fn a_subagent_is_a_side_job_whose_state_the_later_calls_set() {
    let path = rollout("c07-subagent");
    for chunk in [1 << 20, 900, 5000] {
        let open = open_in(&path, chunk);
        let jobs = open.model().facts().jobs;
        assert_eq!(jobs.len(), 1, "in chunks of {chunk}: {jobs:?}");
        let job = &jobs[0];
        assert_eq!(job.id, "exec-8b427275-f06b-489c-93f8-e8222e9f4b69");
        assert_eq!(
            (job.kind.as_str(), job.name.as_str()),
            ("agent", "Chandrasekhar")
        );
        assert_eq!(
            job.detail.as_deref(),
            Some("Reply with the single word ok.")
        );
        assert_eq!(job.state, "done");
        assert!(job.started.is_some() && job.ended.is_some());
        let items = open.model().items();
        let spawn = tools(&items)
            .into_iter()
            .find(|t| t.id == job.id)
            .expect("the spawn's row");
        assert_eq!(spawn.job.as_deref(), Some("agent"));
        assert_eq!(
            spawn.job_state.as_deref(),
            Some("done"),
            "in chunks of {chunk}"
        );
        assert_eq!(
            open.model().codex_child(&job.id).as_deref(),
            Some("01a1d04e-80c0-7cb0-b930-2a48181f8ec9")
        );
    }
}

/// Live, the wait that sees the agent done comes after its spawn's row was shown: the growth
/// sends that row again, with its new state.
#[test]
fn a_spawns_row_is_sent_again_when_its_agent_ends() {
    let source = std::fs::read_to_string(rollout("c07-subagent")).unwrap();
    let wait = source
        .lines()
        .position(|l| l.contains("\"tool\":\"wait\"") && l.contains("item_completed"))
        .expect("the wait's line");
    let lines: Vec<&str> = source.lines().collect();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("rollout-x.jsonl");
    let head: String = lines[..wait].iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(&path, &head).unwrap();
    let mut live = open(&path);
    let spawn = "codex:exec-8b427275-f06b-489c-93f8-e8222e9f4b69";
    let state = |item: &Item| {
        tools(std::slice::from_ref(item))
            .first()
            .and_then(|t| t.job_state.clone())
    };
    let before = live.model().items();
    let shown = before.iter().find(|i| i.id == spawn).unwrap();
    assert_eq!(state(shown).as_deref(), Some("started"));
    let rest: String = lines[wait..].iter().map(|l| format!("{l}\n")).collect();
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    std::io::Write::write_all(&mut file, rest.as_bytes()).unwrap();
    let changes = live.read_growth().unwrap();
    let again = changes
        .iter()
        .find_map(|c| match c {
            Change::Upsert { item } if item.id == spawn => Some(item),
            _ => None,
        })
        .expect("the spawn's row again");
    assert_eq!(state(again).as_deref(), Some("done"));
}

/// 7b.31: the message list's search box reads a Codex session's messages as it reads Claude's.
#[test]
fn a_codex_sessions_messages_are_searched_by_their_text() {
    let open = open(&rollout("c02-command-approval"));
    let model = open.model();
    let messages = model.user_messages();
    assert_eq!(messages.len(), 1);
    let Some(ItemBody::Prompt(prompt)) = model.items().into_iter().next().map(|i| i.body) else {
        panic!("the first item is the prompt");
    };
    let word: String = prompt
        .text
        .split_whitespace()
        .last()
        .unwrap()
        .to_uppercase();
    assert_eq!(
        model.user_messages_matching(&word),
        vec![messages[0].item.clone()]
    );
    assert!(
        model
            .user_messages_matching("no such words in it at all")
            .is_empty()
    );
}

/// 7b.31: a Codex session's prompt row holds just the text Hive sent, which a handoff is found by
/// (its row takes Codex's item id, not Hive's).
#[test]
fn a_prompt_row_holds_just_the_text_sent() {
    let open = open(&rollout("c01-text"));
    let Some(ItemBody::Prompt(prompt)) = open.model().items().into_iter().next().map(|i| i.body)
    else {
        panic!("the first item is the prompt");
    };
    assert_eq!(prompt.text, "Reply with the single word ok.");
}
