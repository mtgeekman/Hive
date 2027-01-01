//! The render model of a Codex session (7b.28), built from its rollout's lines into the same
//! items a Claude session's transcript gives, so the chat shows both alike.
//!
//! Each `item_completed` line is one item at its line's offset: a prompt, a reply's text, the
//! model's reasoning when it wrote a summary, a command (shown as a shell call, its output its
//! result), a file change (an edit or a write per file, with its patch) or a subagent call. Its
//! id is `codex:<item id>`, the live stream's item id, so a live session's rows and its history
//! are one; a second line with an id already read is a copy and passes (the first wins).
//!
//! An older Codex (0.104) wrote no typed item for its tool calls, only the model's own call
//! lines; such a turn's calls show as one notice row, placed at the first of them, until Hive
//! maps them (deferred to 7b.30, option 1 the user chose 2026-11-12). A turn with any typed tool
//! item is taken as shown in full.
//!
//! A subagent (`spawnAgent`) is a side job of the session, as a Claude session's Agent call is:
//! one per child thread, under the spawning call's id, its state the newest any later call
//! (`wait`, `closeAgent`...) reported, which the spawning call's row shows too.
//!
//! Lines may come in any order (a cold open reads back from the end), so every count is kept by
//! offset and the notices are worked out again after each chunk.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use hive_protocol::codex::rollout::{self, Line};
use hive_protocol::codex::{FileChange, ThreadItem};
use serde_json::json;

use super::texts::{Kept, Texts};
use super::{
    Change, Compaction, Item, ItemBody, Notice, PATCH_HEAD_LINES, PayloadRef, Prompt, Reply,
    ReplyBlock, SUBJECT_BYTES, SideJob, ToolCall, ToolDetail, ToolOutcome,
};

/// Which of an item's payloads a [`PayloadRef`] names: its input, or its output.
pub(crate) const INPUT: u32 = 0;
pub(crate) const OUTPUT: u32 = 1;
/// A generated image's picture, read from its line (7b.32): the base64 `result`.
pub(crate) const IMAGE: u32 = 2;

/// A tool call's texts as kept: its input's, and its result's unless that stays on the item.
type CallTexts = (Kept, Option<Kept>);

/// A Codex session's model, by line offset.
#[derive(Default)]
pub(super) struct Codex {
    /// The items read, by offset, their tool calls' texts taken out into `texts` (7b.55).
    items: BTreeMap<u64, Item>,
    texts: Texts,
    /// Each item's tool calls' texts, in block order: the input, and the result's, but for a
    /// failed result's, which stays on the item for the lists of calls.
    kept: HashMap<u64, Box<[CallTexts]>>,
    /// Each item id read, and where.
    seen: HashMap<String, u64>,
    /// Where each turn starts.
    turns: BTreeSet<u64>,
    /// Typed tool items, and the model's own tool call lines, by offset.
    typed_tools: BTreeSet<u64>,
    raw_tools: BTreeSet<u64>,
    /// The notice rows for turns whose calls are not shown, by offset.
    notices: BTreeMap<u64, Item>,
    /// The Codex that wrote the file, from its first line.
    version: Option<String>,
    /// The newest turn's model, the newest token count's context, the window, and the newest
    /// final reply, each with where it was read so an older line never replaces it.
    model: Option<(u64, String)>,
    /// The newest turn's preset (7b.29), by name: the mode a resume starts in when none is
    /// picked.
    preset: Option<(u64, String)>,
    context: Option<(u64, u64)>,
    /// Each token count's context in use, by offset: a reply shows the first after it, as the
    /// Active agents bar reads a Codex agent's (deferred from 7b.32).
    tokens: BTreeMap<u64, u64>,
    window: Option<(u64, u64)>,
    last_reply: Option<(u64, String)>,
    pub(super) unknown_kinds: BTreeMap<String, u64>,
    /// The subagents spawned, by child thread.
    agents: BTreeMap<String, Agent>,
    /// Items whose row changed with a later line (a spawn whose agent's state moved).
    pub(super) touched: Vec<u64>,
    /// The pictures Codex viewed: each `ImageView` item's offset, the model's tool calls by
    /// offset with their call id, and their outputs by offset with their call id, line length
    /// and picture count. A view's picture is in the output of the call it ran inside.
    views: BTreeSet<u64>,
    calls: BTreeMap<u64, String>,
    /// Each call id's first call line, and its first output line with that line's length and
    /// picture count (every output, so a call's span is known though it gave no picture).
    call_at: HashMap<String, u64>,
    outputs: HashMap<String, (u64, u64, u32)>,
}

/// A subagent, as the calls that reached it say.
#[derive(Default)]
struct Agent {
    /// The spawning call: its offset and item id.
    spawn: Option<(u64, String)>,
    started: Option<String>,
    nickname: Option<String>,
    prompt: Option<String>,
    /// The newest state a call reported, where, and when.
    state: Option<(u64, String, Option<String>)>,
}

