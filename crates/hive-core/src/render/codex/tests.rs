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

/// 7b.39 re-review: Open on a spawn whose agent ended shows the state its row shows, not the one
/// the spawn's own line set.
#[test]
fn an_opened_spawn_has_its_rows_state() {
    let open = open(&rollout("c07-subagent"));
    let call = open
        .model()
        .call("exec-8b427275-f06b-489c-93f8-e8222e9f4b69")
        .expect("the spawn opens");
    assert_eq!(call.job_state.as_deref(), Some("done"));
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

/// A Codex prompt's row is found by its item's id when it is above the page shown (2027-01-01).
#[test]
fn a_codex_prompt_above_a_page_is_named_as_sent() {
    let open = open(&rollout("c02-command-approval"));
    let items = open.model().items();
    let ItemBody::Prompt(prompt) = &items[0].body else {
        panic!("the first item is the prompt");
    };
    let id = prompt.source.clone().unwrap();
    assert_eq!(open.model().sent_before(items[1].pos), [id]);
    assert!(open.model().sent_before(items[0].pos).is_empty());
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

/// 7b.32 (the user's choice of 2026-11-14): a generated image is an ImageGen tool row whose
/// result names where Codex saved it and the prompt it used, with the picture as one image the
/// thumbnail reads from the line (0.169.0, c18).
#[test]
fn a_generated_image_is_a_tool_row_with_its_picture() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.169.0/rollout/c18-image-generation");
    let path = std::fs::read_dir(dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let open = open(&path);
    let items = open.model().items();
    let calls = tools(&items);
    let image = calls
        .iter()
        .find(|c| c.name == "ImageGen")
        .expect("an ImageGen row");
    assert!(
        image
            .subject
            .as_deref()
            .is_some_and(|s| s.ends_with(".png")),
        "{:?}",
        image.subject
    );
    let result = image.result.as_ref().expect("the image came");
    assert!(!result.is_error);
    assert!(
        result.text.text.starts_with("Saved to "),
        "{}",
        result.text.text
    );
    assert!(result.text.text.contains("Prompt Codex used:\n"));
    assert_eq!(result.images.len(), 1);
    let picture = &result.images[0];
    assert_eq!(picture.kind, "image");
    assert_eq!(picture.source.block, IMAGE);
    assert!(
        picture
            .title
            .as_deref()
            .is_some_and(|t| t.ends_with(".png") && !t.contains('\\'))
    );
    let Payload::Data { media_type, base64 } = open.payload(picture.source).unwrap() else {
        panic!("the picture is data");
    };
    assert_eq!(media_type.as_deref(), Some("image/png"));
    assert!(base64.starts_with("iVBORw0KGgo"), "a PNG's base64");
    assert!(base64.len() > 100_000);
    // The row's input is the prompt, read again whole.
    let Payload::Text { text } = open.payload(image.input.source).unwrap() else {
        panic!("the prompt is text");
    };
    assert!(text.contains("hexagon"));
}

/// 7b.32: an image that did not come is a failed row with why, and no picture; one still being
/// made has no result yet.
#[test]
fn an_image_that_failed_or_is_being_made_shows_no_picture() {
    let item = |status: &str, failure: Option<&str>, has_image: bool| ThreadItem::ImageGeneration {
        id: "img".into(),
        status: Some(status.into()),
        revised_prompt: Some("a hexagon".into()),
        saved_path: None,
        has_image,
        failure: failure.map(str::to_owned),
    };
    let result_of = |item: ThreadItem| {
        let built = item_of(&item, 0, 10, None).expect("a row");
        let ItemBody::Reply(reply) = built.body else {
            panic!("a reply")
        };
        let ReplyBlock::Tool(call) = reply.blocks.into_iter().next().unwrap() else {
            panic!("a tool row")
        };
        call.result
    };
    let failed = result_of(item("failed", Some("usage limit reached"), false)).unwrap();
    assert!(failed.is_error);
    assert_eq!(failed.text.text, "usage limit reached");
    assert!(failed.images.is_empty());
    let empty = result_of(item("completed", None, false)).unwrap();
    assert!(empty.is_error);
    assert!(empty.images.is_empty());
    assert!(result_of(item("in_progress", None, false)).is_none());
}

#[test]
fn an_images_media_type_is_read_from_its_first_bytes() {
    let line = |result: &str| {
        serde_json::json!({"payload": {"item": {"type": "Extension", "result": result}}})
            .to_string()
            .into_bytes()
    };
    assert_eq!(image_of(&line("iVBORw0KGgo"), None).unwrap().0, "image/png");
    assert_eq!(image_of(&line("/9j/4AAQ"), None).unwrap().0, "image/jpeg");
    assert_eq!(
        image_of(&line("UklGRlYAAABXRUJQ"), None).unwrap().0,
        "image/webp"
    );
    assert_eq!(image_of(&line(""), None), None);
    assert_eq!(image_of(b"not json", None), None);
}

/// 7b.32 review finding 2: a failed image's whole result, read again, is why it failed, as its
/// row says; one that came back empty says so.
#[test]
fn review_f2_a_failed_images_whole_result_is_why() {
    let line = |item: serde_json::Value| {
        serde_json::json!({"type": "event_msg", "timestamp": "2026-11-14T00:00:00.000Z",
            "payload": {"type": "item_completed", "thread_id": "t", "turn_id": "u", "item": item}})
        .to_string()
        .into_bytes()
    };
    let failed = line(
        serde_json::json!({"type": "Extension", "kind": "image_gen.generation",
        "id": "img", "status": "failed", "failure": "usage limit reached"}),
    );
    assert_eq!(
        payload_text(&failed, OUTPUT, None).as_deref(),
        Some("usage limit reached")
    );
    let empty = line(
        serde_json::json!({"type": "Extension", "kind": "image_gen.generation",
        "id": "img", "status": "completed", "result": ""}),
    );
    assert_eq!(
        payload_text(&empty, OUTPUT, None).as_deref(),
        Some("No image came back.")
    );
}

/// Deferred from 7b.32: a Codex agent's bar in Active agents showed no tokens, since its replies
/// carried no context. Each reply now shows the first token count after it, so the newest shows
/// the session's newest, whichever way the file is read.
#[test]
fn a_reply_shows_the_token_count_after_it() {
    for probe in ["c01-text", "c02-command-approval", "c08-resume"] {
        let path = rollout(probe);
        for chunk in [600, 4096, 1 << 20] {
            let open = open_in(&path, chunk);
            let newest = open
                .model()
                .items()
                .iter()
                .rev()
                .find_map(|i| match &i.body {
                    ItemBody::Reply(r) => r.context,
                    _ => None,
                });
            let context = open.model().facts().context;
            assert!(context.is_some(), "{probe}: the rollout has a token count");
            assert_eq!(newest, context, "{probe} in chunks of {chunk}");
        }
    }
}

/// The same, as the UI holds the rows: the tail first, then each chunk's changes, newest first.
/// A token count read after its reply sends the reply again.
#[test]
fn a_replys_token_count_reaches_the_rows_as_they_are_read() {
    use crate::render::Change;
    for probe in ["c01-text", "c02-command-approval", "c08-resume"] {
        let path = rollout(probe);
        let whole = open(&path).model().items();
        for chunk in [300, 600, 4096] {
            let mut open = OpenTranscript::open_codex(&path, chunk).unwrap();
            let mut rows: std::collections::HashMap<String, Item> = open
                .model()
                .items()
                .into_iter()
                .map(|i| (i.id.clone(), i))
                .collect();
            while !open.history_done() {
                for change in open.read_history().unwrap() {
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
            let mut rows: Vec<Item> = rows.into_values().collect();
            rows.sort_by_key(|i| i.pos);
            assert_eq!(rows, whole, "{probe} in chunks of {chunk}");
        }
    }
}

/// As a live session grows: the token count the CLI appends after a reply sends the reply again
/// with it.
#[test]
fn a_token_count_appended_after_a_reply_sends_the_reply_again() {
    use crate::render::Change;
    let path = rollout("c01-text");
    let text = std::fs::read_to_string(&path).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let last_count = lines
        .iter()
        .rposition(|l| l.contains("\"token_count\""))
        .expect("a token count");
    let tmp = tempfile::tempdir().unwrap();
    let grown = tmp.path().join(path.file_name().unwrap());
    let head: String = lines[..last_count]
        .iter()
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(&grown, head).unwrap();
    let mut open = open_in(&grown, 1 << 20);
    let tail: String = lines[last_count..]
        .iter()
        .map(|l| format!("{l}\n"))
        .collect();
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .open(&grown)
        .unwrap()
        .write_all(tail.as_bytes())
        .unwrap();
    let changes = open.read_growth().unwrap();
    let context = open.model().facts().context;
    assert!(
        changes.iter().any(|c| matches!(c, Change::Upsert { item }
            if matches!(&item.body, ItemBody::Reply(r) if r.context.is_some() && r.context == context))),
        "{changes:?}"
    );
}

/// 7b.47 (t721): a compaction is a compaction row, as a Claude session's, under its item's id,
/// which an automatic one's tag names; its kind is no unknown one (0.177.3, c21).
#[test]
fn t721_a_compaction_is_a_compaction_row_under_its_items_id() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/codex-0.177.3/rollout/c21-compact");
    let path = std::fs::read_dir(dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let open = open(&path);
    let items = open.model().items();
    let rows: Vec<&Item> = items
        .iter()
        .filter(|i| matches!(i.body, ItemBody::Compaction(_)))
        .collect();
    assert_eq!(rows.len(), 1, "{items:#?}");
    assert_eq!(rows[0].id, "codex:01a26b4b-41f7-7de3-ad37-44e6e333d99b");
    assert!(
        tools(&items)
            .iter()
            .all(|t| !t.name.eq_ignore_ascii_case("contextCompaction"))
    );
}

/// An item of a kind Hive does not know comes from Codex's `item_completed`, so its row is done,
/// never left running (the user's report, 2026-12-14: ImageView rows stuck on "running").
#[test]
fn an_unknown_items_row_is_done() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("rollout-x.jsonl");
    let text = lines(&[item(json!({"type": "FuturePeek", "id": "p1", "what": "x"}))]);
    std::fs::write(&path, &text).unwrap();
    let items = open(&path).model().items();
    let calls = tools(&items);
    assert_eq!(calls.len(), 1, "{items:#?}");
    assert_eq!(calls[0].name, "FuturePeek");
    let result = calls[0].result.as_ref().expect("done, not running");
    assert!(!result.is_error);
}

/// An image the model looked at (`view_image`) is a View image row naming the image, done (the
/// user's 0.177.3 rollouts, 2026-12-14).
#[test]
fn an_image_view_is_a_done_row_naming_its_image() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("rollout-x.jsonl");
    let text = lines(&[item(
        json!({"type": "ImageView", "id": "exec-1", "path": "file:///F:/Game/.tools/test%20shot.png"}),
    )]);
    std::fs::write(&path, &text).unwrap();
    let open = open(&path);
    let items = open.model().items();
    let calls = tools(&items);
    assert_eq!(calls.len(), 1, "{items:#?}");
    assert_eq!(calls[0].name, "View image");
    assert_eq!(
        calls[0].subject.as_deref(),
        Some("F:/Game/.tools/test shot.png")
    );
    assert!(!calls[0].result.as_ref().expect("done").is_error);
    assert_eq!(items[0].id, "codex:exec-1");
}

fn tool_call(call: &str) -> serde_json::Value {
    json!({"timestamp": "t", "type": "response_item", "payload": {"type": "custom_tool_call", "name": "exec", "call_id": call, "input": "image((await tools.view_image({path})).image_url)"}})
}

fn tool_output(call: &str, pictures: &[&str]) -> serde_json::Value {
    let mut output = vec![json!({"type": "input_text", "text": "Script completed"})];
    output.extend(
        pictures
            .iter()
            .map(|url| json!({"type": "input_image", "image_url": url, "detail": "original"})),
    );
    json!({"timestamp": "t", "type": "response_item", "payload": {"type": "custom_tool_call_output", "call_id": call, "output": output}})
}

fn view(id: &str, name: &str) -> serde_json::Value {
    item(json!({"type": "ImageView", "id": id, "path": format!("file:///E:/p/{name}")}))
}

/// The pictures on each View image row, by row.
fn pictures(open: &OpenTranscript) -> Vec<Vec<(String, Option<String>)>> {
    let items = open.model().items();
    tools(&items)
        .iter()
        .filter(|c| c.name == "View image")
        .map(|c| {
            c.result
                .as_ref()
                .unwrap()
                .images
                .iter()
                .map(|p| match open.payload(p.source).unwrap() {
                    Payload::Data { media_type, base64 } => (base64, media_type),
                    other => panic!("{other:?}"),
                })
                .collect()
        })
        .collect()
}

/// The user's request (2026-12-14): a View image row shows the picture the model was given, read
/// from the output of the call it ran inside (the user's 0.177.3 rollouts: `ImageView` items,
/// then the call's output holding each as an `input_image` `data:` address), in their order,
/// whichever way the file is read.
#[test]
fn a_viewed_image_shows_the_picture_its_calls_output_gave_the_model() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("rollout-x.jsonl");
    let text = lines(&[
        turn("u"),
        tool_call("call_a"),
        view("exec-1", "one.png"),
        view("exec-2", "two.jpg"),
        tool_output(
            "call_a",
            &[
                "data:image/png;base64,iVBORw0KGgo",
                "data:image/jpeg;base64,/9j/4AAQ",
            ],
        ),
    ]);
    std::fs::write(&path, &text).unwrap();
    let want = vec![
        vec![("iVBORw0KGgo".to_owned(), Some("image/png".to_owned()))],
        vec![("/9j/4AAQ".to_owned(), Some("image/jpeg".to_owned()))],
    ];
    assert_eq!(pictures(&open(&path)), want);
    assert_eq!(pictures(&open_in(&path, 300)), want, "read newest first");
    let items = open(&path).model().items();
    let title = tools(&items)[0].result.as_ref().unwrap().images[0]
        .title
        .clone();
    assert_eq!(title.as_deref(), Some("one.png"));
}

/// A View image row shows no picture rather than maybe another's: when its call's output holds
/// none, or fewer than the views inside the call (a script that gave back only some), or when
/// no call holds it.
#[test]
fn a_viewed_image_shows_no_picture_it_cannot_pair() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("rollout-x.jsonl");
    let text = lines(&[
        turn("u"),
        view("exec-0", "alone.png"),
        tool_call("call_a"),
        view("exec-1", "one.png"),
        tool_output("call_a", &[]),
        tool_call("call_b"),
        view("exec-2", "two.png"),
        view("exec-3", "three.png"),
        tool_output("call_b", &["data:image/png;base64,iVBORw0KGgo"]),
    ]);
    std::fs::write(&path, &text).unwrap();
    let none: Vec<Vec<(String, Option<String>)>> = vec![vec![]; 4];
    assert_eq!(pictures(&open(&path)), none);
}

