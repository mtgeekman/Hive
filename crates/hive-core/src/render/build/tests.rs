use std::collections::HashMap;

use serde_json::{Value, json};

use super::*;
use crate::transcript::read::MAX_LINE;

fn envelope(kind: &str, uuid: &str, parent: Option<&str>) -> Value {
    json!({
        "type": kind, "uuid": uuid, "parentUuid": parent, "isSidechain": false,
        "timestamp": format!("2026-10-18T10:00:00.000Z#{uuid}"), "cwd": "E:\\p",
        "version": "2.1.296", "sessionId": "s"
    })
}

fn extend(mut base: Value, fields: Value) -> Value {
    for (k, v) in fields.as_object().unwrap() {
        base[k] = v.clone();
    }
    base
}

fn prompt(uuid: &str, parent: Option<&str>, text: &str) -> Value {
    extend(
        envelope("user", uuid, parent),
        json!({"message": {"role": "user", "content": text}}),
    )
}

fn reply(uuid: &str, parent: &str, msg: &str, blocks: Value) -> Value {
    extend(
        envelope("assistant", uuid, Some(parent)),
        json!({"message": {"id": msg, "model": "claude-haiku-5-5", "role": "assistant", "content": blocks}}),
    )
}

fn text(t: &str) -> Value {
    json!({"type": "text", "text": t})
}

fn tool(id: &str, name: &str) -> Value {
    json!({"type": "tool_use", "id": id, "name": name, "input": {"command": "ls"}})
}

fn result(uuid: &str, parent: &str, source: &str, tool_id: &str, out: &str) -> Value {
    extend(
        envelope("user", uuid, Some(parent)),
        json!({
            "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": tool_id, "content": out}]},
            "sourceToolAssistantUUID": source
        }),
    )
}

fn system(uuid: &str, parent: Option<&str>, subtype: &str, fields: Value) -> Value {
    extend(
        extend(
            envelope("system", uuid, parent),
            json!({"subtype": subtype, "level": "info"}),
        ),
        fields,
    )
}

fn attachment(uuid: &str, parent: &str, body: Value) -> Value {
    extend(
        envelope("attachment", uuid, Some(parent)),
        json!({"attachment": body}),
    )
}

/// One session exercising every rule: a later duplicate, parallel tool calls, a rewind, a
/// compaction, a slash command with output, API retries, a queued prompt, hidden lines, a
/// title written twice and a line that is not JSON.
fn session() -> Vec<String> {
    let lines = vec![
        json!({"type": "queue-operation", "operation": "enqueue", "sessionId": "s"}),
        prompt("p1", None, "hello"),
        reply(
            "a1",
            "p1",
            "m1",
            json!([{"type": "thinking", "thinking": "hmm"}, text("hi")]),
        ),
        reply("a2", "a1", "m1", json!([tool("t1", "Bash")])),
        reply("a3", "a2", "m1", json!([tool("t2", "Read")])),
        result("r1", "a2", "a2", "t1", "out one"),
        result("r2", "a3", "a3", "t2", "out two"),
        reply("a4", "r2", "m2", json!([text("done")])),
        json!({"type": "custom-title", "customTitle": "First", "sessionId": "s"}),
        prompt("p2", Some("a4"), "second"),
        reply("a5", "p2", "m3", json!([text("x")])),
        prompt("p3", Some("a4"), "second, edited"),
        reply("a6", "p3", "m4", json!([text("y")])),
        system(
            "b1",
            None,
            "compact_boundary",
            json!({"logicalParentUuid": "a6", "compactMetadata": {"trigger": "manual"}}),
        ),
        extend(
            prompt("s1", Some("b1"), "Summary of before"),
            json!({"isCompactSummary": true}),
        ),
        prompt(
            "c1",
            Some("s1"),
            "<command-name>/model</command-name>\n<command-message>model</command-message>\n<command-args>haiku</command-args>",
        ),
        prompt(
            "o1",
            Some("c1"),
            "<local-command-stdout>Set model to haiku</local-command-stdout>",
        ),
        system(
            "e1",
            Some("o1"),
            "api_error",
            json!({"level": "error", "error": {"message": "overloaded"}, "retryAttempt": 1, "maxRetries": 10}),
        ),
        system(
            "e2",
            Some("o1"),
            "api_error",
            json!({"level": "error", "error": {"message": "overloaded"}, "retryAttempt": 2, "maxRetries": 10}),
        ),
        reply("a7", "o1", "m5", json!([text("ok")])),
        attachment(
            "q1",
            "a7",
            json!({"type": "queued_command", "prompt": "and this", "commandMode": "prompt"}),
        ),
        attachment("h1", "q1", json!({"type": "total_tokens_reminder"})),
        extend(
            prompt(
                "x1",
                Some("h1"),
                "<system-reminder>injected</system-reminder>",
            ),
            json!({"isMeta": true}),
        ),
        prompt("p1", None, "HELLO, a later copy"),
        reply("a8", "x1", "m6", json!([text("end")])),
        json!({"type": "custom-title", "customTitle": "Second", "sessionId": "s"}),
    ];
    let mut out: Vec<String> = lines
        .iter()
        .map(|l| serde_json::to_string(l).unwrap())
        .collect();
    out.push("{\"type\":\"user\"".into());
    out
}

