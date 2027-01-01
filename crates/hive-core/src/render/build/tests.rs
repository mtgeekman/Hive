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
                ItemBody::Handback(h) => format!("handback {:?} -> {:?}", h.agent, h.call),
                ItemBody::Background(b) => format!("background {:?}", b.text),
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

/// An Agent call starting `subagent` to do `description`.
fn agent(id: &str, description: &str) -> Value {
    json!({"type": "tool_use", "id": id, "name": "Agent",
           "input": {"description": description, "subagent_type": "Explore", "prompt": "go"}})
}

/// An Agent call's result naming the subagent it started (`agentId`), run in place or launched.
fn agent_result(uuid: &str, parent: &str, tool_id: &str, agent: &str, launched: bool) -> Value {
    let status = if launched {
        "async_launched"
    } else {
        "completed"
    };
    extend(
        result(
            uuid,
            parent,
            parent,
            tool_id,
            "This agent's report was delivered to you as a message.",
        ),
        json!({"toolUseResult": {"status": status, "isAsync": launched, "agentId": agent, "description": "d"}}),
    )
}

/// A subagent's hand-back as the CLI files it (2.1.280 to 2.1.305, the user's transcripts): a
/// queued message from a peer whose body frames the report, every line indented two spaces;
/// `origin` adds to or replaces the origin's fields.
fn handback(uuid: &str, parent: &str, agent: &str, report: &str, origin: Value) -> Value {
    let framed: Vec<String> = report.split('\n').map(|l| format!("  {l}")).collect();
    let body = format!(
        "[Subagent hand-back] The text below is the final report of a subagent this session delegated to. The report follows:\n{}",
        framed.join("\n")
    );
    let base = json!({"kind": "peer", "from": agent, "senderTaskId": agent, "name": "Explore",
                      "body": body, "handback": true});
    attachment(
        uuid,
        parent,
        json!({"type": "queued_command", "commandMode": "prompt", "isMeta": true,
               "prompt": format!("<agent-message from=\"{agent}\">\n{body}\n</agent-message>"),
               "source_uuid": format!("src-{uuid}"), "origin": extend(base, origin)}),
    )
}

/// A subagent run in place and one launched in the background, each handing back; the first
/// resumed and handing back again; a hand-back whose call is not in the file; and a later copy
/// of a hand-back.
fn handbacks() -> Vec<String> {
    [
        prompt("p1", None, "look into it"),
        reply("a1", "p1", "m1", json!([agent("t1", "map callers")])),
        agent_result("r1", "a1", "t1", "ag1", false),
        reply("a2", "r1", "m2", json!([agent("t2", "run the tests")])),
        agent_result("r2", "a2", "t2", "ag2", true),
        handback("h1", "r2", "ag1", "Found 3 callers.\n\n- one", json!({})),
        reply("a3", "h1", "m3", json!([text("ok")])),
        handback(
            "h2",
            "a3",
            "ag2",
            "ignored",
            json!({"handbackReportText": "All 40 pass."}),
        ),
        handback("h3", "h2", "ag9", "From elsewhere.", json!({"name": null})),
        handback("h4", "h3", "ag1", "Second report.", json!({})),
        reply("a4", "h4", "m4", json!([text("end")])),
        // A later copy of the first hand-back: the first copy wins.
        handback("h1", "a4", "ag1", "Found 3 callers.\n\n- one", json!({})),
    ]
    .iter()
    .map(|l| serde_json::to_string(l).unwrap())
    .collect()
}

/// The summary, with each tool call's reports and each hand-back's item.
fn reported(t: &Transcript) -> Vec<String> {
    t.items()
        .iter()
        .map(|item| match &item.body {
            ItemBody::Reply(r) => {
                let calls: Vec<String> = r
                    .blocks
                    .iter()
                    .filter_map(|b| match b {
                        ReplyBlock::Tool(call) => Some(format!(
                            "{} {:?}",
                            call.id,
                            call.reports
                                .iter()
                                .map(|r| r.text.as_str())
                                .collect::<Vec<_>>()
                        )),
                        _ => None,
                    })
                    .collect();
                format!("{}: {}", item.id, calls.join(", "))
            }
            ItemBody::Handback(h) => format!(
                "{}: handback {:?} {:?} {:?} -> {:?}",
                item.id, h.agent, h.name, h.report, h.call
            ),
            ItemBody::Prompt(p) => format!("{}: prompt {:?}", item.id, p.text),
            _ => format!("{}: other", item.id),
        })
        .collect()
}

#[test]
fn a_handback_is_its_calls_report_never_a_prompt() {
    let t = forward(&handbacks());
    assert_eq!(
        reported(&t),
        [
            "line:p1: prompt \"look into it\"",
            "reply:m1: t1 [\"Found 3 callers.\\n\\n- one\", \"Second report.\"]",
            "reply:m2: t2 [\"All 40 pass.\"]",
            "line:h1: handback Some(\"ag1\") Some(\"Explore\") \"Found 3 callers.\\n\\n- one\" -> Some(\"t1\")",
            "reply:m3: ",
            "line:h2: handback Some(\"ag2\") Some(\"Explore\") \"All 40 pass.\" -> Some(\"t2\")",
            "line:h3: handback Some(\"ag9\") None \"From elsewhere.\" -> None",
            "line:h4: handback Some(\"ag1\") Some(\"Explore\") \"Second report.\" -> Some(\"t1\")",
            "reply:m4: ",
        ]
    );
    assert_eq!(
        t.messages(),
        5,
        "a hand-back is not one of the user's messages"
    );
    let ItemBody::Reply(r) = &t.items()[1].body else {
        panic!()
    };
    let ReplyBlock::Tool(call) = &r.blocks[0] else {
        panic!()
    };
    assert_eq!(
        call.reports
            .iter()
            .map(|r| r.time.as_deref())
            .collect::<Vec<_>>(),
        [
            Some("2026-10-18T10:00:00.000Z#h1"),
            Some("2026-10-18T10:00:00.000Z#h4")
        ]
    );
}