/// A tool call's output line reads as its call and the pictures it holds.
#[test]
fn a_tool_outputs_line_names_its_call_and_counts_its_pictures() {
    let read = |v: serde_json::Value| hive_protocol::codex::rollout::read(&v.to_string()).line;
    assert_eq!(
        read(tool_output(
            "c",
            &["data:image/png;base64,AA", "data:image/png;base64,BB"]
        )),
        hive_protocol::codex::rollout::Line::ModelToolOutput {
            call_id: Some("c".into()),
            images: 2
        }
    );
    assert_eq!(
        read(
            json!({"type": "response_item", "payload": {"type": "function_call_output", "call_id": "d", "output": "plain text"}})
        ),
        hive_protocol::codex::rollout::Line::ModelToolOutput {
            call_id: Some("d".into()),
            images: 0
        }
    );
}

/// As the session runs, a View image row is read before its call's output is written: the
/// output's growth sends the row again, with its picture.
#[test]
fn a_viewed_image_gets_its_picture_when_its_output_is_written() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("rollout-x.jsonl");
    std::fs::write(
        &path,
        lines(&[turn("u"), tool_call("call_a"), view("exec-1", "one.png")]),
    )
    .unwrap();
    let mut open = open(&path);
    assert_eq!(pictures(&open), vec![vec![]]);
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(
            lines(&[tool_output(
                "call_a",
                &["data:image/png;base64,iVBORw0KGgo"],
            )])
            .as_bytes(),
        )
        .unwrap();
    let changes = open.read_growth().unwrap();
    assert!(
        changes.iter().any(|c| matches!(c, Change::Upsert { item }
            if item.id == "codex:exec-1"
                && matches!(&item.body, ItemBody::Reply(r) if matches!(&r.blocks[0],
                    ReplyBlock::Tool(t) if t.result.as_ref().is_some_and(|o| o.images.len() == 1))))),
        "{changes:?}"
    );
}

