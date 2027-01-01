//! Building the render model from transcript lines, whatever order their chunks arrive in.
//!
//! A cold open reads the newest chunk first and the history behind it later, and growth adds
//! newer chunks after that; so a tool result can arrive before its call, the later copy of a
//! duplicated line before the earlier one, and a compaction summary before its boundary. Every
//! join is keyed by identity (`uuid`, `message.id`, `tool_use_id`, parent), never by
//! adjacency, and the result does not depend on the order (a test checks every split).
//!
//! Rules, from the Phase 0 survey (`reference/protocol-findings` c) and a Phase 3 re-survey of
//! the user's transcripts:
//! - Duplicate `uuid`: the first copy in the file wins, at its position (later copies are
//!   re-writes of old history; taking them breaks the parent chain).
//! - One assistant reply spans every line sharing its `message.id`.
//! - Tool results attach to their call by `tool_use_id`.
//! - The active branch runs back from the last user or assistant line through `parentUuid`,
//!   across each compaction boundary through `logicalParentUuid` (or, when that resolves
//!   nowhere once the whole file is read, the last message before the boundary). A line is
//!   on it too when its parent is and it is an attachment or system line, a tool result whose
//!   call is, or a line of a reply that is. Other lines hanging off it are abandoned: rewinds,
//!   edited prompts, retries. Replies a model fallback withdrew are abandoned as well.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};

use hive_protocol::message::{ContentBlock, ToolResultContent, UserContent};
use serde::Serialize;
use serde_json::Value;
use ts_rs::TS;

use crate::overview::same_path;

use super::texts::{Packed, Texts};

use super::{
    Answered, AttachmentRef, Background, CallRecord, Change, ChangedFile, Command, Compaction,
    ERROR_CHARS, Finding, Handback, Item, ItemBody, LAST_REPLY_BYTES, Notice, PATCH_HEAD_LINES,
    PREVIEW_BYTES, PayloadRef, Preview, Prompt, RECENT_CALLS, Reply, ReplyBlock, Report,
    SUBJECT_BYTES, SentFile, SessionFacts, SideJob, Skill, SkillTurn, SkillWaiting, ToolCall,
    ToolDetail, ToolOutcome, Unreadable,
};
use crate::transcript::line::{self, Body, Line, Meta, UnknownReason};
use crate::transcript::read::Chunk;
use crate::transcript::tool_result::ToolUseResult;
use hashbrown::HashTable;

/// Counts of what was read and what could not be, for diagnostics; never shown as rows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostics {
    pub lines: u64,
    /// Line types Hive has never seen, by type.
    pub unknown_types: BTreeMap<String, u64>,
    pub bad_shapes: u64,
    pub unreadable: u64,
    pub too_long: u64,
    /// Lone-surrogate escapes replaced to read a line.
    pub repaired: u64,
    pub unknown_blocks: u64,
    /// Lines whose `uuid` was already read.
    pub duplicates: u64,
    /// Lines read but not shown, by reason.
    pub hidden: BTreeMap<String, u64>,
}

/// What the metadata lines say about the session; the newest line of each kind wins.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionMeta {
    custom_title: Option<(u64, String)>,
    ai_title: Option<(u64, String)>,
    agent_name: Option<(u64, String)>,
    last_prompt: Option<(u64, String)>,
    branch: Option<(u64, String)>,
    mode: Option<(u64, String)>,
    code_mode: Option<(u64, bool)>,
}

impl SessionMeta {
    pub fn custom_title(&self) -> Option<&str> {
        self.custom_title.as_ref().map(|(_, s)| s.as_str())
    }

    pub fn ai_title(&self) -> Option<&str> {
        self.ai_title.as_ref().map(|(_, s)| s.as_str())
    }

    pub fn agent_name(&self) -> Option<&str> {
        self.agent_name.as_ref().map(|(_, s)| s.as_str())
    }

    pub fn last_prompt(&self) -> Option<&str> {
        self.last_prompt.as_ref().map(|(_, s)| s.as_str())
    }

    /// The git branch on the newest conversation line that names one.
    pub fn branch(&self) -> Option<&str> {
        self.branch.as_ref().map(|(_, s)| s.as_str())
    }

    /// Takes in the branch a conversation line at file offset `pos` names.
    fn note_branch(&mut self, pos: u64, branch: &str) {
        if !branch.is_empty() && self.branch.as_ref().is_none_or(|(at, _)| *at < pos) {
            self.branch = Some((pos, branch.to_owned()));
        }
    }

    /// The permission mode on the newest conversation line that records one (item 210).
    pub fn mode(&self) -> Option<&str> {
        self.mode.as_ref().map(|(_, s)| s.as_str())
    }

    /// Takes in the permission mode a conversation line at file offset `pos` records.
    fn note_mode(&mut self, pos: u64, mode: &str) {
        if !mode.is_empty() && self.mode.as_ref().is_none_or(|(at, _)| *at < pos) {
            self.mode = Some((pos, mode.to_owned()));
        }
    }

    /// Whether the newest `repl-mode` line says the session runs in Code Mode (7b.33).
    pub fn code_mode(&self) -> bool {
        self.code_mode.is_some_and(|(_, on)| on)
    }

    /// Takes in one metadata line at file offset `pos`.
    pub fn note(&mut self, pos: u64, meta: Meta) {
        let (slot, value) = match meta {
            Meta::CustomTitle(s) => (&mut self.custom_title, s),
            Meta::AiTitle(s) => (&mut self.ai_title, s),
            Meta::AgentName(s) => (&mut self.agent_name, s),
            Meta::LastPrompt {
                prompt: Some(s), ..
            } => (&mut self.last_prompt, s),
            Meta::LastPrompt { prompt: None, .. } => return,
            Meta::PermissionMode(mode) => {
                self.note_mode(pos, &mode);
                return;
            }
            Meta::ReplMode(on) => {
                if self.code_mode.is_none_or(|(at, _)| at < pos) {
                    self.code_mode = Some((pos, on));
                }
                return;
            }
        };
        if slot.as_ref().is_none_or(|(at, _)| *at < pos) {
            *slot = Some((pos, value));
        }
    }
}

/// Interned identities: uuids, message ids, tool-use ids and models, each stored once. The largest
/// session has about 75,000, so their text is one string rather than an allocation each.
#[derive(Default)]
struct Names {
    /// Every name's text, one after another.
    text: String,
    /// Where each name ends in `text`, by id; it starts where the one before it ends. Each is a
    /// `u64`: lines are not capped by what they name, so `text` is not capped at a `u32`.
    ends: Vec<u64>,
    /// The ids, found by the hash of their text.
    ids: HashTable<u32>,
    hasher: RandomState,
}

/// The name `id` holds in `text`, by `ends` (see [`Names`]).
fn name_at<'a>(text: &'a str, ends: &[u64], id: u32) -> &'a str {
    let id = id as usize;
    let start = if id == 0 { 0 } else { ends[id - 1] as usize };
    &text[start..ends[id] as usize]
}

impl Names {
    fn id(&mut self, name: &str) -> u32 {
        let hash = self.hasher.hash_one(name);
        let found = self
            .ids
            .find(hash, |&id| name_at(&self.text, &self.ends, id) == name);
        if let Some(&id) = found {
            return id;
        }
        let id = self.ends.len() as u32;
        self.text.push_str(name);
        self.ends.push(self.text.len() as u64);
        self.ids.insert_unique(hash, id, |&other| {
            self.hasher.hash_one(name_at(&self.text, &self.ends, other))
        });
        id
    }

    fn shrink(&mut self) {
        self.text.shrink_to_fit();
        self.ends.shrink_to_fit();
        self.ids
            .shrink_to_fit(|&other| self.hasher.hash_one(name_at(&self.text, &self.ends, other)));
    }

    fn get(&self, name: &str) -> Option<u32> {
        self.ids
            .find(self.hasher.hash_one(name), |&id| self.name(id) == name)
            .copied()
    }

    fn name(&self, id: u32) -> &str {
        name_at(&self.text, &self.ends, id)
    }
}

/// Which item a line belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    /// A reply, by `message.id` (or by `uuid` when the line has none).
    Reply(u32),
    /// A prompt or a notice, by `uuid`.
    Line(u32),
    /// A slash command, by the command line's `uuid` (its output lines name it as parent).
    Command(u32),
    /// A compaction, by the boundary's `uuid` (the summary names it as parent).
    Compaction(u32),
    /// The retries of one API request, by the parent they share.
    Retries(u32),
    /// An unreadable line, by offset.
    Offset(u64),
    /// A non-Claude session's item or notice row, by offset (7b.28 Codex's, [`super::codex`];
    /// 7b.38 Antigravity's).
    Foreign(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    User,
    Assistant,
    Attachment,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Its ancestry is not read yet.
    Pending,
    Active,
    Abandoned,
    /// Under a root that is not on the active branch.
    Detached,
}

/// What one conversation line contributes.
#[derive(Debug)]
///
/// Every variant with data holds it boxed, so a line costs little until it holds something:
/// most lines are hidden attachments, and the largest session has over 100,000 lines.
enum RecBody {
    Prompt(Box<Prompt>),
    Command(Box<CommandRec>),
    CommandOutput(Box<Preview>),
    /// What a `!` command printed (item 146).
    BashOutput(Box<BashRec>),
    ToolResults(Box<[(u32, OutcomeRec)]>),
    Reply(Box<ReplyRec>),
    Boundary(Box<BoundaryRec>),
    Summary(Box<str>),
    Notice(Box<NoticeRec>),
    Handback(Box<HandbackRec>),
    /// A message of the parent session's, copied in as background.
    Background(Box<str>),
    /// A skill's instructions, hidden like any injected line: the Skill call they follow, and
    /// where they are.
    Instructions(Box<(u32, Preview)>),
    Hidden,
}

/// How many items above a page are looked through for sent messages. The transcript is held while
/// they are, so a long session's page does not go to its start; a message further up than this in
/// a turn that still runs shows as on its way.
const SENT_BEFORE: usize = 5_000;

#[derive(Debug)]
struct BashRec {
    output: Option<Preview>,
    errors: Option<Preview>,
}

#[derive(Debug)]
struct CommandRec {
    name: String,
    args: String,
    source: Option<String>,
}

#[derive(Debug)]
struct ReplyRec {
    model: Option<u32>,
    blocks: Box<[BlockRec]>,
    api_error: Option<String>,
    /// Tokens in the context the model was given (`message.usage`).
    context: Option<u64>,
}

/// A reply's block: a tool call as the model keeps it, any other as the UI gets it.
#[derive(Debug)]
enum BlockRec {
    Tool(Box<CallRec>),
    Shown(Box<ReplyBlock>),
}

/// A tool call as the model keeps it (7b.55): what the call's own line says. What others say, its
/// result and its side job's state, is joined when its row is made ([`Transcript::with_result`]).
/// A long session has tens of thousands, so the names are interned and the input is packed.
#[derive(Debug)]
struct CallRec {
    id: u32,
    name: u32,
    subject: Option<Box<str>>,
    /// On an Agent or Task call: the subagent type and the model it asked for.
    spawn: Option<Box<(Option<String>, Option<String>)>>,
    background: bool,
    input: Packed,
    script: Option<Box<super::Script>>,
}

/// A tool's result as the model keeps it (7b.55).
#[derive(Debug)]
struct OutcomeRec {
    text: Packed,
    is_error: bool,
    launched: bool,
    eval: Option<u32>,
    /// What most results do not have.
    more: Option<Box<OutcomeMore>>,
}

#[derive(Debug, Default)]
struct OutcomeMore {
    images: Vec<AttachmentRef>,
    detail: Option<ToolDetail>,
    task: Option<String>,
    agent: Option<String>,
    resumed: Option<String>,
    /// A failed result's first line, which the lists of calls show without unpacking its text.
    error: Option<String>,
}

impl OutcomeMore {
    fn any(&self) -> bool {
        let Self {
            images,
            detail,
            task,
            agent,
            resumed,
            error,
        } = self;
        !images.is_empty()
            || detail.is_some()
            || task.is_some()
            || agent.is_some()
            || resumed.is_some()
            || error.is_some()
    }
}

impl OutcomeRec {
    fn detail(&self) -> Option<&ToolDetail> {
        self.more.as_ref()?.detail.as_ref()
    }

    fn task(&self) -> Option<&str> {
        self.more.as_ref()?.task.as_deref()
    }

    fn agent(&self) -> Option<&str> {
        self.more.as_ref()?.agent.as_deref()
    }

    fn resumed(&self) -> Option<&str> {
        self.more.as_ref()?.resumed.as_deref()
    }

    fn error(&self) -> Option<String> {
        self.is_error.then(|| {
            self.more
                .as_ref()
                .and_then(|more| more.error.clone())
                .unwrap_or_default()
        })
    }
}

#[derive(Debug)]
struct BoundaryRec {
    /// `auto` or `manual`.
    trigger: Option<String>,
    /// The context's size after the compaction, in tokens.
    post_tokens: Option<u64>,
}

#[derive(Debug)]
struct NoticeRec {
    kind: String,
    level: Option<String>,
    text: String,
    retracted: Vec<u32>,
    /// On a task notification: the tool call whose background job it ended, and its status.
    task: Option<(u32, Box<str>)>,
    /// On a task notification naming no tool call, only its tasks: those tasks (a subagent's id,
    /// a shell's background task), and its status. A new CLI process writes one for the work the
    /// process before it left behind (2.1.209 on; 2.1.346 in the user's LibrarianSimulator
    /// session, 2026-12-19, whose subagent Hive showed running two days after).
    orphans: Option<(Vec<u32>, Box<str>)>,
}

/// A subagent's report handed back (a peer's queued message).
#[derive(Debug)]
struct HandbackRec {
    /// The subagent's id, as a name.
    agent: Option<u32>,
    name: Option<String>,
    report: String,
}

/// One conversation line, as kept.
#[derive(Debug)]
struct Rec {
    uuid: u32,
    pos: u64,
    parent: Option<u32>,
    logical_parent: Option<u32>,
    role: Role,
    msg: Option<u32>,
    source_assistant: Option<u32>,
    boundary: bool,
    time: Option<Box<str>>,
    body: RecBody,
    key: Option<Key>,
    state: State,
    /// A line the CLI wrote for a Code Mode script's tool call (`isVirtual`, 7b.33).
    is_virtual: bool,
}

/// A Code Mode script's output, from the `repl-eval` event that delivered it (7b.33).
#[derive(Debug)]
struct EvalRec {
    /// `settled`, or another word for a run that did not end well.
    status: Box<str>,
    output: Preview,
}

/// What a walk up from a script's tool call found (see [`Transcript::script_above`]).
enum ScriptAbove {
    Found(u32),
    /// A line on the way is not read yet.
    Pending,
    None,
}