#[test]
fn every_split_files_a_handback_with_its_call() {
    let lines = handbacks();
    let expected = reported(&forward(&lines));
    for k in 1..lines.len() {
        let t = read_in(&lines, &[(k, lines.len()), (0, k)]);
        assert_eq!(reported(&t), expected, "split at line {k}");
    }
    let chunks: Vec<(usize, usize)> = (0..lines.len()).rev().map(|i| (i, i + 1)).collect();
    assert_eq!(
        reported(&read_in(&lines, &chunks)),
        expected,
        "a line at a time"
    );
    for at in 1..lines.len() {
        let t = read_in(&lines, &[(0, at), (at, lines.len())]);
        assert_eq!(reported(&t), expected, "growth from line {at}");
    }
}

#[test]
fn a_handback_read_as_growth_changes_its_calls_reply() {
    let lines = handbacks();
    let (data, starts) = file(&lines);
    let mut t = Transcript::new();
    t.add(&chunk(&data, starts[0], starts[5]));
    let changes = t.add(&chunk(&data, starts[5], starts[6]));
    let mut ids: Vec<&str> = changes
        .iter()
        .map(|c| match c {
            Change::Upsert { item } => item.id.as_str(),
            Change::Remove { id } => id.as_str(),
        })
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, ["line:h1", "reply:m1"]);
}

#[test]
fn a_handback_names_its_call_only_once_the_call_is_read() {
    let lines = handbacks();
    let (data, starts) = file(&lines);
    let mut t = Transcript::new();
    // The result and everything after it first; the call's reply after.
    t.add(&chunk(&data, starts[2], starts[lines.len()]));
    let h1 = |t: &Transcript| {
        reported(t)
            .into_iter()
            .find(|l| l.starts_with("line:h1"))
            .unwrap()
    };
    assert!(h1(&t).ends_with("-> None"), "{}", h1(&t));
    t.add(&chunk(&data, starts[0], starts[2]));
    assert!(h1(&t).ends_with("-> Some(\"t1\")"), "{}", h1(&t));
}

#[test]
fn the_earliest_result_naming_a_subagent_is_the_call_that_started_it() {
    let mut lines = handbacks();
    // A later call whose result names the same subagent (a resumed one, say).
    lines.extend(
        [
            reply("a5", "a4", "m5", json!([agent("t5", "go on")])),
            agent_result("r5", "a5", "t5", "ag1", false),
        ]
        .iter()
        .map(|l| serde_json::to_string(l).unwrap()),
    );
    let n = lines.len();
    for chunks in [
        vec![(0, n)],
        vec![(n - 1, n), (0, n - 1)],
        vec![(3, n), (0, 3)],
    ] {
        let t = read_in(&lines, &chunks);
        let calls = reported(&t);
        assert!(
            calls.contains(&"reply:m5: t5 []".to_owned()),
            "{chunks:?}: {calls:?}"
        );
        assert!(
            calls.iter().any(|l| l.starts_with("reply:m1: t1 [\"Found")),
            "{chunks:?}: {calls:?}"
        );
    }
}

/// A task notification the CLI queued while the session was busy, as 2.1.281 to 2.1.305 write
/// it (1,027 in the user's transcripts, 2026-10-23; the newer ones say `origin.kind:
/// "task-notification"`).
fn queued_notification(uuid: &str, parent: &str, tool_id: &str, status: &str) -> Value {
    attachment(
        uuid,
        parent,
        json!({"type": "queued_command", "commandMode": "task-notification",
               "prompt": format!("<task-notification>\n<task-id>b1</task-id>\n<tool-use-id>{tool_id}</tool-use-id>\n<status>{status}</status>\n<summary>Background command finished</summary>\n</task-notification>"),
               "source_uuid": format!("src-{uuid}"),
               "origin": {"kind": "task-notification", "producer": "session-task"}}),
    )
}

#[test]
fn a_queued_task_notification_is_a_notice_that_ends_its_job() {
    let background = json!({"type": "tool_use", "id": "t1", "name": "Bash",
                            "input": {"command": "cargo test", "run_in_background": true}});
    let lines: Vec<String> = [
        prompt("p1", None, "run them"),
        reply("a1", "p1", "m1", json!([background])),
        extend(
            result(
                "r1",
                "a1",
                "a1",
                "t1",
                "Command running in background with ID: b1",
            ),
            json!({"toolUseResult": {"backgroundTaskId": "b1"}}),
        ),
        reply("a2", "r1", "m2", json!([text("started")])),
        queued_notification("n1", "a2", "t1", "completed"),
        reply("a3", "n1", "m3", json!([text("done")])),
    ]
    .iter()
    .map(|l| serde_json::to_string(l).unwrap())
    .collect();
    let t = forward(&lines);
    assert_eq!(
        summary(&t)[3],
        "line:n1: notice task \"Background command finished\" x1"
    );
    let ItemBody::Reply(r) = &t.items()[1].body else {
        panic!()
    };
    let ReplyBlock::Tool(call) = &r.blocks[0] else {
        panic!()
    };
    assert_eq!(
        (call.job.as_deref(), call.job_state.as_deref()),
        (Some("shell"), Some("done"))
    );
    assert_eq!(
        t.messages(),
        4,
        "the notification is not one of the user's messages"
    );
}