impl Agent {
    /// The side job's state: `started`, `done`, `failed` or `stopped`, as a Claude job's.
    fn job_state(&self) -> &'static str {
        match self.state.as_ref().map(|(_, s, _)| s.as_str()) {
            Some("completed") => "done",
            Some("errored" | "failed" | "notFound") => "failed",
            Some("interrupted" | "shutdown" | "closed") => "stopped",
            _ => "started",
        }
    }

    fn ended(&self) -> Option<String> {
        match self.job_state() {
            "started" => None,
            _ => self.state.as_ref().and_then(|(_, _, t)| t.clone()),
        }
    }
}

use super::foreign::{Added, Foreign};

impl Foreign for Codex {
    fn add(&mut self, bytes: &[u8], pos: u64, len: u64) -> Added {
        Codex::add(self, bytes, pos, len)
    }
    fn item(&self, pos: u64) -> Option<&Item> {
        Codex::item(self, pos)
    }
    fn item_now(&self, pos: u64) -> Option<Item> {
        Codex::item_now(self, pos)
    }
    fn shrink(&mut self) {
        self.texts.shrink();
    }
    fn holds(&self, pos: u64) -> bool {
        Codex::holds(self, pos)
    }
    fn messages(&self) -> usize {
        Codex::messages(self)
    }
    fn settle_notices(&mut self) -> Vec<Change> {
        Codex::settle_notices(self)
    }
    fn take_unknown_kinds(&mut self) -> Vec<(String, u64)> {
        std::mem::take(&mut self.unknown_kinds)
            .into_iter()
            .collect()
    }
    fn take_touched(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.touched)
    }
    fn child_of(&self, call: &str) -> Option<&str> {
        Codex::child_of(self, call)
    }
    fn model(&self) -> Option<&str> {
        Codex::model(self)
    }
    fn mode(&self) -> Option<&str> {
        Codex::preset(self)
    }
    fn context(&self) -> Option<u64> {
        Codex::context(self)
    }
    fn last_reply(&self) -> Option<&str> {
        Codex::last_reply(self)
    }
    fn jobs(&self) -> Vec<SideJob> {
        Codex::jobs(self)
    }
    fn engine(&self) -> crate::index::Engine {
        crate::index::Engine::Codex
    }
}

impl Codex {
    /// Keeps `item`, its tool calls' texts packed.
    fn keep(&mut self, pos: u64, mut item: Item) {
        let mut kept = Vec::new();
        for call in tool_calls(&mut item) {
            let input = self.texts.keep(&std::mem::take(&mut call.input.text));
            let result = call
                .result
                .as_mut()
                .filter(|result| !result.is_error)
                .map(|result| self.texts.keep(&std::mem::take(&mut result.text.text)));
            kept.push((input, result));
        }
        if !kept.is_empty() {
            self.kept.insert(pos, kept.into_boxed_slice());
        }
        self.items.insert(pos, item);
    }

    /// Takes the item at `pos` out, for an earlier copy of it.
    fn drop_item(&mut self, pos: u64) {
        self.items.remove(&pos);
        self.kept.remove(&pos);
    }

    pub(super) fn item(&self, pos: u64) -> Option<&Item> {
        self.items.get(&pos).or_else(|| self.notices.get(&pos))
    }

    /// Where the picture an `ImageView` at `pos` showed the model is: the output of the one call
    /// that holds it (started before it, its output after it or not read yet), and its place
    /// among that output's pictures. None when two calls hold it, as calls running side by side
    /// do, since either output could have its picture (7b.48 review finding 5), nor when the
    /// views inside the call are not as many as its pictures: a script that viewed an image and
    /// gave none back would pair the rest wrongly.
    fn view_picture(&self, pos: u64) -> Option<PayloadRef> {
        let mut holder: Option<(u64, &String)> = None;
        for (&at, id) in self.calls.range(..pos) {
            if self.outputs.get(id).is_some_and(|(out, _, _)| *out < pos) {
                continue;
            }
            match holder {
                Some((_, held)) if held != id => return None,
                Some(_) => {}
                None => holder = Some((at, id)),
            }
        }
        let (_, id) = holder?;
        let start = *self.call_at.get(id)?;
        let &(out, len, images) = self.outputs.get(id)?;
        let inside: Vec<u64> = self.views.range(start..out).copied().collect();
        if u32::try_from(inside.len()).ok()? != images {
            return None;
        }
        let part = inside.iter().position(|&v| v == pos)?;
        Some(PayloadRef {
            offset: out,
            len,
            block: IMAGE,
            part: Some(u32::try_from(part).ok()?),
        })
    }