/// 7b.48 review finding 5: a view inside two calls running side by side shows no picture, since
/// either output could hold it; a call that ended before the view's does not count.
#[test]
fn r5_a_view_inside_two_calls_shows_no_picture_and_an_ended_call_does_not_count() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("rollout-x.jsonl");
    let text = lines(&[
        turn("u"),
        tool_call("call_x"),
        tool_call("call_a"),
        view("exec-1", "one.png"),
        tool_output("call_x", &["data:image/png;base64,WFhY"]),
        tool_output("call_a", &["data:image/png;base64,QUFB"]),
        tool_call("call_y"),
        tool_output("call_y", &["data:image/png;base64,WVlZ"]),
        tool_call("call_b"),
        view("exec-2", "two.png"),
        tool_output("call_b", &["data:image/png;base64,QkJC"]),
    ]);
    std::fs::write(&path, &text).unwrap();
    assert_eq!(
        pictures(&open(&path)),
        vec![
            vec![],
            vec![("QkJC".to_owned(), Some("image/png".to_owned()))]
        ]
    );
}

/// 7b.48 review finding 8: a view's copy read before its earlier one, as reading newest first
/// does, leaves no stale view behind to break the count.
#[test]
fn r8_a_views_later_copy_read_first_leaves_no_stale_view() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("rollout-x.jsonl");
    let text = lines(&[
        turn("u"),
        tool_call("call_a"),
        view("exec-1", "one.png"),
        view("exec-1", "one.png"),
        tool_output("call_a", &["data:image/png;base64,QUFB"]),
    ]);
    std::fs::write(&path, &text).unwrap();
    let want = vec![vec![("QUFB".to_owned(), Some("image/png".to_owned()))]];
    assert_eq!(pictures(&open(&path)), want);
    for chunk in (40..600).step_by(20) {
        assert_eq!(
            pictures(&open_in(&path, chunk)),
            want,
            "read newest first, {chunk}"
        );
    }
}