/// A task notification naming its tasks only (`<task-id>`, no `<tool-use-id>`), as a new CLI
/// process writes for the background work the one before it left behind (2.1.346, the user's
/// LibrarianSimulator session, 2026-12-19; 2.1.209 to 2.1.311 grouped several in one).
fn orphan_notice(uuid: &str, parent: &str, tasks: &[&str], status: Option<&str>) -> Value {
    let ids: String = tasks
        .iter()
        .map(|t| format!("<task-id>{t}</task-id>\n"))
        .collect();
    let status = status
        .map(|s| format!("<status>{s}</status>\n"))
        .unwrap_or_default();
    prompt(
        uuid,
        Some(parent),
        &format!(
            "<task-notification>\n{ids}{status}<summary>Background agent \"d\" didn't finish before the previous session ended</summary>\n</task-notification>"
        ),
    )
}

/// The job state of the tool call `id`, as its row and the right panel's list have it.
fn job_states(t: &Transcript, id: &str) -> (String, String) {
    let row = t
        .items()
        .iter()
        .find_map(|item| match &item.body {
            ItemBody::Reply(r) => r.blocks.iter().find_map(|b| match b {
                ReplyBlock::Tool(call) if call.id == id => call.job_state.clone(),
                _ => None,
            }),
            _ => None,
        })
        .unwrap();
    let listed = t
        .facts()
        .jobs
        .into_iter()
        .find(|j| j.id == id)
        .unwrap()
        .state;
    (row, listed)
}

#[test]
fn a_stop_notice_naming_only_its_task_ends_the_subagent_it_started() {
    let mut lines = vec![
        prompt("p1", None, "go"),
        reply("a1", "p1", "m1", json!([agent("t1", "shelver spot")])),
        agent_result("r1", "a1", "t1", "ag1", true),
        reply("a2", "r1", "m2", json!([text("started")])),
        orphan_notice("n1", "a2", &["ag1"], Some("stopped")),
        reply("a3", "n1", "m3", json!([text("noted")])),
    ];
    let text = |lines: &[Value]| -> Vec<String> {
        lines
            .iter()
            .map(|l| serde_json::to_string(l).unwrap())
            .collect()
    };
    let stopped = ("stopped".to_owned(), "stopped".to_owned());
    assert_eq!(job_states(&forward(&text(&lines)), "t1"), stopped);
    // Read in two parts, the notice in the second: the call's row is told.
    let t = read_in(&text(&lines), &[(0, 4), (4, 6)]);
    assert_eq!(job_states(&t, "t1"), stopped);
    // A later copy of the notice read first, then the history: the earlier copy takes over.
    let mut copied = lines.clone();
    copied.push(orphan_notice("n1", "a3", &["ag1"], Some("stopped")));
    let t = read_in(&text(&copied), &[(6, 7), (0, 6)]);
    assert_eq!(job_states(&t, "t1"), stopped);
    // After a notice naming the call ("is waiting", completed), the newer one naming only its
    // task wins.
    let mut waited = lines.clone();
    waited.insert(4, queued_notification("w1", "a2", "t1", "completed"));
    waited[5] = orphan_notice("n1", "w1", &["ag1"], Some("stopped"));
    assert_eq!(job_states(&forward(&text(&waited)), "t1"), stopped);
    // A notice with no status ("is working again") ends nothing.
    lines[4] = orphan_notice("n1", "a2", &["ag1"], None);
    let started = ("started".to_owned(), "started".to_owned());
    assert_eq!(job_states(&forward(&text(&lines)), "t1"), started);
}

#[test]
fn a_subagent_resumed_after_a_stop_notice_naming_its_task_runs_again() {
    let send = json!({"type": "tool_use", "id": "t9", "name": "SendMessage",
                      "input": {"to": "ag1", "message": "carry on"}});
    let mut lines: Vec<Value> = vec![
        prompt("p1", None, "go"),
        reply("a1", "p1", "m1", json!([agent("t1", "shelver spot")])),
        agent_result("r1", "a1", "t1", "ag1", true),
        orphan_notice("n1", "r1", &["ag1"], Some("stopped")),
        reply("a2", "n1", "m2", json!([send])),
        extend(
            result("r2", "a2", "a2", "t9", "Agent resumed"),
            json!({"toolUseResult": {"success": true, "resumedAgentId": "ag1"}}),
        ),
    ];
    let text = |lines: &[Value]| -> Vec<String> {
        lines
            .iter()
            .map(|l| serde_json::to_string(l).unwrap())
            .collect()
    };
    let started = ("started".to_owned(), "started".to_owned());
    assert_eq!(job_states(&forward(&text(&lines)), "t1"), started);
    // Stopped again after the resume: that notice ends it.
    lines.push(orphan_notice("n2", "r2", &["ag1"], Some("stopped")));
    let stopped = ("stopped".to_owned(), "stopped".to_owned());
    assert_eq!(job_states(&forward(&text(&lines)), "t1"), stopped);
}