    /// The call `id`'s line or its output was read: the views between them show their pictures
    /// now. Nothing to do in a session that viewed no image (7b.48 review finding 6: each call
    /// line scanned every earlier one).
    fn touch_views(&mut self, id: &str) {
        if self.views.is_empty() {
            return;
        }
        let (Some(&start), Some(&(end, _, _))) = (self.call_at.get(id), self.outputs.get(id))
        else {
            return;
        };
        let inside: Vec<u64> = self.views.range(start..end).copied().collect();
        self.touched.extend(inside);
    }

    /// The item at `pos` as it stands now: a spawn's row with its agent's state, a viewed
    /// image's row with its picture.
    pub(super) fn item_now(&self, pos: u64) -> Option<Item> {
        let mut item = self.item(pos)?.clone();
        if let Some(kept) = self.kept.get(&pos) {
            for (call, &(input, output)) in tool_calls(&mut item).zip(kept) {
                call.input.text = self.texts.text(input);
                if let (Some(result), Some(output)) = (call.result.as_mut(), output) {
                    result.text.text = self.texts.text(output);
                }
            }
        }
        let picture = if self.views.contains(&pos) {
            self.view_picture(pos)
        } else {
            None
        };
        if let ItemBody::Reply(reply) = &mut item.body {
            reply.context = self.tokens.range(pos..).next().map(|(_, &total)| total);
            for block in &mut reply.blocks {
                if let (ReplyBlock::Tool(call), Some(source)) = (&mut *block, picture)
                    && let Some(result) = call.result.as_mut()
                {
                    result.images.push(super::AttachmentRef {
                        kind: "image".into(),
                        media_type: None,
                        title: call.subject.as_deref().map(file_name),
                        source,
                    });
                }
                if let ReplyBlock::Tool(call) = block
                    && call.job.is_some()
                    && let Some(agent) = self
                        .agents
                        .values()
                        .find(|a| a.spawn.as_ref().is_some_and(|(_, id)| *id == call.id))
                {
                    call.job_state = Some(agent.job_state().to_owned());
                }
            }
        }
        Some(item)
    }

    /// The session's subagents as side jobs, oldest first.
    pub(super) fn jobs(&self) -> Vec<SideJob> {
        let mut agents: Vec<&Agent> = self.agents.values().filter(|a| a.spawn.is_some()).collect();
        agents.sort_by_key(|a| a.spawn.as_ref().map(|(pos, _)| *pos));
        agents
            .into_iter()
            .filter_map(|a| {
                let (_, call) = a.spawn.clone()?;
                Some(SideJob {
                    id: call,
                    kind: "agent".into(),
                    name: a.nickname.clone().unwrap_or_else(|| "Subagent".into()),
                    detail: a.prompt.clone(),
                    state: a.job_state().into(),
                    started: a.started.clone(),
                    ended: a.ended(),
                    task: None,
                    forked: None,
                    resumes: None,
                    agent: None,
                    model: None,
                })
            })
            .collect()
    }

    /// The child thread the spawning call `call` started.
    pub(super) fn child_of(&self, call: &str) -> Option<&str> {
        self.agents
            .iter()
            .find(|(_, a)| a.spawn.as_ref().is_some_and(|(_, id)| id == call))
            .map(|(thread, _)| thread.as_str())
    }

    /// What a subagent call says of the agents it reached.
    fn note_agents(&mut self, item: &ThreadItem, pos: u64, time: &Option<String>) {
        let ThreadItem::CollabAgentToolCall {
            id,
            tool,
            receiver_thread_ids,
            prompt,
            agents,
            ..
        } = item
        else {
            return;
        };
        let mut moved = Vec::new();
        if tool == "spawnAgent" {
            for thread in receiver_thread_ids {
                let agent = self.agents.entry(thread.clone()).or_default();
                if agent.spawn.as_ref().is_none_or(|(at, _)| pos < *at) {
                    agent.spawn = Some((pos, id.clone()));
                    agent.started = time.clone();
                    agent.prompt = prompt.clone();
                }
            }
        }
        for reached in agents {
            let agent = self.agents.entry(reached.thread.clone()).or_default();
            if reached.nickname.is_some() {
                agent.nickname = reached.nickname.clone();
            }
            if let Some(state) = &reached.state
                && agent.state.as_ref().is_none_or(|(at, _, _)| *at <= pos)
            {
                agent.state = Some((pos, state.clone(), time.clone()));
                if let Some((spawn, _)) = &agent.spawn
                    && *spawn != pos
                {
                    moved.push(*spawn);
                }
            }
        }
        self.touched.extend(moved);
    }

    pub(super) fn holds(&self, pos: u64) -> bool {
        self.items.contains_key(&pos) || self.notices.contains_key(&pos)
    }