/// One session's render model.
#[derive(Default)]
pub struct Transcript {
    names: Names,
    /// The start of each call's input and result.
    texts: Texts,
    recs: Vec<Rec>,
    /// The live copy of each `uuid`.
    by_uuid: HashMap<u32, usize>,
    /// Live lines by offset.
    by_pos: BTreeMap<u64, usize>,
    /// Each item's lines, by offset; empty for an unreadable line's item.
    items: HashMap<Key, Vec<usize>>,
    /// Items by position.
    order: BTreeMap<u64, Key>,
    /// Tool-use id to the line holding its result and the result's index there.
    results: HashMap<u32, (usize, usize)>,
    /// Tool-use id to the reply that made the call.
    tool_owner: HashMap<u32, Key>,
    /// Tool-use id to the newest task notification that names it.
    endings: HashMap<u32, usize>,
    /// A task's id to the newest task notification naming it with no tool call (`orphans`).
    task_endings: HashMap<u32, usize>,
    /// A background task's id to the tool call whose result names it (`ToolOutcome::task`).
    task_calls: HashMap<u32, u32>,
    /// A Skill call's id to the earliest line holding the instructions it loaded.
    instructions: HashMap<u32, usize>,
    /// A subagent's id to the tool call that started it, and where that call's result is: the
    /// earliest result that names it (`agentId`).
    agent_calls: HashMap<u32, (u32, u64)>,
    /// Tool-use id to the subagent its result names, the other way round.
    call_agents: HashMap<u32, u32>,
    /// A subagent's id to the SendMessage calls whose results resumed it, by their results'
    /// offsets (item 245).
    resumes: HashMap<u32, BTreeMap<u64, u32>>,
    /// A SendMessage call's id to the subagent its result resumed, the other way round.
    resumed_by: HashMap<u32, u32>,
    /// A subagent's id to its hand-backs read, in file order.
    handbacks: HashMap<u32, Vec<usize>>,
    unreadable: HashMap<u64, Unreadable>,
    complete: bool,
    /// Set while lines are read whose changes nobody takes: no row is made of them.
    quiet: bool,
    meta: SessionMeta,
    diagnostics: Diagnostics,
    /// Set for a session that is not Claude Code's (7b.28 Codex's, whose lines are a rollout's;
    /// 7b.38 Antigravity's), whose model makes its items ([`super::foreign`]).
    foreign: Option<Box<dyn super::foreign::Foreign>>,
    /// Code Mode (7b.33): each script run's output by its eval number, by the offset of the line
    /// that delivered it (a later process can number its runs from 1 again).
    evals: HashMap<u32, BTreeMap<u64, EvalRec>>,
    /// An eval number to the script calls whose results name it.
    eval_calls: HashMap<u32, Vec<u32>>,
    /// Eval numbers read in this batch, whose script calls' replies need drawing again.
    evals_read: Vec<u32>,
    /// The script calls (`REPL`) read, and the `Poll` calls, which show no row.
    scripts: HashSet<u32>,
    polls: HashSet<u32>,
    /// A script's tool-call lines not yet filed under the reply holding the script.
    unscripted: Vec<usize>,
    /// Each filed script tool-call line to the script call that made it.
    script_of: HashMap<usize, u32>,
}

/// Item keys a batch touched or emptied.
#[derive(Default)]
struct Touched {
    keys: HashSet<Key>,
    emptied: HashSet<Key>,
}

impl Transcript {
    pub fn new() -> Self {
        Self::default()
    }

    /// A Codex session's model, read from its rollout's lines (7b.28).
    pub fn new_codex() -> Self {
        Self {
            foreign: Some(Box::<super::codex::Codex>::default()),
            ..Self::default()
        }
    }

    /// An Antigravity session's model, read from the lines Hive keeps of its ACP stream (7b.38).
    pub fn new_agy() -> Self {
        Self {
            foreign: Some(Box::<super::agy::Agy>::default()),
            ..Self::default()
        }
    }

    pub fn is_codex(&self) -> bool {
        self.engine() == crate::index::Engine::Codex
    }

    /// Whose lines the model reads.
    pub fn engine(&self) -> crate::index::Engine {
        self.foreign
            .as_ref()
            .map_or(crate::index::Engine::Claude, |f| f.engine())
    }

    /// For a Codex session: the child thread its subagent call `call` started (7b.28).
    pub fn codex_child(&self, call: &str) -> Option<String> {
        self.foreign.as_ref()?.child_of(call).map(str::to_owned)
    }

    /// A non-Claude session's lines: each item line its row, the notices worked out again.
    fn add_foreign(&mut self, chunk: &Chunk) -> Vec<Change> {
        let mut touched = Touched::default();
        for &(offset, len) in &chunk.too_long {
            self.diagnostics.too_long += 1;
            self.unreadable_item(offset, len, "longer than 16 MiB".into(), &mut touched);
        }
        for i in 0..chunk.lines.len() {
            let bytes = chunk.line(i);
            let pos = chunk.offset(i);
            let len = bytes.len() as u64;
            self.diagnostics.lines += 1;
            let Some(foreign) = self.foreign.as_mut() else {
                break;
            };
            match foreign.add(bytes, pos, len) {
                super::foreign::Added::Item { pos, moved_from } => {
                    if let Some(from) = moved_from {
                        self.order.remove(&from);
                    }
                    self.order.insert(pos, Key::Foreign(pos));
                    touched.keys.insert(Key::Foreign(pos));
                }
                super::foreign::Added::Unreadable(why) => {
                    self.diagnostics.unreadable += 1;
                    self.unreadable_item(pos, len, why, &mut touched);
                }
                super::foreign::Added::Nothing => {}
            }
        }
        let Some(foreign) = self.foreign.as_mut() else {
            return Vec::new();
        };
        for (kind, n) in foreign.take_unknown_kinds() {
            *self.diagnostics.unknown_types.entry(kind).or_default() += n;
        }
        // A spawn whose agent's state moved shows it.
        for pos in foreign.take_touched() {
            if foreign.holds(pos) {
                touched.keys.insert(Key::Foreign(pos));
            }
        }
        let notices = foreign.settle_notices();
        for change in &notices {
            match change {
                Change::Upsert { item } => {
                    self.order.insert(item.pos, Key::Foreign(item.pos));
                }
                Change::Remove { id } => {
                    if let Some(pos) = id
                        .strip_prefix("codex-calls:")
                        .and_then(|p| p.parse::<u64>().ok())
                    {
                        self.order.remove(&pos);
                    }
                }
            }
        }
        let mut changes = self.finish(touched);
        changes.extend(notices);
        changes
    }

    /// A non-Claude session's facts: the model and mode its newest turn ran on (a Codex preset
    /// as the mode, 7b.29), the context its newest count used, its last reply and its jobs.
    fn foreign_facts(&self, foreign: &dyn super::foreign::Foreign) -> SessionFacts {
        SessionFacts {
            model: foreign.model().map(str::to_owned),
            mode: foreign.mode().map(str::to_owned),
            context: foreign.context(),
            last_reply: foreign.last_reply().map(cut_reply),
            jobs: foreign.jobs(),
            ..SessionFacts::default()
        }
    }

    /// Adds one chunk's lines. Chunks may come in any order (newest first for history, newer
    /// for growth); lines within a chunk are in file order. Returns what changed for the UI.
    pub fn add(&mut self, chunk: &Chunk) -> Vec<Change> {
        if self.foreign.is_some() {
            return self.add_foreign(chunk);
        }
        let mut touched = Touched::default();
        for &(offset, len) in &chunk.too_long {
            self.diagnostics.too_long += 1;
            self.unreadable_item(offset, len, "longer than 16 MiB".into(), &mut touched);
        }
        for i in 0..chunk.lines.len() {
            let bytes = chunk.line(i);
            let pos = chunk.offset(i);
            let len = bytes.len() as u64;
            self.diagnostics.lines += 1;
            let parsed = line::parse(bytes);
            self.diagnostics.repaired += parsed.repaired as u64;
            match parsed.line {
                Line::Message(m) => self.insert(*m, pos, len, &mut touched),
                Line::Meta(meta) => self.meta.note(pos, meta),
                Line::Ignored(_) => {}
                Line::Unknown(unknown) => match unknown.reason {
                    UnknownReason::NewType => {
                        let kind = unknown.kind.unwrap_or_default();
                        *self.diagnostics.unknown_types.entry(kind).or_default() += 1;
                    }
                    UnknownReason::BadShape(why) => {
                        self.diagnostics.bad_shapes += 1;
                        let kind = unknown.kind.unwrap_or_default();
                        if matches!(
                            kind.as_str(),
                            "user" | "assistant" | "attachment" | "system"
                        ) {
                            let reason = format!("a {kind} line whose fields did not fit: {why}");
                            self.unreadable_item(pos, len, reason, &mut touched);
                        }
                    }
                },
                Line::Unreadable(why) => {
                    self.diagnostics.unreadable += 1;
                    self.unreadable_item(pos, len, why, &mut touched);
                }
            }
        }
        self.finish(touched)
    }

    /// Says the whole file has been read: a compaction boundary whose `logicalParentUuid`
    /// resolved nowhere now continues from the last message before it.
    pub fn set_complete(&mut self) -> Vec<Change> {
        self.complete = true;
        let changes = self.finish(Touched::default());
        // Nothing grows after this but the lines the CLI appends: drop the slack.
        self.names.shrink();
        self.texts.shrink();
        if let Some(foreign) = &mut self.foreign {
            foreign.shrink();
        }
        self.recs.shrink_to_fit();
        self.by_uuid.shrink_to_fit();
        self.items.shrink_to_fit();
        self.results.shrink_to_fit();
        self.tool_owner.shrink_to_fit();
        self.agent_calls.shrink_to_fit();
        self.call_agents.shrink_to_fit();
        self.handbacks.shrink_to_fit();
        changes
    }