#[test]
fn a_grouped_stop_notice_ends_each_shell_it_names() {
    let bash = |id: &str| {
        json!({"type": "tool_use", "id": id, "name": "Bash",
               "input": {"command": "cargo test", "run_in_background": true}})
    };
    let launched = |uuid: &str, parent: &str, tool: &str, task: &str| {
        extend(
            result(uuid, parent, parent, tool, "Command running in background"),
            json!({"toolUseResult": {"backgroundTaskId": task}}),
        )
    };
    let lines: Vec<String> = [
        prompt("p1", None, "run them"),
        reply("a1", "p1", "m1", json!([bash("t1"), bash("t2")])),
        launched("r1", "a1", "t1", "b1"),
        launched("r2", "r1", "t2", "b2"),
        reply("a2", "r2", "m2", json!([text("started")])),
        orphan_notice(
            "n1",
            "a2",
            &["b1", "b2", "__orphan_summary__:shell"],
            Some("stopped"),
        ),
    ]
    .iter()
    .map(|l| serde_json::to_string(l).unwrap())
    .collect();
    let t = forward(&lines);
    let stopped = ("stopped".to_owned(), "stopped".to_owned());
    assert_eq!(job_states(&t, "t1"), stopped);
    assert_eq!(job_states(&t, "t2"), stopped);
    // Read in two parts, the notice in the second: each shell's row is told.
    let t = read_in(&lines, &[(0, 5), (5, 6)]);
    assert_eq!(job_states(&t, "t2"), stopped);
}

#[test]
fn a_sessions_calls_are_listed_slim_in_order_with_their_times_and_sizes() {
    let t = forward(&session());
    let calls = t.calls();
    // The active branch's calls only: the rewound branch made none.
    assert_eq!(
        calls
            .iter()
            .map(|c| (c.id.as_str(), c.name.as_str(), c.item.as_str()))
            .collect::<Vec<_>>(),
        [("t1", "Bash", "reply:m1"), ("t2", "Read", "reply:m1")]
    );
    let bash = &calls[0];
    assert_eq!(bash.subject.as_deref(), Some("ls"));
    assert_eq!(
        (bash.started.as_deref(), bash.ended.as_deref()),
        (
            Some("2026-10-18T10:00:00.000Z#a2"),
            Some("2026-10-18T10:00:00.000Z#r1")
        )
    );
    assert_eq!(
        (bash.failed, bash.input_bytes, bash.output_bytes),
        (false, 16, Some(7))
    );
    assert_eq!(bash.job, None);
}

#[test]
fn a_call_without_its_result_is_listed_without_an_end() {
    let lines: Vec<String> = [
        prompt("p1", None, "go"),
        reply("a1", "p1", "m1", json!([tool("t1", "Bash")])),
    ]
    .iter()
    .map(|l| serde_json::to_string(l).unwrap())
    .collect();
    let t = forward(&lines);
    let calls = t.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        (calls[0].ended.as_deref(), calls[0].output_bytes),
        (None, None)
    );
}

#[test]
fn one_call_reads_whole_with_its_result_and_reports() {
    let t = forward(&handbacks());
    let call = t.call("t1").unwrap();
    assert_eq!(call.name, "Agent");
    assert!(call.result.is_some());
    assert_eq!(call.reports.len(), 2);
    assert_eq!(call.time.as_deref(), Some("2026-10-18T10:00:00.000Z#a1"));
    assert_eq!(t.call("t404"), None);
}

#[test]
fn a_failed_calls_record_carries_its_errors_first_line_and_only_a_failed_one() {
    let long = "x".repeat(400);
    let failed = |uuid: &str, parent: &str, tool_id: &str, text: &str| {
        extend(
            envelope("user", uuid, Some(parent)),
            json!({"message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": tool_id,
                               "content": text, "is_error": true}]}, "sourceToolAssistantUUID": parent}),
        )
    };
    let lines: Vec<String> = [
        prompt("p1", None, "go"),
        reply(
            "a1",
            "p1",
            "m1",
            json!([tool("t1", "Bash"), tool("t2", "Bash"), tool("t3", "Bash")]),
        ),
        failed(
            "r1",
            "a1",
            "t1",
            "Exit code 101\nerror[E0425]: cannot find value",
        ),
        failed("r2", "a1", "t2", &long),
        result("r3", "a1", "a1", "t3", "fine\nsecond line"),
    ]
    .iter()
    .map(|l| serde_json::to_string(l).unwrap())
    .collect();
    let calls = forward(&lines).calls();
    assert_eq!(calls[0].error.as_deref(), Some("Exit code 101"));
    let cut = calls[1].error.as_deref().unwrap();
    assert!(cut.chars().count() <= 200 && cut.ends_with('…'), "{cut}");
    assert_eq!(
        calls[2].error, None,
        "a call that did not fail carries none"
    );
}

/// A Skill call loading `name`.
fn skill(id: &str, name: &str) -> Value {
    json!({"type": "tool_use", "id": id, "name": "Skill", "input": {"skill": name}})
}

/// A skill's instructions as the CLI files them after the call's result: a hidden user line that
/// names the call (`sourceToolUseID`; 2.1.286 to 2.1.305, the user's transcripts).
fn instructions(uuid: &str, parent: &str, tool_id: &str, text: &str) -> Value {
    extend(
        envelope("user", uuid, Some(parent)),
        json!({"isMeta": true, "sourceToolUseID": tool_id,
               "message": {"role": "user", "content": [{"type": "text", "text": text}]}}),
    )
}

/// A skill loaded in the session, its turn working on (a message queued meanwhile joins it), and,
/// when `ended`, a prompt after it whose turn loads a second skill.
fn skill_session(ended: bool) -> Vec<String> {
    let mut lines = vec![
        prompt("p1", None, "reconcile the docs"),
        reply(
            "a1",
            "p1",
            "m1",
            json!([text("Loading it."), skill("s1", "doc-reconcile")]),
        ),
        result("r1", "a1", "a1", "s1", "Launching skill: doc-reconcile"),
        instructions(
            "i1",
            "r1",
            "s1",
            "Base directory for this skill: /skills/doc-reconcile\n\nRead every page.",
        ),
        reply("a2", "i1", "m2", json!([tool("t1", "Bash")])),
        result("r2", "a2", "a2", "t1", "ok"),
        attachment(
            "q1",
            "r2",
            json!({"type": "queued_command", "prompt": "and the wiki", "commandMode": "prompt"}),
        ),
        reply("a3", "q1", "m3", json!([text("Reconciled.")])),
    ];
    if ended {
        lines.push(prompt("p2", Some("a3"), "now review it"));
        lines.push(reply("a4", "p2", "m4", json!([skill("s2", "code-review")])));
        lines.push(result(
            "r3",
            "a4",
            "a4",
            "s2",
            "Launching skill: code-review",
        ));
        lines.push(instructions("i2", "r3", "s2", "Review the diff."));
        lines.push(reply("a5", "i2", "m5", json!([text("Reviewed.")])));
    }
    lines
        .iter()
        .map(|l| serde_json::to_string(l).unwrap())
        .collect()
}

