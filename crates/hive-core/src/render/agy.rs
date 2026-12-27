//! The render model of an Antigravity session (7b.38), built from the lines Hive keeps of its ACP
//! stream ([`crate::agy::Log`]) into the same items a Claude session's transcript gives. Each line
//! is one whole item: a prompt, a reply, the agent's thinking, a tool call with its output, or a
//! notice. Its id is `agy:<id>`, the id the live stream's overlay text goes under, so the row that
//! lands replaces the text that streamed.

use std::collections::BTreeMap;

use super::foreign::{Added, Foreign};
use super::{Item, ItemBody, Notice, PayloadRef, Prompt, Reply, ReplyBlock, ToolCall, ToolOutcome};
use crate::agy::Entry;

/// Which of a tool call's payloads a [`PayloadRef`] names: its input, or its output.
pub(crate) const INPUT: u32 = 0;
pub(crate) const OUTPUT: u32 = 1;

/// An Antigravity session's model, by line offset.
#[derive(Default)]
pub(crate) struct Agy {
    items: BTreeMap<u64, Item>,
    last_reply: Option<(u64, String)>,
    unknown: Vec<(String, u64)>,
    /// Each call's row, by the call's id: a later row of the call (its end after it ran) takes
    /// the earlier one's place (7b.45).
    calls: std::collections::HashMap<String, u64>,
}

impl Foreign for Agy {
    fn add(&mut self, bytes: &[u8], pos: u64, len: u64) -> Added {
        let entry: Entry = match serde_json::from_slice(bytes) {
            Ok(e) => e,
            Err(e) => return Added::Unreadable(format!("an Antigravity line Hive kept: {e}")),
        };
        if let Entry::Reply { text, .. } = &entry
            && self.last_reply.as_ref().is_none_or(|(at, _)| *at < pos)
        {
            self.last_reply = Some((pos, text.clone()));
        }
        // A call's later row (its end, after it ran) takes its earlier row's place, so the call
        // keeps where it began among the rows (7b.45 review finding 3); the item is read from the
        // later line, which its payloads point at.
        let earlier = match &entry {
            Entry::Tool { id, .. } => self.calls.get(id).copied().filter(|at| *at < pos),
            _ => None,
        };
        let mut item = item_of(entry, pos, len);
        if let Some(at) = earlier {
            item.pos = at;
            self.items.insert(at, item);
            return Added::Item {
                pos: at,
                moved_from: None,
            };
        }
        if let ItemBody::Reply(reply) = &item.body
            && let Some(ReplyBlock::Tool(call)) = reply.blocks.first()
        {
            self.calls.insert(call.id.clone(), pos);
        }
        self.items.insert(pos, item);
        Added::Item {
            pos,
            moved_from: None,
        }
    }

    fn item(&self, pos: u64) -> Option<&Item> {
        self.items.get(&pos)
    }

    fn holds(&self, pos: u64) -> bool {
        self.items.contains_key(&pos)
    }

    fn messages(&self) -> usize {
        self.items
            .values()
            .filter(|i| matches!(i.body, ItemBody::Prompt(_) | ItemBody::Reply(_)))
            .count()
    }

    fn take_unknown_kinds(&mut self) -> Vec<(String, u64)> {
        std::mem::take(&mut self.unknown)
    }

    fn last_reply(&self) -> Option<&str> {
        self.last_reply.as_ref().map(|(_, r)| r.as_str())
    }

    fn engine(&self) -> crate::index::Engine {
        crate::index::Engine::Antigravity
    }
}

fn item_of(entry: Entry, pos: u64, len: u64) -> Item {
    let source = |block| PayloadRef {
        offset: pos,
        len,
        block,
        part: None,
    };
    let reply = |blocks| {
        ItemBody::Reply(Reply {
            model: None,
            blocks,
            api_error: None,
            context: None,
        })
    };
    let id = format!("agy:{}", entry.id());
    let body = match entry {
        Entry::Prompt { id, text, .. } => ItemBody::Prompt(Prompt {
            told: super::hive_line(&text),
            text,
            attachments: Vec::new(),
            queued: false,
            source: Some(id),
        }),
        Entry::Reply { text, .. } => reply(vec![ReplyBlock::Text { text }]),
        Entry::Thought { text, .. } => reply(vec![ReplyBlock::Thinking { text }]),
        Entry::Tool {
            id,
            name,
            title,
            failed,
            input,
            output,
            started_ms,
            ended_ms,
            ..
        } => {
            let stamp = |ms: Option<u64>| ms.map(|ms| crate::skill_fork::utc_stamp(ms as i64));
            let result = output.map(|out| {
                Box::new(ToolOutcome {
                    text: super::build::preview(&out, source(OUTPUT)),
                    is_error: failed,
                    images: Vec::new(),
                    time: stamp(ended_ms),
                    detail: None,
                    launched: false,
                    task: None,
                    agent: None,
                    resumed: None,
                    eval: None,
                })
            });
            reply(vec![ReplyBlock::Tool(Box::new(ToolCall {
                id,
                name,
                subject: title,
                agent: None,
                asked_model: None,
                background: false,
                job: None,
                job_state: None,
                time: stamp(started_ms),
                input: super::build::preview(&input.to_string(), source(INPUT)),
                result,
                reports: Vec::new(),
                resumed_call: None,
                script: None,
            }))])
        }
        Entry::Notice { text, .. } => ItemBody::Notice(Notice {
            subtype: "antigravity".into(),
            level: Some("info".into()),
            text,
            count: 1,
        }),
    };
    Item {
        id,
        pos,
        time: None,
        abandoned: false,
        body,
    }
}