/// The file: lines joined, each ending in a newline, and every line's start offset.
fn file(lines: &[String]) -> (Vec<u8>, Vec<usize>) {
    let mut data = Vec::new();
    let mut starts = Vec::new();
    for line in lines {
        starts.push(data.len());
        data.extend_from_slice(line.as_bytes());
        data.push(b'\n');
    }
    starts.push(data.len());
    (data, starts)
}

fn chunk(data: &[u8], from: usize, to: usize) -> Chunk {
    Chunk::split(from as u64, data[from..to].to_vec(), MAX_LINE)
}

/// Items as the UI would hold them after applying every change, in position order.
#[derive(Default)]
struct Ui {
    items: HashMap<String, Item>,
}

impl Ui {
    fn apply(&mut self, changes: Vec<Change>) {
        for change in changes {
            match change {
                Change::Upsert { item } => {
                    self.items.insert(item.id.clone(), item);
                }
                Change::Remove { id } => {
                    assert!(
                        self.items.remove(&id).is_some(),
                        "removed {id}, never inserted"
                    );
                }
            }
        }
    }

    fn list(&self) -> Vec<Item> {
        let mut items: Vec<Item> = self.items.values().cloned().collect();
        items.sort_by_key(|i| i.pos);
        items
    }
}

/// Reads `lines` in the given chunks (each a range of line indexes), in that order, then marks
/// the file complete; checks the UI's copy matches the model after every step.
fn read_in(lines: &[String], chunks: &[(usize, usize)]) -> Transcript {
    let (data, starts) = file(lines);
    let mut t = Transcript::new();
    let mut ui = Ui::default();
    for &(from, to) in chunks {
        ui.apply(t.add(&chunk(&data, starts[from], starts[to])));
        assert_eq!(ui.list(), t.items(), "after lines {from}..{to}");
    }
    ui.apply(t.set_complete());
    assert_eq!(ui.list(), t.items(), "after completion");
    t
}

fn forward(lines: &[String]) -> Transcript {
    read_in(lines, &[(0, lines.len())])
}