    /// Prompts and replies: what "the last screen of messages" counts.
    pub(super) fn messages(&self) -> usize {
        self.items
            .values()
            .filter(|i| matches!(i.body, ItemBody::Prompt(_) | ItemBody::Reply(_)))
            .count()
    }

    pub(super) fn model(&self) -> Option<&str> {
        self.model.as_ref().map(|(_, m)| m.as_str())
    }

    pub(super) fn context(&self) -> Option<u64> {
        self.context.map(|(_, c)| c)
    }

    pub(super) fn preset(&self) -> Option<&str> {
        self.preset.as_ref().map(|(_, p)| p.as_str())
    }

    pub(super) fn last_reply(&self) -> Option<&str> {
        self.last_reply.as_ref().map(|(_, r)| r.as_str())
    }

    /// Reads one line at `pos`, `len` bytes long.
    pub(super) fn add(&mut self, bytes: &[u8], pos: u64, len: u64) -> Added {
        let Ok(text) = std::str::from_utf8(bytes) else {
            return Added::Unreadable("a line that is not UTF-8".into());
        };
        let entry = rollout::read(text);
        match entry.line {
            Line::Meta(meta) => {
                self.version = meta.cli_version;
                Added::Nothing
            }
            Line::TurnStarted { context_window, .. } => {
                self.turns.insert(pos);
                if let Some(window) = context_window {
                    newest(&mut self.window, pos, window);
                }
                Added::Nothing
            }
            Line::TurnContext { model, preset, .. } => {
                if let Some(model) = model {
                    newest(&mut self.model, pos, model);
                }
                if let Some(preset) = preset {
                    newest(&mut self.preset, pos, preset.name().to_owned());
                }
                Added::Nothing
            }
            Line::Tokens {
                last,
                context_window,
                ..
            } => {
                newest(&mut self.context, pos, last.total_tokens);
                // The replies since the count before this one show it now.
                let before = self
                    .tokens
                    .range(..pos)
                    .next_back()
                    .map_or(0, |(&at, _)| at);
                if self.tokens.insert(pos, last.total_tokens).is_none() {
                    let replies = self
                        .items
                        .range(before..pos)
                        .filter(|(_, item)| matches!(item.body, ItemBody::Reply(_)))
                        .map(|(&at, _)| at);
                    self.touched.extend(replies);
                }
                if let Some(window) = context_window {
                    newest(&mut self.window, pos, window);
                }
                Added::Nothing
            }
            Line::ModelToolCall { call_id, .. } => {
                self.raw_tools.insert(pos);
                if let Some(call) = call_id {
                    let first = self.call_at.entry(call.clone()).or_insert(pos);
                    *first = (*first).min(pos);
                    self.calls.insert(pos, call.clone());
                    self.touch_views(&call);
                }
                Added::Nothing
            }
            Line::ModelToolOutput {
                call_id: Some(call),
                images,
            } => {
                let first = self
                    .outputs
                    .entry(call.clone())
                    .or_insert((pos, len, images));
                if pos < first.0 {
                    *first = (pos, len, images);
                }
                self.touch_views(&call);
                Added::Nothing
            }
            Line::ModelToolOutput { call_id: None, .. } => Added::Nothing,
            Line::Item { item, .. } => {
                let Some(id) = item.id().map(str::to_owned) else {
                    return Added::Nothing;
                };
                let moved_from = match self.seen.get(&id) {
                    Some(&at) if at <= pos => return Added::Nothing,
                    // A later copy was read first: the earlier one wins its place.
                    Some(&at) => {
                        self.drop_item(at);
                        self.typed_tools.remove(&at);
                        // Nor a view there (7b.48 review finding 8).
                        self.views.remove(&at);
                        Some(at)
                    }
                    None => None,
                };
                self.seen.insert(id, pos);
                if is_tool(&item) {
                    self.typed_tools.insert(pos);
                }
                // Any reply's text, as a Claude session's facts take it.
                if let ThreadItem::AgentMessage { text, .. } = &item
                    && !text.trim().is_empty()
                {
                    newest(&mut self.last_reply, pos, text.clone());
                }
                if let ThreadItem::Other { kind, .. } = &item {
                    *self.unknown_kinds.entry(kind.clone()).or_default() += 1;
                }
                if matches!(item, ThreadItem::ImageView { .. }) {
                    self.views.insert(pos);
                }
                self.note_agents(&item, pos, &entry.time);
                match item_of(&item, pos, len, entry.time) {
                    Some(made) => {
                        self.keep(pos, made);
                        Added::Item { pos, moved_from }
                    }
                    None => Added::Nothing,
                }
            }
            // A stopped turn reads as a Claude session's does (`interrupt`).
            Line::TurnEnded {
                turn_id,
                aborted: Some(reason),
                ..
            } => {
                let id = format!("codex-turn:{turn_id}");
                if self.seen.get(&id).is_some_and(|&at| at <= pos) {
                    return Added::Nothing;
                }
                let moved_from = self.seen.insert(id.clone(), pos);
                if let Some(at) = moved_from {
                    self.drop_item(at);
                }
                let text = if reason == "interrupted" {
                    "Request interrupted by user".to_owned()
                } else {
                    format!("The turn ended: {reason}")
                };
                self.items.insert(
                    pos,
                    Item {
                        id,
                        pos,
                        time: entry.time,
                        abandoned: false,
                        body: ItemBody::Notice(Notice {
                            subtype: "interrupt".into(),
                            level: None,
                            text,
                            count: 1,
                        }),
                    },
                );
                Added::Item { pos, moved_from }
            }
            Line::TurnEnded { .. } => Added::Nothing,
            Line::Other { kind } => {
                if !known_other(&kind) {
                    *self.unknown_kinds.entry(kind).or_default() += 1;
                }
                Added::Nothing
            }
            Line::Unreadable { why } => Added::Unreadable(why),
        }
    }