    /// Runs `read`, whose changes its caller drops, without making them: a row's texts are
    /// unpacked to make it, and reading a history would unpack all it had just packed.
    pub(crate) fn quietly<T>(&mut self, read: impl FnOnce(&mut Self) -> T) -> T {
        // Set back as the guard goes, a panic in `read` included: the transcript outlives one
        // (`cache::Shared`), and a model left quiet would say nothing of what it reads after.
        struct Quiet<'a>(&'a mut Transcript);
        impl Drop for Quiet<'_> {
            fn drop(&mut self) {
                self.0.quiet = false;
            }
        }
        self.quiet = true;
        read(Quiet(self).0)
    }

    /// How many items there are.
    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Every item, in file order.
    pub fn items(&self) -> Vec<Item> {
        self.each_item().collect()
    }

    /// Every item, in file order, each built as it is taken: a pass over a whole session that
    /// holds one item at a time (the search's, Phase 7b.4 review RV8).
    pub(crate) fn each_item(&self) -> impl Iterator<Item = Item> + '_ {
        self.order.values().map(|&key| self.item(key))
    }

    /// The messages the user typed and sent, in file order, as far as the history has been read
    /// (Phase 7b.7, item 45): the prompts on the active branch (`render::messages`). Only the
    /// items that are prompts are made, as `Self::item` reads a line item's last line (review
    /// F9: the list is asked with each refresh of a session's facts).
    pub fn user_messages(&self) -> Vec<super::UserMessage> {
        self.prompt_items()
            .filter_map(|item| super::messages::of(&item))
            .collect()
    }

    /// The ids of the user's messages ([`Self::user_messages`]) whose whole text holds `query`,
    /// without regard to case (7b.31, the user's request of 2026-11-12: the message list's search
    /// box). An empty query matches every message; a message of attachments only, whose list row
    /// reads how many it carried, matches by that row's words too.
    pub fn user_messages_matching(&self, query: &str) -> Vec<String> {
        let needle = query.to_lowercase();
        self.prompt_items()
            .filter_map(|item| {
                let message = super::messages::of(&item)?;
                let ItemBody::Prompt(prompt) = &item.body else {
                    return None;
                };
                let found = prompt.text.to_lowercase().contains(&needle)
                    || message.line.to_lowercase().contains(&needle);
                found.then_some(message.item)
            })
            .collect()
    }

    /// The items that are prompts, in file order, each made as it is taken (a Codex session's
    /// borrowed, as its reader keeps them made).
    fn prompt_items(&self) -> Box<dyn Iterator<Item = std::borrow::Cow<'_, Item>> + '_> {
        if let Some(foreign) = &self.foreign {
            return Box::new(
                self.order
                    .values()
                    .filter_map(|key| match key {
                        Key::Foreign(pos) => foreign.item(*pos),
                        _ => None,
                    })
                    .filter(|item| matches!(item.body, ItemBody::Prompt(_)))
                    .map(std::borrow::Cow::Borrowed),
            );
        }
        Box::new(
            self.order
                .values()
                .filter(|key| {
                    matches!(key, Key::Line(_))
                        && self
                            .items
                            .get(key)
                            .and_then(|members| members.last())
                            .is_some_and(|&r| matches!(self.recs[r].body, RecBody::Prompt(_)))
                })
                .map(|&key| std::borrow::Cow::Owned(self.item(key))),
        )
    }

    /// The last `n` items, in file order.
    pub fn tail(&self, n: usize) -> Vec<Item> {
        let mut items: Vec<Item> = self
            .order
            .values()
            .rev()
            .take(n)
            .map(|&k| self.item(k))
            .collect();
        items.reverse();
        items
    }

    /// The items that start at file offset `from` or after it and before `to`, in file order.
    pub fn between(&self, from: u64, to: u64) -> Vec<Item> {
        if from >= to {
            return Vec::new();
        }
        self.order
            .range(from..to)
            .map(|(_, &k)| self.item(k))
            .collect()
    }

    /// Up to `n` items that start before file offset `pos`, in file order: the page above an
    /// item the UI already shows.
    pub fn before(&self, pos: u64, n: usize) -> Vec<Item> {
        let mut items: Vec<Item> = self
            .order
            .range(..pos)
            .rev()
            .take(n)
            .map(|(_, &k)| self.item(k))
            .collect();
        items.reverse();
        items
    }

    /// The ids the messages and typed commands among the [`SENT_BEFORE`] items before file offset
    /// `pos` were sent with, newest first: what a page says has arrived above it. Read off the
    /// lines, no item made.
    pub fn sent_before(&self, pos: u64) -> Vec<String> {
        let sent = |key: &Key| -> Option<String> {
            if let Key::Foreign(at) = key {
                return match &self.foreign.as_ref()?.item(*at)?.body {
                    ItemBody::Prompt(prompt) => prompt.source.clone(),
                    ItemBody::Command(command) => command.source.clone(),
                    _ => None,
                };
            }
            self.items
                .get(key)?
                .iter()
                .find_map(|&r| match &self.recs[r].body {
                    RecBody::Prompt(prompt) => prompt.source.clone(),
                    RecBody::Command(command) => command.source.clone(),
                    _ => None,
                })
        };
        self.order
            .range(..pos)
            .rev()
            .take(SENT_BEFORE)
            .filter_map(|(_, key)| sent(key))
            .collect()
    }

    /// The item holding the line `uuid`, and where it starts, as far as the history has been read
    /// (item 244, a `hive://` link's line): its own item, or for a line with no row of its own (a
    /// tool's result, an attachment) the nearest line above it that has one.
    pub fn locate(&self, uuid: &str) -> Option<crate::links::LinePlace> {
        let mut at = self.names.get(uuid)?;
        for _ in 0..64 {
            let &r = self.by_uuid.get(&at)?;
            let rec = &self.recs[r];
            // A tool's result has no row of its own: its parent, the call's line, is in the reply.
            if let Some(key) = rec.key
                && let Some(pos) = self.key_pos(key)
                && self.order.get(&pos) == Some(&key)
            {
                return Some(crate::links::LinePlace {
                    item: self.key_id(key),
                    pos,
                });
            }
            at = rec.parent?;
        }
        None
    }

    /// Prompts and replies on the active branch: what "the last screen of messages" counts.
    pub fn messages(&self) -> usize {
        if let Some(foreign) = &self.foreign {
            return foreign.messages();
        }
        self.order
            .values()
            .filter(|&&key| {
                let Some(&first) = self.items.get(&key).and_then(|m| m.first()) else {
                    return false;
                };
                let rec = &self.recs[first];
                rec.state != State::Abandoned
                    && matches!(rec.body, RecBody::Prompt(_) | RecBody::Reply(_))
            })
            .count()
    }

    pub fn meta(&self) -> &SessionMeta {
        &self.meta
    }

    pub fn diagnostics(&self) -> &Diagnostics {
        &self.diagnostics
    }

    fn insert(&mut self, m: line::Message, pos: u64, len: u64, touched: &mut Touched) {
        if let Some(branch) = &m.git_branch {
            self.meta.note_branch(pos, branch);
        }
        if let Some(mode) = &m.permission_mode {
            self.meta.note_mode(pos, mode);
        }
        let uuid = self.names.id(&m.uuid);
        if let Some(&existing) = self.by_uuid.get(&uuid) {
            self.diagnostics.duplicates += 1;
            if self.recs[existing].pos <= pos {
                return;
            }
            self.retire(existing, touched);
        }
        let rec = self.rec(uuid, m, pos, len);
        let index = self.recs.len();
        self.recs.push(rec);
        self.by_uuid.insert(uuid, index);
        self.by_pos.insert(pos, index);
        self.attach(index, touched);
    }

    /// Takes a later copy of a line out, for the earlier copy that replaces it.
    fn retire(&mut self, index: usize, touched: &mut Touched) {
        self.by_pos.remove(&self.recs[index].pos);
        self.unscripted.retain(|&r| r != index);
        self.script_of.remove(&index);
        if let Some(key) = self.recs[index].key {
            self.remove_member(key, index, touched);
        }
        if let RecBody::ToolResults(results) = &self.recs[index].body {
            for &(tool, _) in results {
                if self.results.get(&tool).is_some_and(|&(r, _)| r == index) {
                    self.results.remove(&tool);
                    if let Some(&owner) = self.tool_owner.get(&tool) {
                        touched.keys.insert(owner);
                    }
                }
            }
            let pos = self.recs[index].pos;
            let mut gone = Vec::new();
            for (agent, by) in &mut self.resumes {
                if by.remove(&pos).is_some() {
                    gone.push(*agent);
                }
            }
            for agent in gone {
                self.touch_call(agent, touched);
            }
        }
        if let RecBody::Notice(notice) = &self.recs[index].body
            && let Some((tool, _)) = notice.task
            && self.endings.get(&tool) == Some(&index)
        {
            // The newest notification still read ends the job now; this copy is already out of
            // `by_pos`.
            match self.newest_ending(tool) {
                Some(n) => self.endings.insert(tool, n),
                None => self.endings.remove(&tool),
            };
            if let Some(&owner) = self.tool_owner.get(&tool) {
                touched.keys.insert(owner);
            }
            if let Some(&agent) = self.resumed_by.get(&tool) {
                self.touch_call(agent, touched);
            }
        }
        if let RecBody::Notice(notice) = &self.recs[index].body
            && let Some((tasks, _)) = &notice.orphans
        {
            for task in tasks.clone() {
                if self.task_endings.get(&task) != Some(&index) {
                    continue;
                }
                match self.newest_task_ending(task) {
                    Some(n) => self.task_endings.insert(task, n),
                    None => self.task_endings.remove(&task),
                };
                self.touch_task(task, touched);
            }
        }
        if let RecBody::Instructions(found) = &self.recs[index].body
            && self.instructions.get(&found.0) == Some(&index)
        {
            // The earliest copy still read holds them now; this one is already out of `by_pos`.
            let tool = found.0;
            match self.earliest_instructions(tool) {
                Some(n) => self.instructions.insert(tool, n),
                None => self.instructions.remove(&tool),
            };
        }
        // A retired copy is never read again; keep its slot, not its content, but for its calls'
        // texts, which stay packed with their block's others (a hand-back's list
        // skips it, and the earlier copy files itself).
        self.recs[index].body = RecBody::Hidden;
        self.recs[index].time = None;
    }

    /// The command a command's output answers: its parent, or the nearest command above it past
    /// lines Hive hides (injected ones), which the CLI's schema allows between the two (item 223).
    /// `None` when another kind of row comes first, or past a short walk.
    fn command_above(&self, parent: Option<u32>) -> Option<u32> {
        let mut at = parent?;
        for _ in 0..16 {
            let rec = &self.recs[*self.by_uuid.get(&at)?];
            match rec.body {
                RecBody::Command(_) => return Some(at),
                RecBody::Hidden | RecBody::Instructions(_) => at = rec.parent?,
                _ => return None,
            }
        }
        None
    }

    /// Files a new line under its item, or under the tool calls its results answer.
    fn attach(&mut self, index: usize, touched: &mut Touched) {
        let rec = &self.recs[index];
        let key = match &rec.body {
            RecBody::Prompt(_) => Some(Key::Line(rec.uuid)),
            RecBody::Command(_) => Some(Key::Command(rec.uuid)),
            RecBody::CommandOutput(_) | RecBody::BashOutput(_) => Some(Key::Command(
                self.command_above(rec.parent)
                    .unwrap_or(rec.parent.unwrap_or(rec.uuid)),
            )),
            // A Code Mode script's tool call: filed with its script once that is read (7b.33).
            RecBody::Reply(_) if rec.is_virtual => None,
            RecBody::Reply(_) => Some(Key::Reply(rec.msg.unwrap_or(rec.uuid))),
            RecBody::Boundary(_) => Some(Key::Compaction(rec.uuid)),
            RecBody::Summary(_) => Some(Key::Compaction(rec.parent.unwrap_or(rec.uuid))),
            RecBody::Notice(notice) if notice.kind == "api_error" => {
                Some(Key::Retries(rec.parent.unwrap_or(rec.uuid)))
            }
            RecBody::Notice(_) | RecBody::Handback(_) | RecBody::Background(_) => {
                Some(Key::Line(rec.uuid))
            }
            RecBody::ToolResults(_) | RecBody::Instructions(_) | RecBody::Hidden => None,
        };
        // The subagents the results name, filed once the line is.
        let mut agents: Vec<(u32, String)> = Vec::new();
        let mut resumed: Vec<(u32, String)> = Vec::new();
        if let RecBody::ToolResults(results) = &rec.body {
            let pos = rec.pos;
            let tools: Vec<(u32, usize)> = results
                .iter()
                .enumerate()
                .map(|(j, &(t, _))| (t, j))
                .collect();
            agents.extend(
                results
                    .iter()
                    .filter_map(|(t, o)| o.agent().map(|a| (*t, a.to_owned()))),
            );
            resumed.extend(
                results
                    .iter()
                    .filter_map(|(t, o)| o.resumed().map(|a| (*t, a.to_owned()))),
            );
            for &(tool, ref outcome) in results.iter() {
                if let Some(eval) = outcome.eval {
                    let calls = self.eval_calls.entry(eval).or_default();
                    if !calls.contains(&tool) {
                        calls.push(tool);
                    }
                }
                if let Some(task) = outcome.task() {
                    let task = self.names.id(task);
                    self.task_calls.insert(task, tool);
                }
            }
            for (tool, j) in tools {
                let earlier = self
                    .results
                    .get(&tool)
                    .is_some_and(|&(r, _)| self.recs[r].pos < pos);
                if !earlier {
                    self.results.insert(tool, (index, j));
                    if let Some(&owner) = self.tool_owner.get(&tool) {
                        touched.keys.insert(owner);
                    }
                }
            }
        }
        // A task notification ends the job its tool call started; the newest one wins, since a
        // resumed subagent notifies again.
        if let RecBody::Notice(notice) = &rec.body
            && let Some((tool, _)) = notice.task
        {
            let pos = rec.pos;
            let newer = self
                .endings
                .get(&tool)
                .is_some_and(|&n| self.recs[n].pos > pos);
            if !newer {
                self.endings.insert(tool, index);
                if let Some(&owner) = self.tool_owner.get(&tool) {
                    touched.keys.insert(owner);
                }
                if let Some(&agent) = self.resumed_by.get(&tool) {
                    self.touch_call(agent, touched);
                }
            }
        }
        // One naming its tasks only ends the job each started, the newest again winning.
        if let RecBody::Notice(notice) = &self.recs[index].body
            && let Some((tasks, _)) = &notice.orphans
        {
            let pos = self.recs[index].pos;
            for task in tasks.clone() {
                let newer = self
                    .task_endings
                    .get(&task)
                    .is_some_and(|&n| self.recs[n].pos > pos);
                if !newer {
                    self.task_endings.insert(task, index);
                    self.touch_task(task, touched);
                }
            }
        }
        let pos = self.recs[index].pos;
        if let RecBody::Instructions(found) = &self.recs[index].body {
            let tool = found.0;
            let earlier = self
                .instructions
                .get(&tool)
                .is_some_and(|&n| self.recs[n].pos < pos);
            if !earlier {
                self.instructions.insert(tool, index);
            }
        }
        for (tool, agent) in agents {
            let agent = self.names.id(&agent);
            self.name_agent(agent, tool, pos, touched);
        }
        for (tool, agent) in resumed {
            let agent = self.names.id(&agent);
            self.resumes.entry(agent).or_default().insert(pos, tool);
            self.resumed_by.insert(tool, agent);
            self.touch_call(agent, touched);
        }
        if let RecBody::Handback(handback) = &self.recs[index].body
            && let Some(agent) = handback.agent
        {
            let recs = &self.recs;
            let list = self.handbacks.entry(agent).or_default();
            let at = list.partition_point(|&r| recs[r].pos < pos);
            list.insert(at, index);
            self.touch_call(agent, touched);
        }
        let rec = &self.recs[index];
        if let (Some(key @ Key::Reply(_)), RecBody::Reply(reply)) = (key, &rec.body) {
            let tools: Vec<u32> = reply
                .blocks
                .iter()
                .filter_map(|b| match b {
                    BlockRec::Tool(call) => Some(call.id),
                    _ => None,
                })
                .collect();
            for tool in tools {
                self.tool_owner.insert(tool, key);
                // Its subagent's hand-backs now have their call read.
                if let Some(&agent) = self.call_agents.get(&tool) {
                    self.touch_handbacks(agent, touched);
                }
            }
        }
        if let Some(key) = key {
            self.recs[index].key = Some(key);
            self.add_member(key, index, touched);
        } else if self.recs[index].is_virtual && matches!(self.recs[index].body, RecBody::Reply(_))
        {
            self.unscripted.push(index);
        }
    }

    /// Files each script tool-call line waiting for its script under the reply holding that
    /// script, once both are read (7b.33). Once the whole file is read, a line whose script is
    /// nowhere is filed as a reply of its own, as it was before.
    fn place_scripts(&mut self, touched: &mut Touched) {
        for index in std::mem::take(&mut self.unscripted) {
            if self.recs[index].key.is_some() || !matches!(self.recs[index].body, RecBody::Reply(_))
            {
                continue;
            }
            match self.script_above(index) {
                ScriptAbove::Found(tool) => match self.tool_owner.get(&tool).copied() {
                    Some(owner) => {
                        self.script_of.insert(index, tool);
                        self.file_reply(index, owner, touched);
                    }
                    None if !self.complete => self.unscripted.push(index),
                    None => self.file_own(index, touched),
                },
                ScriptAbove::Pending if !self.complete => self.unscripted.push(index),
                ScriptAbove::Pending | ScriptAbove::None => self.file_own(index, touched),
            }
        }
    }

    fn file_own(&mut self, index: usize, touched: &mut Touched) {
        let rec = &self.recs[index];
        let key = Key::Reply(rec.msg.unwrap_or(rec.uuid));
        self.file_reply(index, key, touched);
    }

    /// Files reply line `index` under `key`, which then owns its tool calls.
    fn file_reply(&mut self, index: usize, key: Key, touched: &mut Touched) {
        if let RecBody::Reply(reply) = &self.recs[index].body {
            let tools: Vec<u32> = reply
                .blocks
                .iter()
                .filter_map(|b| match b {
                    BlockRec::Tool(call) => Some(call.id),
                    _ => None,
                })
                .collect();
            for tool in tools {
                self.tool_owner.insert(tool, key);
            }
        }
        self.recs[index].key = Some(key);
        self.add_member(key, index, touched);
    }

    /// The script call a script tool-call line at `index` came from: the nearest script above it,
    /// past hidden lines, the script's other tool calls and their results, and Poll results. The
    /// CLI writes a script's tool calls after the script settles, under the line that delivered
    /// its output (the user's Code Mode session on 2.1.325, 2026-11-16).
    fn script_above(&self, index: usize) -> ScriptAbove {
        let mut at = self.recs[index].parent;
        for _ in 0..64 {
            let Some(uuid) = at else {
                return ScriptAbove::None;
            };
            let Some(&r) = self.by_uuid.get(&uuid) else {
                return ScriptAbove::Pending;
            };
            let rec = &self.recs[r];
            match &rec.body {
                RecBody::Hidden | RecBody::Instructions(_) => {}
                RecBody::Reply(reply) => {
                    let script = reply.blocks.iter().rev().find_map(|b| match b {
                        BlockRec::Tool(call) if call.script.is_some() => Some(call.id),
                        _ => None,
                    });
                    if let Some(tool) = script {
                        return ScriptAbove::Found(tool);
                    }
                    if !rec.is_virtual {
                        return ScriptAbove::None;
                    }
                }
                RecBody::ToolResults(results) => {
                    if let Some(&(tool, _)) =
                        results.iter().rev().find(|(t, _)| self.scripts.contains(t))
                    {
                        return ScriptAbove::Found(tool);
                    }
                    let polls = results.iter().all(|(t, _)| self.polls.contains(t));
                    if !(rec.is_virtual || polls) {
                        // A result whose call is not read yet may be a Poll's.
                        let unread = results
                            .iter()
                            .any(|(t, _)| !self.tool_owner.contains_key(t));
                        return if unread {
                            ScriptAbove::Pending
                        } else {
                            ScriptAbove::None
                        };
                    }
                }
                _ => return ScriptAbove::None,
            }
            at = rec.parent;
        }
        ScriptAbove::None
    }

    /// Notes that the result at `pos` of tool call `tool` names subagent `agent`; the earliest
    /// such result's call is the one that started it.
    fn name_agent(&mut self, agent: u32, tool: u32, pos: u64, touched: &mut Touched) {
        let old = self.agent_calls.get(&agent).copied();
        if old.is_some_and(|(_, at)| at <= pos) {
            return;
        }
        if let Some((old_tool, _)) = old
            && old_tool != tool
        {
            self.call_agents.remove(&old_tool);
            if let Some(&owner) = self.tool_owner.get(&old_tool) {
                touched.keys.insert(owner);
            }
        }
        self.agent_calls.insert(agent, (tool, pos));
        self.call_agents.insert(tool, agent);
        if let Some(&owner) = self.tool_owner.get(&tool) {
            touched.keys.insert(owner);
        }
        self.touch_handbacks(agent, touched);
    }

    /// Touches the reply holding the call that started subagent `agent`, whose row shows its
    /// reports.
    fn touch_call(&self, agent: u32, touched: &mut Touched) {
        if let Some((tool, _)) = self.agent_calls.get(&agent)
            && let Some(&owner) = self.tool_owner.get(tool)
        {
            touched.keys.insert(owner);
        }
    }

    /// Touches the reply holding the call that started task `task`: a subagent (its id is its
    /// task's) or a background shell.
    fn touch_task(&self, task: u32, touched: &mut Touched) {
        let tool = self
            .agent_calls
            .get(&task)
            .map(|&(tool, _)| tool)
            .or_else(|| self.task_calls.get(&task).copied());
        if let Some(owner) = tool.and_then(|t| self.tool_owner.get(&t)) {
            touched.keys.insert(*owner);
        }
    }

    /// Touches the items of subagent `agent`'s hand-backs, which name its call once read.
    fn touch_handbacks(&self, agent: u32, touched: &mut Touched) {
        for &r in self.handbacks.get(&agent).into_iter().flatten() {
            if let Some(key) = self.recs[r].key {
                touched.keys.insert(key);
            }
        }
    }

    fn add_member(&mut self, key: Key, index: usize, touched: &mut Touched) {
        let pos = self.recs[index].pos;
        let members = self.items.entry(key).or_default();
        let old_first = members.first().map(|&r| self.recs[r].pos);
        let at = members.partition_point(|&r| self.recs[r].pos < pos);
        members.insert(at, index);
        if old_first.is_none_or(|old| pos < old) {
            if let Some(old) = old_first {
                self.order.remove(&old);
            }
            self.order.insert(pos, key);
        }
        touched.keys.insert(key);
        touched.emptied.remove(&key);
    }

    fn remove_member(&mut self, key: Key, index: usize, touched: &mut Touched) {
        let Some(members) = self.items.get_mut(&key) else {
            return;
        };
        let old_first = members.first().map(|&r| self.recs[r].pos);
        members.retain(|&r| r != index);
        let new_first = members.first().map(|&r| self.recs[r].pos);
        if new_first != old_first {
            if let Some(old) = old_first {
                self.order.remove(&old);
            }
            if let Some(new) = new_first {
                self.order.insert(new, key);
            }
        }
        if new_first.is_none() {
            self.items.remove(&key);
            touched.keys.remove(&key);
            touched.emptied.insert(key);
        } else {
            touched.keys.insert(key);
        }
    }

    fn unreadable_item(&mut self, pos: u64, len: u64, reason: String, touched: &mut Touched) {
        let key = Key::Offset(pos);
        self.unreadable.insert(pos, Unreadable { reason, len });
        self.items.insert(key, Vec::new());
        self.order.insert(pos, key);
        touched.keys.insert(key);
    }

    /// Re-derives the active branch, then lists the changes for every item touched.
    fn finish(&mut self, mut touched: Touched) -> Vec<Change> {
        self.place_scripts(&mut touched);
        for eval in std::mem::take(&mut self.evals_read) {
            for tool in self.eval_calls.get(&eval).into_iter().flatten() {
                if let Some(&owner) = self.tool_owner.get(tool) {
                    touched.keys.insert(owner);
                }
            }
        }
        for index in self.classify() {
            if let Some(key) = self.recs[index].key
                && self.items.get(&key).and_then(|m| m.first()) == Some(&index)
            {
                touched.keys.insert(key);
            }
        }
        if self.quiet {
            return Vec::new();
        }
        let mut changes: Vec<Change> = touched
            .emptied
            .iter()
            .filter(|key| !self.items.contains_key(key))
            .map(|&key| Change::Remove {
                id: self.key_id(key),
            })
            .collect();
        let mut keys: Vec<(u64, Key)> = touched
            .keys
            .into_iter()
            .filter_map(|key| self.key_pos(key).map(|pos| (pos, key)))
            .collect();
        keys.sort_by_key(|&(pos, _)| pos);
        changes.extend(keys.into_iter().map(|(_, key)| Change::Upsert {
            item: self.item(key),
        }));
        changes
    }

    fn key_pos(&self, key: Key) -> Option<u64> {
        match key {
            Key::Offset(pos) => self.unreadable.contains_key(&pos).then_some(pos),
            Key::Foreign(pos) => self
                .foreign
                .as_ref()
                .is_some_and(|c| c.holds(pos))
                .then_some(pos),
            _ => self.items.get(&key)?.first().map(|&r| self.recs[r].pos),
        }
    }

    fn key_id(&self, key: Key) -> String {
        match key {
            Key::Reply(id) => format!("reply:{}", self.names.name(id)),
            Key::Line(id) => format!("line:{}", self.names.name(id)),
            Key::Command(id) => format!("command:{}", self.names.name(id)),
            Key::Compaction(id) => format!("compaction:{}", self.names.name(id)),
            Key::Retries(id) => format!("retries:{}", self.names.name(id)),
            Key::Offset(pos) => format!("offset:{pos}"),
            Key::Foreign(pos) => self
                .foreign
                .as_ref()
                .and_then(|c| c.item(pos))
                .map_or_else(|| format!("codex-offset:{pos}"), |i| i.id.clone()),
        }
    }

    /// Works out every live line's state; returns the lines whose state changed.
    fn classify(&mut self) -> Vec<usize> {
        let n = self.recs.len();
        let mut state = vec![State::Pending; n];
        let mut done = vec![false; n];
        let live: Vec<usize> = self.by_pos.values().copied().collect();
        let lookup = |uuid: u32| self.by_uuid.get(&uuid).copied();

        let mut retracted = HashSet::new();
        for &r in &live {
            if let RecBody::Notice(notice) = &self.recs[r].body {
                retracted.extend(notice.retracted.iter().filter_map(|&u| lookup(u)));
            }
        }
        for &r in &retracted {
            state[r] = State::Abandoned;
            done[r] = true;
        }

        let mut accepted_msgs = HashSet::new();
        let leaf = live
            .iter()
            .rev()
            .copied()
            .find(|&r| matches!(self.recs[r].role, Role::User | Role::Assistant));
        let mut cursor = leaf;
        let mut walked = vec![false; n];
        while let Some(r) = cursor {
            if walked[r] {
                break;
            }
            walked[r] = true;
            let rec = &self.recs[r];
            // A withdrawn line stays abandoned, but the branch runs on through it.
            if !retracted.contains(&r) {
                state[r] = State::Active;
                done[r] = true;
                if let (Role::Assistant, Some(msg)) = (rec.role, rec.msg) {
                    accepted_msgs.insert(msg);
                }
            }
            cursor = match (rec.parent, rec.boundary) {
                (Some(parent), _) => lookup(parent),
                (None, true) => match rec.logical_parent.and_then(lookup) {
                    Some(logical) => Some(logical),
                    None if rec.logical_parent.is_none() || self.complete => self
                        .by_pos
                        .range(..rec.pos)
                        .rev()
                        .map(|(_, &x)| x)
                        .find(|&x| matches!(self.recs[x].role, Role::User | Role::Assistant)),
                    None => None,
                },
                (None, false) => None,
            };
        }

        loop {
            let mut changed = false;
            for &r in &live {
                if done[r] {
                    continue;
                }
                let rec = &self.recs[r];
                let Some(parent) = rec.parent.and_then(lookup) else {
                    continue;
                };
                if state[parent] != State::Active {
                    continue;
                }
                let joins = match rec.role {
                    Role::Attachment | Role::System => true,
                    Role::User => rec
                        .source_assistant
                        .and_then(lookup)
                        .is_some_and(|s| state[s] == State::Active),
                    Role::Assistant => rec.msg.is_some_and(|m| accepted_msgs.contains(&m)),
                };
                if joins {
                    state[r] = State::Active;
                    done[r] = true;
                    if let (Role::Assistant, Some(msg)) = (rec.role, rec.msg) {
                        accepted_msgs.insert(msg);
                    }
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        for &start in &live {
            if done[start] {
                continue;
            }
            let mut path = Vec::new();
            let mut at = start;
            let verdict = loop {
                path.push(at);
                done[at] = true;
                let rec = &self.recs[at];
                let Some(parent_uuid) = rec.parent else {
                    break State::Detached;
                };
                let Some(parent) = lookup(parent_uuid) else {
                    break State::Pending;
                };
                if done[parent] {
                    break match state[parent] {
                        State::Active | State::Abandoned => State::Abandoned,
                        other => other,
                    };
                }
                at = parent;
            };
            for r in path {
                state[r] = verdict;
            }
        }

        let mut changed = Vec::new();
        for &r in &live {
            if self.recs[r].state != state[r] {
                self.recs[r].state = state[r];
                changed.push(r);
            }
        }
        changed
    }

    /// The item for `key`, built from its lines.
    fn item(&self, key: Key) -> Item {
        if let Key::Foreign(pos) = key
            && let Some(item) = self.foreign.as_ref().and_then(|c| c.item_now(pos))
        {
            return item;
        }
        let id = self.key_id(key);
        if let Key::Offset(pos) = key {
            let unreadable = self.unreadable.get(&pos).cloned().unwrap_or(Unreadable {
                reason: String::new(),
                len: 0,
            });
            return Item {
                id,
                pos,
                time: None,
                abandoned: false,
                body: ItemBody::Unreadable(unreadable),
            };
        }
        let members: &[usize] = self.items.get(&key).map(Vec::as_slice).unwrap_or_default();
        let recs: Vec<&Rec> = members.iter().map(|&r| &self.recs[r]).collect();
        let Some(first) = recs.first() else {
            return Item {
                id,
                pos: 0,
                time: None,
                abandoned: false,
                body: ItemBody::Unreadable(Unreadable {
                    reason: "an item with no lines".into(),
                    len: 0,
                }),
            };
        };
        let body = match key {
            Key::Reply(_) => {
                let mut reply = Reply {
                    model: None,
                    blocks: Vec::new(),
                    api_error: None,
                    context: None,
                };
                // A script's tool calls, by the script call that made them (7b.33).
                let mut script_calls: HashMap<u32, Vec<ToolCall>> = HashMap::new();
                for (&r, rec) in members.iter().zip(&recs) {
                    if let (Some(&script), RecBody::Reply(line)) =
                        (self.script_of.get(&r), &rec.body)
                    {
                        let calls = script_calls.entry(script).or_default();
                        for block in &line.blocks {
                            if let ReplyBlock::Tool(call) = self.with_result(block, rec) {
                                calls.push(*call);
                            }
                        }
                        continue;
                    }
                    if let RecBody::Reply(line) = &rec.body {
                        reply.model = reply
                            .model
                            .or_else(|| line.model.map(|m| self.names.name(m).to_owned()));
                        // The newest line's, as the facts read the newest reply's.
                        reply.context = line.context.or(reply.context);
                        reply.api_error = reply.api_error.or_else(|| line.api_error.clone());
                        reply
                            .blocks
                            .extend(line.blocks.iter().map(|b| self.with_result(b, rec)));
                    }
                }
                for block in &mut reply.blocks {
                    if let ReplyBlock::Tool(call) = block
                        && let Some(script) = call.script.as_mut()
                        && let Some(calls) = self
                            .names
                            .get(&call.id)
                            .and_then(|t| script_calls.remove(&t))
                    {
                        script.calls = calls;
                    }
                }
                ItemBody::Reply(reply)
            }
            Key::Command(_) => {
                let mut command = Command {
                    name: String::new(),
                    args: String::new(),
                    output: None,
                    errors: None,
                    source: None,
                };
                for rec in &recs {
                    match &rec.body {
                        RecBody::Command(c) => {
                            command.name = c.name.clone();
                            command.args = c.args.clone();
                            command.source = c.source.clone();
                        }
                        RecBody::CommandOutput(output) => {
                            command.output = Some(Preview::clone(output));
                        }
                        RecBody::BashOutput(bash) => {
                            command.output = bash.output.clone();
                            command.errors = bash.errors.clone().map(Box::new);
                        }
                        _ => {}
                    }
                }
                ItemBody::Command(command)
            }
            Key::Compaction(_) => {
                let mut compaction = Compaction {
                    trigger: None,
                    summary: None,
                };
                for rec in &recs {
                    match &rec.body {
                        RecBody::Boundary(boundary) => {
                            compaction.trigger = boundary.trigger.clone();
                        }
                        RecBody::Summary(text) => compaction.summary = Some(text.to_string()),
                        _ => {}
                    }
                }
                ItemBody::Compaction(compaction)
            }
            Key::Line(_) | Key::Retries(_) => {
                let last = recs.last().unwrap_or(first);
                match &last.body {
                    RecBody::Prompt(prompt) => ItemBody::Prompt(Prompt::clone(prompt)),
                    RecBody::Notice(notice) => ItemBody::Notice(Notice {
                        subtype: notice.kind.clone(),
                        level: notice.level.clone(),
                        text: notice.text.clone(),
                        count: recs.len() as u32,
                    }),
                    RecBody::Handback(handback) => ItemBody::Handback(Handback {
                        agent: handback.agent.map(|a| self.names.name(a).to_owned()),
                        name: handback.name.clone(),
                        report: handback.report.clone(),
                        call: handback.agent.and_then(|a| self.call_of(a)),
                    }),
                    RecBody::Background(text) => ItemBody::Background(Background {
                        text: text.to_string(),
                    }),
                    _ => ItemBody::Unreadable(Unreadable {
                        reason: "a line filed under the wrong item".into(),
                        len: 0,
                    }),
                }
            }
            Key::Offset(_) | Key::Foreign(_) => unreachable_offset(),
        };
        Item {
            id,
            pos: first.pos,
            time: first.time.as_deref().map(str::to_owned),
            abandoned: first.state == State::Abandoned,
            body,
        }
    }

    /// A block of reply line `rec` as the UI gets it: a tool call carries its line's time and,
    /// once read, its result with the result line's time.
    fn with_result(&self, block: &BlockRec, rec: &Rec) -> ReplyBlock {
        match block {
            BlockRec::Tool(call) => ReplyBlock::Tool(Box::new(self.whole_call(call, rec))),
            BlockRec::Shown(block) => ReplyBlock::clone(block),
        }
    }

    /// Tool call `call` of reply line `rec`, as its row shows it.
    fn whole_call(&self, call: &CallRec, rec: &Rec) -> ToolCall {
        let read = self.result_of(call.id);
        let result = read.map(|(outcome, line)| {
            let mut result = self.outcome(outcome, line);
            // A script's output, in place of "(dispatched #N)", once its event is read (7b.33).
            if let Some(eval) = result.eval
                && let Some(found) = self.eval_output(call.id, eval)
            {
                result.text = found.output.clone();
                result.is_error = &*found.status != "settled";
            }
            Box::new(result)
        });
        let job = self.job(call, read.map(|(outcome, _)| outcome));
        let (agent, asked_model) = call.spawn.as_deref().cloned().unwrap_or_default();
        ToolCall {
            id: self.names.name(call.id).to_owned(),
            name: self.names.name(call.name).to_owned(),
            subject: call.subject.as_deref().map(str::to_owned),
            agent,
            asked_model,
            background: call.background,
            job: job.map(|(kind, _)| kind.to_owned()),
            job_state: job.map(|(_, state)| state.to_owned()),
            time: rec.time.as_deref().map(str::to_owned),
            input: self.texts.unpack(&call.input, rec.pos),
            reports: self.reports(call.id),
            resumed_call: read
                .and_then(|(outcome, _)| outcome.resumed())
                .and_then(|agent| self.names.get(agent))
                .and_then(|agent| self.call_of(agent)),
            result,
            script: call.script.clone(),
        }
    }

    /// The result `outcome` of result line `rec`, as its call's row shows it.
    fn outcome(&self, outcome: &OutcomeRec, rec: &Rec) -> ToolOutcome {
        let more = outcome.more.as_deref();
        ToolOutcome {
            text: self.texts.unpack(&outcome.text, rec.pos),
            is_error: outcome.is_error,
            images: more.map(|m| m.images.clone()).unwrap_or_default(),
            time: rec.time.as_deref().map(str::to_owned),
            detail: more.and_then(|m| m.detail.clone()),
            launched: outcome.launched,
            task: more.and_then(|m| m.task.clone()),
            agent: more.and_then(|m| m.agent.clone()),
            resumed: more.and_then(|m| m.resumed.clone()),
            eval: outcome.eval,
        }
    }

    /// The output of script run `eval` that script call `tool` started: the first event naming the
    /// run after the call's result, or the newest one when none is after it.
    fn eval_output(&self, tool: u32, eval: u32) -> Option<&EvalRec> {
        let by_pos = self.evals.get(&eval)?;
        let after = self
            .results
            .get(&tool)
            .map_or(0, |&(r, _)| self.recs[r].pos);
        by_pos
            .range(after..)
            .next()
            .or_else(|| by_pos.iter().next_back())
            .map(|(_, found)| found)
    }

    /// The call that started subagent `agent`, once both it and the result naming the subagent
    /// are read.
    fn call_of(&self, agent: u32) -> Option<String> {
        let &(tool, _) = self.agent_calls.get(&agent)?;
        self.tool_owner
            .contains_key(&tool)
            .then(|| self.names.name(tool).to_owned())
    }

    /// The reports handed back by the subagent tool call `tool` started, oldest first.
    fn reports(&self, tool: u32) -> Vec<Report> {
        let Some(agent) = self.call_agents.get(&tool) else {
            return Vec::new();
        };
        self.handbacks
            .get(agent)
            .into_iter()
            .flatten()
            .filter_map(|&r| match &self.recs[r].body {
                RecBody::Handback(handback) => Some(Report {
                    time: self.recs[r].time.as_deref().map(str::to_owned),
                    text: handback.report.clone(),
                }),
                _ => None,
            })
            .collect()
    }

    /// The side job `call` started, if it started one, and where it stands: the notification
    /// that ended it, else its result, else `started`. A shell is a side job when it asked to
    /// run in the background or its result says the CLI moved it there (past its timeout). One
    /// rule for the rows and the facts.
    fn job(
        &self,
        call: &CallRec,
        result: Option<&OutcomeRec>,
    ) -> Option<(&'static str, &'static str)> {
        let launched = result.is_some_and(|o| o.launched);
        let (kind, detached) = job(self.names.name(call.name), call.background || launched)?;
        let ending = self
            .ending_index(call.id, result)
            .and_then(|n| self.ending_status(n));
        if self.resumed(call.id).is_some() {
            // Resumed: the newest resume's notice ends it, and until then it runs (item 245).
            let state = match ending {
                Some("completed") => "done",
                Some("failed") => "failed",
                Some(_) => "stopped",
                None => "started",
            };
            return Some((kind, state));
        }
        let state = match (ending, result) {
            (Some("completed"), _) => "done",
            (Some("failed"), _) => "failed",
            (Some(_), _) => "stopped",
            (None, Some(o)) if o.is_error => "failed",
            (None, Some(_)) if !detached => "done",
            _ => "started",
        };
        Some((kind, state))
    }

    /// The newest SendMessage call that resumed the subagent the call `tool` started, and how
    /// many did (item 245); `None` when none has.
    fn resumed(&self, tool: u32) -> Option<(u32, u32)> {
        let agent = self.call_agents.get(&tool)?;
        let by = self.resumes.get(agent)?;
        let (_, &newest) = by.last_key_value()?;
        Some((newest, by.len() as u32))
    }

    /// The status of task notification `n`.
    fn ending_status(&self, n: usize) -> Option<&str> {
        match &self.recs[n].body {
            RecBody::Notice(notice) => notice
                .task
                .as_ref()
                .map(|(_, status)| &**status)
                .or_else(|| notice.orphans.as_ref().map(|(_, status)| &**status)),
            _ => None,
        }
    }

    /// The newest task notification read that ends the job tool call `tool` started: one naming
    /// the call (once resumed, the newest resume's call, item 245), or one naming only its task
    /// (its subagent, or the shell's background task) written since it started or was resumed.
    fn ending_index(&self, tool: u32, result: Option<&OutcomeRec>) -> Option<usize> {
        let agent = self.call_agents.get(&tool).copied();
        let resume = agent
            .and_then(|a| self.resumes.get(&a))
            .and_then(|by| by.last_key_value());
        let (by_call, since) = match resume {
            Some((&pos, resume)) => (self.endings.get(resume).copied(), Some(pos)),
            None => (self.endings.get(&tool).copied(), None),
        };
        let task = agent.or_else(|| {
            result
                .and_then(OutcomeRec::task)
                .and_then(|t| self.names.get(t))
        });
        let by_task = task
            .and_then(|t| self.task_endings.get(&t).copied())
            .filter(|&n| since.is_none_or(|pos| self.recs[n].pos > pos));
        match (by_call, by_task) {
            (Some(a), Some(b)) if self.recs[b].pos > self.recs[a].pos => Some(b),
            (a, b) => a.or(b),
        }
    }

    /// The newest task notification still read that names task `task` only.
    fn newest_task_ending(&self, task: u32) -> Option<usize> {
        self.by_pos.values().rev().copied().find(|&n| {
            matches!(&self.recs[n].body, RecBody::Notice(notice)
                if notice.orphans.as_ref().is_some_and(|(tasks, _)| tasks.contains(&task)))
        })
    }

    /// The newest task notification still read that names `tool`.
    fn newest_ending(&self, tool: u32) -> Option<usize> {
        self.by_pos.values().rev().copied().find(|&n| {
            matches!(&self.recs[n].body, RecBody::Notice(notice)
                if notice.task.as_ref().is_some_and(|(t, _)| *t == tool))
        })
    }

    /// The result read for tool call `tool`, and its line.
    fn result_of(&self, tool: u32) -> Option<(&OutcomeRec, &Rec)> {
        let &(r, j) = self.results.get(&tool)?;
        let rec = &self.recs[r];
        match &rec.body {
            RecBody::ToolResults(results) => results.get(j).map(|(_, o)| (o, rec)),
            _ => None,
        }
    }

    /// The session's tool calls, in session order, as far as the history has been read: the
    /// items on the active branch, as the facts and the edits take them.
    pub fn calls(&self) -> Vec<CallRecord> {
        if self.foreign.is_some() {
            return self
                .foreign_calls()
                .map(|(key, time, call)| {
                    let result = call.result.as_deref();
                    CallRecord {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        subject: call.subject.clone(),
                        item: self.key_id(key),
                        // A call's own times where its row has them (an Antigravity call, 7b.45),
                        // else its item's.
                        started: call.time.as_deref().or(time).map(str::to_owned),
                        ended: result
                            .and_then(|o| o.time.as_deref().or(time))
                            .map(str::to_owned),
                        failed: result.is_some_and(|o| o.is_error),
                        error: result.and_then(|o| o.is_error.then(|| first_line(&o.text.text))),
                        job: call.job.clone(),
                        input_bytes: call.input.full_len,
                        output_bytes: result.map(|o| o.text.full_len),
                    }
                })
                .collect();
        }
        let mut calls = Vec::new();
        for (key, members) in self.active_replies() {
            for &r in members {
                let RecBody::Reply(reply) = &self.recs[r].body else {
                    continue;
                };
                for block in &reply.blocks {
                    let BlockRec::Tool(call) = block else {
                        continue;
                    };
                    calls.push(self.call_record(key, r, call));
                }
            }
        }
        calls
    }

    /// One tool call slim, as the table, the timeline and the right panel's newest calls list it:
    /// the call `call`, in reply line `r` of item `key`.
    fn call_record(&self, key: Key, r: usize, call: &CallRec) -> CallRecord {
        let read = self.result_of(call.id);
        let job = self.job(call, read.map(|(o, _)| o));
        CallRecord {
            id: self.names.name(call.id).to_owned(),
            name: self.names.name(call.name).to_owned(),
            subject: call.subject.as_deref().map(str::to_owned),
            item: self.key_id(key),
            started: self.recs[r].time.as_deref().map(str::to_owned),
            ended: read
                .and_then(|(_, line)| line.time.as_deref())
                .map(str::to_owned),
            failed: read.is_some_and(|(o, _)| o.is_error),
            error: read.and_then(|(o, _)| o.error()),
            job: job.map(|(kind, _)| kind.to_owned()),
            input_bytes: call.input.full_len,
            output_bytes: read.map(|(o, _)| o.text.full_len),
        }
    }

    /// The tool call `id` as its row has it (its result and reports with it), for the inspector;
    /// `None` when no reply read made it.
    pub fn call(&self, id: &str) -> Option<ToolCall> {
        // A Codex or Antigravity session's calls are its model's items' (7b.39, the user's report
        // of 2026-12-03: Open on an Antigravity call found none), as its row shows it now: a Codex
        // spawn's state is set by later lines (7b.39 re-review).
        if let Some(foreign) = self.foreign.as_deref() {
            let (key, _, _) = self.foreign_calls().find(|(_, _, call)| call.id == id)?;
            let Key::Foreign(pos) = key else { return None };
            let ItemBody::Reply(reply) = foreign.item_now(pos)?.body else {
                return None;
            };
            return reply.blocks.into_iter().find_map(|block| match block {
                ReplyBlock::Tool(call) if call.id == id => Some(*call),
                _ => None,
            });
        }
        let tool = self.names.get(id)?;
        let key = self.tool_owner.get(&tool)?;
        for &r in self.items.get(key)? {
            let RecBody::Reply(reply) = &self.recs[r].body else {
                continue;
            };
            for block in &reply.blocks {
                if let BlockRec::Tool(call) = block
                    && call.id == tool
                {
                    return Some(self.whole_call(call, &self.recs[r]));
                }
            }
        }
        None
    }

    /// A Codex or Antigravity session's tool calls in session order, each with its item's key
    /// and time.
    fn foreign_calls(&self) -> impl Iterator<Item = (Key, Option<&str>, &ToolCall)> {
        let foreign = self.foreign.as_deref();
        self.order
            .values()
            .filter_map(move |&key| {
                let Key::Foreign(pos) = key else { return None };
                foreign?.item(pos).map(|item| (key, item))
            })
            .flat_map(|(key, item)| {
                let blocks = match &item.body {
                    ItemBody::Reply(reply) => reply.blocks.as_slice(),
                    _ => &[],
                };
                blocks.iter().filter_map(move |block| match block {
                    ReplyBlock::Tool(call) => Some((key, item.time.as_deref(), call.as_ref())),
                    _ => None,
                })
            })
    }

    /// The replies on the active branch, in file order, with their lines.
    fn active_replies(&self) -> impl Iterator<Item = (Key, &[usize])> {
        self.order.values().filter_map(|&key| {
            let Key::Reply(_) = key else {
                return None;
            };
            let members = self.items.get(&key)?;
            let first = *members.first()?;
            (self.recs[first].state != State::Abandoned).then_some((key, members.as_slice()))
        })
    }

    /// The edits the session made to the file at `path` (a changed file's path as
    /// [`SessionFacts::files`] gives it), in session order, as far as the history has been read:
    /// each tool call whose result carries a patch, as the chat's rows show it. One rule with the
    /// facts: the items on the active branch, and a path as Windows compares it (7b.9, item 56).
    pub fn edits(&self, path: &str) -> Vec<ToolCall> {
        let path = same_path(path);
        let mut edits = Vec::new();
        for (_, members) in self.active_replies() {
            for &r in members {
                let RecBody::Reply(reply) = &self.recs[r].body else {
                    continue;
                };
                for block in &reply.blocks {
                    let BlockRec::Tool(call) = block else {
                        continue;
                    };
                    if call.subject.as_deref().is_none_or(|s| same_path(s) != path) {
                        continue;
                    }
                    // Asked of the record, so a call that failed is not unpacked.
                    let patched = self
                        .result_of(call.id)
                        .is_some_and(|(o, _)| matches!(o.detail(), Some(ToolDetail::Patch { .. })));
                    if patched {
                        edits.push(self.whole_call(call, &self.recs[r]));
                    }
                }
            }
        }
        edits
    }

    /// What the history says beside its rows, from the items on the active branch.
    pub fn facts(&self) -> SessionFacts {
        if let Some(foreign) = &self.foreign {
            return self.foreign_facts(foreign.as_ref());
        }
        let mut facts = SessionFacts {
            branch: self.meta.branch().map(str::to_owned),
            mode: self.meta.mode().map(str::to_owned),
            code_mode: self.meta.code_mode(),
            ..SessionFacts::default()
        };
        // By the path as Windows compares it; an entry shows the newest casing, the first seen.
        let mut files: HashMap<String, usize> = HashMap::new();
        // Read newest first: once an item that ends a turn (`ends_turn`: a prompt, a command or a
        // background job's notice) is passed, every earlier item is in a turn that has ended, and
        // so is every skill it loaded.
        let mut turn_over = false;
        // A compaction newer than every reply sets the context: the reply before it was given
        // the context it replaced (seen 2026-10-22: 403k shown after /compact).
        let mut context_known = false;
        for key in self.order.values().rev() {
            let Some(members) = self.items.get(key) else {
                continue;
            };
            let Some(&first) = members.first() else {
                continue;
            };
            if self.recs[first].state == State::Abandoned {
                continue;
            }
            turn_over |= self.ends_turn(*key);
            if let (Key::Compaction(_), RecBody::Boundary(boundary)) = (key, &self.recs[first].body)
                && !context_known
            {
                facts.context = boundary.post_tokens;
                context_known = true;
            }
            let Key::Reply(_) = key else {
                continue;
            };
            if facts.last_reply.is_none() {
                facts.last_reply = self.reply_text(members);
            }
            for &r in members.iter().rev() {
                let RecBody::Reply(reply) = &self.recs[r].body else {
                    continue;
                };
                let time = self.recs[r].time.as_deref();
                if facts.model.is_none()
                    && reply.api_error.is_none()
                    && let Some(model) = reply
                        .model
                        .map(|m| self.names.name(m))
                        .filter(|m| *m != "<synthetic>")
                {
                    facts.model = Some(model.to_owned());
                    if !context_known {
                        facts.context = reply.context;
                        context_known = true;
                    }
                }
                for block in reply.blocks.iter().rev() {
                    let BlockRec::Tool(call) = block else {
                        continue;
                    };
                    if facts.calls.len() < RECENT_CALLS {
                        facts.calls.push(self.call_record(*key, r, call));
                    }
                    let read = self.result_of(call.id);
                    let result = read.map(|(o, _)| o);
                    if let (
                        Some(path),
                        Some(ToolDetail::Patch {
                            added,
                            removed,
                            created,
                            ..
                        }),
                    ) = (call.subject.as_deref(), result.and_then(OutcomeRec::detail))
                    {
                        let key = same_path(path);
                        match files.get(&key) {
                            Some(&at) => {
                                let file = &mut facts.files[at];
                                file.added += added;
                                file.removed += removed;
                                file.created |= created;
                            }
                            None => {
                                files.insert(key, facts.files.len());
                                facts.files.push(ChangedFile {
                                    path: path.to_owned(),
                                    added: *added,
                                    removed: *removed,
                                    created: *created,
                                });
                            }
                        }
                    }
                    if let Some((kind, state)) = self.job(call, result) {
                        // Ended by its notification, else by its result; not yet when started.
                        let resumed = self.resumed(call.id);
                        let ending = self.ending_index(call.id, result);
                        let ended = match state {
                            "started" => None,
                            _ => ending
                                .and_then(|n| self.recs[n].time.as_deref())
                                .or(read.and_then(|(_, line)| line.time.as_deref())),
                        };
                        let mut job = self.side_job(call, kind, state, time, ended);
                        job.resumes = resumed.map(|(_, n)| n);
                        if kind == "agent" {
                            job.agent = self
                                .call_agents
                                .get(&call.id)
                                .map(|&a| self.names.name(a).to_owned());
                        }
                        if kind == "shell" {
                            job.task = result.and_then(|o| o.task()).map(str::to_owned);
                        }
                        facts.jobs.push(job);
                    } else if self.names.name(call.name) == "Skill" {
                        // A skill runs in the session itself: it has no task lines, and it ends
                        // with the turn that loaded it. One that forked ends with its fork: the
                        // result that names the fork is written as the fork's transcript ends
                        // (within half a second on all 13 looked at, 2026-10-31).
                        let (state, ended) = match result {
                            Some(o) if o.is_error => ("failed", None),
                            Some(o) if o.agent().is_some() => {
                                ("done", read.and_then(|(_, line)| line.time.as_deref()))
                            }
                            _ if turn_over => ("done", None),
                            _ => ("started", None),
                        };
                        let mut job = self.side_job(call, "skill", state, time, ended);
                        // A failed call ran no fork (7b.23 review finding 5).
                        job.forked = result.map(|o| !o.is_error && o.agent().is_some());
                        facts.jobs.push(job);
                    }
                }
            }
        }
        facts
    }

    /// The right panel's entry for the side job of `kind` that `call` started at `started`,
    /// standing at `state`, ended at `ended`.
    fn side_job(
        &self,
        call: &CallRec,
        kind: &str,
        state: &str,
        started: Option<&str>,
        ended: Option<&str>,
    ) -> SideJob {
        let (agent, asked_model) = call.spawn.as_deref().cloned().unwrap_or_default();
        let subject = call.subject.as_deref().map(str::to_owned);
        let (name, detail) = if kind == "agent" {
            (
                agent.unwrap_or_else(|| self.names.name(call.name).to_owned()),
                subject,
            )
        } else {
            (subject.unwrap_or_default(), None)
        };
        SideJob {
            id: self.names.name(call.id).to_owned(),
            kind: kind.into(),
            name,
            detail,
            state: state.into(),
            started: started.map(str::to_owned),
            ended: ended.map(str::to_owned),
            task: None,
            forked: None,
            resumes: None,
            agent: None,
            model: asked_model,
        }
    }

    /// Whether item `key` ends the turn before it: a prompt typed (a message sent while a turn
    /// ran joins that turn, p23), a background job's notice that starts a turn, or a command. One
    /// rule for the facts' skills and a skill's turn;
    /// a prompt edited away later was still typed after the turn (the facts skip abandoned items
    /// before they ask).
    fn ends_turn(&self, key: Key) -> bool {
        let Some(&first) = self.items.get(&key).and_then(|m| m.first()) else {
            return false;
        };
        match (key, &self.recs[first].body) {
            (Key::Line(_), RecBody::Prompt(prompt)) => !prompt.queued,
            // A background job's notice written as a line of the user's starts a turn of its own;
            // one queued while the session was busy joins the turn running (1,397 of 1,459 such
            // lines follow a finished turn, and 1,094 of 1,164 queued ones a tool's result, in the
            // user's transcripts on 2026-10-31).
            // One right after a tool's result (44 of the 1,459) came with the model's turn still
            // open, so it joins that turn too (item 129).
            (Key::Line(_), RecBody::Notice(notice)) => {
                notice.kind == "task"
                    && self.recs[first].role == Role::User
                    && !self.follows_a_result(first)
            }
            (Key::Command(_), _) => true,
            _ => false,
        }
    }

    /// Whether the line at `rec` follows a tool's result, past the lines the chat hides (reminders,
    /// hooks' context), which the CLI may write between them.
    fn follows_a_result(&self, rec: usize) -> bool {
        let mut at = rec;
        // A parent that loops would be a broken file; it is read as following nothing.
        for _ in 0..self.recs.len() {
            let Some(&parent) = self.recs[at]
                .parent
                .and_then(|parent| self.by_uuid.get(&parent))
            else {
                return false;
            };
            match self.recs[parent].body {
                RecBody::ToolResults(_) => return true,
                RecBody::Hidden | RecBody::Instructions(_) => at = parent,
                _ => return false,
            }
        }
        false
    }

    /// The earliest line still read holding the instructions Skill call `tool` loaded.
    fn earliest_instructions(&self, tool: u32) -> Option<usize> {
        self.by_pos.values().copied().find(
            |&r| matches!(&self.recs[r].body, RecBody::Instructions(found) if found.0 == tool),
        )
    }

    /// What the Skill call `id` ran, as far as the history has been read: the fork its result
    /// names, else the items of its turn from position `from` on (every one when `None`) with its
    /// instructions. `None` when no reply read made a Skill call `id`.
    pub fn skill(&self, id: &str, from: Option<u64>) -> Option<Skill> {
        let tool = self.names.get(id)?;
        let key = *self.tool_owner.get(&tool)?;
        let made = self.items.get(&key)?.iter().any(|&r| {
            matches!(&self.recs[r].body, RecBody::Reply(reply) if reply.blocks.iter().any(
                |b| matches!(b, BlockRec::Tool(call) if call.id == tool && self.names.name(call.name) == "Skill")))
        });
        if !made {
            return None;
        }
        if let Some(agent) = self
            .result_of(tool)
            .and_then(|(o, _)| o.agent().map(str::to_owned))
        {
            return Some(Skill::Forked { agent });
        }
        // From the reply that made the call, which is no prompt and no command.
        let start = self.key_pos(key)?;
        let mut items = Vec::new();
        let mut ended = false;
        for (&pos, &k) in self.order.range(start..) {
            if self.ends_turn(k) {
                ended = true;
                break;
            }
            if from.is_none_or(|from| pos >= from) {
                items.push(self.item(k));
            }
        }
        let instructions = self
            .instructions
            .get(&tool)
            .and_then(|&r| match &self.recs[r].body {
                RecBody::Instructions(found) => Some(found.1.clone()),
                _ => None,
            });
        Some(Skill::Turn(SkillTurn {
            instructions,
            items,
            ended,
        }))
    }

    /// Skill call `id` while no result of it is read (item 240): its skill's name, when the
    /// reply that made it was written, and the forks the session's other Skill results name.
    /// `None` once its result is read, or when no reply read made it.
    pub fn skill_waiting(&self, id: &str) -> Option<SkillWaiting> {
        let calls = self.calls();
        let call = calls.iter().find(|c| c.id == id && c.name == "Skill")?;
        let result = |id: &str| self.result_of(self.names.get(id)?);
        if result(id).is_some() {
            return None;
        }
        let claimed = calls
            .iter()
            .filter(|c| c.name == "Skill")
            .filter_map(|c| result(&c.id)?.0.agent().map(str::to_owned))
            .collect();
        Some(SkillWaiting {
            skill: call.subject.clone()?,
            called: call.started.clone()?,
            claimed,
        })
    }

    /// A reply's text blocks, joined and cut to [`LAST_REPLY_BYTES`]; `None` when it has none.
    fn reply_text(&self, members: &[usize]) -> Option<String> {
        let mut text = String::new();
        for &r in members {
            let RecBody::Reply(reply) = &self.recs[r].body else {
                continue;
            };
            // The CLI's own replies (an API error, "No response requested.") are not the model's.
            if reply.api_error.is_some()
                || reply
                    .model
                    .is_some_and(|m| self.names.name(m) == "<synthetic>")
            {
                continue;
            }
            for block in &reply.blocks {
                if let BlockRec::Shown(block) = block
                    && let ReplyBlock::Text { text: part } = &**block
                    && !part.trim().is_empty()
                {
                    if !text.is_empty() {
                        text.push_str("\n\n");
                    }
                    text.push_str(part.trim());
                }
            }
        }
        if text.is_empty() {
            return None;
        }
        if text.len() > LAST_REPLY_BYTES {
            let mut cut = LAST_REPLY_BYTES;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
        }
        Some(text)
    }

    /// Turns a parsed conversation line into what is kept of it.
    fn rec(&mut self, uuid: u32, m: line::Message, pos: u64, len: u64) -> Rec {
        let source = |block: usize| PayloadRef {
            offset: pos,
            len,
            block: block as u32,
            part: None,
        };
        let mut msg = None;
        let mut source_assistant = None;
        let mut boundary = false;
        let (role, body) = match m.body {
            Body::User(user) => {
                source_assistant = user
                    .source_tool_assistant
                    .as_deref()
                    .map(|s| self.names.id(s));
                let body = if m.meta
                    && let Some(other) = &m.from_other
                {
                    // A message the parent session (or another) sent this one: not the user's
                    // and not the CLI's own, so shown, without the frame the CLI puts round it.
                    let words = other
                        .body
                        .clone()
                        .unwrap_or_else(|| unframed(&text_of(&user.content)).to_owned());
                    notice(
                        "message".into(),
                        None,
                        format!("From {}: {words}", other.who),
                        Vec::new(),
                    )
                } else if m.meta {
                    let hidden = self.hide("user: isMeta");
                    // A skill's instructions name the call that loaded them: its sheet shows them.
                    match &user.source_tool_use {
                        Some(tool) => {
                            let tool = self.names.id(tool);
                            let text = text_of(&user.content);
                            let at = source(first_text_block(&user.content));
                            RecBody::Instructions(Box::new((tool, preview(&text, at))))
                        }
                        None => hidden,
                    }
                } else if user.compact_summary {
                    RecBody::Summary(text_of(&user.content).into_boxed_str())
                } else {
                    let mut body = self.user_body(user.content, user.tool_use_result, &source);
                    match &mut body {
                        RecBody::Prompt(prompt) => prompt.source = Some(m.uuid.clone()),
                        RecBody::Command(command) => command.source = Some(m.uuid.clone()),
                        _ => {}
                    }
                    body
                };
                (Role::User, body)
            }
            Body::Assistant(a) => {
                msg = a.id.as_deref().map(|id| self.names.id(id));
                let mut blocks = Vec::new();
                let mut polled = false;
                for (i, block) in a.content.into_iter().enumerate() {
                    let shown = match block {
                        ContentBlock::Text(t) => ReplyBlock::Text { text: t.text },
                        ContentBlock::Thinking(t) => ReplyBlock::Thinking { text: t.thinking },
                        ContentBlock::ToolUse(t) => {
                            let tool = self.names.id(&t.id);
                            let script = (t.name == "REPL").then(|| {
                                self.scripts.insert(tool);
                                Box::new(super::script::script_code(&t.input))
                            });
                            // A Poll call only fetches a Code Mode script's output, which its
                            // script's row shows (7b.33): no row of its own.
                            if t.name == "Poll" {
                                self.polls.insert(tool);
                                polled = true;
                                continue;
                            }
                            let input = serde_json::to_string(&t.input).unwrap_or_default();
                            let spawns = matches!(t.name.as_str(), "Agent" | "Task");
                            let asked = |key: &str| {
                                t.input.get(key).and_then(Value::as_str).map(str::to_owned)
                            };
                            blocks.push(BlockRec::Tool(Box::new(CallRec {
                                id: tool,
                                name: self.names.id(&t.name),
                                subject: subject(&t.name, &t.input).map(String::into_boxed_str),
                                spawn: spawns
                                    .then(|| Box::new((asked("subagent_type"), asked("model")))),
                                background: t.input.get("run_in_background")
                                    == Some(&Value::Bool(true)),
                                input: self.texts.pack(&preview(&input, source(i))),
                                script,
                            })));
                            continue;
                        }
                        ContentBlock::Fallback(f) => ReplyBlock::Fallback {
                            from: f.from,
                            to: f.to,
                        },
                        ContentBlock::Unknown(v) => {
                            self.diagnostics.unknown_blocks += 1;
                            ReplyBlock::Unknown {
                                block_type: v
                                    .get("type")
                                    .and_then(|t| t.as_str())
                                    .map(str::to_owned),
                            }
                        }
                        other => ReplyBlock::Unknown {
                            block_type: Some(block_name(&other).into()),
                        },
                    };
                    blocks.push(BlockRec::Shown(Box::new(shown)));
                }
                // A line of nothing but Poll calls is hidden.
                let body = if blocks.is_empty() && polled {
                    self.hide("assistant: Poll")
                } else {
                    RecBody::Reply(Box::new(ReplyRec {
                        model: a.model.as_deref().map(|m| self.names.id(m)),
                        blocks: blocks.into_boxed_slice(),
                        api_error: a.api_error,
                        // A script's tool call carries no usage of its own.
                        context: a.usage.filter(|_| !m.is_virtual).map(|u| u.context()),
                    }))
                };
                (Role::Assistant, body)
            }
            Body::Attachment(att) => {
                let body = match (att.kind.as_str(), att.prompt, att.handback) {
                    // A subagent's report: filed with the call that started it, never as the
                    // user's message.
                    ("queued_command", _, Some(handback)) => {
                        RecBody::Handback(Box::new(HandbackRec {
                            agent: handback.agent.map(|a| self.names.id(&a)),
                            name: handback.name,
                            report: handback.report,
                        }))
                    }
                    // Before the rest: a copied task notice ends no job of this session's.
                    ("queued_command", Some(prompt), None) if att.forwarded => {
                        RecBody::Background(text_of(&prompt).into_boxed_str())
                    }
                    ("queued_command", Some(prompt), None) => match att.from_other {
                        // Another session's message, or the parent's: not one the user typed.
                        Some(other) => {
                            let words = other.body.unwrap_or_else(|| text_of(&prompt));
                            let text = format!("From {}: {words}", other.who);
                            notice("message".into(), None, text, Vec::new())
                        }
                        None => {
                            let words = text_of(&prompt);
                            match self.task_notice(&words) {
                                Some(notice) => notice,
                                None => RecBody::Prompt(Box::new(Prompt {
                                    told: super::hive_line(&words),
                                    text: words,
                                    attachments: self.attachments_of(&prompt, &source),
                                    queued: true,
                                    source: att.source_uuid,
                                })),
                            }
                        }
                    },
                    (kind, _, _) => {
                        // The events a Code Mode session was handed hold its scripts' output.
                        for event in &att.events {
                            self.note_eval(event, pos, len);
                        }
                        self.hide(&format!("attachment: {kind}"))
                    }
                };
                (Role::Attachment, body)
            }
            Body::System(s) => {
                boundary = s.subtype == "compact_boundary";
                let body = match s.subtype.as_str() {
                    "compact_boundary" => RecBody::Boundary(Box::new(BoundaryRec {
                        trigger: s.trigger,
                        post_tokens: s.post_tokens,
                    })),
                    "local_command" => {
                        let content = s.content.unwrap_or_default();
                        match command_output(&content) {
                            Some(output) => {
                                RecBody::CommandOutput(Box::new(preview(output, source(0))))
                            }
                            None => notice(s.subtype, s.level, content, Vec::new()),
                        }
                    }
                    "api_error" => {
                        let mut text = s.error.unwrap_or_else(|| "API error".into());
                        if let (Some(attempt), Some(max)) = (s.retry_attempt, s.max_retries) {
                            text = format!("{text} (retry {attempt} of {max})");
                        }
                        notice(s.subtype, s.level, text, Vec::new())
                    }
                    "stop_hook_summary" if s.hook_errors > 0 => {
                        let text = format!("{} stop hook error(s)", s.hook_errors);
                        notice(s.subtype, s.level, text, Vec::new())
                    }
                    "stop_hook_summary" | "turn_duration" => {
                        self.hide(&format!("system: {}", s.subtype))
                    }
                    "model_refusal_fallback" => {
                        let retracted = s.retracted.iter().map(|u| self.names.id(u)).collect();
                        notice(s.subtype, s.level, s.content.unwrap_or_default(), retracted)
                    }
                    _ => notice(
                        s.subtype,
                        s.level,
                        s.content.unwrap_or_default(),
                        Vec::new(),
                    ),
                };
                (Role::System, body)
            }
        };
        Rec {
            uuid,
            pos,
            parent: m.parent.as_deref().map(|p| self.names.id(p)),
            logical_parent: m.logical_parent.as_deref().map(|p| self.names.id(p)),
            role,
            msg,
            source_assistant,
            boundary,
            // Only an item's first line shows its time, and a hidden line heads no item.
            time: m
                .timestamp
                .filter(|_| !matches!(body, RecBody::Hidden))
                .map(String::into_boxed_str),
            body,
            key: None,
            state: State::Pending,
            is_virtual: m.is_virtual,
        }
    }

    /// Notes the script output a `repl-eval` event in the line at `pos` delivered, if `event` is
    /// one (7b.33); the first copy at an offset wins.
    fn note_eval(&mut self, event: &str, pos: u64, len: u64) {
        for (eval, status, output) in super::script::repl_evals(event) {
            let source = PayloadRef {
                offset: pos,
                len,
                block: super::script::EVAL_BLOCK,
                part: Some(eval),
            };
            let by_pos = self.evals.entry(eval).or_default();
            if let std::collections::btree_map::Entry::Vacant(slot) = by_pos.entry(pos) {
                slot.insert(EvalRec {
                    status: status.into(),
                    output: preview(&output, source),
                });
                self.evals_read.push(eval);
            }
        }
    }

    /// A user line that is not injected and not a compaction summary.
    fn user_body(
        &mut self,
        content: UserContent,
        tool_use_result: Option<ToolUseResult>,
        source: &dyn Fn(usize) -> PayloadRef,
    ) -> RecBody {
        if let UserContent::Blocks(blocks) = &content
            && blocks
                .iter()
                .any(|b| matches!(b, ContentBlock::ToolResult(_)))
        {
            // The line's structured result belongs to its tool result only when it has one.
            let single = blocks
                .iter()
                .filter(|b| matches!(b, ContentBlock::ToolResult(_)))
                .count()
                == 1;
            let structured = tool_use_result.filter(|_| single);
            let launched = structured.as_ref().is_some_and(|r| r.launched);
            let task = structured.as_ref().and_then(|r| r.task.clone());
            let agent = structured.as_ref().and_then(|r| r.agent.clone());
            let resumed = structured.as_ref().and_then(|r| r.resumed.clone());
            let eval = structured.as_ref().and_then(|r| r.eval);
            let detail = structured.as_ref().and_then(detail);
            let mut results = Vec::new();
            for (j, block) in blocks.iter().enumerate() {
                match block {
                    ContentBlock::ToolResult(r) => {
                        let text = self.result_text(&r.content);
                        // A Poll call's result holds the output of the scripts it waited on: it opens
                        // with the delivery's nonces, which another tool's result quoting an event
                        // (a file read) does not (7b.33 review finding 3).
                        if text.starts_with(super::script::DELIVERY) {
                            let at = source(j);
                            self.note_eval(&text, at.offset, at.len);
                        }
                        let images = result_images(&r.content, source(j));
                        let text = preview(&text, source(j));
                        let tool = self.names.id(&r.tool_use_id);
                        let more = OutcomeMore {
                            images,
                            detail: detail.clone(),
                            task: task.clone(),
                            agent: agent.clone(),
                            resumed: resumed.clone(),
                            error: r.is_error.then(|| first_line(&text.text)),
                        };
                        results.push((
                            tool,
                            OutcomeRec {
                                text: self.texts.pack(&text),
                                is_error: r.is_error,
                                launched,
                                eval,
                                more: more.any().then(|| Box::new(more)),
                            },
                        ));
                    }
                    ContentBlock::Unknown(_) => self.diagnostics.unknown_blocks += 1,
                    // Not shown beside the results (an interrupt notice is text here); counted.
                    other => {
                        let reason = format!("user: {} beside tool results", block_name(other));
                        self.count_hidden(&reason);
                    }
                }
            }
            return RecBody::ToolResults(results.into_boxed_slice());
        }
        let text = text_of(&content);
        // A `!` command, which the CLI writes as two user lines (item 146). Beside an image or a
        // document it stays a prompt, which keeps them (item 224).
        if let Some(line) = bash_input(&text).filter(|_| !has_media(&content)) {
            return RecBody::Command(Box::new(CommandRec {
                name: BASH_NAME.to_owned(),
                args: line,
                source: None,
            }));
        }
        if let Some(bash) = bash_output(&text) {
            let at = source(first_text_block(&content));
            return RecBody::BashOutput(Box::new(BashRec {
                output: (!bash.output.trim().is_empty()).then(|| preview(&bash.output, at)),
                // Its own whole: `part` says which of the line's two a payload is.
                errors: (!bash.errors.trim().is_empty()).then(|| {
                    let source = PayloadRef {
                        part: Some(1),
                        ..at
                    };
                    preview(&bash.errors, source)
                }),
            }));
        }
        let trimmed = text.trim_start();
        if trimmed.starts_with("<command-name>") || trimmed.starts_with("<command-message>") {
            let name = tag(&text, "command-name")
                .or_else(|| tag(&text, "command-message"))
                .unwrap_or_default();
            let args = tag(&text, "command-args").unwrap_or_default();
            return RecBody::Command(Box::new(CommandRec {
                name: name.to_owned(),
                args: args.to_owned(),
                source: None,
            }));
        }
        if let Some(output) = command_output(&text) {
            let at = first_text_block(&content);
            return RecBody::CommandOutput(Box::new(preview(output, source(at))));
        }
        if trimmed.starts_with("<local-command-caveat>") || trimmed.starts_with("<system-reminder>")
        {
            return self.hide("user: injected");
        }
        // Written by the CLI when the user stops a turn; shown as a notice, not as a prompt. Only
        // the CLI's own two lines: a prompt the user typed in that form stays a prompt.
        if let interrupt @ ("[Request interrupted by user]"
        | "[Request interrupted by user for tool use]") = trimmed.trim_end()
        {
            let text = interrupt.trim_matches(['[', ']']).to_owned();
            return notice("interrupt".into(), None, text, Vec::new());
        }
        if let Some(notice) = self.task_notice(&text) {
            return notice;
        }
        let attachments = self.attachments_of(&content, source);
        let text = prompt_text(&content, text);
        RecBody::Prompt(Box::new(Prompt {
            told: super::hive_line(&text),
            text,
            attachments,
            queued: false,
            source: None,
        }))
    }

    /// The images and documents a message holds, whether typed or queued.
    fn attachments_of(
        &mut self,
        content: &UserContent,
        source: &dyn Fn(usize) -> PayloadRef,
    ) -> Vec<AttachmentRef> {
        let mut attachments = Vec::new();
        if let UserContent::Blocks(blocks) = content {
            for (j, block) in blocks.iter().enumerate() {
                match block {
                    ContentBlock::Image(image) => attachments.push(AttachmentRef {
                        kind: "image".into(),
                        media_type: image.source.media_type.clone(),
                        title: None,
                        source: source(j),
                    }),
                    ContentBlock::Document(doc) => attachments.push(AttachmentRef {
                        kind: "document".into(),
                        media_type: doc.source.media_type.clone(),
                        title: doc.title.clone(),
                        source: source(j),
                    }),
                    ContentBlock::Unknown(_) => self.diagnostics.unknown_blocks += 1,
                    _ => {}
                }
            }
        }
        attachments
    }

    /// A background task's report, whether the CLI wrote it as a user line or queued it while
    /// the session was busy: a notice, which ends the job its tool call started.
    fn task_notice(&mut self, text: &str) -> Option<RecBody> {
        if !text.trim_start().starts_with("<task-notification>") {
            return None;
        }
        let summary = tag(text, "summary").unwrap_or(text).to_owned();
        let status = tag(text, "status");
        let task = tag(text, "tool-use-id")
            .zip(status)
            .map(|(tool, status)| (self.names.id(tool), status.into()));
        // Named by its tasks only: each `<task-id>` before the summary (the CLI's own scan marker
        // among them, `__orphan_summary__:shell` since 2.1.295, names no call and ends nothing).
        let orphans = match (&task, status) {
            (None, Some(status)) => {
                let head = &text[..text.find("<summary>").unwrap_or(text.len())];
                let ids: Vec<u32> = head
                    .split("<task-id>")
                    .skip(1)
                    .filter_map(|rest| rest.split_once("</task-id>"))
                    .map(|(id, _)| self.names.id(id.trim()))
                    .collect();
                (!ids.is_empty()).then(|| (ids, status.into()))
            }
            _ => None,
        };
        Some(RecBody::Notice(Box::new(NoticeRec {
            kind: "task".into(),
            level: None,
            text: summary,
            retracted: Vec::new(),
            task,
            orphans,
        })))
    }

    /// A tool result's text (borrowed when it is one string, as most are), counting the blocks Hive
    /// does not model.
    fn result_text<'a>(&mut self, content: &'a ToolResultContent) -> Cow<'a, str> {
        let (text, unknown) = tool_result_text(content);
        self.diagnostics.unknown_blocks += unknown;
        text
    }

    fn hide(&mut self, reason: &str) -> RecBody {
        self.count_hidden(reason);
        RecBody::Hidden
    }

    fn count_hidden(&mut self, reason: &str) {
        *self
            .diagnostics
            .hidden
            .entry(reason.to_owned())
            .or_default() += 1;
    }
}