fn summary(t: &Transcript) -> Vec<String> {
    t.items()
        .iter()
        .map(|item| {
            let flag = if item.abandoned { " (abandoned)" } else { "" };
            let what = match &item.body {
                ItemBody::Prompt(p) => format!(
                    "prompt {:?}{}",
                    p.text,
                    if p.queued { " queued" } else { "" }
                ),
                ItemBody::Reply(r) => {
                    let blocks: Vec<String> = r
                        .blocks
                        .iter()
                        .map(|b| match b {
                            ReplyBlock::Text { text } => format!("text {text:?}"),
                            ReplyBlock::Thinking { text } => format!("thinking {text:?}"),
                            ReplyBlock::Tool(call) => format!(
                                "tool {} -> {:?}",
                                call.name,
                                call.result.as_ref().map(|o| o.text.text.as_str())
                            ),
                            ReplyBlock::Fallback { from, to } => {
                                format!("fallback {from:?} {to:?}")
                            }
                            ReplyBlock::Unknown { block_type } => format!("unknown {block_type:?}"),
                        })
                        .collect();
                    format!("reply [{}]", blocks.join(", "))
                }
                ItemBody::Command(c) => format!(
                    "command {} {} -> {:?}",
                    c.name,
                    c.args,
                    c.output.as_ref().map(|o| o.text.as_str())
                ),
                ItemBody::Compaction(c) => format!("compaction {:?} {:?}", c.trigger, c.summary),
                ItemBody::Notice(n) => format!("notice {} {:?} x{}", n.subtype, n.text, n.count),
                ItemBody::Unreadable(u) => {
                    format!("unreadable {}", u.reason.split(':').next().unwrap())
                }
            };
            format!("{}: {what}{flag}", item.id)
        })
        .collect()
}

#[test]
fn a_session_read_forwards() {
    let lines = session();
    let (_, starts) = file(&lines);
    let t = forward(&lines);
    let unreadable = format!("offset:{}: unreadable not JSON", starts[lines.len() - 1]);
    assert_eq!(
        summary(&t),
        [
            "line:p1: prompt \"hello\"",
            "reply:m1: reply [thinking \"hmm\", text \"hi\", tool Bash -> Some(\"out one\"), tool Read -> Some(\"out two\")]",
            "reply:m2: reply [text \"done\"]",
            "line:p2: prompt \"second\" (abandoned)",
            "reply:m3: reply [text \"x\"] (abandoned)",
            "line:p3: prompt \"second, edited\"",
            "reply:m4: reply [text \"y\"]",
            "compaction:b1: compaction Some(\"manual\") Some(\"Summary of before\")",
            "command:c1: command /model haiku -> Some(\"Set model to haiku\")",
            "retries:o1: notice api_error \"overloaded (retry 2 of 10)\" x2",
            "reply:m5: reply [text \"ok\"]",
            "line:q1: prompt \"and this\" queued",
            "reply:m6: reply [text \"end\"]",
            unreadable.as_str(),
        ]
    );
    assert_eq!(t.messages(), 8);
    assert_eq!(t.meta().custom_title(), Some("Second"));
    let d = t.diagnostics();
    assert_eq!((d.duplicates, d.unreadable, d.lines), (1, 1, 27));
    assert_eq!(d.hidden.get("attachment: total_tokens_reminder"), Some(&1));
    assert_eq!(d.hidden.get("user: isMeta"), Some(&1));
}

#[test]
fn every_two_chunk_split_read_newest_first_gives_the_same_model() {
    let lines = session();
    let expected = summary(&forward(&lines));
    for k in 1..lines.len() {
        let t = read_in(&lines, &[(k, lines.len()), (0, k)]);
        assert_eq!(summary(&t), expected, "split at line {k}");
    }
}

#[test]
fn one_line_per_chunk_newest_first_gives_the_same_model() {
    let lines = session();
    let expected = summary(&forward(&lines));
    let chunks: Vec<(usize, usize)> = (0..lines.len()).rev().map(|i| (i, i + 1)).collect();
    assert_eq!(summary(&read_in(&lines, &chunks)), expected);
}

#[test]
fn history_then_growth_gives_the_same_model() {
    let lines = session();
    let expected = summary(&forward(&lines));
    for (tail, growth) in [(10, 20), (5, 15), (20, 24)] {
        let t = read_in(&lines, &[(tail, growth), (0, tail), (growth, lines.len())]);
        assert_eq!(
            summary(&t),
            expected,
            "tail from {tail}, growth from {growth}"
        );
    }
}