    /// The notice rows worked out again: the changes to them since the last time.
    pub(super) fn settle_notices(&mut self) -> Vec<Change> {
        let mut by_turn: BTreeMap<Option<u64>, (u64, u32)> = BTreeMap::new();
        for &pos in &self.raw_tools {
            let turn = self.turns.range(..=pos).next_back().copied();
            let entry = by_turn.entry(turn).or_insert((pos, 0));
            entry.0 = entry.0.min(pos);
            entry.1 += 1;
        }
        let shown = |turn: Option<u64>| {
            let from = turn.unwrap_or(0);
            let to = self
                .turns
                .range(from + u64::from(turn.is_some())..)
                .next()
                .copied()
                .unwrap_or(u64::MAX);
            self.typed_tools.range(from..to).next().is_some()
        };
        let version = self.version.clone();
        let wanted: BTreeMap<u64, Item> = by_turn
            .into_iter()
            .filter(|(turn, _)| !shown(*turn))
            .map(|(_, (pos, count))| (pos, notice(pos, count, version.as_deref())))
            .collect();
        let mut changes = Vec::new();
        for (pos, old) in &self.notices {
            if !wanted.contains_key(pos) {
                changes.push(Change::Remove { id: old.id.clone() });
            }
        }
        for (pos, item) in &wanted {
            if self.notices.get(pos) != Some(item) {
                changes.push(Change::Upsert { item: item.clone() });
            }
        }
        self.notices = wanted;
        changes
    }
}

/// The tool calls of a reply, in block order.
fn tool_calls(item: &mut Item) -> impl Iterator<Item = &mut ToolCall> {
    let blocks = match &mut item.body {
        ItemBody::Reply(reply) => reply.blocks.as_mut_slice(),
        _ => &mut [],
    };
    blocks.iter_mut().filter_map(|block| match block {
        ReplyBlock::Tool(call) => Some(&mut **call),
        _ => None,
    })
}

/// Keeps `value` when it was read later in the file than what `slot` holds.
fn newest<T>(slot: &mut Option<(u64, T)>, pos: u64, value: T) {
    if slot.as_ref().is_none_or(|(at, _)| *at <= pos) {
        *slot = Some((pos, value));
    }
}

fn is_tool(item: &ThreadItem) -> bool {
    match item {
        ThreadItem::CommandExecution { .. }
        | ThreadItem::FileChange { .. }
        | ThreadItem::CollabAgentToolCall { .. }
        | ThreadItem::DynamicToolCall { .. }
        | ThreadItem::ImageGeneration { .. }
        | ThreadItem::ImageView { .. } => true,
        ThreadItem::Other { kind, .. } => kind.ends_with("ToolCall"),
        ThreadItem::UserMessage { .. }
        | ThreadItem::AgentMessage { .. }
        | ThreadItem::Reasoning { .. }
        | ThreadItem::ContextCompaction { .. } => false,
    }
}

/// The lines Hive reads past on purpose: the model's own input and output, the session's
/// settings and state, which the items above already say.
fn known_other(kind: &str) -> bool {
    kind.starts_with("response_item:")
        || matches!(
            kind,
            "world_state"
                | "token_usage_record"
                | "compacted"
                | "retained_context"
                | "event_msg:token_count"
                | "event_msg:thread_settings_applied"
                | "event_msg:user_message"
                | "event_msg:agent_message"
                | "event_msg:agent_reasoning"
        )
}

fn notice(pos: u64, count: u32, version: Option<&str>) -> Item {
    let from = version.map_or("an older Codex".to_owned(), |v| format!("Codex {v}"));
    let calls = if count == 1 {
        "tool call"
    } else {
        "tool calls"
    };
    Item {
        id: format!("codex-calls:{pos}"),
        pos,
        time: None,
        abandoned: false,
        body: ItemBody::Notice(Notice {
            subtype: "codex_calls_not_shown".into(),
            level: Some("info".into()),
            text: format!("{count} {calls} from {from} not shown"),
            count,
        }),
    }
}