fn turn_of(t: &Transcript, id: &str, from: Option<u64>) -> SkillTurn {
    match t.skill(id, from) {
        Some(Skill::Turn(turn)) => turn,
        other => panic!("{id}: {other:?}"),
    }
}

fn item_ids(items: &[Item]) -> Vec<&str> {
    items.iter().map(|i| i.id.as_str()).collect()
}

#[test]
fn an_in_session_skill_is_its_turns_items_with_its_instructions() {
    let lines = skill_session(true);
    let t = forward(&lines);
    let turn = turn_of(&t, "s1", None);
    assert_eq!(
        item_ids(&turn.items),
        ["reply:m1", "reply:m2", "line:q1", "reply:m3"]
    );
    assert!(turn.ended);
    let instructions = turn.instructions.unwrap();
    assert!(
        instructions.text.ends_with("Read every page."),
        "{instructions:?}"
    );
    // It points at its own line, to be read whole on demand.
    let (_, starts) = file(&lines);
    assert_eq!(instructions.source.offset, starts[3] as u64);
    // Not rows, and counted as hidden as before.
    assert_eq!(t.diagnostics().hidden.get("user: isMeta"), Some(&2));
    assert!(!item_ids(&t.items()).iter().any(|id| id.contains(":i")));
    // One rule with the right panel: the turn has ended, so has the skill; the next one's has not.
    let state = |id: &str| {
        let job = t.facts().jobs.into_iter().find(|j| j.id == id).unwrap();
        (job.kind, job.state)
    };
    assert_eq!(state("s1"), ("skill".into(), "done".into()));
    assert_eq!(state("s2"), ("skill".into(), "started".into()));
    // Each skill's instructions are its own.
    let second = turn_of(&t, "s2", None);
    assert_eq!(second.instructions.unwrap().text, "Review the diff.");
    assert_eq!(item_ids(&second.items), ["reply:m4", "reply:m5"]);
    assert!(!second.ended);
}

#[test]
fn a_prompt_typed_after_a_skill_ends_its_turn_even_when_edited_away_later() {
    let mut lines = skill_session(false);
    // The user typed a prompt, then went back and typed another in its place.
    for line in [
        prompt("p2", Some("a3"), "thanks"),
        reply("a4", "p2", "m4", json!([text("Welcome.")])),
        prompt("p3", Some("a3"), "thanks, edited"),
    ] {
        lines.push(serde_json::to_string(&line).unwrap());
    }
    let t = forward(&lines);
    assert!(summary(&t).iter().any(|s| s.contains("(abandoned)")));
    let turn = turn_of(&t, "s1", None);
    assert!(turn.ended);
    assert_eq!(
        item_ids(&turn.items),
        ["reply:m1", "reply:m2", "line:q1", "reply:m3"]
    );
}

#[test]
fn a_skill_whose_turn_goes_on_runs_to_the_end_and_reads_on_from_an_item() {
    let t = forward(&skill_session(false));
    let turn = turn_of(&t, "s1", None);
    assert!(!turn.ended);
    assert_eq!(turn.items.len(), 4);
    let job = t.facts().jobs.into_iter().find(|j| j.id == "s1").unwrap();
    assert_eq!(job.state, "started");
    // Read on from the item it last had (which may have grown): that one and every later one.
    let more = turn_of(&t, "s1", Some(turn.items[2].pos));
    assert_eq!(item_ids(&more.items), ["line:q1", "reply:m3"]);
    assert!(more.instructions.is_some());
}

#[test]
fn every_split_finds_a_skills_turn_and_instructions() {
    let lines = skill_session(true);
    let whole = forward(&lines);
    let expected = turn_of(&whole, "s1", None);
    for cut in 1..lines.len() {
        let t = read_in(&lines, &[(cut, lines.len()), (0, cut)]);
        assert_eq!(turn_of(&t, "s1", None), expected, "split at {cut}");
    }
    let t = read_in(
        &lines,
        &(0..lines.len())
            .rev()
            .map(|i| (i, i + 1))
            .collect::<Vec<_>>(),
    );
    assert_eq!(
        turn_of(&t, "s1", None),
        expected,
        "one line a chunk, newest first"
    );
}

#[test]
fn a_forked_skill_names_its_fork_and_other_calls_are_no_skills() {
    let lines: Vec<String> = [
        prompt("p1", None, "review it"),
        reply(
            "a1",
            "p1",
            "m1",
            json!([skill("s1", "review"), tool("t1", "Bash")]),
        ),
        extend(
            result("r1", "a1", "a1", "s1", "The review found nothing."),
            json!({"toolUseResult": {"success": true, "commandName": "review", "status": "forked",
                                     "agentId": "ag9", "result": "The review found nothing."}}),
        ),
        result("r2", "a1", "a1", "t1", "ok"),
    ]
    .iter()
    .map(|l| serde_json::to_string(l).unwrap())
    .collect();
    let t = forward(&lines);
    assert_eq!(
        t.skill("s1", None),
        Some(Skill::Forked {
            agent: "ag9".into()
        })
    );
    assert_eq!(t.skill("t1", None), None, "a Bash call is no skill");
    assert_eq!(t.skill("t404", None), None, "a call not read");
}