/// The text of payload `block` of the line `bytes`: a tool call's input as JSON, or its output.
pub(crate) fn payload_text(bytes: &[u8], block: u32) -> Option<String> {
    match serde_json::from_slice::<Entry>(bytes).ok()? {
        Entry::Tool { input, output, .. } => match block {
            INPUT => Some(input.to_string()),
            OUTPUT => output,
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::agy::{Entry, Log};
    use crate::transcript::open::OpenTranscript;
    use serde_json::json;

    /// 7b.39, the user's report of 2026-12-03: Open on an Antigravity session's tool call said
    /// "has no tool call ... read": the call was looked up only among a Claude transcript's.
    #[test]
    fn a_tool_call_opens_by_its_id() {
        let log = Log::new();
        log.push(&Entry::Prompt {
            id: "u1".into(),
            text: "go".into(),
            images: 0,
        });
        log.push(&Entry::Tool {
            id: "call_1".into(),
            name: "run_command".into(),
            title: Some("echo hive".into()),
            tool_kind: Some("execute".into()),
            failed: false,
            input: json!({"CommandLine": "echo hive"}),
            output: Some("hive".into()),
            started_ms: None,
            ended_ms: None,
        });
        let open = OpenTranscript::open_agy(log, "s");
        let call = open.model().call("call_1").expect("the call is found");
        assert_eq!(call.name, "run_command");
        assert!(call.result.is_some());
        assert!(open.model().call("call_2").is_none());
        let ids: Vec<String> = open.model().calls().into_iter().map(|c| c.id).collect();
        assert_eq!(ids, ["call_1"]);
    }

    /// 7b.45 (the user's check of 2026-12-04): a call's row written as it runs is replaced by its
    /// row written as it ends: one row, one call, running until then.
    #[test]
    fn a_running_calls_row_gives_way_to_its_ended_one() {
        let log = Log::new();
        let row = |ended_ms: Option<u64>, output: Option<&str>| Entry::Tool {
            id: "call_1".into(),
            name: "run_command".into(),
            title: Some("Start-Sleep -Seconds 20".into()),
            tool_kind: Some("execute".into()),
            failed: false,
            input: json!({"CommandLine": "Start-Sleep -Seconds 20"}),
            output: output.map(str::to_owned),
            started_ms: Some(1_796_300_000_000),
            ended_ms,
        };
        log.push(&row(None, None));
        let mut open = OpenTranscript::open_agy(log.clone(), "s");
        let calls = open.model().calls();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].started.is_some());
        assert_eq!(calls[0].ended, None, "running");
        log.push(&row(Some(1_796_300_020_000), Some("")));
        open.read_growth().unwrap();
        let calls = open.model().calls();
        assert_eq!(calls.len(), 1, "one row: {calls:?}");
        assert_eq!(calls[0].ended.as_deref(), Some("2026-12-03T12:13:40.000Z"));
        let tools = open
            .model()
            .items()
            .into_iter()
            .filter(|i| i.id == "agy:call_1")
            .count();
        assert_eq!(tools, 1);
    }

    /// 7b.45 review finding 3: a call that ends after others began keeps its place, above them,
    /// rather than moving below them to where its end was written.
    #[test]
    fn an_ended_call_keeps_the_place_it_ran_in() {
        let log = Log::new();
        let row = |id: &str, ended_ms: Option<u64>| Entry::Tool {
            id: id.into(),
            name: "run_command".into(),
            title: Some(id.into()),
            tool_kind: None,
            failed: false,
            input: json!({}),
            output: ended_ms.map(|_| format!("{id} done")),
            started_ms: Some(1),
            ended_ms,
        };
        log.push(&row("helper", None));
        log.push(&row("inner", Some(5)));
        let mut open = OpenTranscript::open_agy(log.clone(), "s");
        log.push(&row("helper", Some(9)));
        open.read_growth().unwrap();
        let order: Vec<String> = open.model().items().into_iter().map(|i| i.id).collect();
        assert_eq!(order, ["agy:helper", "agy:inner"]);
        let calls = open.model().calls();
        assert_eq!(calls[0].id, "helper");
        assert!(calls[0].ended.is_some(), "its end is read: {calls:?}");
        // The whole output is read from the ended row's own line.
        let opened = open.model().call("helper").unwrap();
        assert_eq!(opened.result.unwrap().text.text, "helper done");
        // Read whole from the start, the same.
        let again = OpenTranscript::open_agy(log, "s");
        let order: Vec<String> = again.model().items().into_iter().map(|i| i.id).collect();
        assert_eq!(order, ["agy:helper", "agy:inner"]);
    }

    /// 7b.45 (t546): a row's times are the call's start and end on the calls list and the
    /// timeline; an older row with none is listed with none.
    #[test]
    fn a_calls_times_reach_the_calls_list() {
        let log = Log::new();
        let tool = |id: &str, started_ms, ended_ms| Entry::Tool {
            id: id.into(),
            name: "run_command".into(),
            title: None,
            tool_kind: None,
            failed: false,
            input: json!({}),
            output: Some("ok".into()),
            started_ms,
            ended_ms,
        };
        log.push(&tool(
            "timed",
            Some(1_796_300_000_000),
            Some(1_796_300_002_500),
        ));
        log.push(&tool("old", None, None));
        let open = OpenTranscript::open_agy(log, "s");
        let calls = open.model().calls();
        assert_eq!(
            calls[0].started.as_deref(),
            Some("2026-12-03T12:13:20.000Z")
        );
        assert_eq!(calls[0].ended.as_deref(), Some("2026-12-03T12:13:22.500Z"));
        assert_eq!(
            (calls[1].started.as_deref(), calls[1].ended.as_deref()),
            (None, None)
        );
        let opened = open.model().call("timed").unwrap();
        assert_eq!(opened.time.as_deref(), Some("2026-12-03T12:13:20.000Z"));
    }
}