/// The item a rollout's item becomes; `None` for one with nothing to show (a reasoning item
/// without a summary).
fn item_of(item: &ThreadItem, pos: u64, len: u64, time: Option<String>) -> Option<Item> {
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
    let (id, body) = match item {
        ThreadItem::UserMessage { id, text } => (
            id,
            ItemBody::Prompt(Prompt {
                told: super::hive_line(text),
                text: text.clone(),
                attachments: Vec::new(),
                queued: false,
                source: Some(id.clone()),
            }),
        ),
        ThreadItem::AgentMessage { id, text, .. } => {
            (id, reply(vec![ReplyBlock::Text { text: text.clone() }]))
        }
        ThreadItem::Reasoning { id, summary } => {
            if summary.iter().all(|s| s.trim().is_empty()) {
                return None;
            }
            (
                id,
                reply(vec![ReplyBlock::Thinking {
                    text: summary.join("\n\n"),
                }]),
            )
        }
        ThreadItem::CommandExecution {
            id,
            command,
            cwd,
            status,
            output,
            exit_code,
        } => {
            let input = json!({"command": command, "cwd": cwd}).to_string();
            let failed = match exit_code {
                Some(code) => *code != 0,
                None => status.as_deref() == Some("failed"),
            };
            let result = output
                .as_ref()
                .map(|out| outcome(out, failed, source(OUTPUT), None, &time));
            (
                id,
                reply(vec![tool(
                    id.clone(),
                    "Bash",
                    Some(subject(command)),
                    &input,
                    source(INPUT),
                    result,
                    &time,
                )]),
            )
        }
        ThreadItem::FileChange {
            id,
            changes,
            status,
        } => {
            let failed = status.as_deref() == Some("failed");
            let blocks = changes
                .iter()
                .enumerate()
                .map(|(i, change)| {
                    // A file's payloads name it by its place in the change (`part`).
                    let source = |block| PayloadRef {
                        offset: pos,
                        len,
                        block,
                        part: Some(i as u32),
                    };
                    let name = match change.kind.as_str() {
                        "add" => "Write",
                        "delete" => "Delete",
                        _ => "Edit",
                    };
                    let input = json!({"file_path": change.path, "kind": change.kind}).to_string();
                    let detail = patch(change);
                    let summary = format!("{} {}", change.kind, change.path);
                    tool(
                        format!("{id}:{i}"),
                        name,
                        Some(subject(&change.path)),
                        &input,
                        source(INPUT),
                        Some(outcome(
                            &summary,
                            failed,
                            source(OUTPUT),
                            Some(detail),
                            &time,
                        )),
                        &time,
                    )
                })
                .collect();
            (id, reply(blocks))
        }
        ThreadItem::CollabAgentToolCall {
            id,
            tool: name,
            status,
            receiver_thread_ids,
            prompt,
            model,
            ..
        } => {
            let input = json!({"tool": name, "prompt": prompt, "model": model, "threads": receiver_thread_ids})
                .to_string();
            let failed = status.as_deref() == Some("failed");
            let said = match status.as_deref() {
                Some(st) => format!("{name}: {st}"),
                None => name.clone(),
            };
            let mut call = tool(
                id.clone(),
                name,
                prompt.as_deref().map(subject),
                &input,
                source(INPUT),
                Some(outcome(&said, failed, source(OUTPUT), None, &time)),
                &time,
            );
            if name == "spawnAgent"
                && let ReplyBlock::Tool(call) = &mut call
            {
                call.job = Some("agent".into());
                call.job_state = Some("started".into());
            }
            (id, reply(vec![call]))
        }
        // Hive's own tool, named as a Claude session's call on it is (7b.30).
        ThreadItem::DynamicToolCall {
            id,
            namespace,
            tool: name,
            arguments,
            output,
            success,
            ..
        } => {
            let name = match namespace {
                Some(server) => format!("mcp__{server}__{name}"),
                None => name.clone(),
            };
            let result =
                success.map(|ok| outcome(&output.join("\n"), !ok, source(OUTPUT), None, &time));
            (
                id,
                reply(vec![tool(
                    id.clone(),
                    &name,
                    None,
                    &arguments.to_string(),
                    source(INPUT),
                    result,
                    &time,
                )]),
            )
        }
        // A generated image (0.169.0, c18) as a tool row with its picture as a thumbnail (7b.32,
        // the user's choice of 2026-11-14): where Codex saved it and the prompt it gave the
        // image model, or why none came. The picture is read from the line when it shows.
        ThreadItem::ImageGeneration {
            id,
            status,
            revised_prompt,
            saved_path,
            has_image,
            failure,
        } => {
            let done = status.as_deref().is_some_and(|st| st != "in_progress");
            let result = done.then(|| {
                let mut result = match failure {
                    Some(why) => outcome(why, true, source(OUTPUT), None, &time),
                    None if !has_image => {
                        outcome("No image came back.", true, source(OUTPUT), None, &time)
                    }
                    None => outcome(
                        &image_text(saved_path.as_deref(), revised_prompt.as_deref()),
                        false,
                        source(OUTPUT),
                        None,
                        &time,
                    ),
                };
                if *has_image && failure.is_none() {
                    result.images.push(super::AttachmentRef {
                        kind: "image".into(),
                        media_type: Some("image/png".into()),
                        title: saved_path.as_deref().map(file_name),
                        source: source(IMAGE),
                    });
                }
                result
            });
            (
                id,
                reply(vec![tool(
                    id.clone(),
                    "ImageGen",
                    saved_path.clone(),
                    revised_prompt.as_deref().unwrap_or_default(),
                    source(INPUT),
                    result,
                    &time,
                )]),
            )
        }
        // A compaction (7b.47, t721; c21 on 0.177.3, the user's or Hive's own): its row, as a Claude
        // session's, which an automatic one's tag names by the item's id.
        ThreadItem::ContextCompaction { id } => (
            id,
            ItemBody::Compaction(Compaction {
                trigger: None,
                summary: None,
            }),
        ),
        // An image the model looked at: done once its item is (the user's report, 2026-12-14).
        ThreadItem::ImageView { id, path } => (
            id,
            reply(vec![tool(
                id.clone(),
                "View image",
                Some(subject(path)),
                path,
                source(INPUT),
                Some(outcome(path, false, source(OUTPUT), None, &time)),
                &time,
            )]),
        ),
        ThreadItem::Other { kind, id, raw } => {
            let id = id.as_ref()?;
            // Read from Codex's `item_completed`: done, with nothing more to say, never running
            // (the user's report, 2026-12-14).
            let done = outcome("", false, source(OUTPUT), None, &time);
            (
                id,
                reply(vec![tool(
                    id.clone(),
                    kind,
                    None,
                    &raw.to_string(),
                    source(INPUT),
                    Some(done),
                    &time,
                )]),
            )
        }
    };
    Some(Item {
        id: format!("codex:{id}"),
        pos,
        time,
        abandoned: false,
        body,
    })
}