/// Item 72: a forked skill's job ends with its fork, though the turn goes on.
#[test]
fn a_forked_skills_job_is_done_when_its_result_is_read() {
    let line = |l: Value| serde_json::to_string(&l).unwrap();
    let mut lines = vec![
        line(prompt("p1", None, "review it")),
        line(reply("a1", "p1", "m1", json!([skill("s1", "review")]))),
    ];
    let job_of = |lines: &[String]| {
        let jobs = forward(lines).facts().jobs;
        jobs.into_iter().find(|j| j.id == "s1").unwrap()
    };
    let running = job_of(&lines);
    assert_eq!((running.state.as_str(), running.ended), ("started", None));
    lines.push(line(extend(
        result("r1", "a1", "a1", "s1", "Nothing found."),
        json!({"timestamp": "2026-10-31T10:00:00.000Z",
               "toolUseResult": {"success": true, "commandName": "review", "status": "forked",
                                 "agentId": "ag9", "result": "Nothing found."}}),
    )));
    let ended = job_of(&lines);
    assert_eq!(ended.state, "done", "the turn has not ended, the fork has");
    assert_eq!(ended.ended.as_deref(), Some("2026-10-31T10:00:00.000Z"));
}

/// 7b.13, item 104: the table's text is one string, so each name must come back whole, as itself,
/// past a rehash and the shrink at the end of a read, and an empty one must not run into its
/// neighbours.
#[test]
fn a_name_comes_back_as_itself_from_the_table_that_holds_them_all_in_one_string() {
    let mut names = Names::default();
    let spelled: Vec<String> = (0..5_000).map(|i| format!("toolu_{i:x}")).collect();
    let ids: Vec<u32> = spelled.iter().map(|name| names.id(name)).collect();
    let empty = names.id("");
    let accented = names.id("café-uuid");
    let after = names.id("after");

    assert_eq!(ids[0], 0, "the first name's id starts the text");
    for (name, &id) in spelled.iter().zip(&ids) {
        assert_eq!(names.name(id), name);
        assert_eq!(names.id(name), id, "{name} is kept once");
        assert_eq!(names.get(name), Some(id));
    }
    assert_eq!(names.name(empty), "");
    assert_eq!(names.name(accented), "café-uuid");
    assert_eq!(names.name(after), "after");
    assert_eq!(names.get("never-seen"), None);
    assert_eq!(names.get("toolu_"), None, "part of a name is no name");

    names.shrink();
    for (name, &id) in spelled.iter().zip(&ids) {
        assert_eq!(names.get(name), Some(id), "{name} after the shrink");
        assert_eq!(names.name(id), name);
    }
    assert_eq!(names.id("after"), after);
    let more = names.id("one-more");
    assert_eq!(names.name(more), "one-more");
}

/// A task notice written as a line of the user's, under `parent`.
fn notice_line(uuid: &str, parent: &str) -> Value {
    prompt(
        uuid,
        Some(parent),
        "<task-notification>\n<task-id>b1</task-id>\n<status>completed</status>\n<summary>Done</summary>\n</task-notification>",
    )
}

fn skill_then_notice(after: &str) -> Vec<String> {
    let mut lines = vec![
        prompt("p1", None, "reconcile the docs"),
        reply("a1", "p1", "m1", json!([skill("s1", "doc-reconcile")])),
        result("r1", "a1", "a1", "s1", "Launching skill: doc-reconcile"),
        instructions("i1", "r1", "s1", "Read every page."),
        reply("a2", "i1", "m2", json!([tool("t1", "Bash")])),
        result("r2", "a2", "a2", "t1", "ok"),
    ];
    if after == "a3" {
        lines.push(reply("a3", "r2", "m3", json!([text("Reconciled.")])));
    }
    lines.push(notice_line("n1", after));
    lines
        .iter()
        .map(|l| serde_json::to_string(l).unwrap())
        .collect()
}

/// Item 129: 44 of 1,459 such notices follow a tool's result, where the model still has the turn, and
/// a skill read done early on them.
#[test]
fn a_notice_line_right_after_a_tools_result_does_not_end_the_turn() {
    let t = forward(&skill_then_notice("r2"));
    let turn = turn_of(&t, "s1", None);
    assert!(!turn.ended);
    let job = t.facts().jobs.into_iter().find(|j| j.id == "s1").unwrap();
    assert_eq!(job.state, "started");
}

/// The other 1,415 follow a finished turn, and start a turn of their own as before.
#[test]
fn a_notice_line_after_a_reply_still_ends_the_turn() {
    let t = forward(&skill_then_notice("a3"));
    assert!(turn_of(&t, "s1", None).ended);
    let job = t.facts().jobs.into_iter().find(|j| j.id == "s1").unwrap();
    assert_eq!(job.state, "done");
}

/// 7b.14 review 6: a line hidden from the chat between the result and the notice leaves the turn open.
#[test]
fn a_notice_line_after_a_hidden_line_after_a_tools_result_does_not_end_the_turn() {
    let lines: Vec<String> = [
        prompt("p1", None, "reconcile the docs"),
        reply("a1", "p1", "m1", json!([skill("s1", "doc-reconcile")])),
        result("r1", "a1", "a1", "s1", "Launching skill: doc-reconcile"),
        instructions("i1", "r1", "s1", "Read every page."),
        reply("a2", "i1", "m2", json!([tool("t1", "Bash")])),
        result("r2", "a2", "a2", "t1", "ok"),
        attachment("h1", "r2", json!({"type": "hook_additional_context"})),
        attachment("h2", "h1", json!({"type": "total_tokens_reminder"})),
        notice_line("n1", "h2"),
    ]
    .iter()
    .map(|l| serde_json::to_string(l).unwrap())
    .collect();
    let t = forward(&lines);
    assert!(!turn_of(&t, "s1", None).ended);
}