fn unreachable_offset() -> ItemBody {
    ItemBody::Unreadable(Unreadable {
        reason: "an offset key with lines".into(),
        len: 0,
    })
}

/// A message to a running subagent as the CLI frames it in the subagent's transcript (p48, 2.1.318).
const SENT_WHILE_WORKING: &str = "The coordinator sent a message while you were working:\n";
const ADDRESS_IT: &str = "\n\nAddress this before completing your current task.";

/// `text` without the CLI's frame round a message sent to a subagent, when it has that frame.
fn unframed(text: &str) -> &str {
    let inner = text.strip_prefix(SENT_WHILE_WORKING).unwrap_or(text);
    inner.strip_suffix(ADDRESS_IT).unwrap_or(inner)
}

fn notice(kind: String, level: Option<String>, text: String, retracted: Vec<u32>) -> RecBody {
    RecBody::Notice(Box::new(NoticeRec {
        kind,
        level,
        text,
        retracted,
        task: None,
        orphans: None,
    }))
}

/// The field a tool row shows for each tool Hive summarizes, as `subject`: its first line,
/// cut to [`SUBJECT_BYTES`], with an ellipsis when anything was left out.
fn subject(name: &str, input: &Value) -> Option<String> {
    // AskUserQuestion's subject is its first question.
    let input = match name {
        "AskUserQuestion" => input.get("questions")?.get(0)?,
        _ => input,
    };
    let field = match name {
        "AskUserQuestion" => "question",
        "Read" | "Edit" | "Write" | "MultiEdit" => "file_path",
        "NotebookEdit" => "notebook_path",
        "Bash" | "PowerShell" | "Monitor" => "command",
        "Grep" | "Glob" => "pattern",
        "Agent" | "Task" | "REPL" => "description",
        "Skill" => "skill",
        "WebFetch" => "url",
        "WebSearch" | "ToolSearch" => "query",
        _ => return None,
    };
    let text = input.get(field)?.as_str()?;
    let mut lines = text.lines();
    let first = lines.next().unwrap_or_default().trim_end();
    let mut end = first.len().min(SUBJECT_BYTES);
    while !first.is_char_boundary(end) {
        end -= 1;
    }
    let cut = end < first.len() || lines.next().is_some();
    Some(if cut {
        format!("{}\u{2026}", &first[..end])
    } else {
        first.to_owned()
    })
}