fn tool(
    id: String,
    name: &str,
    subject: Option<String>,
    input: &str,
    source: PayloadRef,
    result: Option<ToolOutcome>,
    time: &Option<String>,
) -> ReplyBlock {
    ReplyBlock::Tool(Box::new(ToolCall {
        id,
        name: name.to_owned(),
        subject,
        agent: None,
        asked_model: None,
        background: false,
        job: None,
        job_state: None,
        time: time.clone(),
        input: super::build::preview(input, source),
        result: result.map(Box::new),
        reports: Vec::new(),
        resumed_call: None,
        script: None,
    }))
}

fn outcome(
    text: &str,
    is_error: bool,
    source: PayloadRef,
    detail: Option<ToolDetail>,
    time: &Option<String>,
) -> ToolOutcome {
    ToolOutcome {
        text: super::build::preview(text, source),
        is_error,
        images: Vec::new(),
        time: time.clone(),
        detail,
        launched: false,
        task: None,
        agent: None,
        resumed: None,
        eval: None,
    }
}

/// A one-line subject: the first line, at most [`SUBJECT_BYTES`].
fn subject(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    let mut end = line.len().min(SUBJECT_BYTES);
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    line[..end].to_owned()
}

/// A change's patch, one line each as the chat's patch rows have them (`+`, `-`, a space, or
/// `@@` for a hunk's header): an added file's text all added, a diff as written without its file
/// header lines.
pub(crate) fn patch_lines(change: &FileChange) -> Vec<String> {
    if change.kind == "add" {
        return change.diff.lines().map(|l| format!("+{l}")).collect();
    }
    change
        .diff
        .lines()
        .filter(|l| !l.starts_with("--- ") && !l.starts_with("+++ "))
        .filter(|l| {
            l.starts_with('+') || l.starts_with('-') || l.starts_with(' ') || l.starts_with("@@")
        })
        .map(str::to_owned)
        .collect()
}

fn patch(change: &FileChange) -> ToolDetail {
    let lines = patch_lines(change);
    let added = lines.iter().filter(|l| l.starts_with('+')).count() as u32;
    let removed = lines.iter().filter(|l| l.starts_with('-')).count() as u32;
    let more = lines.len().saturating_sub(PATCH_HEAD_LINES) as u32;
    ToolDetail::Patch {
        added,
        removed,
        created: change.kind == "add",
        head: lines.into_iter().take(PATCH_HEAD_LINES).collect(),
        more,
    }
}