#[test]
fn the_first_copy_of_a_duplicate_wins_even_when_read_second() {
    let lines = session();
    let (data, starts) = file(&lines);
    let mut t = Transcript::new();
    let newest = t.add(&chunk(&data, starts[20], starts[lines.len()]));
    let copy = newest
        .iter()
        .find_map(|c| match c {
            Change::Upsert { item } if item.id == "line:p1" => Some(item.clone()),
            _ => None,
        })
        .expect("the later copy shows until the earlier one is read");
    assert!(matches!(copy.body, ItemBody::Prompt(ref p) if p.text == "HELLO, a later copy"));
    let older = t.add(&chunk(&data, starts[0], starts[20]));
    let replaced = older
        .iter()
        .find_map(|c| match c {
            Change::Upsert { item } if item.id == "line:p1" => Some(item.clone()),
            _ => None,
        })
        .expect("the earlier copy replaces it");
    assert!(matches!(replaced.body, ItemBody::Prompt(ref p) if p.text == "hello"));
    assert_eq!(replaced.pos, starts[1] as u64);
}

#[test]
fn a_tool_result_read_before_its_call_attaches_once_the_call_is_read() {
    let lines = session();
    let (data, starts) = file(&lines);
    let mut t = Transcript::new();
    t.add(&chunk(&data, starts[5], starts[lines.len()]));
    let older = t.add(&chunk(&data, starts[0], starts[5]));
    let m1 = older
        .iter()
        .find_map(|c| match c {
            Change::Upsert { item } if item.id == "reply:m1" => Some(item.clone()),
            _ => None,
        })
        .unwrap();
    let ItemBody::Reply(r) = m1.body else {
        panic!()
    };
    assert!(
        r.blocks
            .iter()
            .all(|b| !matches!(b, ReplyBlock::Tool(c) if c.result.is_none()))
    );
}

#[test]
fn growth_reports_only_what_changed() {
    let lines = session();
    let (data, starts) = file(&lines);
    let mut t = Transcript::new();
    t.add(&chunk(&data, starts[0], starts[5]));
    let changes = t.add(&chunk(&data, starts[5], starts[6]));
    let ids: Vec<&str> = changes
        .iter()
        .map(|c| match c {
            Change::Upsert { item } => item.id.as_str(),
            Change::Remove { id } => id.as_str(),
        })
        .collect();
    assert_eq!(
        ids,
        ["reply:m1"],
        "a result changes only the reply holding its call"
    );
}

#[test]
fn an_unresolved_boundary_continues_from_the_last_message_once_complete() {
    let lines: Vec<String> = [
        prompt("p1", None, "one"),
        reply("a1", "p1", "m1", json!([text("1")])),
        prompt("p2", Some("a1"), "dropped"),
        prompt("p3", Some("a1"), "kept"),
        reply("a3", "p3", "m3", json!([text("3")])),
        system(
            "b1",
            None,
            "compact_boundary",
            json!({"logicalParentUuid": "gone"}),
        ),
        extend(
            prompt("s1", Some("b1"), "summary"),
            json!({"isCompactSummary": true}),
        ),
        reply("a4", "s1", "m4", json!([text("4")])),
    ]
    .iter()
    .map(|l| serde_json::to_string(l).unwrap())
    .collect();
    let (data, starts) = file(&lines);
    let mut t = Transcript::new();
    let mut ui = Ui::default();
    ui.apply(t.add(&chunk(&data, 0, starts[lines.len()])));
    let abandoned = |items: &[Item]| {
        items
            .iter()
            .filter(|i| i.abandoned)
            .map(|i| i.id.clone())
            .collect::<Vec<_>>()
    };
    assert!(
        abandoned(&t.items()).is_empty(),
        "before the file is complete nothing is judged"
    );
    ui.apply(t.set_complete());
    assert_eq!(abandoned(&t.items()), ["line:p2"]);
    assert_eq!(ui.list(), t.items());
}

#[test]
fn a_reply_withdrawn_by_a_model_fallback_is_abandoned() {
    let lines: Vec<String> = [
        prompt("p1", None, "q"),
        reply("a1", "p1", "m1", json!([text("refused")])),
        system(
            "f1",
            Some("a1"),
            "model_refusal_fallback",
            json!({"content": "retrying on another model", "retractedMessageUuids": ["a1"]}),
        ),
        reply("a2", "f1", "m2", json!([text("answer")])),
    ]
    .iter()
    .map(|l| serde_json::to_string(l).unwrap())
    .collect();
    let t = forward(&lines);
    assert_eq!(
        summary(&t),
        [
            "line:p1: prompt \"q\"",
            "reply:m1: reply [text \"refused\"] (abandoned)",
            "line:f1: notice model_refusal_fallback \"retrying on another model\" x1",
            "reply:m2: reply [text \"answer\"]",
        ]
    );
}