/// A tool result's summary, from the shape of its structured copy.
fn detail(r: &ToolUseResult) -> Option<ToolDetail> {
    // Both, since another tool's result may well hold `findings` (7b.17 review 5).
    if r.findings_listed && r.level.is_some() {
        let findings = r
            .findings
            .iter()
            .map(|f| Finding {
                file: f.file.clone(),
                line: f.line,
                short_summary: f.short_summary.clone(),
                summary: f.summary.clone(),
                failure_scenario: f.failure_scenario.clone(),
                category: f.category.clone(),
                verdict: f.verdict.clone(),
                outcome: f.outcome.clone(),
            })
            .collect();
        return Some(ToolDetail::Findings {
            level: r.level.clone(),
            findings,
            left_out: r.findings_left_out,
        });
    }
    // Files with a message beside them are another tool's, whose message the card would drop.
    if !r.sent.is_empty() && !r.message {
        return Some(ToolDetail::Sent {
            caption: r.caption.clone().filter(|c| !c.trim().is_empty()),
            files: r
                .sent
                .iter()
                .map(|f| SentFile {
                    path: f.path.clone(),
                    size: f.size,
                })
                .collect(),
            left_out: r.sent_left_out,
        });
    }
    if !r.answers.is_empty() {
        let answers = r
            .answers
            .iter()
            .map(|(question, answer)| Answered {
                question: question.clone(),
                answer: answer.clone(),
            })
            .collect();
        return Some(ToolDetail::Answers { answers });
    }
    if let (Some("create"), Some(content)) = (r.kind.as_deref(), r.content.as_deref()) {
        let head: Vec<String> = content
            .lines()
            .take(PATCH_HEAD_LINES)
            .map(|l| format!("+{l}"))
            .collect();
        let added = content.lines().count() as u32;
        return Some(ToolDetail::Patch {
            added,
            removed: 0,
            created: true,
            more: added - head.len() as u32,
            head,
        });
    }
    if !r.patch.is_empty() {
        let (mut added, mut removed, mut total) = (0, 0, 0);
        let mut head = Vec::new();
        for line in patch_iter(r) {
            match line.as_bytes().first() {
                Some(b'+') => added += 1,
                Some(b'-') => removed += 1,
                _ => {}
            }
            total += 1;
            if head.len() < PATCH_HEAD_LINES {
                head.push(line.into_owned());
            }
        }
        return Some(ToolDetail::Patch {
            added,
            removed,
            created: false,
            more: total - head.len() as u32,
            head,
        });
    }
    if let Some(lines) = r.read_lines {
        return Some(ToolDetail::Lines {
            lines,
            total: r.total_lines,
        });
    }
    r.files.map(|files| ToolDetail::Matches {
        files,
        lines: r.lines.filter(|_| r.mode.as_deref() == Some("content")),
    })
}