/// A line hidden after a finished reply still lets the notice end the turn.
#[test]
fn a_notice_line_after_a_hidden_line_after_a_reply_still_ends_the_turn() {
    let lines: Vec<String> = [
        prompt("p1", None, "reconcile the docs"),
        reply("a1", "p1", "m1", json!([skill("s1", "doc-reconcile")])),
        result("r1", "a1", "a1", "s1", "Launching skill: doc-reconcile"),
        reply("a2", "r1", "m2", json!([text("Done.")])),
        attachment("h1", "a2", json!({"type": "total_tokens_reminder"})),
        notice_line("n1", "h1"),
    ]
    .iter()
    .map(|l| serde_json::to_string(l).unwrap())
    .collect();
    let t = forward(&lines);
    assert!(turn_of(&t, "s1", None).ended);
}

/// 7b.17 review: what makes a result a review's report.
fn detail_of(result: Value) -> Option<ToolDetail> {
    let read: crate::transcript::tool_result::Lenient<
        crate::transcript::tool_result::ToolUseResult,
    > = serde_json::from_value(result).unwrap();
    super::detail(&read.0.unwrap())
}

#[test]
fn rv5_another_tools_findings_are_no_review() {
    assert_eq!(detail_of(json!({"findings": ["x", "y"]})), None);
    assert_eq!(
        detail_of(json!({"findings": [{"summary": "looks like one"}]})),
        None
    );
}

#[test]
fn rv6_a_clean_review_is_a_review_with_nothing_found() {
    assert_eq!(
        detail_of(json!({"count": 0, "level": "high", "findings": []})),
        Some(ToolDetail::Findings {
            level: Some("high".into()),
            findings: Vec::new(),
            left_out: 0,
        })
    );
}

/// 7b.52: a file sent to the user is a card's, unless the result says more than the card shows.
#[test]
fn files_sent_to_the_user_are_the_calls_detail() {
    let files = json!([{"path": "F:\\g\\a.png", "size": 5, "isImage": true}, {"size": 1}]);
    assert_eq!(
        detail_of(json!({"caption": "Look", "attachments": files})),
        Some(ToolDetail::Sent {
            caption: Some("Look".into()),
            files: vec![SentFile {
                path: "F:\\g\\a.png".into(),
                size: Some(5),
            }],
            left_out: 1,
        })
    );
    assert_eq!(
        detail_of(json!({"message": "Read this", "attachments": files})),
        None
    );
    assert_eq!(detail_of(json!({"caption": "x", "attachments": []})), None);
}

#[test]
fn rv5_a_level_with_no_findings_list_is_no_review() {
    assert_eq!(detail_of(json!({"level": "high"})), None);
    assert_eq!(
        detail_of(json!({"level": "high", "findings": "none"})),
        None
    );
}

/// Item 210: the session's permission mode is the one its newest line that records one names,
/// whatever order the file's parts were read in; a line with no mode, or an empty one, leaves it.
#[test]
fn the_permission_mode_is_the_newest_lines() {
    let line = |l: Value| serde_json::to_string(&l).unwrap();
    let lines = vec![
        line(extend(
            prompt("p1", None, "first"),
            json!({"permissionMode": "default"}),
        )),
        line(reply("a1", "p1", "m1", json!([text("ok")]))),
        line(extend(
            prompt("p2", Some("a1"), "second"),
            json!({"permissionMode": "auto"}),
        )),
        line(reply("a2", "p2", "m2", json!([text("ok")]))),
        line(extend(
            prompt("p3", Some("a2"), "third"),
            json!({"permissionMode": ""}),
        )),
        line(prompt("p4", Some("p3"), "fourth")),
    ];
    assert_eq!(forward(&lines).facts().mode.as_deref(), Some("auto"));
    // Read from the end back, as a cold open reads.
    // The older part, read last, ends on the line naming "default".
    let back = read_in(&lines, &[(2, 6), (0, 2)]);
    assert_eq!(back.facts().mode.as_deref(), Some("auto"));
    // Before any line names one.
    assert_eq!(forward(&lines[1..2]).facts().mode, None);
}

/// 7b.21 review finding 7: the CLI writes a `permission-mode` line when the mode changes; the
/// newest of it and a prompt's `permissionMode` is the session's mode.
#[test]
fn a_permission_mode_line_after_the_last_prompt_is_the_mode() {
    let line = |l: Value| serde_json::to_string(&l).unwrap();
    let mode =
        |m: &str| line(json!({"type": "permission-mode", "permissionMode": m, "sessionId": "s"}));
    let lines = vec![
        line(extend(
            prompt("p1", None, "go"),
            json!({"permissionMode": "plan"}),
        )),
        line(reply("a1", "p1", "m1", json!([text("ok")]))),
        mode("acceptEdits"),
    ];
    assert_eq!(forward(&lines).facts().mode.as_deref(), Some("acceptEdits"));
    let back = read_in(&lines, &[(2, 3), (0, 2)]);
    assert_eq!(
        back.facts().mode.as_deref(),
        Some("acceptEdits"),
        "read from the end back"
    );
    let later = vec![
        mode("acceptEdits"),
        line(extend(
            prompt("p1", None, "go"),
            json!({"permissionMode": "auto"}),
        )),
    ];
    assert_eq!(
        forward(&later).facts().mode.as_deref(),
        Some("auto"),
        "a newer prompt wins"
    );
}