#[test]
fn task_notifications_hook_errors_and_attachments_in_prompts() {
    let lines: Vec<String> = [
        extend(
            envelope("user", "p1", None),
            json!({"message": {"role": "user", "content": [
                {"type": "text", "text": "look"},
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAAA"}}
            ]}}),
        ),
        prompt("n1", Some("p1"), "<task-notification>\n<task-id>b1</task-id>\n<summary>Background command finished</summary>\n</task-notification>"),
        system("h1", Some("n1"), "stop_hook_summary", json!({"hookErrors": ["bad"], "hookCount": 1})),
        system("h2", Some("h1"), "stop_hook_summary", json!({"hookErrors": [], "hookCount": 1})),
    ]
    .iter()
    .map(|l| serde_json::to_string(l).unwrap())
    .collect();
    let t = forward(&lines);
    assert_eq!(
        summary(&t),
        [
            "line:p1: prompt \"look\"",
            "line:n1: notice task \"Background command finished\" x1",
            "line:h1: notice stop_hook_summary \"1 stop hook error(s)\" x1",
        ]
    );
    let ItemBody::Prompt(p) = &t.items()[0].body else {
        panic!()
    };
    assert_eq!(p.attachments.len(), 1);
    assert_eq!(
        (
            p.attachments[0].kind.as_str(),
            p.attachments[0].source.block
        ),
        ("image", 1)
    );
}

#[test]
fn tool_payloads_are_cut_to_a_preview_that_points_at_the_whole() {
    let big = "é".repeat(PREVIEW_BYTES);
    let lines: Vec<String> = [
        prompt("p1", None, "go"),
        reply("a1", "p1", "m1", json!([tool("t1", "Bash")])),
        result("r1", "a1", "a1", "t1", &big),
    ]
    .iter()
    .map(|l| serde_json::to_string(l).unwrap())
    .collect();
    let (_, starts) = file(&lines);
    let t = forward(&lines);
    let ItemBody::Reply(r) = &t.items()[1].body else {
        panic!()
    };
    let ReplyBlock::Tool(call) = &r.blocks[0] else {
        panic!()
    };
    let out = &call.result.as_ref().unwrap().text;
    assert!(out.text.len() <= PREVIEW_BYTES && out.text.len() > PREVIEW_BYTES - 2);
    assert_eq!(out.full_len, big.len() as u64);
    assert_eq!(out.source.offset, starts[2] as u64);
    assert_eq!(out.source.len, (starts[3] - starts[2] - 1) as u64);
    assert_eq!(call.input.text, "{\"command\":\"ls\"}");
    assert_eq!(call.input.source.offset, starts[1] as u64);
}

#[test]
fn too_long_and_unreadable_lines_become_items() {
    let mut c = chunk(b"not json\n", 0, 9);
    c.too_long.push((100, 20_000_000));
    let mut t = Transcript::new();
    t.add(&c);
    assert_eq!(
        summary(&t),
        [
            "offset:0: unreadable not JSON",
            "offset:100: unreadable longer than 16 MiB"
        ]
    );
    assert_eq!(
        (t.diagnostics().too_long, t.diagnostics().unreadable),
        (1, 1)
    );
}

#[test]
fn before_pages_back_from_an_offset_in_file_order() {
    let t = forward(&session());
    let all = t.items();
    assert!(all.len() >= 4, "{}", all.len());
    let last = &all[all.len() - 1];
    let page = t.before(last.pos, 2);
    assert_eq!(page, all[all.len() - 3..all.len() - 1]);
    assert_eq!(t.before(all[0].pos, 5), [], "nothing before the first item");
    assert_eq!(
        t.before(u64::MAX, all.len() + 10),
        all,
        "a page larger than the rest"
    );
}