/// A patch's lines in unified-diff order, each hunk led by its `@@` header.
fn patch_iter(r: &ToolUseResult) -> impl Iterator<Item = Cow<'_, str>> {
    r.patch.iter().flat_map(|h| {
        let header = format!(
            "@@ -{},{} +{},{} @@",
            h.old_start, h.old_lines, h.new_start, h.new_lines
        );
        std::iter::once(Cow::Owned(header)).chain(h.lines.iter().map(|l| Cow::Borrowed(l.as_str())))
    })
}

/// The whole patch a tool row's detail heads: what `OpenTranscript::patch` hands back for it.
pub(crate) fn patch_lines(r: &ToolUseResult) -> Option<Vec<String>> {
    if let (Some("create"), Some(content)) = (r.kind.as_deref(), r.content.as_deref()) {
        return Some(content.lines().map(|l| format!("+{l}")).collect());
    }
    if r.patch.is_empty() {
        return None;
    }
    Some(patch_iter(r).map(Cow::into_owned).collect())
}

/// The side job a call of tool `name` starts, if it starts one, and whether it runs detached
/// from the call: its result says only that it began, and its end comes in a task notification.
fn job(name: &str, background: bool) -> Option<(&'static str, bool)> {
    match name {
        "Agent" | "Task" => Some(("agent", background)),
        "Bash" | "PowerShell" if background => Some(("shell", true)),
        // Always in the background; its result carries a `taskId`, not a `backgroundTaskId`
        // (p19b).
        "Monitor" => Some(("shell", true)),
        _ => None,
    }
}