/// 7b.23 review finding 5: a Skill call whose result is an error ran no fork, so the active
/// agents pane, which lists a skill unless it is known not to have forked, leaves it out.
#[test]
fn a_failed_skill_call_is_known_not_to_have_forked() {
    let line = |l: Value| serde_json::to_string(&l).unwrap();
    let lines = vec![
        line(prompt("p1", None, "run it")),
        line(reply("a1", "p1", "m1", json!([skill("s1", "nope")]))),
        line(extend(
            envelope("user", "r1", Some("a1")),
            json!({"message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "s1",
                       "content": "Unknown skill: nope", "is_error": true}]},
                   "sourceToolAssistantUUID": "a1"}),
        )),
    ];
    let job = forward(&lines)
        .facts()
        .jobs
        .into_iter()
        .find(|j| j.id == "s1")
        .unwrap();
    assert_eq!((job.state.as_str(), job.forked), ("failed", Some(false)));
}

/// 7b.45 (t555, the user's report of 2026-12-04: agents seemed to run on the wrong model): a
/// subagent's side job says the model its Agent call asked for, when the call names one.
#[test]
fn a_subagents_job_says_the_model_its_call_asked_for() {
    let asked = json!({"type": "tool_use", "id": "t2", "name": "Agent",
        "input": {"description": "cheap look", "subagent_type": "Explore", "prompt": "go",
                  "model": "haiku"}});
    let lines: Vec<String> = [
        prompt("p1", None, "look"),
        reply(
            "a1",
            "p1",
            "m1",
            json!([agent("t1", "default model"), asked]),
        ),
    ]
    .iter()
    .map(|l| serde_json::to_string(l).unwrap())
    .collect();
    let jobs = forward(&lines).facts().jobs;
    let model = |id: &str| jobs.iter().find(|j| j.id == id).unwrap().model.clone();
    assert_eq!(model("t1"), None);
    assert_eq!(model("t2").as_deref(), Some("haiku"));
}

/// A copy of one of the parent session's messages, as the CLI writes them at the top of a subagent's
/// transcript and beside a later message of the parent's (2.1.353 and 2.1.354, 202 lines of the
/// user's transcripts, 2026-12-21); `marker` is its `forwardedIntent`.
fn forwarded(uuid: &str, parent: &str, words: &str, marker: Value) -> Value {
    attachment(
        uuid,
        parent,
        json!({"type": "queued_command", "isMeta": true, "prompt": words,
               "source_uuid": format!("src-{uuid}"), "origin": {"kind": "unclassified"},
               "forwardedIntent": marker, "reminderId": "0a"}),
    )
}

#[test]
fn a_message_copied_from_the_parent_session_is_background_and_not_a_message_sent() {
    let marker = json!({"lineage": "x:older-turns-cut", "source": "unattributed"});
    let stop = "<task-notification>\n<task-id>ag1</task-id>\n<tool-use-id>t1</tool-use-id>\n<status>stopped</status>\n<summary>s</summary>\n</task-notification>";
    let lines: Vec<String> = [
        prompt("p0", None, "the task"),
        forwarded("f1", "p0", "yes please.", marker.clone()),
        // No marker: a message queued, as before.
        forwarded("q1", "f1", "queued words", Value::Null),
        reply("a1", "q1", "m1", json!([agent("t1", "d")])),
        agent_result("r1", "a1", "t1", "ag1", true),
        // A copy of a notice is background too: it ends no job here.
        forwarded("f2", "r1", stop, marker),
    ]
    .iter()
    .map(|l| serde_json::to_string(l).unwrap())
    .collect();
    let t = forward(&lines);
    let bodies: Vec<Value> = t
        .items()
        .iter()
        .map(|item| serde_json::to_value(&item.body).unwrap())
        .collect();
    let kinds: Vec<&str> = bodies.iter().map(|b| b["kind"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        ["prompt", "background", "prompt", "reply", "background"]
    );
    assert_eq!(bodies[1]["text"], "yes please.");
    assert_eq!(bodies[2]["queued"], true);
    assert_eq!(
        job_states(&t, "t1"),
        ("started".to_owned(), "started".to_owned())
    );
    let sent: Vec<String> = t.user_messages().into_iter().map(|m| m.line).collect();
    assert_eq!(sent, ["the task", "queued words"]);
    // The task, the queued message and the reply.
    assert_eq!(t.messages(), 3);
    assert_eq!(t.search("YES PLEASE", true).total, 1);
}

/// A model that panicked while it read quietly still says what it reads after (7b.55): the
/// transcript outlives a panic, and a live chat would stop without a word. Quiet, it makes none.
#[test]
fn a_panic_in_a_quiet_read_does_not_leave_the_model_quiet() {
    let line = |id: &str| {
        let line =
            json!({"type": "user", "uuid": id, "parentUuid": null, "message": {"content": "hi"}});
        format!("{line}\n").into_bytes()
    };
    let mut model = Transcript::new();
    let first = Chunk::split(0, line("a"), MAX_LINE);
    assert!(model.quietly(|model| model.add(&first)).is_empty());
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        model.quietly(|_| panic!("a read that fails"))
    }));
    assert!(panicked.is_err());
    let second = Chunk::split(1_000, line("b"), MAX_LINE);
    assert!(
        !model.add(&second).is_empty(),
        "what it reads after is told"
    );
    assert_eq!(model.len(), 2, "what it read quietly is kept");
}