/// The whole text of an item's payload (`block` [`INPUT`] or [`OUTPUT`]), read from its line
/// again, as its preview showed it; for a file change `part` names the file.
pub(crate) fn payload_text(line: &[u8], block: u32, part: Option<u32>) -> Option<String> {
    let text = std::str::from_utf8(line).ok()?;
    let Line::Item { item, .. } = rollout::read(text).line else {
        return None;
    };
    match (item, block) {
        (ThreadItem::CommandExecution { command, cwd, .. }, INPUT) => {
            Some(json!({"command": command, "cwd": cwd}).to_string())
        }
        (ThreadItem::CommandExecution { output, .. }, OUTPUT) => output,
        (ThreadItem::FileChange { changes, .. }, INPUT) => {
            let change = changes.get(part.unwrap_or(0) as usize)?;
            Some(json!({"file_path": change.path, "kind": change.kind}).to_string())
        }
        (ThreadItem::FileChange { changes, .. }, OUTPUT) => {
            let change = changes.get(part.unwrap_or(0) as usize)?;
            Some(format!("{} {}", change.kind, change.path))
        }
        (
            ThreadItem::CollabAgentToolCall {
                tool,
                prompt,
                model,
                receiver_thread_ids,
                ..
            },
            INPUT,
        ) => Some(
            json!({"tool": tool, "prompt": prompt, "model": model, "threads": receiver_thread_ids})
                .to_string(),
        ),
        (ThreadItem::DynamicToolCall { arguments, .. }, INPUT) => Some(arguments.to_string()),
        (ThreadItem::DynamicToolCall { output, .. }, OUTPUT) => Some(output.join("\n")),
        // As the row's result says it (review finding 2): why it failed, or that none came.
        (
            ThreadItem::ImageGeneration {
                saved_path,
                revised_prompt,
                has_image,
                failure,
                ..
            },
            OUTPUT,
        ) => Some(match failure {
            Some(why) => why,
            None if !has_image => "No image came back.".to_owned(),
            None => image_text(saved_path.as_deref(), revised_prompt.as_deref()),
        }),
        (ThreadItem::ImageGeneration { revised_prompt, .. }, INPUT) => revised_prompt,
        (ThreadItem::ImageView { path, .. }, INPUT | OUTPUT) => Some(path),
        (ThreadItem::Other { raw, .. }, INPUT) => Some(raw.to_string()),
        _ => None,
    }
}

/// What a generated image's row says when opened: where Codex saved it, then the prompt it gave
/// the image model.
fn image_text(saved_path: Option<&str>, revised_prompt: Option<&str>) -> String {
    let saved = saved_path.map_or_else(
        || "Codex named no file for it.".to_owned(),
        |path| format!("Saved to {path}"),
    );
    match revised_prompt {
        Some(prompt) => format!("{saved}\n\nPrompt Codex used:\n{prompt}"),
        None => saved,
    }
}

/// The last part of a Windows or other path.
fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_owned()
}

/// A picture as its line holds it, and its media type. A generated image's is its item's `result`
/// (base64), its type read from its first bytes: PNG as Codex writes them (0.169.0, c18), else
/// JPEG or WebP when it is one. A viewed image's (`part`) is that `input_image` of a tool call's
/// output, a `data:` address naming its type.
pub(crate) fn image_of(line: &[u8], part: Option<u32>) -> Option<(String, String)> {
    let value: serde_json::Value = serde_json::from_slice(line).ok()?;
    if let Some(part) = part {
        let url = value
            .pointer("/payload/output")?
            .as_array()?
            .iter()
            .filter(|p| p.get("type").and_then(serde_json::Value::as_str) == Some("input_image"))
            .nth(part as usize)?
            .get("image_url")?
            .as_str()?;
        let (media, base64) = url.strip_prefix("data:")?.split_once(";base64,")?;
        return (!base64.is_empty()).then(|| (media.to_owned(), base64.to_owned()));
    }
    let item = value
        .pointer("/payload/item")
        .or_else(|| value.pointer("/params/item"))?;
    let base64 = item.get("result")?.as_str().filter(|r| !r.is_empty())?;
    let media = if base64.starts_with("/9j/") {
        "image/jpeg"
    } else if base64.starts_with("UklGR") {
        "image/webp"
    } else {
        "image/png"
    };
    Some((media.to_owned(), base64.to_owned()))
}

/// A file change's whole patch, read from its line again.
pub(crate) fn patch_of(line: &[u8], part: Option<u32>) -> Option<Vec<String>> {
    let text = std::str::from_utf8(line).ok()?;
    let Line::Item {
        item: ThreadItem::FileChange { changes, .. },
        ..
    } = rollout::read(text).line
    else {
        return None;
    };
    changes.get(part.unwrap_or(0) as usize).map(patch_lines)
}

#[cfg(test)]
mod tests;