/// A failed call's error as its record carries it: the first line with text, cut to
/// [`ERROR_CHARS`] characters with an ellipsis.
fn first_line(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    if line.chars().count() <= ERROR_CHARS {
        return line.to_owned();
    }
    let mut cut: String = line.chars().take(ERROR_CHARS - 1).collect();
    cut.push('…');
    cut
}

/// A reply's text as the facts carry it: at most [`LAST_REPLY_BYTES`], cut with an ellipsis.
fn cut_reply(text: &str) -> String {
    let text = text.trim();
    if text.len() <= LAST_REPLY_BYTES {
        return text.to_owned();
    }
    let mut cut = LAST_REPLY_BYTES;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}\u{2026}", &text[..cut])
}

pub(super) fn preview(full: &str, source: PayloadRef) -> Preview {
    let mut end = full.len().min(PREVIEW_BYTES);
    while !full.is_char_boundary(end) {
        end -= 1;
    }
    Preview {
        text: full[..end].to_owned(),
        full_len: full.len() as u64,
        source,
    }
}

/// A user message's text: the string, or its text blocks joined.
pub(crate) fn text_of(content: &UserContent) -> String {
    match content {
        UserContent::Text(text) => text.clone(),
        UserContent::Blocks(blocks) => blocks
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text(t) => Some(t.text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// A tool result's text (borrowed when it is one string, as most are), and how many of its
/// blocks Hive does not model. Previews and payloads both read results here.
pub(crate) fn tool_result_text(content: &ToolResultContent) -> (Cow<'_, str>, u64) {
    match content {
        ToolResultContent::Text(text) => (Cow::Borrowed(text), 0),
        ToolResultContent::Blocks(blocks) => {
            let mut parts = Vec::new();
            let mut unknown = 0;
            for block in blocks {
                match block {
                    ContentBlock::Text(t) => parts.push(t.text.clone()),
                    ContentBlock::ToolReference(r) => {
                        parts.push(format!("Loaded tool: {}", r.tool_name))
                    }
                    ContentBlock::Unknown(_) => unknown += 1,
                    _ => {}
                }
            }
            (Cow::Owned(parts.join("\n")), unknown)
        }
    }
}

/// The images in a tool result whose block is at `result`: each one's place in the result's
/// content, so its payload reads that image alone.
fn result_images(content: &ToolResultContent, result: PayloadRef) -> Vec<AttachmentRef> {
    let ToolResultContent::Blocks(blocks) = content else {
        return Vec::new();
    };
    blocks
        .iter()
        .enumerate()
        .filter_map(|(k, block)| match block {
            ContentBlock::Image(image) => Some(AttachmentRef {
                kind: "image".into(),
                media_type: image.source.media_type.clone(),
                title: None,
                source: PayloadRef {
                    part: Some(k as u32),
                    ..result
                },
            }),
            _ => None,
        })
        .collect()
}

/// Where a user message's text starts: its first text block (0 for a string). A preview of
/// the text points there, which is how `payload` knows to read the text back.
fn first_text_block(content: &UserContent) -> usize {
    match content {
        UserContent::Text(_) => 0,
        UserContent::Blocks(blocks) => blocks
            .iter()
            .position(|b| matches!(b, ContentBlock::Text(_)))
            .unwrap_or(0),
    }
}

/// The text inside `<name>...</name>`, trimmed.
fn tag<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(text[start..end].trim())
}

/// What a slash command printed, if `text` is its output.
pub(crate) fn command_output(text: &str) -> Option<&str> {
    let trimmed = text.trim_start();
    if trimmed.starts_with("<local-command-stdout>") {
        tag(text, "local-command-stdout")
    } else if trimmed.starts_with("<local-command-stderr>") {
        tag(text, "local-command-stderr")
    } else {
        None
    }
}

/// A `!` command's [`Command::name`]; its line is the args.
pub const BASH_NAME: &str = "!";

/// Whether a user line holds an image or a document.
fn has_media(content: &UserContent) -> bool {
    matches!(content, UserContent::Blocks(blocks) if blocks
        .iter()
        .any(|b| matches!(b, ContentBlock::Image(_) | ContentBlock::Document(_))))
}

/// A prompt's text, `text` being its text blocks joined ([`text_of`]): a block that is nothing but
/// a `!` command's `<bash-input>` tag shows as `! line`, not as the raw tag (item 224). Words the
/// user typed, a mention of the tag among them, stay as typed.
fn prompt_text(content: &UserContent, text: String) -> String {
    let UserContent::Blocks(blocks) = content else {
        return text;
    };
    let shown: Vec<Cow<'_, str>> = blocks
        .iter()
        .filter_map(|b| match b {
            ContentBlock::Text(t) => Some(match bash_input(&t.text) {
                Some(line) => Cow::Owned(format!("{BASH_NAME} {line}")),
                None => Cow::Borrowed(t.text.as_str()),
            }),
            _ => None,
        })
        .collect();
    if shown.iter().all(|s| matches!(s, Cow::Borrowed(_))) {
        return text;
    }
    shown.join("\n")
}

/// The line of a `!` command, if `text` is only its `<bash-input>` tag: a prompt that merely
/// starts with one, or mentions one, stays a prompt. The CLI writes the line as typed, unescaped.
fn bash_input(text: &str) -> Option<String> {
    let inner = text
        .trim()
        .strip_prefix("<bash-input>")?
        .strip_suffix("</bash-input>")?;
    Some(inner.trim().to_owned())
}

const LINE_BREAKS: [char; 2] = ['\r', '\n'];

/// What a `!` command printed, read back from the CLI's tags.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct BashOutput {
    pub(crate) output: String,
    pub(crate) errors: String,
}

/// A `!` command's output, if `text` is nothing but its tags: `<bash-stdout>`, `<bash-stderr>` and
/// `<bash-exit-code>`, each optional. A prompt with words beside a tag stays a prompt, though one
/// that starts and ends with the same tag reads as a command, as the CLI itself reads it. The CLI
/// escapes what it puts in them, but for a `<persisted-output>` too large for the line, whose
/// preview may hold anything: so a tag ends at its last closing, and that one is not unescaped.
/// Only line breaks go from each end, since a first line's indent is the output's.
pub(crate) fn bash_output(text: &str) -> Option<BashOutput> {
    let mut read = BashOutput::default();
    let mut exit: Option<String> = None;
    let mut rest = text.trim();
    if rest.is_empty() {
        return None;
    }
    while !rest.is_empty() {
        let (name, after) = ["bash-stdout", "bash-stderr", "bash-exit-code"]
            .iter()
            .find_map(|n| Some((*n, rest.strip_prefix(&format!("<{n}>"))?)))?;
        let close = format!("</{name}>");
        let end = after.rfind(&close)?;
        let raw = after[..end].trim_matches(LINE_BREAKS);
        let inner = match raw.strip_prefix("<persisted-output>") {
            Some(kept) => kept
                .strip_suffix("</persisted-output>")
                .unwrap_or(kept)
                .trim_matches(LINE_BREAKS)
                .to_owned(),
            None => unescaped(raw),
        };
        match name {
            "bash-stdout" => read.output = inner,
            "bash-stderr" => read.errors = inner,
            _ => exit = Some(inner),
        }
        rest = after[end + close.len()..].trim_start();
    }
    // First, so that a long stderr's cut cannot take it.
    if let Some(code) = exit.filter(|code| code != "0" && !code.is_empty()) {
        let sep = if read.errors.is_empty() { "" } else { "\n" };
        read.errors = format!("Exit code {code}{sep}{}", read.errors);
    }
    Some(read)
}

/// The text the CLI escaped to put it in a tag: `&gt;`, `&lt;` and `&amp;`, in one pass, so an
/// escaped `&amp;gt;` reads back as the `&gt;` it was.
fn unescaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let entity = [("&gt;", '>'), ("&lt;", '<'), ("&amp;", '&')]
            .iter()
            .find(|(name, _)| rest.starts_with(name));
        match entity {
            Some((name, c)) => {
                out.push(*c);
                rest = &rest[name.len()..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn block_name(block: &ContentBlock) -> &'static str {
    match block {
        ContentBlock::Text(_) => "text",
        ContentBlock::Thinking(_) => "thinking",
        ContentBlock::ToolUse(_) => "tool_use",
        ContentBlock::ToolResult(_) => "tool_result",
        ContentBlock::Image(_) => "image",
        ContentBlock::Document(_) => "document",
        ContentBlock::ToolReference(_) => "tool_reference",
        ContentBlock::Fallback(_) => "fallback",
        ContentBlock::Unknown(_) => "unknown",
    }
}

#[cfg(test)]
mod tests;
