//! Core's state for one Hive window: the index, the layout, Hive's settings, the projects'
//! notes and preview tabs, live status and the open transcripts. The shell keeps one inside a [`Window`], which holds the lock, and turns its
//! methods into commands and events. Everything here is synchronous file work, so the shell
//! calls it off the UI thread; reading a session's history runs through [`read_history`]
//! without holding the state.
//!
//! Every change to the layout is saved at once. A save that fails keeps the change for the run
//! and says so in [`Overview::layout_notice`].

use crate::render::{ItemBody, ReplyBlock, ToolDetail};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;
use ts_rs::TS;

use crate::cache::{MemoryCache, Shared, TranscriptCache, hold};
use crate::claude_paths::{self, ClaudeRoot};
use crate::engine::{CodexUsage, Engine, PlanUsage};
use crate::focus::{self, Focus, FocusFacts, FocusSession, Placement};
use crate::index::Index;
use crate::layout::{self, Cell, LayoutStore, Loaded, RegionError};
use crate::live::{Live, Whereabouts};
use crate::notes::{self, NotesStore, ProjectCommand, ProjectNotes};
use crate::overview::{self, Overview, SessionSummary, Tile};
use crate::preview_tabs::{self, TabsView};
use crate::preview_tools::Hosts;
use crate::render::{
    CallRecord, Change, Item, PayloadRef, Search, SessionFacts, Skill, SkillTurn, ToolCall,
    UserMessage,
};
use crate::settings::{
    self, CHAT_FONT_SIZES, CHAT_WIDTHS, COMPACT_ATS, COMPOSER_HEIGHTS, FILE_PANE_HEIGHTS,
    LinkClick, PREVIEW_WIDTHS, RIGHT_PANEL_WIDTHS, Settings, SettingsStore, TERMINAL_KEY,
    UsageGoal, font_problem, is_colour, key_problem,
};
use crate::side_job::{self, TaskOutput};
use crate::skill_fork;
use crate::transcript::open::{OpenTranscript, Payload, Streams};

/// What [`State::aim_preview_tab`] came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Aimed {
    /// The tab; none where a call other than a navigate has none to act on.
    pub tab: Option<u32>,
    /// The address core keeps for it.
    pub url: String,
    /// The project's tabs, when a tab was opened for the call.
    pub opened: Option<TabsView>,
}

/// The permission mode a local session never starts in: its safety check needs Anthropic's
/// models.
pub const AUTO_MODE: &str = "auto";

/// The records of sessions the startup scan did not list, agents', local sessions' and the
/// sessions' automatic compactions' (7b.47 close): none when it read no session at all (a Claude
/// directory not there or not readable), or hit a problem (a folder or transcript it could not
/// read may hold a session still on disk; 7b.33 review finding 2).
fn records_to_drop(index: &Index, settings: &Settings) -> (Vec<String>, Vec<String>, Vec<String>) {
    if index.projects.is_empty() || !index.problems.is_empty() {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let here = |id: &str| overview::session_of(index, id).is_some();
    let gone = |ids: &mut dyn Iterator<Item = &String>| -> Vec<String> {
        ids.filter(|id| !here(id)).cloned().collect()
    };
    (
        gone(&mut settings.agent_parents.keys()),
        gone(&mut settings.local_sessions.keys()),
        gone(&mut settings.auto_compactions.keys()),
    )
}

/// The sessions no longer on disk whose choice to fold tool calls is kept (7b.51), with
/// [`records_to_drop`]'s guard.
fn folds_to_drop(index: &Index, settings: &Settings) -> Vec<String> {
    if index.projects.is_empty() || !index.problems.is_empty() {
        return Vec::new();
    }
    let ids = settings.tool_folds.sessions.keys();
    ids.filter(|id| overview::session_of(index, id).is_none())
        .cloned()
        .collect()
}

/// The project keys Hive's settings keep something under (the rail's hidden sub-projects, the
/// shown sub-project tabs, the folded panel parts, the pinned and hidden session tabs, the preview
/// tabs) that name no project on disk now (deferred from 7b.34, done in 7b.36), with
/// [`records_to_drop`]'s guard: a scan that read no project, or hit a problem, drops nothing,
/// since a project it missed is not gone.
fn project_keys_to_drop(index: &Index, settings: &Settings) -> BTreeSet<String> {
    if index.projects.is_empty() || !index.problems.is_empty() {
        return BTreeSet::new();
    }
    let present = overview::present(index);
    let kept = settings
        .hidden_subprojects
        .iter()
        .chain(&settings.sub_tabs)
        .chain(settings.folded.keys())
        .chain(settings.pinned_sessions.keys())
        .chain(settings.hidden_sessions.keys())
        .chain(settings.preview_tabs.keys())
        .chain(settings.agents_unasked.keys())
        .chain(settings.tool_folds.projects.keys());
    kept.filter(|key| !present.contains(&key.as_str()))
        .cloned()
        .collect()
}

/// Takes `key`, a project no longer on disk, out of every setting kept by project.
fn forget_project(s: &mut Settings, key: &str) {
    s.hidden_subprojects.remove(key);
    s.sub_tabs.remove(key);
    s.folded.remove(key);
    s.pinned_sessions.remove(key);
    s.hidden_sessions.remove(key);
    s.preview_tabs.remove(key);
    s.agents_unasked.remove(key);
    s.tool_folds.projects.remove(key);
}

/// What [`State::for_engine`] holds.
pub struct ForEngine {
    open_sites: std::collections::BTreeSet<String>,
    agent_sessions: std::collections::BTreeSet<String>,
    agents_unasked: BTreeMap<String, crate::settings::Unasked>,
    local_servers: Vec<crate::local::LocalServer>,
    artifacts: bool,
    prompt_suggestions: bool,
    auto_compact: crate::settings::AutoCompact,
    usage_limits: crate::wind_down::UsageLimits,
    usage_readings: crate::usage_limits::Readings,
    notes: notes::Shared,
    tasks: crate::tasks::Shared,
    inbox: crate::inbox::Shared,
    task_lists: bool,
    features: crate::settings::Features,
    editors: crate::claude_md::Editors,
}

impl ForEngine {
    /// Gives the engine its copies: awaited inside the state's fill, since a warm or a send waits
    /// on the fill and would otherwise reach the engine first, starting a process with no project
    /// tools for its life (7b.7 review F8). Answers what could not be given.
    pub async fn give(self, engine: &Engine) -> Vec<String> {
        let mut problems = Vec::new();
        if let Err(e) = engine.open_sites(self.open_sites).await {
            problems.push(format!(
                "the sessions allowed any site were not given to the engine: {e}"
            ));
        }
        if let Err(e) = engine.agent_sessions(self.agent_sessions).await {
            problems.push(format!(
                "the sessions allowed to start agents were not given to the engine: {e}"
            ));
        }
        if let Err(e) = engine.agents_unasked(self.agents_unasked).await {
            problems.push(format!(
                "the projects whose agents run without asking were not given to the engine: {e}"
            ));
        }
        if let Err(e) = engine.local_servers(self.local_servers).await {
            problems.push(format!(
                "the local servers were not given to the engine, so no agents: {e}"
            ));
        }
        if let Err(e) = engine.artifacts(self.artifacts).await {
            problems.push(format!(
                "the artifacts switch was not given to the engine: {e}"
            ));
        }
        if let Err(e) = engine.prompt_suggestions(self.prompt_suggestions).await {
            problems.push(format!(
                "the prompt suggestions switch was not given to the engine: {e}"
            ));
        }
        if let Err(e) = engine.auto_compact(self.auto_compact).await {
            problems.push(format!("auto compact was not given to the engine: {e}"));
        }
        if let Err(e) = engine.usage_limits(self.usage_limits).await {
            problems.push(format!(
                "the usage limits were not given to the engine: {e}"
            ));
        }
        if let Err(e) = engine.usage_readings(self.usage_readings).await {
            problems.push(format!("the plans' usage was not given to the engine: {e}"));
        }
        if let Err(e) = engine.serve_editors(self.editors).await {
            problems.push(format!("the CLAUDE.md editors: {e}"));
        }
        if let Err(e) = engine.serve_notes(self.notes).await {
            problems.push(format!(
                "the notes were not given to the engine, so no project tools: {e}"
            ));
        }
        if let Err(e) = engine.task_lists(self.task_lists).await {
            problems.push(format!(
                "the task lists' switch was not given to the engine: {e}"
            ));
        }
        if let Err(e) = engine.features(self.features).await {
            problems.push(format!(
                "the features' switches were not given to the engine: {e}"
            ));
        }
        if let Err(e) = engine.serve_tasks(self.tasks).await {
            problems.push(format!(
                "the task lists were not given to the engine, so no task tools: {e}"
            ));
        }
        if let Err(e) = engine.serve_inbox(self.inbox).await {
            problems.push(format!(
                "the messages were not given to the engine, so sessions leave none: {e}"
            ));
        }
        problems
    }
}

/// Items in one page of a session: the first screen, and each "earlier" step after it.
pub const PAGE_ITEMS: usize = 50;
/// Items loaded above a search's match far above the page shown, so it does not open at the top.
const BACK_TO_CONTEXT: usize = 5;

/// What reading a session's new lines found ([`Window::follow`]).
#[derive(Debug, Default)]
pub struct Grown {
    /// Rows to insert, replace or remove in a session the UI has open.
    pub changes: Vec<Change>,
    /// The session's last page, when this read opened it: its transcript had just appeared.
    pub opened: Option<SessionPage>,
    /// The Hive view, when the rescan that looked for a new transcript changed it.
    pub overview: Option<Overview>,
}

impl Grown {
    /// The messages this read found taken into a turn already running, by the id each was sent
    /// with (7b.30): a queued prompt row, which the CLI writes only for such a message (a
    /// `queued_command` line, p23 on 2.1.322; none in p24, p40, p43, p49 or p50, whose messages
    /// each had a turn of their own). The engine is told, so none waits for a turn of its own.
    pub fn joined(&self) -> Vec<String> {
        let changed = self.changes.iter().filter_map(|c| match c {
            Change::Upsert { item } => Some(item),
            Change::Remove { .. } => None,
        });
        let opened = self.opened.iter().flat_map(|page| page.items.iter());
        let mut joined: Vec<String> = changed
            .chain(opened)
            .filter_map(|item| match &item.body {
                crate::render::ItemBody::Prompt(p) if p.queued => p.source.clone(),
                _ => None,
            })
            .collect();
        joined.dedup();
        joined
    }
}

/// A run of a session's items, in file order.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionPage {
    pub session: String,
    pub items: Vec<Item>,
    /// Whether there are items before the first one here, or may be once the history is read.
    pub more: bool,
    /// Whether the whole file has been read.
    pub complete: bool,
    /// The ids the messages and typed commands not far above the first item here were sent with
    /// (`Prompt::source`): a message Hive shows as on its way has arrived once its id is here,
    /// though its row is on no page the UI holds.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub sent_before: Vec<String>,
}

/// What a skill's sheet shows (Phase 7b.3): a fork's transcript, opened under its own id as a
/// subagent's is, or the turn of a skill run in the session.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SkillView {
    Forked { page: SessionPage },
    Turn(SkillTurn),
}

/// The pillar 2 counters (spec Verifiers): transcripts parsed and processes started this run,
/// `claude` processes and terminal shells alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Counters {
    pub opened: u64,
    pub started: u64,
}

pub struct State {
    /// The folders the user picked in the system's folder dialog this run (`same_path`'s form):
    /// a project just added has no transcript yet, so the index does not list it, and its
    /// editors must still save (7b.42 review finding 1). The dialog is the user's own act, which
    /// the UI cannot make for them.
    picked: HashSet<String>,
    root: ClaudeRoot,
    /// Codex's data directory, whose threads the index lists too (7b.28); `None` leaves them out.
    codex: Option<crate::codex_paths::CodexRoot>,
    /// Antigravity's data directory (7b.38), which no session's preview tools open and the file
    /// pane never writes; `None` until the shell names it ([`State::closing_antigravity`]).
    antigravity: Option<crate::antigravity_paths::AntigravityRoot>,
    /// The open Antigravity sessions' logs (7b.38), shared with the engine, which writes them:
    /// such a session has no file, so its rows open from its log.
    agy_logs: crate::agy::Logs,
    /// The Antigravity sessions Hive started (7b.38), which the index lists after each scan.
    agy_sessions: crate::agy_sessions::AgySessions,
    index: Index,
    layout: LayoutStore,
    /// What loading the layout file reported.
    load_notice: Option<String>,
    /// Hive's settings (Phase 7b.3), from the same directory as the layout.
    settings: SettingsStore,
    /// What loading the settings file reported.
    settings_notice: Option<String>,
    /// The user's notes on each project (Phase 7b.4), from the same directory as the layout.
    notes: notes::Shared,
    /// The CLAUDE.md editors open now, which the engine reads for a session's tools (item 161).
    editors: crate::claude_md::Editors,
    /// What loading the notes file reported.
    notes_notice: Option<String>,
    /// Each project's task list (7b.33), shared with the session engine for the task tools.
    tasks: crate::tasks::Shared,
    inbox: crate::inbox::Shared,
    tasks_notice: Option<String>,
    inbox_notice: Option<String>,
    /// Where this start keeps its files, when the user should hear it (7b.46): a first start
    /// that could not be portable, or a move to portable that left part of the profile.
    home_notice: Option<String>,
    /// Hive's own files (7b.46 review finding 4), closed to the file pane: [`State::closing_own`].
    own: Vec<PathBuf>,
    /// Why the last save failed, until one succeeds or the user dismisses it.
    save_error: Option<String>,
    live: Option<Live>,
    /// Shared with each [`Opening`], so a first open parses without the state held.
    cache: Arc<MemoryCache>,
    /// The last [`Overview::revision`] handed out.
    revision: AtomicU64,
    /// Each project's preview tabs' ids this run (Phase 7b.8, item 52).
    tabs: preview_tabs::Ids,
    /// The default chat folder (7b.40): [`crate::chat::DEFAULT_FOLDER`] in Hive's own folder.
    chat_default: PathBuf,
}

impl State {
    /// Scans `root` and loads the layout from `layout_dir`; projects without a cell are placed
    /// and the layout saved.
    pub fn open(root: ClaudeRoot, layout_dir: &Path) -> Self {
        Self::open_with(root, None, layout_dir)
    }

    /// [`State::open`], listing Codex's threads under `codex` as well (7b.28).
    pub fn open_with(
        root: ClaudeRoot,
        codex: Option<crate::codex_paths::CodexRoot>,
        layout_dir: &Path,
    ) -> Self {
        // No session's preview tools open a file in the Claude data directory (7b.25 review).
        crate::preview_tools::close_path(root.dir());
        if let Some(config) = root.config_file() {
            crate::preview_tools::close_path(&config);
        }
        // Nor in Codex's, which holds its login (`auth.json`) (7b.28).
        if let Some(codex) = &codex {
            crate::preview_tools::close_path(codex.dir());
        }
        let mut index = Index::rescan_with(&root, codex.as_ref(), &Index::default()).index;
        let (agy_sessions, agy_notice) = crate::agy_sessions::AgySessions::load(layout_dir);
        if let Some(notice) = agy_notice {
            eprintln!("hive: {notice}");
        }
        index.add_foreign(agy_sessions.sessions());
        let Loaded { store, notice } = LayoutStore::load(layout_dir);
        let (settings, settings_notice) = SettingsStore::load(layout_dir);
        let (notes, notes_notice) = NotesStore::load(layout_dir);
        let notes = Arc::new(parking_lot::Mutex::new(notes));
        let (tasks, tasks_notice) = crate::tasks::TasksStore::load(layout_dir);
        let tasks = Arc::new(parking_lot::Mutex::new(tasks));
        let (inbox, inbox_notice) = crate::inbox::InboxStore::load(layout_dir);
        let inbox = Arc::new(parking_lot::Mutex::new(inbox));
        let mut state = Self {
            picked: HashSet::new(),
            root,
            codex,
            antigravity: None,
            agy_logs: crate::agy::Logs::default(),
            agy_sessions,
            index,
            layout: store,
            load_notice: notice,
            settings,
            settings_notice,
            notes,
            editors: crate::claude_md::Editors::default(),
            notes_notice,
            tasks,
            tasks_notice,
            inbox,
            inbox_notice,
            home_notice: None,
            own: Vec::new(),
            save_error: None,
            live: None,
            cache: Arc::new(MemoryCache::new()),
            revision: AtomicU64::new(0),
            tabs: preview_tabs::Ids::default(),
            chat_default: layout_dir.join(crate::chat::DEFAULT_FOLDER),
        };
        state.keep_touched();
        state.settle();
        state.forget_gone_sessions();
        state
    }

    /// Drops Hive's records of sessions no longer on disk (see [`records_to_drop`]): which are
    /// agents (`agent_parents`) and which run on a local server (`local_sessions`), which
    /// otherwise grow with every session (deferred from 7b.32 and 7b.26). Only at startup, before
    /// any process runs: later, an agent just started may have no transcript yet. A scan that read
    /// no session at all, or hit a problem, drops nothing; a problem keeping records says so. A
    /// Codex agent's record
    /// goes when Codex is not on this machine (its folder absent), since its thread is then not
    /// listed.
    fn forget_gone_sessions(&mut self) {
        let settings = self.settings.settings();
        let held = settings.agent_parents.len() + settings.local_sessions.len();
        if !self.index.problems.is_empty() && held > 0 {
            // Not silent (7b.33 re-review RR2): a problem that stays keeps the records growing.
            eprintln!(
                "hive: {held} session records were not checked: the scan reported {} problems",
                self.index.problems.len()
            );
        }
        let (agents, local, compacted) = records_to_drop(&self.index, self.settings.settings());
        // A gone project's keys go too (7b.36), from every setting kept by project.
        let projects = project_keys_to_drop(&self.index, self.settings.settings());
        let folds = folds_to_drop(&self.index, self.settings.settings());
        if agents.is_empty()
            && local.is_empty()
            && compacted.is_empty()
            && projects.is_empty()
            && folds.is_empty()
        {
            return;
        }
        let saved = self.settings.change(|s| {
            for id in &agents {
                s.agent_parents.remove(id);
            }
            for id in &local {
                s.local_sessions.remove(id);
            }
            for id in &compacted {
                s.auto_compactions.remove(id);
            }
            for id in &folds {
                s.tool_folds.sessions.remove(id);
            }
            for key in &projects {
                forget_project(s, key);
            }
        });
        if let Err(e) = saved {
            // Kept in memory as dropped; the next startup tries again.
            eprintln!(
                "hive: the records of {} sessions and {} projects no longer on disk were not \
                 removed: {e}",
                agents.len() + local.len() + compacted.len(),
                projects.len()
            );
        }
    }

    /// Item 219: projects come from their sessions, so a project whose last session went would
    /// lose its tile. One the user touched keeps it, with no sessions: a name of theirs, a
    /// sub-project or one of its own, one of their groups, a painted region under its tile, a pin,
    /// or notes, links or commands. Whether Hive or the user chose a tile's cell is not recorded, so
    /// a cell alone does not keep it (the user's decision, 2026-11-05). Run after every scan and
    /// every layout change; a change to the notes alone counts at the next of those.
    fn keep_touched(&mut self) {
        self.index.projects.retain(|p| !p.sessions.is_empty());
        let present: HashSet<String> = self
            .index
            .projects
            .iter()
            .map(|p| p.key().to_owned())
            .collect();
        let layout = self.layout.layout();
        let regions: HashSet<Cell> = layout
            .regions
            .iter()
            .flat_map(|r| r.cells.iter().copied())
            .collect();
        let notes = self.notes.lock();
        let touched = |key: &str| {
            let entry = layout.projects.get(key);
            let has_notes = notes.all().get(key).is_some_and(|n| {
                !n.text.trim().is_empty()
                    || n.link.is_some()
                    || n.repo.is_some()
                    || !n.commands.is_empty()
            });
            entry.is_some_and(|e| e.alias.is_some() || e.parent.is_some())
                || entry
                    .and_then(|e| e.cell)
                    .is_some_and(|c| regions.contains(&c))
                || layout
                    .projects
                    .values()
                    .any(|p| p.parent.as_deref() == Some(key))
                || self.layout.pinned().iter().any(|p| p == key)
                || self
                    .layout
                    .groups()
                    .iter()
                    .any(|g| g.members.iter().any(|m| m == key))
                || has_notes
        };
        let candidates: std::collections::BTreeSet<&str> = layout
            .projects
            .keys()
            .chain(notes.all().keys())
            .map(String::as_str)
            .chain(self.layout.pinned().iter().map(String::as_str))
            .chain(
                self.layout
                    .groups()
                    .iter()
                    .flat_map(|g| g.members.iter().map(String::as_str)),
            )
            .filter(|key| !present.contains(*key) && !self.layout.is_group(key))
            .collect();
        let kept: Vec<crate::index::Project> = candidates
            .into_iter()
            .filter(|key| touched(key))
            .map(|key| {
                // A key is the project's path whenever a session gave one that encodes to its
                // folder ([`crate::index::Project::key`]); otherwise it is the folder's name.
                let folder = crate::index::encode(key);
                let path = (folder != key).then(|| key.to_owned());
                crate::index::Project {
                    folder,
                    path,
                    sessions: Vec::new(),
                }
            })
            .collect();
        drop(notes);
        self.index.projects.extend(kept);
    }

    /// The overview, stamped with the next revision.
    pub fn overview(&self) -> Overview {
        self.stamp(self.model())
    }

    /// Clears the notice the user dismissed, by its text, so a newer one that took its place while
    /// they clicked stays (7b.9, item 58). Only for this run: nothing is saved, so a load notice
    /// still true says so at the next launch, and the next failed save says so again.
    pub fn dismiss_notice(&mut self, notice: &str) -> Overview {
        for held in [
            &mut self.save_error,
            &mut self.load_notice,
            &mut self.settings_notice,
            &mut self.notes_notice,
            &mut self.tasks_notice,
            &mut self.inbox_notice,
            &mut self.home_notice,
        ] {
            if held.as_deref() == Some(notice) {
                *held = None;
            }
        }
        self.overview()
    }

    /// The overview without a revision, for telling whether anything shown changed.
    fn model(&self) -> Overview {
        let notice = self
            .save_error
            .as_deref()
            .or(self.load_notice.as_deref())
            .or(self.settings_notice.as_deref())
            .or(self.notes_notice.as_deref())
            .or(self.tasks_notice.as_deref())
            .or(self.inbox_notice.as_deref())
            .or(self.home_notice.as_deref());
        let agents: HashSet<String> = self
            .settings
            .settings()
            .agent_parents
            .keys()
            .cloned()
            .collect();
        overview::build(
            &self.index,
            &self.layout,
            self.live.as_ref(),
            notice,
            &agents,
            &self.chat_folders(),
        )
    }

    /// The chat folders (7b.40): the one Settings names, else the default, then the earlier ones.
    pub fn chat_folders(&self) -> crate::chat::ChatFolders {
        let settings = self.settings.settings();
        let current = settings
            .chat_folder
            .clone()
            .unwrap_or_else(|| self.chat_default.to_string_lossy().into_owned());
        crate::chat::ChatFolders::new(&current, &settings.chat_folders_before)
    }

    /// The folder a new chat starts in, made first when it is the default and missing: the CLI
    /// needs its folder to exist. A folder the user chose is never made; one gone since is
    /// refused, so the user picks again.
    pub fn chat_folder_ready(&self) -> Result<String, String> {
        let folders = self.chat_folders();
        let current = folders.current();
        if Path::new(current) == self.chat_default.as_path() {
            std::fs::create_dir_all(&self.chat_default)
                .map_err(|e| format!("the chat folder {current} could not be made: {e}"))?;
        } else if !Path::new(current).is_dir() {
            return Err(format!(
                "the chat folder {current} is gone; choose another in Settings"
            ));
        }
        Ok(current.to_owned())
    }

    /// Whether a session in `cwd` is a chat (7b.40), the current chat folder made first when it is
    /// the default and missing ([`State::chat_folder_ready`]); a session in an earlier chat folder
    /// is a chat too, and its folder is never made.
    pub fn chat_at(&self, cwd: &str) -> Result<bool, String> {
        let folders = self.chat_folders();
        if !folders.is_folder(cwd) {
            return Ok(false);
        }
        if crate::chat::ChatFolders::new(folders.current(), &[]).is_folder(cwd) {
            self.chat_folder_ready()?;
        }
        Ok(true)
    }

    /// Points new chats at `folder`, an existing folder of the user's (7b.40), or back at the
    /// default with `None`. The folder chats used until now joins the earlier ones, so their
    /// sessions stay under Chat. Refused for a folder [`crate::chat::folder_problem`] names. The
    /// change holds for this run even when the file cannot be written, which the error says.
    pub fn set_chat_folder(&mut self, folder: Option<String>) -> Result<Overview, String> {
        let folder = folder.map(|f| f.trim().to_owned());
        if folder.as_deref() == Some("") {
            return Err("a folder needs a path".to_owned());
        }
        let folders = self.chat_folders();
        if let Some(f) = &folder
            && let Some(problem) = crate::chat::folder_problem(
                Path::new(f),
                self.root.dir(),
                &self.index.projects,
                &folders,
            )
        {
            return Err(problem);
        }
        let new = folder
            .clone()
            .unwrap_or_else(|| self.chat_default.to_string_lossy().into_owned());
        let before = crate::chat::earlier_after(folders.current(), &new, &folders.all()[1..]);
        let saved = self.settings.change(|s| {
            s.chat_folder = folder;
            s.chat_folders_before = before;
        });
        // A folder that held a project's cell (a chat folder now) gives it up, and one that is no
        // chat folder any more takes one.
        self.settle();
        saved.map_err(|e| format!("the folder holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.overview())
    }

    /// Project keys the grid places: [`State::present`] without the chat folders' (7b.40).
    fn placed(&self) -> Vec<String> {
        let chat = self.chat_folders();
        let chats: HashSet<&str> = self
            .index
            .projects
            .iter()
            .filter(|p| chat.holds(p))
            .map(crate::index::Project::key)
            .collect();
        let mut present = self.present();
        present.retain(|key| !chats.contains(key.as_str()));
        present
    }

    fn stamp(&self, mut overview: Overview) -> Overview {
        overview.revision = self.revision.fetch_add(1, Ordering::Relaxed) + 1;
        overview
    }

    /// What Hive remembers across restarts (Phase 7b.3).
    pub fn settings(&self) -> Settings {
        self.settings.settings().clone()
    }

    /// Remembers the tool calls timeline's zoom, in pixels a second (1 to 1,000). The change
    /// holds for this run even when the file cannot be written, which the error says.
    pub fn set_timeline_zoom(&mut self, px: u32) -> Result<Settings, String> {
        if !(1..=1000).contains(&px) {
            return Err(format!(
                "{px} pixels a second is not a zoom the timeline draws"
            ));
        }
        let saved = self.settings.change(|s| s.timeline_zoom = Some(px));
        saved.map_err(|e| format!("the zoom holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Remembers whether a session past the compact mark shows a banner over its composer (7b.45).
    /// The change holds for this run even when the file cannot be written, which the error says.
    pub fn set_compact_banner(&mut self, on: bool) -> Result<Settings, String> {
        let saved = self.settings.change(|s| s.compact_banner = on);
        saved.map_err(|e| {
            format!("the banner shows so until Hive closes, but it was not saved: {e}")
        })?;
        Ok(self.settings())
    }

    /// Remembers whether a local model's reasoning shows as it streams (7b.31). The change holds
    /// for this run even when the file cannot be written, which the error says.
    pub fn set_show_thinking(&mut self, show: bool) -> Result<Settings, String> {
        let saved = self.settings.change(|s| s.show_thinking = show);
        saved.map_err(|e| {
            format!("the thinking shows so until Hive closes, but it was not saved: {e}")
        })?;
        Ok(self.settings())
    }

    /// Hides or shows project `key`'s sub-projects in the rail (7b.34), kept across restarts.
    /// Refused for a key that names no project. The change holds for this run even when the
    /// file cannot be written, which the error says.
    pub fn set_subprojects_hidden(&mut self, key: &str, hidden: bool) -> Result<Settings, String> {
        if !self.present().iter().any(|p| p == key) {
            return Err(format!("there is no project {key}"));
        }
        let saved = self.settings.change(|s| {
            if hidden {
                s.hidden_subprojects.insert(key.to_owned());
            } else {
                s.hidden_subprojects.remove(key);
            }
        });
        saved
            .map_err(|e| format!("the rail stays so until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Whether the Tasks pane shows finished phases (7b.34), kept across restarts. The change
    /// holds for this run even when the file cannot be written, which the error says.
    pub fn set_tasks_finished_shown(&mut self, shown: bool) -> Result<Settings, String> {
        let saved = self.settings.change(|s| s.tasks_finished_shown = shown);
        saved
            .map_err(|e| format!("the pane stays so until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Remembers whether the chat's rail is open (showing each project's name) or closed. The
    /// change holds for this run even when the file cannot be written, which the error says.
    pub fn set_rail_open(&mut self, open: bool) -> Result<Settings, String> {
        let saved = self.settings.change(|s| s.rail_open = open);
        saved
            .map_err(|e| format!("the rail stays so until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Remembers whether the chat folds a run of tool calls in `session` (7b.51), and in the
    /// sessions of `project` not picked in themselves. The change holds for this run even when the
    /// file cannot be written, which the error says.
    pub fn set_tool_folds(
        &mut self,
        project: &str,
        session: &str,
        fold: bool,
    ) -> Result<Settings, String> {
        let saved = self.settings.change(|s| {
            s.tool_folds.projects.insert(project.to_owned(), fold);
            s.tool_folds.sessions.insert(session.to_owned(), fold);
        });
        saved.map_err(|e| format!("the choice holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Remembers whether the list of your messages shows Hive's too (7b.51), as
    /// [`Self::set_show_thinking`] keeps its choice.
    pub fn set_show_hive_messages(&mut self, show: bool) -> Result<Settings, String> {
        let saved = self.settings.change(|s| s.show_hive_messages = show);
        saved.map_err(|e| format!("the choice holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Lets a project's agents started with `everything` run without asking, and how, or makes
    /// them ask again (`None`; the user's request of 2026-12-15). Refused for a key that names no
    /// project. The change holds for this run even when the file cannot be written, which the
    /// error says; agents already running keep what they started with.
    pub fn set_agents_unasked(
        &mut self,
        project: &str,
        unasked: Option<crate::settings::Unasked>,
    ) -> Result<Settings, String> {
        if !self.present().iter().any(|p| p == project) {
            return Err(format!("there is no project {project}"));
        }
        let saved = self.settings.change(|s| match unasked {
            Some(how) => {
                s.agents_unasked.insert(project.to_owned(), how);
            }
            None => {
                s.agents_unasked.remove(project);
            }
        });
        saved.map_err(|e| format!("the choice holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Sets the rail's recent filter (7b.47): refused for a day count the rail does not offer. The
    /// change holds for this run even when the file cannot be written, which the error says.
    pub fn set_rail_recent(
        &mut self,
        recent: crate::settings::RailRecent,
    ) -> Result<Settings, String> {
        if !crate::settings::RAIL_RECENT_DAYS.contains(&recent.days) {
            return Err(format!(
                "The rail shows projects active within {:?} days.",
                crate::settings::RAIL_RECENT_DAYS
            ));
        }
        let saved = self.settings.change(|s| s.rail_recent = recent);
        saved
            .map_err(|e| format!("the rail stays so until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Sets the conversation's typeface and text size (Phase 7b.5's settings page); `None` puts
    /// either back to Hive's default. Refused for a name that cannot be a font family's or a size
    /// outside [`CHAT_FONT_SIZES`]. The change holds for this run even when the file cannot be
    /// written, which the error says.
    pub fn set_chat_font(
        &mut self,
        family: Option<String>,
        size: Option<u32>,
    ) -> Result<Settings, String> {
        if let Some(problem) = family.as_deref().and_then(font_problem) {
            return Err(problem.to_owned());
        }
        if let Some(px) = size
            && !CHAT_FONT_SIZES.contains(&px)
        {
            return Err(format!(
                "{px} pixels is not a size the conversation offers ({} to {})",
                CHAT_FONT_SIZES.start(),
                CHAT_FONT_SIZES.end()
            ));
        }
        let family = family.map(|f| f.trim().to_owned());
        let saved = self.settings.change(|s| {
            s.chat_font = family;
            s.chat_font_size = size;
        });
        saved.map_err(|e| format!("the font holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Sets the conversation's background, `#rrggbb`, or `None` for Hive's default. The change
    /// holds for this run even when the file cannot be written, which the error says.
    pub fn set_chat_ground(&mut self, colour: Option<String>) -> Result<Settings, String> {
        if let Some(c) = colour.as_deref()
            && !is_colour(c)
        {
            return Err(format!("{c} is not a colour written as #rrggbb"));
        }
        let colour = colour.map(|c| c.to_ascii_lowercase());
        let saved = self.settings.change(|s| s.chat_ground = colour);
        saved.map_err(|e| {
            format!("the background holds until Hive closes, but was not saved: {e}")
        })?;
        Ok(self.settings())
    }

    /// Sets the folder Add project's picker opens in, or `None` for wherever Windows opens it.
    /// A folder that is gone by the time the picker opens is passed over there, not refused here.
    pub fn set_project_folder(&mut self, folder: Option<String>) -> Result<Settings, String> {
        let folder = folder.map(|f| f.trim().to_owned());
        if folder.as_deref() == Some("") {
            return Err("a folder needs a path".to_owned());
        }
        let saved = self.settings.change(|s| s.project_folder = folder);
        saved.map_err(|e| format!("the folder holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Sets the combination that opens and closes the terminal dock (Phase 7b.6, item 35), or
    /// `None` for Ctrl+`. Refused for one [`key_problem`] names. The change holds for this run
    /// even when the file cannot be written, which the error says.
    pub fn set_terminal_key(&mut self, combo: Option<String>) -> Result<Settings, String> {
        if let Some(problem) = combo.as_deref().and_then(key_problem) {
            return Err(problem);
        }
        // Ctrl+` chosen again is the default, kept as none.
        let combo = combo.filter(|c| c != TERMINAL_KEY);
        let saved = self.settings.change(|s| s.terminal_key = combo);
        saved.map_err(|e| format!("the key holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Keeps the composer's height as dragged (item 36), or `None` for its default. Refused
    /// outside [`COMPOSER_HEIGHTS`]. The change holds for this run even when the file cannot be
    /// written, which the error says.
    pub fn set_composer_height(&mut self, px: Option<u32>) -> Result<Settings, String> {
        if let Some(px) = px
            && !COMPOSER_HEIGHTS.contains(&px)
        {
            return Err(format!(
                "{px} pixels is not a height the composer keeps ({} to {})",
                COMPOSER_HEIGHTS.start(),
                COMPOSER_HEIGHTS.end()
            ));
        }
        let saved = self.settings.change(|s| s.composer_height = px);
        saved.map_err(|e| format!("the height holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Keeps the preview pane's width as dragged (7b.9, item 61), or `None` for its default.
    /// Refused outside [`PREVIEW_WIDTHS`]. The change holds for this run even when the file cannot
    /// be written, which the error says.
    pub fn set_preview_width(&mut self, share: Option<u32>) -> Result<Settings, String> {
        if let Some(share) = share
            && !PREVIEW_WIDTHS.contains(&share)
        {
            return Err(format!(
                "{share} is not a width the preview pane keeps ({} to {} thousandths)",
                PREVIEW_WIDTHS.start(),
                PREVIEW_WIDTHS.end()
            ));
        }
        let saved = self.settings.change(|s| s.preview_width = share);
        saved.map_err(|e| format!("the width holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Keeps the right panel's width as dragged (7b.52), or `None` for its default. Refused outside
    /// [`RIGHT_PANEL_WIDTHS`]. The change holds for this run even when the file cannot be written,
    /// which the error says.
    pub fn set_right_panel_width(&mut self, px: Option<u32>) -> Result<Settings, String> {
        if let Some(px) = px
            && !RIGHT_PANEL_WIDTHS.contains(&px)
        {
            return Err(format!(
                "{px} pixels is not a width the right panel keeps ({} to {})",
                RIGHT_PANEL_WIDTHS.start(),
                RIGHT_PANEL_WIDTHS.end()
            ));
        }
        let saved = self.settings.change(|s| s.right_panel_width = px);
        saved.map_err(|e| format!("the width holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Keeps how wide the conversation runs (item 189), or `None` for its column. Refused outside
    /// [`CHAT_WIDTHS`]. The change holds for this run even when the file cannot be written, which
    /// the error says.
    pub fn set_chat_width(&mut self, share: Option<u32>) -> Result<Settings, String> {
        if let Some(share) = share
            && !CHAT_WIDTHS.contains(&share)
        {
            return Err(format!(
                "{share} is not a width the conversation keeps ({} to {} thousandths)",
                CHAT_WIDTHS.start(),
                CHAT_WIDTHS.end()
            ));
        }
        let saved = self.settings.change(|s| s.chat_width = share);
        saved.map_err(|e| format!("the width holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// The shell a new terminal tab runs (item 243); `None` is the platform's default.
    pub fn set_default_shell(&mut self, shell: Option<String>) -> Result<Settings, String> {
        let shell = crate::notes::check_shell(shell.as_deref())?;
        let saved = self.settings.change(|s| s.default_shell = shell);
        saved
            .map_err(|e| format!("the setting holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Saves a local model server (item 258): a new one, or one of the same id replaced. Its key is
    /// not here: the shell keeps it in the Windows Credential Manager.
    pub fn save_local_server(
        &mut self,
        server: crate::local::LocalServer,
    ) -> Result<Settings, String> {
        let server = crate::local::check_server(server)?;
        let saved = self.settings.change(|s| {
            match s.local_servers.iter_mut().find(|k| k.id == server.id) {
                Some(kept) => *kept = server,
                None => s.local_servers.push(server),
            }
        });
        saved.map_err(|e| format!("the server holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Removes local server `id` (item 258). The records of its sessions stay (review finding 2):
    /// such a session is then refused, never resumed on the user's own login; a fork of it goes on
    /// with another model. Settings gives no new server a recorded id (re-review RR3).
    pub fn remove_local_server(&mut self, id: &str) -> Result<Settings, String> {
        let saved = self.settings.change(|s| {
            s.local_servers.retain(|k| k.id != id);
            if s.explain_server.as_deref() == Some(id) {
                s.explain_server = None;
            }
        });
        saved.map_err(|e| format!("the change holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Picks the local server that explains commands (7b.50), or none.
    pub fn set_explain_server(&mut self, id: Option<String>) -> Result<Settings, String> {
        if let Some(id) = &id
            && self.local_server(id).is_none()
        {
            return Err(format!("Settings has no local server \"{id}\"."));
        }
        let saved = self.settings.change(|s| s.explain_server = id);
        saved
            .map_err(|e| format!("the setting holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// The local server `id`, if Settings keeps one.
    pub fn local_server(&self, id: &str) -> Option<crate::local::LocalServer> {
        self.settings
            .settings()
            .local_servers
            .iter()
            .find(|s| s.id == id)
            .cloned()
    }

    /// Drops the record of the server `session` runs on, if any.
    pub fn forget_local_session(&mut self, session: &str) -> Result<(), String> {
        if !self
            .settings
            .settings()
            .local_sessions
            .contains_key(session)
        {
            return Ok(());
        }
        self.settings
            .change(|s| {
                s.local_sessions.remove(session);
            })
            .map_err(|e| format!("the session's server record was not removed: {e}"))?;
        Ok(())
    }

    /// Records that `parent` started `agent` through the agent tools (7b.32): the session tabs
    /// leave it out. Recorded once; the same again writes nothing.
    pub fn remember_agent(&mut self, agent: &str, parent: &str) -> Result<(), String> {
        let settings = self.settings.settings();
        if settings.agent_parents.get(agent).map(String::as_str) == Some(parent) {
            return Ok(());
        }
        let saved = self.settings.change(|s| {
            s.agent_parents.insert(agent.to_owned(), parent.to_owned());
        });
        saved.map_err(|e| format!("the agent's session was not recorded: {e}"))
    }

    /// Records that `session` runs on local server `id` (item 260), so it resumes there.
    pub fn remember_local_session(&mut self, session: &str, id: &str) -> Result<(), String> {
        if self
            .settings
            .settings()
            .local_sessions
            .get(session)
            .map(String::as_str)
            == Some(id)
        {
            return Ok(());
        }
        self.settings
            .change(|s| {
                s.local_sessions.insert(session.to_owned(), id.to_owned());
            })
            .map_err(|e| format!("the session's server was not saved: {e}"))?;
        Ok(())
    }

    /// For how many minutes an ended subagent keeps its tab in the active agents pane (item 238);
    /// `None` is the default.
    pub fn set_agents_recent(&mut self, minutes: Option<u32>) -> Result<Settings, String> {
        if let Some(minutes) = minutes
            && !crate::settings::AGENTS_RECENTS.contains(&minutes)
        {
            return Err(format!(
                "{minutes} minutes is not a time Hive keeps an ended agent's tab ({} to {})",
                crate::settings::AGENTS_RECENTS.start(),
                crate::settings::AGENTS_RECENTS.end()
            ));
        }
        let saved = self.settings.change(|s| s.agents_recent = minutes);
        saved
            .map_err(|e| format!("the setting holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Keeps the context size past which Hive suggests compacting (item 192), or `None` for
    /// off. Refused outside [`COMPACT_ATS`]. The change holds for this run even when the file
    /// cannot be written, which the error says.
    pub fn set_compact_at(&mut self, tokens: Option<u32>) -> Result<Settings, String> {
        if let Some(tokens) = tokens
            && !COMPACT_ATS.contains(&tokens)
        {
            return Err(format!(
                "{tokens} is not a size Hive suggests compacting at ({} to {} tokens)",
                COMPACT_ATS.start(),
                COMPACT_ATS.end()
            ));
        }
        let saved = self.settings.change(|s| s.compact_at = tokens);
        saved
            .map_err(|e| format!("the setting holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Keeps the file browser's height as dragged (item 154), or `None` for its default. Refused
    /// outside [`FILE_PANE_HEIGHTS`]. The change holds for this run even when the file cannot be
    /// written, which the error says.
    pub fn set_file_pane_height(&mut self, px: Option<u32>) -> Result<Settings, String> {
        if let Some(px) = px
            && !FILE_PANE_HEIGHTS.contains(&px)
        {
            return Err(format!(
                "{px} is not a height the file list keeps ({} to {} px)",
                FILE_PANE_HEIGHTS.start(),
                FILE_PANE_HEIGHTS.end()
            ));
        }
        let saved = self.settings.change(|s| s.file_pane_height = px);
        saved.map_err(|e| format!("the height holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Sets where a plain click on a chat link opens it (item 38). The change holds for this run
    /// even when the file cannot be written, which the error says.
    pub fn set_link_click(&mut self, click: LinkClick) -> Result<Settings, String> {
        let saved = self.settings.change(|s| s.link_click = click);
        saved.map_err(|e| format!("the choice holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Lets a session's preview tools open any host but a closed site, or takes it back (7b.6
    /// review finding 2, decided 2026-10-28: a site card's Always allow, kept across restarts by
    /// session id). The change holds for this run even when the file cannot be written, which the
    /// error says.
    pub fn set_open_site(&mut self, session: &str, open: bool) -> Result<Settings, String> {
        let saved = self.settings.change(|s| {
            if open {
                s.open_sites.insert(session.to_owned());
            } else {
                s.open_sites.remove(session);
            }
        });
        saved.map_err(|e| format!("the choice holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Lets a session's agent starts go without a card (an agent card's Always allow; item 264),
    /// or takes that back.
    pub fn set_agent_session(&mut self, session: &str, on: bool) -> Result<Settings, String> {
        let saved = self.settings.change(|s| {
            if on {
                s.agent_sessions.insert(session.to_owned());
            } else {
                s.agent_sessions.remove(session);
            }
        });
        saved.map_err(|e| format!("the choice holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Folds or unfolds part of the chat's right panel in a project (Phase 7b.7, items 39 and 40):
    /// the whole pane or one section ([`settings::PANEL_PARTS`]), kept per project across
    /// restarts; or a section of the Commands dialog (item 145, [`settings::folds`]). Refused for a
    /// key that names no project or a part neither has. The change holds for this run even when
    /// the file cannot be written, which the error says.
    pub fn set_folded(&mut self, key: &str, part: &str, folded: bool) -> Result<Settings, String> {
        if !self.present().iter().any(|p| p == key) {
            return Err(format!("there is no project {key}"));
        }
        if !settings::folds(part) {
            return Err(format!("the right panel has no part {part}"));
        }
        let saved = self.settings.change(|s| {
            let parts = s.folded.entry(key.to_owned()).or_default();
            if folded {
                parts.insert(part.to_owned());
            } else {
                parts.remove(part);
            }
            if parts.is_empty() {
                s.folded.remove(key);
            }
        });
        saved
            .map_err(|e| format!("the panel stays so until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Sets a project's pinned session tabs (Phase 7b.8, item 46): `sessions` in the order the
    /// strip shows them, the whole list, so a pin, an unpin and a drag are each one call. An
    /// empty list forgets the project's pins. Refused for a key that names no project, an empty
    /// id or one named twice. A session pinned is no longer hidden (item 47). The change holds
    /// for this run even when the file cannot be written, which the error says.
    pub fn set_session_pins(
        &mut self,
        key: &str,
        sessions: Vec<String>,
    ) -> Result<Settings, String> {
        if !self.present().iter().any(|p| p == key) {
            return Err(format!("there is no project {key}"));
        }
        let mut seen = std::collections::BTreeSet::new();
        for id in &sessions {
            if id.is_empty() {
                return Err("a pinned session needs an id".to_owned());
            }
            if !seen.insert(id.as_str()) {
                return Err(format!("the session {id} is pinned twice"));
            }
        }
        let saved = self.settings.change(|s| {
            if let Some(hidden) = s.hidden_sessions.get_mut(key) {
                hidden.retain(|id| !sessions.contains(id));
                if hidden.is_empty() {
                    s.hidden_sessions.remove(key);
                }
            }
            if sessions.is_empty() {
                s.pinned_sessions.remove(key);
            } else {
                s.pinned_sessions.insert(key.to_owned(), sessions);
            }
        });
        saved.map_err(|e| format!("the pins hold until Hive closes, but were not saved: {e}"))?;
        Ok(self.settings())
    }

    /// What moving `sessions` of project `key` to the Recycle Bin takes (item 169, pillar 1's
    /// amendment of 2026-11-02), or why they may not go: one that is not this project's, or one
    /// live here or elsewhere, or any while live status is unknown. Nothing is moved here: the
    /// shell does that without holding the state, then calls [`State::sessions_moved`].
    pub fn sessions_to_move(
        &self,
        key: &str,
        sessions: &[String],
        hive_pids: &dyn Fn(&str) -> HashSet<u32>,
    ) -> Result<Vec<PathBuf>, String> {
        let project = self
            .index
            .projects
            .iter()
            .find(|p| p.key() == key)
            .ok_or_else(|| format!("there is no project {key}"))?;
        let projects = self.root.projects();
        let mut files = Vec::new();
        for id in sessions {
            let session = project
                .sessions
                .iter()
                .find(|s| &s.id == id)
                .ok_or_else(|| format!("this project has no session {id}"))?;
            // Hive's own processes are asked for each session (item 213).
            match self.whereabouts(id, &hive_pids(id)) {
                Whereabouts::NotLive => {}
                Whereabouts::Unknown => {
                    return Err(
                        "Hive cannot tell yet which sessions are live, so none were moved"
                            .to_owned(),
                    );
                }
                _ => return Err(format!("the session {id} is live, so none were moved")),
            }
            if !session.file.starts_with(&projects) {
                return Err(format!("the session {id} is not under Claude's projects"));
            }
            files.extend(claude_paths::session_files(&session.file));
        }
        Ok(files)
    }

    /// After a move to the Recycle Bin, whole or not: lets go of what Hive kept for the sessions
    /// whose transcripts went, and reads what is there now. One that stayed keeps its pin and its
    /// hiding: Windows's question answered No, or a locked file, changes nothing the user sees.
    pub fn sessions_moved(&mut self, key: &str, sessions: &[String]) -> Overview {
        // This project's copy: another project's folder may hold the same id.
        let here = self.index.projects.iter().find(|p| p.key() == key);
        let sessions: Vec<&String> = sessions
            .iter()
            .filter(|id| {
                let this = here.and_then(|p| p.sessions.iter().find(|s| &s.id == *id));
                this.is_none_or(|session| !session.file.exists())
            })
            .collect();
        for id in &sessions {
            self.cache.remove(id);
        }
        let saved = self.settings.change(|s| {
            if let Some(ids) = s.hidden_sessions.get_mut(key) {
                ids.retain(|id| !sessions.contains(&id));
                if ids.is_empty() {
                    s.hidden_sessions.remove(key);
                }
            }
            if let Some(pins) = s.pinned_sessions.get_mut(key) {
                pins.retain(|id| !sessions.contains(&id));
                if pins.is_empty() {
                    s.pinned_sessions.remove(key);
                }
            }
            // Their automatic compactions' tags (7b.47 close).
            for id in &sessions {
                s.auto_compactions.remove(*id);
                s.tool_folds.sessions.remove(*id);
            }
        });
        // Only pins and hidden tabs of sessions now gone, right for this run and harmless if read
        // again: the move has happened, so this does not fail it.
        if let Err(e) = saved {
            eprintln!("hive: the settings were not saved after moving sessions: {e}");
        }
        let _ = self.rescan();
        self.overview()
    }

    /// Hides or shows a session's tab in a project (Phase 7b.8, item 47); hiding a pinned tab
    /// unpins it. Refused for a key that names no project or an empty id. The change holds for
    /// this run even when the file cannot be written, which the error says.
    pub fn set_session_hidden(
        &mut self,
        key: &str,
        session: &str,
        hidden: bool,
    ) -> Result<Settings, String> {
        if !self.present().iter().any(|p| p == key) {
            return Err(format!("there is no project {key}"));
        }
        if session.is_empty() {
            return Err("a hidden session needs an id".to_owned());
        }
        let saved = self.settings.change(|s| {
            let ids = s.hidden_sessions.entry(key.to_owned()).or_default();
            if hidden {
                ids.insert(session.to_owned());
            } else {
                ids.remove(session);
            }
            if ids.is_empty() {
                s.hidden_sessions.remove(key);
            }
            if hidden && let Some(pins) = s.pinned_sessions.get_mut(key) {
                pins.retain(|id| id != session);
                if pins.is_empty() {
                    s.pinned_sessions.remove(key);
                }
            }
        });
        saved.map_err(|e| format!("the tab stays so until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// A project's preview tabs (Phase 7b.8, item 52).
    pub fn preview_tabs(&mut self, key: &str) -> TabsView {
        self.tabs.view(self.settings.settings(), key)
    }

    /// The tab a session's call acts on (Phase 7b.8; here since item 149): the one it names, else
    /// the one that shows. A navigate in a project with no tabs opens one, showing; another call
    /// there has none to act on. A navigate is refused from a tab that holds a closed site's page,
    /// by the address core keeps, before it opens anything.
    pub fn aim_preview_tab(
        &mut self,
        key: &str,
        named: Option<u32>,
        navigate: bool,
    ) -> Result<Aimed, String> {
        let view = self.preview_tabs(key);
        let url_of = |id: u32| view.tabs.iter().find(|t| t.id == id).map(|t| t.url.clone());
        let aimed = match (named, view.shown) {
            (Some(id), _) => Aimed {
                tab: Some(id),
                url: url_of(id).ok_or_else(|| {
                    format!("This project's preview has no tab {id}: list_tabs names them.")
                })?,
                opened: None,
            },
            (None, Some(id)) => Aimed {
                tab: Some(id),
                url: url_of(id).unwrap_or_default(),
                opened: None,
            },
            (None, None) if navigate => {
                let (id, tabs) = self.open_preview_tab(key, "", true)?;
                Aimed {
                    tab: Some(id),
                    url: String::new(),
                    opened: Some(tabs),
                }
            }
            (None, None) => Aimed {
                tab: None,
                url: String::new(),
                opened: None,
            },
        };
        if navigate {
            preview_tabs::may_replace(&aimed.url)?;
        }
        Ok(aimed)
    }

    /// The settings and the store the engine keeps a copy of or works on, to give it before any
    /// session can start (7b.7 review F8; item 149).
    /// Whether a CLAUDE.md, skills or agents editor holds unsaved text, which closing Hive would
    /// lose.
    pub fn claude_md_unsaved(&self) -> bool {
        self.editors.lock().values().any(|e| {
            e.project_draft.is_some()
                || e.global_draft.is_some()
                || !e.skills.drafts.is_empty()
                || !e.agents.drafts.is_empty()
        })
    }

    /// Hive's page began again (7b.53): the editors its last one had open are gone with it.
    pub fn forget_editors(&self) {
        self.editors.lock().clear();
    }

    /// What a project's CLAUDE.md editor now holds, or `None` as it closes (item 161).
    pub fn set_claude_md_editor(
        &self,
        project: String,
        editor: Option<crate::claude_md::EditorState>,
    ) {
        let mut editors = self.editors.lock();
        let (skills, agents) = editors
            .get(&project)
            .map(|e| (e.skills.clone(), e.agents.clone()))
            .unwrap_or_default();
        let now = crate::claude_md::EditorState {
            skills,
            agents,
            ..editor.unwrap_or_default()
        };
        if now == crate::claude_md::EditorState::default() {
            editors.remove(&project);
        } else {
            editors.insert(project, now);
        }
    }

    /// What a project's skills editor now holds, or `None` as it closes (item 176). The CLAUDE.md
    /// editor's state beside it stays.
    pub fn set_skills_editor(&self, project: String, held: Option<crate::skills::SkillsHeld>) {
        let mut editors = self.editors.lock();
        let mut now = editors.remove(&project).unwrap_or_default();
        now.skills = held.unwrap_or_default();
        if now != crate::claude_md::EditorState::default() {
            editors.insert(project, now);
        }
    }

    /// What a project's agents editor now holds (item 206), or nothing as it closes; the other
    /// editors' word stays.
    pub fn set_agents_editor(&self, project: String, held: Option<crate::agents::AgentsHeld>) {
        let mut editors = self.editors.lock();
        let mut now = editors.remove(&project).unwrap_or_default();
        now.agents = held.unwrap_or_default();
        if now != crate::claude_md::EditorState::default() {
            editors.insert(project, now);
        }
    }

    pub fn for_engine(&self) -> ForEngine {
        let settings = self.settings();
        ForEngine {
            open_sites: settings.open_sites,
            agent_sessions: settings.agent_sessions,
            agents_unasked: settings.agents_unasked,
            local_servers: settings.local_servers,
            artifacts: settings.artifacts,
            prompt_suggestions: settings.prompt_suggestions,
            auto_compact: settings.auto_compact,
            usage_limits: settings.usage_limits,
            usage_readings: self.usage_readings(),
            notes: self.notes_store(),
            tasks: self.tasks.clone(),
            inbox: self.inbox.clone(),
            task_lists: settings.task_lists.is_on(),
            features: settings.features,
            editors: self.editors.clone(),
        }
    }

    /// Changes a project's preview tabs by `edit` and keeps them: refused for a key that names
    /// no project, or as `edit` refuses. The change holds for this run even when the file cannot
    /// be written, so the call still answers the tabs, and `unsaved` says why (review F3).
    fn change_tabs<T>(
        &mut self,
        key: &str,
        edit: impl FnOnce(&mut preview_tabs::Ids, &mut Settings) -> Result<T, String>,
    ) -> Result<(T, TabsView), String> {
        if !self.present().iter().any(|p| p == key) {
            return Err(format!("there is no project {key}"));
        }
        let mut next = self.settings.settings().clone();
        let made = edit(&mut self.tabs, &mut next)?;
        let saved = self.settings.change(|s| s.preview_tabs = next.preview_tabs);
        self.tabs.changed();
        let mut view = self.preview_tabs(key);
        view.unsaved = saved
            .err()
            .map(|e| format!("the tabs hold until Hive closes, but were not saved: {e}"));
        Ok((made, view))
    }

    /// Opens a preview tab at `url` (empty for none yet) after the others, showing it when
    /// `show`; answers its id. Refused at the cap or for an address that is not http or https.
    pub fn open_preview_tab(
        &mut self,
        key: &str,
        url: &str,
        show: bool,
    ) -> Result<(u32, TabsView), String> {
        self.change_tabs(key, |ids, s| ids.open(s, key, url, show))
    }

    /// Closes preview tab `id`; the tab that showed gives way to its right neighbour, else its left.
    pub fn close_preview_tab(&mut self, key: &str, id: u32) -> Result<TabsView, String> {
        self.change_tabs(key, |ids, s| ids.close(s, key, id))
            .map(|(_, v)| v)
    }

    /// Closes preview tab `id` for a session's `close_tab`: not one on a closed site, which stays
    /// whatever the pane has open (7b.10 third round). The tab that showed gives way to the nearest
    /// the session may open, since one on another host would load with no site card; with none, an
    /// empty tab takes its place, which loads nothing (7b.13, item 111).
    pub fn close_preview_tab_for(
        &mut self,
        key: &str,
        id: u32,
        hosts: &Hosts,
    ) -> Result<TabsView, String> {
        let view = self.preview_tabs(key);
        if let Some(tab) = view.tabs.iter().find(|t| t.id == id) {
            preview_tabs::may_replace(&tab.url)?;
        }
        let shown = view.shown == Some(id);
        let next = preview_tabs::nearest_open(&view, id, hosts);
        self.change_tabs(key, |ids, s| match next {
            Some(tab) if shown => {
                ids.close(s, key, id)?;
                ids.switch(s, key, tab)
            }
            None if shown && view.tabs.len() > 1 => ids.empty_in_place(s, key, id).map(drop),
            _ => ids.close(s, key, id),
        })
        .map(|(_, v)| v)
    }

    /// Shows preview tab `id`.
    pub fn switch_preview_tab(&mut self, key: &str, id: u32) -> Result<TabsView, String> {
        self.change_tabs(key, |ids, s| ids.switch(s, key, id))
            .map(|(_, v)| v)
    }

    /// Shows preview tab `id` for a session's `switch_tab`: not one on a host the session may not
    /// open, whose page showing would load that host with no site card (re-review RR2).
    pub fn switch_preview_tab_for(
        &mut self,
        key: &str,
        id: u32,
        hosts: &Hosts,
    ) -> Result<TabsView, String> {
        if let Some(tab) = self.preview_tabs(key).tabs.iter().find(|t| t.id == id) {
            preview_tabs::may_wake(&tab.url, hosts)?;
        }
        self.switch_preview_tab(key, id)
    }

    /// Keeps preview tab `id`'s address: the user's Go, or where its page loaded.
    pub fn set_preview_tab_url(
        &mut self,
        key: &str,
        id: u32,
        url: &str,
    ) -> Result<TabsView, String> {
        self.change_tabs(key, |ids, s| ids.set_url(s, key, id, url))
            .map(|(_, v)| v)
    }

    /// Turns on or off whether a session's process, when it next starts, may publish artifacts
    /// (Phase 7b.10, item 62). The change holds for this run even when the file cannot be written.
    /// Turns the task lists on or off (7b.33): the Tasks button and pane, and a session's task
    /// tools from its process's next start. The lists stay in their file either way.
    pub fn set_task_lists(&mut self, on: bool) -> Result<Settings, String> {
        let saved = self
            .settings
            .change(|s| s.task_lists = crate::settings::On(on));
        saved.map_err(|e| format!("the switch holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Keeps the features' switches (7b.45, t552). The change holds for this run even when the
    /// file cannot be written, which the error says.
    pub fn set_features(
        &mut self,
        features: crate::settings::Features,
    ) -> Result<Settings, String> {
        let saved = self.settings.change(|s| s.features = features);
        saved.map_err(|e| format!("the switch holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    pub fn set_artifacts(&mut self, on: bool) -> Result<Settings, String> {
        let saved = self.settings.change(|s| s.artifacts = on);
        saved.map_err(|e| format!("the switch holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Turns prompt suggestions on or off (7b.47, t635) for the processes that start from now on.
    /// The change holds for this run even when the file cannot be written, which the error says.
    pub fn set_prompt_suggestions(&mut self, on: bool) -> Result<Settings, String> {
        let saved = self.settings.change(|s| s.prompt_suggestions = on);
        saved.map_err(|e| format!("the switch holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Sets auto compact while idle (7b.47, t721), refused with why outside its ranges. The caller
    /// gives the engine what this returns. The change holds for this run even when the file cannot
    /// be written, which the error says.
    pub fn set_auto_compact(
        &mut self,
        auto: crate::settings::AutoCompact,
    ) -> Result<Settings, String> {
        if let Some(why) = auto.refused() {
            return Err(why);
        }
        let saved = self.settings.change(|s| s.auto_compact = auto);
        saved.map_err(|e| format!("the change holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Records a compaction Hive made by itself (7b.47, t721), by its row's id, so the row keeps
    /// its tag after a restart.
    pub fn remember_auto_compaction(
        &mut self,
        session: &str,
        row: &str,
        minutes: u32,
    ) -> Result<(), String> {
        let kept = self.settings.settings().auto_compactions.get(session);
        if kept.and_then(|rows| rows.get(row)) == Some(&minutes) {
            return Ok(());
        }
        self.settings
            .change(|s| {
                s.auto_compactions
                    .entry(session.to_owned())
                    .or_default()
                    .insert(row.to_owned(), minutes);
            })
            .map_err(|e| format!("an automatic compaction's tag was not saved: {e}"))
    }

    /// Sets what the Optimize button asks (item 165); blank goes back to the default. Holds for this
    /// run even when the file cannot be written, which the error says.
    pub fn set_optimize_prompt(&mut self, prompt: Option<String>) -> Result<Settings, String> {
        let prompt = prompt.filter(|text| !text.trim().is_empty());
        if prompt
            .as_ref()
            .is_some_and(|text| text.chars().count() > settings::OPTIMIZE_PROMPT_MAX)
        {
            return Err(format!(
                "the prompt is longer than {} characters",
                settings::OPTIMIZE_PROMPT_MAX
            ));
        }
        let saved = self.settings.change(|s| s.optimize_prompt = prompt);
        saved.map_err(|e| format!("the prompt holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Sets what "Continue on another model" asks (item 266); blank goes back to the default. Holds
    /// for this run even when the file cannot be written, which the error says.
    pub fn set_handoff_prompt(&mut self, prompt: Option<String>) -> Result<Settings, String> {
        let prompt = prompt.filter(|text| !text.trim().is_empty());
        if prompt
            .as_ref()
            .is_some_and(|text| text.chars().count() > settings::HANDOFF_PROMPT_MAX)
        {
            return Err(format!(
                "the prompt is longer than {} characters",
                settings::HANDOFF_PROMPT_MAX
            ));
        }
        let saved = self.settings.change(|s| s.handoff_prompt = prompt);
        saved.map_err(|e| format!("the prompt holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Shows a project's sub-projects' session tabs in its tab bar, or hides them (item 178). The
    /// change holds for this run even when the file cannot be written, which the error says.
    pub fn set_sub_tabs(&mut self, key: &str, shown: bool) -> Result<Settings, String> {
        if !self.present().iter().any(|p| p == key) {
            return Err(format!("there is no project {key}"));
        }
        let saved = self.settings.change(|s| {
            if shown {
                s.sub_tabs.insert(key.to_owned());
            } else {
                s.sub_tabs.remove(key);
            }
        });
        saved
            .map_err(|e| format!("the tabs stay so until Hive closes, but were not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Sets the model and effort a new session starts with (item 180), each `None` for the CLI's
    /// own. Neither is the CLI's setting, which Hive never writes. Refused: a model name with a
    /// space in it or over 100 characters, an effort that is not one plain word.
    pub fn set_session_defaults(
        &mut self,
        model: Option<String>,
        effort: Option<String>,
    ) -> Result<Settings, String> {
        let model = model.filter(|m| !m.trim().is_empty());
        let effort = effort.filter(|e| !e.trim().is_empty());
        if let Some(model) = &model
            && (model.chars().count() > 100 || model.chars().any(char::is_whitespace))
        {
            return Err(format!("{model:?} is not a model's name"));
        }
        if let Some(effort) = &effort
            && (effort.len() > 20 || !effort.chars().all(|c| c.is_ascii_lowercase()))
        {
            return Err(format!("{effort:?} is not an effort level"));
        }
        let saved = self.settings.change(|s| {
            s.default_model = model;
            s.default_effort = effort;
        });
        saved
            .map_err(|e| format!("the defaults hold until Hive closes, but were not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Sets the permission mode a new session starts in (item 210), one of the composer's
    /// [`settings::PERMISSION_MODES`], or `None` for the CLI's own. Hive's setting only: the
    /// CLI's settings are never written. Holds for this run when the file cannot be written.
    pub fn set_default_mode(&mut self, mode: Option<String>) -> Result<Settings, String> {
        if let Some(mode) = &mode
            && !settings::PERMISSION_MODES.contains(&mode.as_str())
        {
            return Err(format!("{mode:?} is not a mode a new session may start in"));
        }
        self.settings
            .change(|s| s.default_mode = mode)
            .map_err(|e| format!("the default holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Sets the spend limits (item 211): each one dollar's millionth up to [`settings::SPEND_LIMIT_MAX`],
    /// or `None`. The change holds for this run even when the file cannot be written, which the error
    /// says.
    pub fn set_spend_limits(&mut self, limits: settings::SpendLimits) -> Result<Settings, String> {
        for (name, limit) in [
            ("day", limits.day),
            ("week", limits.week),
            ("month", limits.month),
        ] {
            if let Some(limit) = limit
                && (limit == 0 || limit > settings::SPEND_LIMIT_MAX)
            {
                return Err(format!(
                    "{limit} millionths of a dollar is not a limit for a {name}"
                ));
            }
        }
        let saved = self.settings.change(|s| s.spend_limits = limits);
        saved.map_err(|e| format!("the limits hold until Hive closes, but were not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Sets the daily goal on the 7-day limit (item 159), or `None` for none. The change holds for
    /// this run even when the file cannot be written, which the error says.
    pub fn set_usage_goal(&mut self, goal: Option<UsageGoal>) -> Result<Settings, String> {
        if let Some(goal) = goal {
            if !settings::GOAL_PER_DAY.contains(&goal.per_day) {
                return Err(format!("{}% is not a share of a day's goal", goal.per_day));
            }
            if !settings::GOAL_WITHIN.contains(&goal.within) {
                return Err(format!("{} is not how close a notice comes", goal.within));
            }
        }
        let saved = self.settings.change(|s| s.usage_goal = goal);
        saved.map_err(|e| format!("the goal holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Sets the user's usage limits (7b.51). The change holds for this run even when the file cannot
    /// be written, which the error says.
    pub fn set_usage_limits(
        &mut self,
        limits: crate::wind_down::UsageLimits,
    ) -> Result<Settings, String> {
        if let Some(problem) = limits.problem() {
            return Err(problem);
        }
        let saved = self.settings.change(|s| s.usage_limits = limits);
        saved.map_err(|e| format!("the limits hold until Hive closes, but were not saved: {e}"))?;
        Ok(self.settings())
    }

    /// What Hive holds of each engine's limits, as last read.
    pub fn usage_readings(&self) -> crate::usage_limits::Readings {
        let settings = self.settings.settings();
        crate::usage_limits::Readings {
            claude: settings.plan_usage.clone(),
            codex: settings.codex_usage.clone(),
            agy: self.agy_usage(),
        }
    }

    /// Sets how many preview tabs a project may hold (Phase 7b.8, item 52: 1 to 20); lowering it
    /// closes no tab. The change holds for this run even when the file cannot be written.
    pub fn set_preview_tab_cap(&mut self, cap: u32) -> Result<Settings, String> {
        if let Some(problem) = preview_tabs::cap_problem(cap) {
            return Err(problem);
        }
        let saved = self.settings.change(|s| s.preview_tab_cap = Some(cap));
        saved.map_err(|e| format!("the cap holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// Whether `root` is the folder of a project Hive lists.
    fn lists(&self, root: &str) -> bool {
        self.index
            .projects
            .iter()
            .filter_map(|p| p.path.as_deref())
            .any(|path| overview::same_path(path) == overview::same_path(root))
    }

    /// A folder the user picked in the system's folder dialog: a project's from then on, for its
    /// editors' saves, though it has no transcript yet.
    pub fn picked_folder(&mut self, folder: &str) {
        self.picked.insert(overview::same_path(folder));
    }

    /// Whether the CLAUDE.md, skills or agents editor's Save may name `root` as its project's
    /// folder (7b.42): pillar 1 lets those saves write in a listed project's folder, and the
    /// commands took any folder the UI named. A chat folder is one too: a chat's sessions run
    /// there and read its CLAUDE.md. So is a folder picked this run (`picked_folder`).
    pub fn editors_folder(&self, root: &str) -> Result<(), String> {
        if self.lists(root)
            || self.chat_folders().is_folder(root)
            || self.picked.contains(&overview::same_path(root))
        {
            Ok(())
        } else {
            Err(format!("{root} is not the folder of a project Hive lists"))
        }
    }

    /// Records Antigravity session `id` in `cwd`, with its title when agy named one (7b.38): the
    /// index lists it from now, and across restarts.
    pub fn record_agy(
        &mut self,
        id: &str,
        cwd: &str,
        title: Option<&str>,
        at: u64,
    ) -> Result<Option<Overview>, String> {
        let before = self.model();
        self.agy_sessions.record(id, cwd, title, at)?;
        let session = self
            .agy_sessions
            .sessions()
            .into_iter()
            .filter(|s| s.id == id)
            .collect();
        self.index.add_foreign(session);
        // A new folder's project is placed as a rescan places one.
        self.keep_touched();
        self.settle();
        // Handed back for the shell to send: the UI finds the session's folder in the overview
        // once it lets go of its draft (the user's report, 2026-12-01).
        let after = self.model();
        Ok((after != before).then(|| self.stamp(after)))
    }

    /// The image `name` agy made for Antigravity session `session`, which its chat shows (the
    /// spec's amendment of 2026-12-03): its path and media type, for the caller to read. Only for
    /// a session Hive lists, and only through [`AntigravityRoot::session_image`]'s checks.
    ///
    /// [`AntigravityRoot::session_image`]: crate::antigravity_paths::AntigravityRoot::session_image
    pub fn agy_image(&self, session: &str, name: &str) -> Result<(PathBuf, &'static str), String> {
        let Some(root) = &self.antigravity else {
            return Err("Hive does not know where Antigravity keeps its files.".into());
        };
        if !self.agy_sessions.lists(session) {
            return Err(format!(
                "{session} is not an Antigravity session Hive lists"
            ));
        }
        root.session_image(session, name)
    }

    /// Load again (7b.39, decided by the user 2026-12-03): lets go of Antigravity session `id`'s
    /// rows, here and in what was opened of it, so it opens to none and its next start's
    /// `session/load` replays agy's own record into a fresh log. Hive's copy on disk stays until
    /// that load settles and replaces it, so a load that fails loses nothing. Only for a session
    /// Hive lists; the caller makes sure its process is not running.
    pub fn load_again_agy(&mut self, id: &str) -> Result<(), String> {
        if !self.agy_sessions.lists(id) {
            return Err(format!("{id} is not an Antigravity session Hive lists"));
        }
        self.agy_logs.insert(id, crate::agy::Log::new());
        self.cache.remove(id);
        Ok(())
    }

    /// Antigravity session `id`'s log: the one in memory, else Hive's copy of its rows read into
    /// a new one (an empty one when there is none), which the engine and the window then share.
    /// A fork's source is read so before the fork starts, since the engine copies only a log in
    /// memory (7b.39 review finding 6).
    pub fn agy_log(&self, id: &str) -> crate::agy::Log {
        self.agy_logs.get(id).unwrap_or_else(|| {
            let log = match self.agy_sessions.read_log(id) {
                Some(bytes) => crate::agy::Log::from_bytes(bytes),
                None => crate::agy::Log::new(),
            };
            self.agy_logs.insert(id, log.clone());
            log
        })
    }

    /// The Antigravity agents `parents` started through the agent tools that Hive still lists: they
    /// are no tabs of their own, so they go with their parent (the user's choice of 2026-12-04,
    /// option A). Agents start no agents, so one level.
    pub fn agy_agents_of(&self, parents: &[String]) -> Vec<String> {
        self.settings
            .settings()
            .agent_parents
            .iter()
            .filter(|(agent, parent)| parents.contains(parent) && self.agy_sessions.lists(agent))
            .map(|(agent, _)| agent.clone())
            .collect()
    }

    /// Hive's copies of the rows of listed Antigravity sessions `ids`, those that have one: the
    /// shell moves them to the Recycle Bin before [`State::remove_agy`], so a move that fails
    /// leaves every session listed, to remove again (the review of 32e00f5). Changes nothing;
    /// refused for a session not listed.
    pub fn agy_copies(&self, ids: &[String]) -> Result<Vec<PathBuf>, String> {
        ids.iter()
            .filter_map(|id| self.agy_sessions.copy(id).transpose())
            .collect()
    }

    /// Those of `ids` no project lists now: the sessions a move to the Recycle Bin took.
    pub fn unlisted(&self, ids: &[String]) -> Vec<String> {
        ids.iter()
            .filter(|id| overview::session_of(&self.index, id).is_none())
            .cloned()
            .collect()
    }

    /// Remove from Hive on Antigravity session `id` (the user's choice of 2026-12-04, option A):
    /// off Hive's list, its rows let go, its pins and hidden tab gone as a moved session's are.
    /// Hands back Hive's copy of its rows, when there is one, for the shell to move to the
    /// Recycle Bin (both are Hive's own files), and the overview. agy's own conversation is agy's
    /// (pillar 1) and stays. The caller makes sure its process is not running.
    pub fn remove_agy(&mut self, id: &str) -> Result<(Option<PathBuf>, Overview), String> {
        let key = self
            .index
            .projects
            .iter()
            .find(|p| p.sessions.iter().any(|s| s.id == id))
            .map(|p| p.key().to_owned());
        let copy = self.agy_sessions.forget(id)?;
        self.agy_logs.remove(id);
        let overview = match key {
            Some(key) => self.sessions_moved(&key, &[id.to_owned()]),
            None => {
                self.cache.remove(id);
                let _ = self.rescan();
                self.overview()
            }
        };
        Ok((copy, overview))
    }

    /// Keeps Hive's copy of Antigravity session `id`'s rows as they stand (the user's choice of
    /// 2026-12-02): a past session opens to them, with no process started.
    pub fn save_agy_log(&self, id: &str) -> Result<(), String> {
        let Some(log) = self.agy_logs.get(id) else {
            return Ok(());
        };
        self.agy_sessions.save_log(id, &log.from(0))
    }

    /// Antigravity's last usage read (7b.39), kept across restarts.
    pub fn agy_usage(&self) -> Option<crate::agy_usage::AgyUsage> {
        self.agy_sessions.usage()
    }

    /// Keeps Antigravity's newest usage read (7b.39).
    pub fn set_agy_usage(&mut self, usage: crate::agy_usage::AgyUsage) -> Result<(), String> {
        self.agy_sessions.set_usage(usage)
    }

    /// Antigravity's model, thinking and mode lists as the newest session read them (7b.38).
    pub fn agy_choices(&self) -> crate::agy_sessions::AgyChoices {
        self.agy_sessions.choices()
    }

    /// Keeps Antigravity's lists for the pickers (7b.38, the user's choice of 2026-12-01).
    pub fn set_agy_choices(
        &mut self,
        choices: crate::agy_sessions::AgyChoices,
    ) -> Result<(), String> {
        self.agy_sessions.set_choices(choices)
    }

    /// The state reading Antigravity sessions' rows from `logs`, the engine's (7b.38).
    pub fn with_agy_logs(mut self, logs: crate::agy::Logs) -> Self {
        self.agy_logs = logs;
        self
    }

    /// The state with Hive's own files closed (7b.46 review finding 4, [`crate::home::own_paths`]):
    /// no session's preview tools open them, and the file pane writes nothing there, even when a
    /// portable Hive's folder sits inside a listed project's.
    /// `folder` itself, Hive's data folder, is closed to the file pane too, which no chat uses (a
    /// chat folder has no file pane), so it is neither moved nor written in at its top level; the
    /// preview keeps the chat folder inside it open to its chats (7b.46 re-review).
    pub fn closing_own(mut self, paths: &[PathBuf], folder: &Path) -> Self {
        for path in paths {
            crate::preview_tools::close_path(path);
        }
        self.own = paths.to_vec();
        self.own.push(folder.to_owned());
        self
    }

    /// The state with the notice of where this start keeps its files (7b.46), if any.
    pub fn with_home_notice(mut self, notice: Option<String>) -> Self {
        self.home_notice = notice;
        self
    }

    /// The state with Antigravity's data directory closed (7b.38, the spec's amendment of
    /// 2026-11-27): no session's preview tools open a file in it (it holds `agy`'s sign-in), and
    /// the file pane writes nothing there.
    pub fn closing_antigravity(mut self, root: crate::antigravity_paths::AntigravityRoot) -> Self {
        crate::preview_tools::close_path(root.dir());
        self.antigravity = Some(root);
        self
    }

    /// Where the file pane may write for project folder `root` (item 220): refused unless `root` is
    /// the folder of a project Hive lists, so the UI cannot name another folder to write in. Each
    /// path written is then checked inside it and outside the Claude data directory.
    pub fn writable(&self, root: &str) -> Result<crate::project_files::Writable, String> {
        if !self.lists(root) {
            return Err(format!("{root} is not the folder of a project Hive lists"));
        }
        // A chat folder holds no project (7b.40): its chats get no file pane and no git pane.
        if self.chat_folders().is_folder(root) {
            return Err(format!("{root} is a chat folder, not a project's"));
        }
        // Codex's folder and the CLI's own config file are no more Hive's to write (7b.42), nor
        // Antigravity's folder (7b.38).
        let config = self.root.config_file();
        let also: Vec<&Path> = config
            .as_deref()
            .into_iter()
            .chain(self.codex.as_ref().map(|codex| codex.dir()))
            .chain(self.antigravity.as_ref().map(|a| a.dir()))
            .chain(self.own.iter().map(PathBuf::as_path))
            .collect();
        crate::project_files::Writable::new(Path::new(root), self.root.dir())
            .map(|w| w.closing(&also))
            .map_err(|e| format!("Hive cannot write in {root}: {e}"))
    }

    /// The git pane's folder for project folder `root` (item 255, pillar 1 and 3 amendments
    /// 2026-11-11): refused unless `root` is the folder of a project Hive lists, as the file pane's
    /// writes are; answers it with the Claude data directory, which the repository must not hold
    /// (`git::Repo::holding`). git itself runs without the state held.
    pub fn git_folder(&self, root: &str) -> Result<(PathBuf, PathBuf), String> {
        let known = self
            .index
            .projects
            .iter()
            .filter_map(|p| p.path.as_deref())
            .any(|path| overview::same_path(path) == overview::same_path(root));
        if !known {
            return Err(format!("{root} is not the folder of a project Hive lists"));
        }
        // A chat folder holds no project (7b.40): its chats get no file pane and no git pane.
        if self.chat_folders().is_folder(root) {
            return Err(format!("{root} is a chat folder, not a project's"));
        }
        Ok((PathBuf::from(root), self.root.dir().to_path_buf()))
    }

    /// How many sessions run in `folder` or below it: those `claude agents --json` lists, and of
    /// Hive's own `awake` ones those started there, whatever their CLI. None when the listing is
    /// not known, or one of Hive's own is not in the index yet (a draft: its folder is not known
    /// here; 7b.50 review finding 5), unless some are known to be there (7b.50).
    pub fn running_in(&self, folder: &str, awake: &[String]) -> Option<u32> {
        let folder = format!("{}\\", overview::same_path(folder));
        let inside = |cwd: Option<&str>| {
            cwd.is_some_and(|cwd| format!("{}\\", overview::same_path(cwd)).starts_with(&folder))
        };
        let mut found: HashSet<&str> = awake
            .iter()
            .filter(|id| {
                overview::session_of(&self.index, id).is_some_and(|s| inside(s.cwd.as_deref()))
            })
            .map(String::as_str)
            .collect();
        let placed = awake
            .iter()
            .all(|id| overview::session_of(&self.index, id).is_some_and(|s| s.cwd.is_some()));
        let listed = match &self.live {
            Some(crate::live::Live::Listed(agents)) => {
                let there = agents.iter().filter(|a| inside(a.cwd.as_deref()));
                found.extend(there.map(|a| a.session_id.as_str()));
                true
            }
            _ => false,
        };
        ((listed && placed) || !found.is_empty()).then_some(found.len() as u32)
    }

    /// The key of the project whose folder is `path` (a session's folder), or `path` itself when
    /// no project read so far has it (a new project's first session): what the preview pages are
    /// kept by (Phase 7b.6).
    pub fn project_key_at(&self, path: &str) -> String {
        self.index
            .projects
            .iter()
            .find(|p| p.path.as_deref() == Some(path))
            .map_or_else(|| path.to_owned(), |p| p.key().to_owned())
    }

    /// The user's notes on every project, by key (Phase 7b.4).
    pub fn notes(&self) -> BTreeMap<String, ProjectNotes> {
        self.notes.lock().all().clone()
    }

    /// The notes store, which the session engine shares for the project's tools (Phase 7b.7).
    pub fn notes_store(&self) -> notes::Shared {
        self.notes.clone()
    }

    /// Replaces a project's notes: Markdown as typed, and its wiki link (an http or https address,
    /// or empty for none). Refused for a key that names no project, a link that is not such an
    /// address, or notes past [`notes::NOTE_MAX_CHARS`]. A change holds for this run even when the
    /// file cannot be written, which the error says.
    pub fn set_notes(
        &mut self,
        key: &str,
        text: String,
        link: &str,
    ) -> Result<ProjectNotes, String> {
        if !self.present().iter().any(|p| p == key) {
            return Err(format!("there is no project {key}"));
        }
        self.notes.lock().keep(key, text, link)
    }

    /// Replaces a project's repository link (item 204): an http or https address, or empty for
    /// none. Refused for a key that names no project or a link that is not such an address; the
    /// notes and the wiki link stay as they are.
    pub fn set_repo(&mut self, key: &str, repo: &str) -> Result<ProjectNotes, String> {
        if !self.present().iter().any(|p| p == key) {
            return Err(format!("there is no project {key}"));
        }
        self.notes.lock().keep_repo(key, repo)
    }

    /// Says whether a project's repository link is on a GitLab server its address does not name
    /// (7b.47, t634). Refused for a key that names no project.
    pub fn set_repo_gitlab(&mut self, key: &str, on: bool) -> Result<ProjectNotes, String> {
        if !self.present().iter().any(|p| p == key) {
            return Err(format!("there is no project {key}"));
        }
        self.notes.lock().keep_repo_gitlab(key, on)
    }

    /// The repository page the project's folder names as its `origin` remote, read from its
    /// `.git/config` on the user's ask (item 204); none when it names none Hive can open.
    pub fn repo_suggestion(&self, key: &str) -> Result<Option<String>, String> {
        if !self.present().iter().any(|p| p == key) {
            return Err(format!("there is no project {key}"));
        }
        Ok(notes::origin_page(std::path::Path::new(key)))
    }

    /// Replaces a project's commands and whether Run in terminal presses Enter after typing one
    /// (Phase 7b.7, item 44). Refused for a key that names no project, or commands the store
    /// refuses ([`NotesStore::keep_commands`]); its notes and link stay as they are.
    pub fn set_commands(
        &mut self,
        key: &str,
        commands: Vec<ProjectCommand>,
        press_enter: bool,
    ) -> Result<ProjectNotes, String> {
        if !self.present().iter().any(|p| p == key) {
            return Err(format!("there is no project {key}"));
        }
        self.notes.lock().keep_commands(key, commands, press_enter)
    }

    /// The messages sessions left the user (7b.52): the open ones, newest first.
    pub fn inbox(&self) -> Vec<crate::inbox::InboxMessage> {
        self.inbox.lock().open()
    }

    /// The user has the Messages pane in front of them: the open ones, each read.
    pub fn read_inbox(&self) -> Result<Vec<crate::inbox::InboxMessage>, String> {
        let mut inbox = self.inbox.lock();
        inbox.read_all()?;
        Ok(inbox.open())
    }

    /// The user answered or dismissed one: the open ones after it.
    pub fn close_inbox(
        &self,
        id: &str,
        answered: bool,
    ) -> Result<Vec<crate::inbox::InboxMessage>, String> {
        let mut inbox = self.inbox.lock();
        inbox.close(id, answered)?;
        Ok(inbox.open())
    }

    /// A project's task list (7b.33): empty when it has none.
    pub fn tasks(&self, key: &str) -> crate::tasks::TaskList {
        self.tasks.lock().get(key)
    }

    /// How many items are still to do in each project's list that has any (7b.33): the count on
    /// the project's Tasks button.
    pub fn task_counts(&self) -> BTreeMap<String, crate::tasks::OpenCount> {
        self.tasks.lock().open_counts()
    }

    /// The user's change to a project's task list, from the pane (7b.33): refused for a key that
    /// names no project, or as the store refuses it, a change that cannot be saved included
    /// (nothing changes then). The list after it.
    pub fn change_tasks(
        &mut self,
        key: &str,
        change: crate::tasks::UserChange,
    ) -> Result<crate::tasks::TaskList, String> {
        if !self.present().iter().any(|p| p == key) {
            return Err(format!("there is no project {key}"));
        }
        crate::tasks::apply_user(&mut self.tasks.lock(), key, change)
    }

    /// Keeps the plan's usage limits a process reported, newest only, for the next run.
    /// Keeps the plan's usage a process reported for the next run, a report from a session on
    /// another model keeping the last Fable window (7b.32), and answers the report as kept, the
    /// one the top bar shows (review finding 6: one merge, here), whether or not it could be
    /// saved (re-review RR1: the settings hold it this run either way), with the save's result.
    pub fn set_plan_usage(&mut self, usage: PlanUsage) -> (PlanUsage, Result<(), String>) {
        let now_s = usage.seen_ms / 1000;
        let kept = usage.keeping_fable(self.settings().plan_usage.as_ref(), now_s);
        let saved = self.settings.change(|s| s.plan_usage = Some(kept.clone()));
        (
            kept,
            saved.map_err(|e| format!("the plan's usage was not saved: {e}")),
        )
    }

    /// Keeps Codex's plan limits a Codex process reported, newest only, for the next run (7b.30).
    pub fn set_codex_usage(&mut self, usage: CodexUsage) -> Result<(), String> {
        let saved = self.settings.change(|s| s.codex_usage = Some(usage));
        saved.map_err(|e| format!("Codex's usage was not saved: {e}"))
    }

    pub fn counters(&self) -> Counters {
        Counters {
            opened: self.cache.opened(),
            started: hive_protocol::driver::started() + crate::terminal::started(),
        }
    }

    /// Moves a tile; a shown tile on `cell` swaps with it.
    pub fn place(&mut self, key: &str, cell: Cell) -> Overview {
        let present = self.placed();
        if self.layout.place(&refs(&present), key, cell) {
            self.save();
        }
        self.overview()
    }

    pub fn set_hidden(&mut self, key: &str, hidden: bool) -> Overview {
        let present = self.placed();
        let changed = if hidden {
            let was = self.layout.is_hidden(key);
            self.layout.set_hidden(key, true);
            // Its sub-projects stand on their own now, each needing a cell (item 178).
            let placed = self.layout.settle(&refs(&present));
            !was || placed
        } else {
            let shown = self.layout.show(&refs(&present), key);
            self.layout.settle(&refs(&present));
            shown
        };
        if changed {
            self.save();
        }
        self.overview()
    }

    /// Pins a project to the top of the chat's rail, after the others, or unpins it. A key that
    /// names no project here changes nothing.
    pub fn set_pinned(&mut self, key: &str, pinned: bool) -> Overview {
        // A group of the rail is pinned by its id, as a project by its key (item 197).
        let known = self.present().iter().any(|p| p == key) || self.layout.is_group(key);
        if known && self.layout.set_pinned(key, pinned) {
            self.save();
        }
        self.overview()
    }

    /// Gives a project a name of the user's choosing (item 179), or its folder's back with `None` or
    /// a blank name. The folder and the CLI's data are untouched. Refused for a key that names no
    /// project here, or a name over [`layout::ALIAS_MAX`] characters.
    pub fn set_alias(&mut self, key: &str, alias: Option<&str>) -> Result<Overview, String> {
        if !self.present().iter().any(|p| p == key) {
            return Err(format!("there is no project {key}"));
        }
        let alias = alias.map(str::trim).filter(|a| !a.is_empty());
        if let Some(alias) = alias
            && alias.chars().count() > layout::ALIAS_MAX
        {
            return Err(format!(
                "a project's name is at most {} characters",
                layout::ALIAS_MAX
            ));
        }
        if self.layout.alias(key) != alias {
            self.layout.set_alias(key, alias.map(str::to_owned));
            self.save();
        }
        Ok(self.overview())
    }

    /// An agent's folder, inside its parent session's project `project`, shows inside that
    /// project as a sub-project (7b.30, the user's report: an agent run in a subfolder became a
    /// project of its own). The folder is keyed as the CLI records its sessions' folder, and may
    /// have none yet: the layout keeps the parent until it appears. Only such a folder: one
    /// already a project (kept with no sessions included) keeps its place, wherever the user put
    /// it (7b.30 review finding 4, option A), and a hidden project takes none. A project that is
    /// itself inside another lends its own parent, one level only as the dialog allows. The new
    /// view when it changed.
    pub fn agent_folder(
        &mut self,
        folder: &str,
        project: &str,
    ) -> Result<Option<Overview>, String> {
        let folder: std::path::PathBuf = std::path::Path::new(folder).components().collect();
        let folder = folder.to_string_lossy().into_owned();
        let stored = |s: &Self, key: &str| {
            s.layout
                .layout()
                .projects
                .get(key)
                .and_then(|p| p.parent.clone())
        };
        let top = stored(self, project).unwrap_or_else(|| project.to_owned());
        if folder == top || folder == project || stored(self, &folder).is_some() {
            return Ok(None);
        }
        // A folder already a project keeps its place: the layout cannot tell one never placed
        // from one the user took out (review finding 4, option A, the user's choice). A hidden
        // project takes none, which would vanish with it.
        let present = self.present();
        if present.contains(&folder) || self.layout.is_hidden(&top) {
            return Ok(None);
        }
        self.layout.set_parent(&folder, Some(top));
        self.layout.set_cell(&folder, None);
        self.settle();
        self.save();
        Ok(Some(self.overview()))
    }

    /// Shows a project inside another as a sub-project (item 178), or on its own again with
    /// `None`, beside the project it was in. One level only: a project with sub-projects of its
    /// own cannot go inside another, nor can one go inside a sub-project or itself.
    pub fn set_parent(&mut self, key: &str, parent: Option<&str>) -> Result<Overview, String> {
        let present = self.placed();
        let keys = refs(&present);
        if !keys.contains(&key) {
            return Err(format!("there is no project {key}"));
        }
        let was = self.layout.parent_of(key, &keys).map(str::to_owned);
        match parent {
            Some(parent) => {
                if parent == key {
                    return Err("a project cannot be inside itself".to_owned());
                }
                if !keys.contains(&parent) || self.layout.is_hidden(parent) {
                    return Err(format!("there is no shown project {parent}"));
                }
                if self.layout.parent_of(parent, &keys).is_some() {
                    return Err("a sub-project holds no sub-projects of its own".to_owned());
                }
                if keys
                    .iter()
                    .any(|k| self.layout.parent_of(k, &keys) == Some(key))
                {
                    return Err(
                        "this project has sub-projects, so it cannot go inside another".to_owned(),
                    );
                }
                self.layout.set_parent(key, Some(parent.to_owned()));
                // Its cell is free for another tile.
                self.layout.set_cell(key, None);
            }
            None => {
                self.layout.set_parent(key, None);
                // Back on the floor on the free cell beside the project it was in, which stays
                // where it is (review 1). One that was in none keeps its cell (review 8).
                let near = was
                    .as_deref()
                    .and_then(|p| self.layout.layout().projects.get(p))
                    .and_then(|p| p.cell);
                if let Some(near) = near {
                    self.layout.place_beside(&keys, key, near);
                }
            }
        }
        self.settle();
        self.save();
        Ok(self.overview())
    }

    /// Moves a pinned project just before the pinned project `before`, or after the others with
    /// `None` (Phase 7b.5). A move that names nothing pinned, or leaves the order as it is,
    /// changes nothing and writes nothing.
    pub fn move_pin(&mut self, key: &str, before: Option<&str>) -> Overview {
        if self.layout.move_pin(key, before) {
            self.save();
        }
        self.overview()
    }

    /// Makes an empty group in the chat's rail (item 197).
    pub fn create_group(&mut self, name: &str) -> Result<Overview, String> {
        self.layout.create_group(name)?;
        self.save();
        Ok(self.overview())
    }

    pub fn rename_group(&mut self, id: &str, name: &str) -> Result<Overview, String> {
        self.layout.rename_group(id, name)?;
        self.save();
        Ok(self.overview())
    }

    /// Removes a group the user made; its projects show where they did before.
    pub fn delete_group(&mut self, id: &str) -> Result<Overview, String> {
        self.layout.delete_group(id)?;
        self.save();
        Ok(self.overview())
    }

    /// Puts a project in a group of the rail (item 197), out of any other. A group the user made
    /// keeps it in the rail alone; a region is a patch of the floor, so the project's tile moves
    /// to a free cell of it, refused when it has none. `None` takes it out of the group it was put
    /// in, and its tile stays where it is.
    pub fn set_group(&mut self, key: &str, group: Option<&str>) -> Result<Overview, String> {
        if !self.present().iter().any(|p| p == key) {
            return Err(format!("there is no project {key}"));
        }
        let region =
            group.and_then(|id| self.layout.regions().iter().find(|r| r.id == id).cloned());
        let changed = match region {
            Some(region) => {
                let overview = self.overview();
                let tile = overview.tiles.iter().find(|t| t.key == key);
                if tile.is_some_and(|t| t.parent.is_some()) {
                    return Err(
                        "a sub-project shows inside its project, so it moves with it".into(),
                    );
                }
                let already = tile.is_some_and(|t| region.cells.contains(&t.cell));
                // The cell is found before anything changes: a full region's refusal leaves the
                // project in the group it was in (7b.42).
                let free = if already {
                    None
                } else {
                    let taken: std::collections::HashSet<Cell> = overview
                        .tiles
                        .iter()
                        .filter(|t| t.key != key && t.parent.is_none())
                        .map(|t| t.cell)
                        .collect();
                    let free = region.cells.iter().find(|c| !taken.contains(c));
                    let Some(&free) = free else {
                        return Err(format!("the region {} has no free cell", region.name));
                    };
                    Some(free)
                };
                let mut changed = self.layout.set_group(key, None)?;
                if let Some(free) = free {
                    self.layout.set_cell(key, Some(free));
                    changed = true;
                }
                changed
            }
            None => self.layout.set_group(key, group)?,
        };
        if changed {
            self.save();
        }
        Ok(self.overview())
    }

    /// Folds or unfolds a group in the rail, a region's included.
    pub fn fold_group(&mut self, id: &str, folded: bool) -> Result<Overview, String> {
        if self.layout.set_folded(id, folded)? {
            self.save();
        }
        Ok(self.overview())
    }

    pub fn create_region(&mut self, name: &str, cells: &[Cell]) -> Result<Overview, RegionError> {
        self.layout.create_region(name, cells)?;
        self.save();
        Ok(self.overview())
    }

    pub fn update_region(
        &mut self,
        id: &str,
        name: Option<&str>,
        cells: Option<&[Cell]>,
    ) -> Result<Overview, RegionError> {
        self.layout.update_region(id, name, cells)?;
        self.save();
        Ok(self.overview())
    }

    /// Moves a region by `offset` with the projects on it; see [`LayoutStore::move_region`].
    pub fn move_region(&mut self, id: &str, offset: Cell) -> Result<Overview, RegionError> {
        let present = self.placed();
        if self.layout.move_region(&refs(&present), id, offset)? {
            self.save();
        }
        Ok(self.overview())
    }

    pub fn delete_region(&mut self, id: &str) -> Result<Overview, RegionError> {
        self.layout.delete_region(id)?;
        self.save();
        Ok(self.overview())
    }

    pub fn tidy(&mut self) -> Overview {
        let present = self.placed();
        if self.layout.tidy(&refs(&present)) {
            self.save();
        }
        self.overview()
    }

    /// Scans again, re-reading only sessions whose size or time changed. Returns the overview
    /// when what it shows changed.
    pub fn rescan(&mut self) -> Option<Overview> {
        let before = self.model();
        self.index = Index::rescan_with(&self.root, self.codex.as_ref(), &self.index).index;
        self.index.add_foreign(self.agy_sessions.sessions());
        self.keep_touched();
        self.settle();
        let after = self.model();
        (after != before).then(|| self.stamp(after))
    }

    /// Takes a new live listing. Returns the overview when what it shows changed.
    pub fn set_live(&mut self, live: Live) -> Option<Overview> {
        let before = self.model();
        self.live = Some(live);
        let after = self.model();
        (after != before).then(|| self.stamp(after))
    }

    /// Where session `id` is live by the last listing, given the pids of Hive's own processes:
    /// the chat opens a session live elsewhere read-only, with Fork (spec D9). Unknown before
    /// the first listing, and while listings fail unless the process list can say (item 138).
    pub fn whereabouts(&self, id: &str, hive_pids: &HashSet<u32>) -> Whereabouts {
        // Codex lists no live threads and Claude's listing names none (7b.28 review): a Codex
        // session is not live elsewhere, as the engine takes it.
        // Nor is an Antigravity one (7b.38): agy keeps no listing either.
        if overview::session_of(&self.index, id)
            .is_some_and(|s| s.engine != crate::index::Engine::Claude)
        {
            return Whereabouts::NotLive;
        }
        match &self.live {
            Some(live) => live.whereabouts(id, hive_pids),
            None => Whereabouts::Unknown,
        }
    }

    /// The last page of session `id`, opening (parsing) its transcript only the first time;
    /// also the transcript, for [`read_history`]. Holds the state for the whole open; the shell
    /// opens through [`Window::open_session`], which does not.
    pub fn open_session(&self, id: &str) -> Result<(SessionPage, Shared), String> {
        self.opening(id)?.open()
    }

    /// `link` with the project on this disk that holds its session, if any (item 244).
    pub fn place_link(&self, link: crate::links::HiveLink) -> crate::links::HiveLink {
        crate::links::placed(&self.index, link)
    }

    /// Whether `hive://` links are on (item 244); the shell writes the scheme's key.
    pub fn set_hive_links(&mut self, on: bool) -> Result<Settings, String> {
        let saved = self.settings.change(|s| s.hive_links = on);
        saved
            .map_err(|e| format!("the setting holds until Hive closes, but was not saved: {e}"))?;
        Ok(self.settings())
    }

    /// What opening session `id` needs, to open it without the state.
    pub fn opening(&self, id: &str) -> Result<Opening, String> {
        let Some(session) = overview::session_of(&self.index, id) else {
            // An Antigravity session has no file: its rows are its log's (7b.38). A draft's log
            // is no session until it holds a row, as a Claude draft is none until its transcript
            // exists: the UI lets go of a draft whose session opens (the user's report,
            // 2026-12-02), and agy has named the session by its first row.
            let log = self
                .agy_logs
                .get(id)
                .filter(|log| !log.is_empty())
                .ok_or_else(|| format!("there is no session {id}"))?;
            return Ok(Opening {
                id: id.to_owned(),
                file: PathBuf::from(format!("agy:{id}")),
                engine: crate::index::Engine::Antigravity,
                log: Some(log),
                cache: self.cache.clone(),
            });
        };
        // A past Antigravity session (7b.38) opens to Hive's copy of its rows (the user's choice of
        // 2026-12-02), else to an empty log of its own: agy keeps the conversation, the composer
        // says so beside Load conversation, which replays it into this log. No placeholder row,
        // which stayed above the loaded conversation and reached Hive's copy (review finding 5).
        // No process starts here.
        let log = (session.engine == crate::index::Engine::Antigravity).then(|| self.agy_log(id));
        Ok(Opening {
            id: id.to_owned(),
            file: session.file.clone(),
            engine: session.engine,
            log,
            cache: self.cache.clone(),
        })
    }

    /// The last `count` items of an open session: the window the UI shows, fetched again once
    /// the history is read, since reading it can change or remove items the first page showed.
    pub fn latest(&self, id: &str, count: usize) -> Result<SessionPage, String> {
        Ok(latest(id, &self.session(id)?, count))
    }

    /// The page before file offset `before` in an open session.
    pub fn earlier(&self, id: &str, before: u64) -> Result<SessionPage, String> {
        Ok(earlier(id, &self.session(id)?, before))
    }

    /// The whole payload a preview in an open session points at.
    pub fn payload(&self, id: &str, source: PayloadRef) -> Result<Payload, String> {
        payload(&self.session(id)?, source)
    }

    /// The whole patch an edit's tool row heads, `source` being its result's preview source.
    pub fn patch(&self, id: &str, source: PayloadRef) -> Result<Vec<String>, String> {
        patch(&self.session(id)?, source)
    }

    /// What an open session's history says beside its rows, as far as it has been read.
    pub fn facts(&self, id: &str) -> Result<SessionFacts, String> {
        Ok(facts(&self.session(id)?))
    }

    /// An open session's edits to the file at `path`, as far as it has been read.
    pub fn edits(&self, id: &str, path: &str) -> Result<Vec<ToolCall>, String> {
        Ok(hold(&self.session(id)?).model().edits(path))
    }

    /// An open session's transcript, to read without the state held.
    pub fn session(&self, id: &str) -> Result<Shared, String> {
        self.cache
            .get(id)
            .ok_or_else(|| format!("session {id} is not open"))
    }

    /// Project `key`'s Focus view, each shown session opened (parsed only the first time this
    /// run). Holds the state for the whole read; the shell reads through [`Window::focus`].
    pub fn focus(&mut self, key: &str) -> Result<Focus, String> {
        Ok(self.focus_plan(key)?.read())
    }

    /// Project `key`'s Focus view without its sessions' facts, and what opening each shown
    /// session needs. A shown session without a cell takes one, and the layout is saved.
    pub fn focus_plan(&mut self, key: &str) -> Result<FocusPlan, String> {
        let tile = self.tile(key)?;
        let (shown, older) = focus::shown(&tile.sessions);
        let placement = self.placement(key, &tile, None)?;
        let openings = shown.iter().map(|s| self.opening(&s.id)).collect();
        Ok(FocusPlan {
            project: key.to_owned(),
            placement,
            owners: vec![key.to_owned(); shown.len()],
            shown: shown.into_iter().cloned().collect(),
            older: older.into_iter().cloned().collect(),
            openings,
        })
    }

    /// Moves session `id` in project `key`'s Focus view to `cell`; a session there takes its
    /// cell. The layout is saved.
    pub fn place_session(&mut self, key: &str, id: &str, cell: Cell) -> Result<Placement, String> {
        let tile = self.tile(key)?;
        self.placement(key, &tile, Some((id, cell)))
    }

    /// A set of projects' Focus view (item 207): their shown sessions on one field, newest of each
    /// project first, projects in the order given; `group` names the rail's group the set is, if
    /// any, which keeps its cells under the group's id. No older sessions are listed: each
    /// project's own Focus view lists them. Refused for no project or a key that names none.
    pub fn focus_set_plan(
        &mut self,
        keys: &[String],
        group: Option<&str>,
    ) -> Result<FocusPlan, String> {
        let (set, placement, owners, shown) = self.set_placement(keys, group, None)?;
        let openings = shown.iter().map(|s| self.opening(&s.id)).collect();
        Ok(FocusPlan {
            project: set,
            placement,
            owners,
            shown,
            older: Vec::new(),
            openings,
        })
    }

    /// Moves session `id` in a set's Focus view to `cell`; a session there takes its cell.
    pub fn place_set_session(
        &mut self,
        keys: &[String],
        group: Option<&str>,
        id: &str,
        cell: Cell,
    ) -> Result<Placement, String> {
        Ok(self.set_placement(keys, group, Some((id, cell)))?.1)
    }

    /// A set's key, placement, each shown session's project and the shown sessions, after moving
    /// one when `moving` says so; the cells are saved when they changed. The first time a set
    /// shows, each project's own cells start it, stacked ([`focus::stacked`]).
    #[allow(clippy::type_complexity)]
    fn set_placement(
        &mut self,
        keys: &[String],
        group: Option<&str>,
        moving: Option<(&str, Cell)>,
    ) -> Result<(String, Placement, Vec<String>, Vec<SessionSummary>), String> {
        if keys.is_empty() {
            return Err("a set of projects needs a project".into());
        }
        let mut owners = Vec::new();
        let mut shown = Vec::new();
        let mut present = Vec::new();
        let mut each = Vec::new();
        let mut skipped = false;
        for key in keys {
            // A project hidden or gone since the set opened leaves it; the others still show
            // (7b.21 review finding 2).
            let Ok(tile) = self.tile(key) else {
                skipped = true;
                continue;
            };
            let (on, _) = focus::shown(&tile.sessions);
            each.push((self.layout.session_cells(key), on.len()));
            for s in on {
                owners.push(key.clone());
                shown.push(s.clone());
            }
            present.extend(tile.sessions.iter().map(|s| s.id.clone()));
        }
        if each.is_empty() {
            return Err("none of these projects is in the hive".into());
        }
        // A group gone since the set opened keeps nothing under its id: the set is its projects.
        let group = group.filter(|id| self.layout.is_group(id));
        let set = focus::set_key(group, keys);
        let stored = match self.layout.set_cells(&set) {
            Some(cells) => cells.clone(),
            None => focus::stacked(&each),
        };
        let ids: Vec<&str> = shown.iter().map(|s| s.id.as_str()).collect();
        let mut placement = focus::place(&ids, &stored);
        if let Some((id, cell)) = moving {
            placement = focus::moved(&placement, id, cell)?;
        }
        // A project skipped here keeps its sessions' cells, which this view cannot tell from a
        // gone session's, so it comes back to where the user put it (7b.21 re-review).
        if skipped {
            present.extend(stored.keys().cloned());
        }
        let present: Vec<&str> = present.iter().map(String::as_str).collect();
        let cells = focus::stored_after(&placement, &stored, &present);
        if self.layout.set_cells(&set) != Some(&cells) {
            self.layout.set_set_cells(&set, cells);
            self.save();
        }
        Ok((set, placement, owners, shown))
    }

    /// The shown tile of project `key`.
    fn tile(&self, key: &str) -> Result<Tile, String> {
        let tiles = self.model().tiles;
        let tile = tiles.into_iter().find(|t| t.key == key);
        tile.ok_or_else(|| format!("there is no project {key} in the hive"))
    }

    /// Where the tile's shown sessions sit, after moving one when `moving` says so; the cells
    /// are saved when they changed.
    fn placement(
        &mut self,
        key: &str,
        tile: &Tile,
        moving: Option<(&str, Cell)>,
    ) -> Result<Placement, String> {
        let (shown, _) = focus::shown(&tile.sessions);
        let ids: Vec<&str> = shown.iter().map(|s| s.id.as_str()).collect();
        let stored = self.layout.session_cells(key);
        let mut placement = focus::place(&ids, &stored);
        if let Some((id, cell)) = moving {
            placement = focus::moved(&placement, id, cell)?;
        }
        let present: Vec<&str> = tile.sessions.iter().map(|s| s.id.as_str()).collect();
        let cells = focus::stored_after(&placement, &stored, &present);
        if cells != stored {
            self.layout.set_session_cells(key, cells);
            self.save();
        }
        Ok(placement)
    }

    /// Project keys, most recently active first.
    fn present(&self) -> Vec<String> {
        let present = overview::present(&self.index);
        present.into_iter().map(str::to_owned).collect()
    }

    fn settle(&mut self) {
        let present = self.placed();
        if self.layout.settle(&refs(&present)) {
            self.save();
        }
    }

    fn save(&mut self) {
        // Every layout change comes through here, and may make or end a reason to keep a project
        // with no sessions (item 219).
        self.keep_touched();
        // A file Hive may not overwrite already says why in the load notice.
        if self.layout.read_only().is_some() {
            return;
        }
        self.save_error = self
            .layout
            .save()
            .err()
            .map(|e| format!("The layout could not be saved: {e}"));
    }
}

/// What opening one session needs, taken from the state: the open, a parse on a first open,
/// runs without the state held.
pub struct Opening {
    id: String,
    file: PathBuf,
    /// Whose session it is: a Codex one opens its rollout (7b.28).
    engine: crate::index::Engine,
    /// An Antigravity session's log, which it opens from in place of a file (7b.38).
    log: Option<crate::agy::Log>,
    cache: Arc<MemoryCache>,
}

impl Opening {
    /// The session's last page, and its transcript; parsed only the first time this run.
    pub fn open(&self) -> Result<(SessionPage, Shared), String> {
        let shared = self.transcript()?;
        let page = {
            let open = hold(&shared);
            page(&self.id, &open, open.model().tail(PAGE_ITEMS))
        };
        Ok((page, shared))
    }

    /// The session's transcript; parsed only the first time this run.
    pub fn transcript(&self) -> Result<Shared, String> {
        let (shared, _) = self
            .cache
            .get_or_open(&self.id, &mut || match &self.log {
                Some(log) => Ok(OpenTranscript::open_agy(log.clone(), &self.id)),
                None => OpenTranscript::open_as(&self.file, self.engine),
            })
            .map_err(|e| format!("cannot open {}: {e}", self.file.display()))?;
        Ok(shared)
    }
}

/// A project's Focus view before its shown sessions are read ([`State::focus_plan`]), so the
/// reads run without the state held.
pub struct FocusPlan {
    project: String,
    placement: Placement,
    /// Each shown session's project, beside `shown`.
    owners: Vec<String>,
    shown: Vec<SessionSummary>,
    older: Vec<SessionSummary>,
    openings: Vec<Result<Opening, String>>,
}

impl FocusPlan {
    /// Opens the shown sessions side by side (a first open parses the session's last page) and
    /// reads each one's facts as far as its transcript has been read.
    pub fn read(self) -> Focus {
        let read: Vec<Result<FocusFacts, String>> = std::thread::scope(|scope| {
            let reads: Vec<_> = self
                .openings
                .iter()
                .map(|opening| {
                    scope.spawn(move || {
                        let shared = opening.as_ref().map_err(Clone::clone)?.transcript()?;
                        Ok(FocusFacts::from(facts(&shared)))
                    })
                })
                .collect();
            reads
                .into_iter()
                .map(|r| r.join().unwrap_or_else(|_| Err("reading it failed".into())))
                .collect()
        });
        let sessions = self
            .shown
            .into_iter()
            .zip(self.owners)
            .zip(read)
            .map(|((summary, project), read)| match read {
                Ok(facts) => FocusSession {
                    project,
                    summary,
                    facts: Some(facts),
                    problem: None,
                },
                Err(problem) => FocusSession {
                    project,
                    summary,
                    facts: None,
                    problem: Some(problem),
                },
            })
            .collect();
        Focus {
            project: self.project,
            placement: self.placement,
            sessions,
            older: self.older,
        }
    }
}

fn latest(id: &str, shared: &Shared, count: usize) -> SessionPage {
    let open = hold(shared);
    page(id, &open, open.model().tail(count))
}

fn earlier(id: &str, shared: &Shared, before: u64) -> SessionPage {
    let open = hold(shared);
    page(id, &open, open.model().before(before, PAGE_ITEMS))
}

fn payload(shared: &Shared, source: PayloadRef) -> Result<Payload, String> {
    hold(shared)
        .payload(source)
        .map_err(|e| format!("cannot read that payload: {e}"))
}

fn patch(shared: &Shared, source: PayloadRef) -> Result<Vec<String>, String> {
    hold(shared)
        .patch(source)
        .map_err(|e| format!("cannot read that patch: {e}"))
}

fn facts(shared: &Shared) -> SessionFacts {
    hold(shared).model().facts()
}

/// Core's state behind the one lock the shell holds, with the reads of a session the UI asks
/// for. A read of one session takes its transcript (or what opening it needs) under the lock and
/// reads after letting go, so a session that is slow to read, a first open's parse or a session
/// whose history is being read, holds up nothing else (Phase 4 review finding F6: the facts read
/// of a 276 MB session held the lock for 1.5 s, and every command queued behind it).
pub struct Window {
    state: Mutex<State>,
    /// What each transcript's last cost line said, for the project's spend (item 158).
    spends: Mutex<crate::spend::Scans>,
    /// Each transcript's cost lines with their times, for the spend limits (item 211).
    periods: Mutex<crate::spend_period::Scans>,
}

impl Window {
    pub fn new(state: State) -> Self {
        Self {
            state: Mutex::new(state),
            spends: Mutex::default(),
            periods: Mutex::default(),
        }
    }

    /// What a project's sessions have spent, reading without the state held: a first read can take
    /// a moment, since a session's last cost line can be far from its file's end.
    pub fn project_spend(&self, project: &str) -> crate::spend::ProjectSpends {
        let sessions: Vec<crate::index::Session> = self.with(|s| {
            s.index
                .projects
                .iter()
                .filter(|p| p.key() == project)
                .flat_map(|p| p.sessions.iter().filter(|s| spent(s)).cloned())
                .collect()
        });
        let mut scans = self
            .spends
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let sessions = self.not_local(sessions, &mut scans);
        crate::spend::read(&sessions, &mut scans)
    }

    /// `sessions` without those on a local server (item 261, decided 2026-11-11: they show tokens,
    /// no dollars): each Hive recorded to one, and, while Settings keeps a server, each whose last
    /// cost line names only servers' models (a session the local-worker skill started).
    fn not_local(
        &self,
        sessions: Vec<crate::index::Session>,
        scans: &mut crate::spend::Scans,
    ) -> Vec<crate::index::Session> {
        let (recorded, models) = self.with(|s| {
            let settings = s.settings.settings();
            let recorded: std::collections::HashSet<String> =
                settings.local_sessions.keys().cloned().collect();
            let models: Vec<String> = settings
                .local_servers
                .iter()
                .map(|k| k.model.clone())
                .collect();
            (recorded, models)
        });
        let models: Vec<&str> = models.iter().map(String::as_str).collect();
        sessions
            .into_iter()
            .filter(|s| !recorded.contains(&s.id))
            .filter(|s| models.is_empty() || !crate::spend::local_only(s, &models, scans))
            .collect()
    }

    /// Every session's spend since `since_ms`, for the spend limits (item 211), reading without
    /// the state held: a first read goes through this month's transcripts' cost lines, later ones
    /// only what each file grew by.
    pub fn spend_since(&self, since_ms: u64) -> crate::spend_period::PeriodSpend {
        let sessions: Vec<crate::index::Session> = self.with(|s| {
            s.index
                .projects
                .iter()
                .flat_map(|p| p.sessions.iter().filter(|s| spent(s)).cloned())
                .collect()
        });
        // Only the sessions changed in the period are looked at for local models: the others count
        // nothing but as a fork's base, which a local session never is to a Claude one.
        let (changed, rest): (Vec<_>, Vec<_>) = sessions
            .into_iter()
            .partition(|s| s.modified_ms >= since_ms);
        let mut changed = {
            let mut spends = self
                .spends
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            self.not_local(changed, &mut spends)
        };
        changed.extend(rest);
        let mut scans = self
            .periods
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::spend_period::spend_since(&changed, since_ms, &mut scans)
    }

    /// `target` placed on its local server, if it runs on one (item 260, decided 2026-11-11): the
    /// server the picker named, else the one Hive recorded for the session (for a fork, the
    /// session it forks), else the one whose model its open transcript names. Placed, it gets
    /// that server's model and environment, `key` reading the server's key. A server named or
    /// recorded that Settings no longer keeps is an error, so a local session never falls back to
    /// the user's own login. Nothing is recorded here: [`Window::record_local`] does that once
    /// the engine took the target (review finding 1). Reads without the state held, and reads no
    /// transcript while Settings keeps no server (review finding 3).
    pub fn place_local(
        &self,
        mut target: crate::engine::Target,
        key: impl FnOnce(&str) -> std::io::Result<Option<String>>,
    ) -> Result<crate::engine::Target, String> {
        let from = match &target.start {
            crate::engine::Start::Fork { from } => from.clone(),
            _ => target.session.clone(),
        };
        // A new session's server is the picker's alone (re-review RR1): one warmed on a server
        // and moved back to Claude before its first message starts on the login.
        let new = matches!(target.start, crate::engine::Start::New);
        let (servers, recorded) = self.with(|s| {
            let settings = s.settings.settings();
            let recorded = target
                .local
                .clone()
                .or_else(|| (!new).then(|| settings.local_sessions.get(&from).cloned())?);
            (settings.local_servers.clone(), recorded)
        });
        if recorded.is_none() && (servers.is_empty() || new) {
            return Ok(target);
        }
        let model = match recorded {
            Some(_) => None,
            None => self.facts(&from).ok().and_then(|f| f.model),
        };
        let server =
            crate::local::server_for(&servers, recorded.as_deref(), model.as_deref()).cloned();
        let server = match (server, recorded) {
            (Some(server), _) => server,
            (None, Some(id)) => {
                return Err(format!(
                    "This session runs on the local server \"{id}\", which Settings no longer has.                      Fork it to go on with another model."
                ));
            }
            (None, None) => return Ok(target),
        };
        let key = key(&server.id).map_err(|e| {
            format!(
                "The key of local server \"{}\" could not be read: {e}",
                server.name
            )
        })?;
        target.local = Some(server.id.clone());
        target.model = Some(server.model.clone());
        target.local_env = crate::local::LocalEnv::for_server(&server, key);
        // Auto mode's safety check does not run on a local server, so every action it would
        // check is denied (the user's report, 2026-11-11): a local session never starts in it,
        // whatever the Settings default or the transcript's last mode says.
        if target.mode.as_deref() == Some(AUTO_MODE) {
            target.mode = None;
        }
        Ok(target)
    }

    /// Records which server `target`'s session runs on, once the engine took it: its server, or,
    /// for a new session on the login, none, so one warmed on a server and moved back to Claude
    /// before its first message is not put on the server once it resumes (third round).
    pub fn record_local(&self, target: &crate::engine::Target) -> Result<(), String> {
        match &target.local {
            Some(id) => self.with(|s| s.remember_local_session(&target.session, id)),
            None if matches!(target.start, crate::engine::Start::New) => {
                self.with(|s| s.forget_local_session(&target.session))
            }
            None => Ok(()),
        }
    }

    /// Runs `f` on the state, holding the lock.
    pub fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.lock())
    }

    /// [`State::open_session`], parsing without the state held.
    pub fn open_session(&self, id: &str) -> Result<(SessionPage, Shared), String> {
        self.with(|s| s.opening(id))?.open()
    }

    /// [`State::latest`], reading without the state held.
    pub fn latest(&self, id: &str, count: usize) -> Result<SessionPage, String> {
        Ok(latest(id, &self.with(|s| s.session(id))?, count))
    }

    /// [`State::earlier`], reading without the state held.
    pub fn earlier(&self, id: &str, before: u64) -> Result<SessionPage, String> {
        Ok(earlier(id, &self.with(|s| s.session(id))?, before))
    }

    /// Every match of `query` in an open session, as far as it has been read (Phase 7b.4).
    pub fn search(&self, id: &str, query: &str) -> Result<Search, String> {
        let shared = self.with(|s| s.session(id))?;
        let open = hold(&shared);
        // A command output cut to its preview is searched whole, read from disk (item 214).
        let mut whole = |source: &crate::render::PayloadRef| match open.payload(*source) {
            Ok(Payload::Text { text }) => Some(text),
            _ => None,
        };
        Ok(open
            .model()
            .search_with(query, open.history_done(), &mut whole))
    }

    /// Where the line `uuid` of an open session shows (item 244): its history read whole first,
    /// one chunk per lock as [`read_history`] reads, since a link's line may be old. `None` when
    /// no line of the session has that id.
    pub fn locate_line(
        &self,
        id: &str,
        uuid: &str,
    ) -> Result<Option<crate::links::LinePlace>, String> {
        let shared = self.with(|s| s.session(id))?;
        read_history(&shared).map_err(|e| format!("cannot read session {id}: {e}"))?;
        Ok(hold(&shared).model().locate(uuid))
    }

    /// Where a session's chat stood at `at_ms` (7b.52): the last item written by then, its history
    /// read whole first; `None` when the session's items carry no times, or none is that old.
    pub fn locate_time(
        &self,
        id: &str,
        at_ms: u64,
    ) -> Result<Option<crate::links::LinePlace>, String> {
        let shared = self.with(|s| s.session(id))?;
        read_history(&shared).map_err(|e| format!("cannot read session {id}: {e}"))?;
        let items = hold(&shared).model().items();
        let by_then = |time: &str| {
            crate::skill_fork::epoch_ms(time)
                .is_some_and(|t| u64::try_from(t).is_ok_and(|t| t <= at_ms))
        };
        Ok(items
            .iter()
            .rev()
            .find(|i| !i.abandoned && i.time.as_deref().is_some_and(by_then))
            .map(|i| crate::links::LinePlace {
                item: i.id.clone(),
                pos: i.pos,
            }))
    }

    /// The ids of the messages of [`State::user_messages`] whose whole text holds `query`, for the
    /// message list's search box (7b.31).
    pub fn user_messages_matching(&self, id: &str, query: &str) -> Result<Vec<String>, String> {
        let shared = self.with(|s| s.session(id))?;
        let open = hold(&shared);
        Ok(open.model().user_messages_matching(query))
    }

    /// Claude's models from Claude Code's model catalog (7b.31): the picker's Claude group before
    /// a process is warm, or why there is none.
    pub fn claude_models(&self) -> Result<Vec<crate::engine::ModelChoice>, String> {
        let root = self.with(|s| s.root.dir().to_path_buf());
        let path = crate::claude_paths::model_catalog(&root)
            .ok_or("Claude Code has not written its model catalog on this machine yet.")?;
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("Claude Code's model catalog could not be read: {e}"))?;
        crate::model_catalog::claude_choices(&text)
    }

    /// The messages the user typed and sent in an open session, as far as it has been read
    /// (Phase 7b.7, item 45): what the composer's Up, List and Down step through.
    pub fn user_messages(&self, id: &str) -> Result<Vec<UserMessage>, String> {
        let shared = self.with(|s| s.session(id))?;
        let open = hold(&shared);
        Ok(open.model().user_messages())
    }

    /// The items of an open session from file offset `from` up to `before` (the first item the
    /// UI has), with a few more above for context: what a jump to a search's match far above
    /// the page shown loads.
    pub fn back_to(&self, id: &str, from: u64, before: u64) -> Result<SessionPage, String> {
        let shared = self.with(|s| s.session(id))?;
        let open = hold(&shared);
        let model = open.model();
        let mut items = model.before(from, BACK_TO_CONTEXT);
        items.extend(model.between(from, before));
        Ok(page(id, &open, items))
    }

    /// [`State::payload`], reading without the state held.
    pub fn payload(&self, id: &str, source: PayloadRef) -> Result<Payload, String> {
        payload(&self.with(|s| s.session(id))?, source)
    }

    /// [`State::patch`], reading without the state held.
    pub fn patch(&self, id: &str, source: PayloadRef) -> Result<Vec<String>, String> {
        patch(&self.with(|s| s.session(id))?, source)
    }

    /// [`State::facts`], reading without the state held.
    pub fn facts(&self, id: &str) -> Result<SessionFacts, String> {
        Ok(facts(&self.with(|s| s.session(id))?))
    }

    /// The transcript of the subagent tool call `job` started in session `session`, opened under
    /// its own id (`agent:<id>`) so its rows read, grow and fetch payloads as a session's do,
    /// read whole (a subagent's transcript is short). Reads without the state held.
    pub fn open_agent(&self, session: &str, job: &str) -> Result<SessionPage, String> {
        if let Some(page) = self.open_codex_agent(session, job)? {
            return Ok(page);
        }
        let (file, cache) = self.with(|s| {
            let file = overview::session_file(&s.index, session).map(Path::to_path_buf);
            (file, s.cache.clone())
        });
        let file = file.ok_or_else(|| format!("there is no session {session}"))?;
        let (agent, path) = side_job::find_agent(&file, job)
            .map_err(|e| format!("cannot look for the subagent's transcript: {e}"))?
            .ok_or(
                "Hive cannot find this subagent's transcript. The CLI may not have written it \
                 yet, or the subagent is an older one whose files do not name the call that \
                 started it.",
            )?;
        whole(cache.as_ref(), &format!("agent:{agent}"), &path)
    }

    /// A Codex session's subagent (7b.28): the child thread its call `job` started, read whole
    /// from the child's own rollout, which the index keeps apart. `None` for a Claude session.
    fn open_codex_agent(&self, session: &str, job: &str) -> Result<Option<SessionPage>, String> {
        let codex = self.with(|s| {
            overview::session_of(&s.index, session)
                .is_some_and(|x| x.engine == crate::index::Engine::Codex)
        });
        if !codex {
            return Ok(None);
        }
        let shared = self.open_session(session)?.1;
        let child = hold(&shared).model().codex_child(job).ok_or(
            "Hive cannot find the thread this subagent call started. Codex may not have \
             written it yet.",
        )?;
        let (file, cache) = self.with(|s| {
            let file = s
                .index
                .child_threads
                .iter()
                .find(|c| c.session.id == child && c.parent == session)
                .map(|c| c.session.file.clone());
            (file, s.cache.clone())
        });
        let file = file.ok_or("Hive has not found this subagent's rollout yet.")?;
        whole_as(
            cache.as_ref(),
            &format!("agent:{child}"),
            &file,
            crate::index::Engine::Codex,
        )
        .map(Some)
    }

    /// What the Skill call `job` of session `session` ran: a fork's transcript, read whole as a
    /// subagent's is, or its turn's items from position `from` on (every one when `None`), as
    /// far as the session has been read. Reads without the state held.
    pub fn open_skill(
        &self,
        session: &str,
        job: &str,
        from: Option<u64>,
    ) -> Result<SkillView, String> {
        let (file, cache, shared) = self.with(|s| {
            let file = overview::session_file(&s.index, session).map(Path::to_path_buf);
            (file, s.cache.clone(), s.session(session))
        });
        // A skill a subagent ran is in the subagent's transcript, open under its `agent:` id since
        // its sheet opened (item 221). Each of the 253 such calls in the user's transcripts
        // (2026-11-05) ran inline; where a subagent's fork would be written is not recorded.
        let file = match file {
            Some(file) => file,
            None if session.starts_with("agent:") => hold(&shared.clone()?).path().to_path_buf(),
            None => return Err(format!("there is no session {session}")),
        };
        let (skill, waiting) = {
            let shared = shared?;
            let held = hold(&shared);
            let model = held.model();
            (model.skill(job, from), model.skill_waiting(job))
        };
        let skill =
            skill.ok_or_else(|| format!("session {session} has no skill call {job} read"))?;
        let agent = match skill {
            // A fork still running, which its result has not named yet (item 240).
            Skill::Turn(turn) => match waiting
                .and_then(|w| skill_fork::running_fork(&file, &w.skill, &w.called, &w.claimed))
            {
                Some(agent) => agent,
                None => return Ok(SkillView::Turn(turn)),
            },
            Skill::Forked { agent } => agent,
        };
        let path = claude_paths::agent_transcript(&file, &agent)
            .ok_or_else(|| format!("{agent} is not a subagent id Hive can look for"))?;
        if !path.is_file() {
            return Err("The CLI wrote no transcript for this skill's fork.".into());
        }
        let page = whole(cache.as_ref(), &format!("agent:{agent}"), &path)?;
        Ok(SkillView::Forked { page })
    }

    /// The findings a forked skill reported in its own transcript (item 196), which the
    /// conversation never shows: it holds only the Skill call. A fork's ReportFindings call, the
    /// last when it made more than one; else a ```` ```json ```` list of findings in the newest
    /// of the fork's replies that holds one, as most forked reviews give them ([`crate::render::report_in_text`]).
    /// `None` for a skill run in the session (its report is a row of the conversation already)
    /// and for a fork that reported none. Reads the fork as its sheet does, without the state
    /// held.
    pub fn skill_findings(&self, session: &str, job: &str) -> Result<Option<ToolDetail>, String> {
        // A fork that wrote no transcript has nothing to show; its sheet says why when the user
        // opens it, and asking here would put that under its row unasked (7b.20 review finding 1).
        let (file, shared) = self.with(|s| {
            let file = overview::session_file(&s.index, session).map(Path::to_path_buf);
            (file, s.session(session))
        });
        let file = file.ok_or_else(|| format!("there is no session {session}"))?;
        if let Some(Skill::Forked { agent }) = hold(&shared?).model().skill(job, Some(u64::MAX))
            && !claude_paths::agent_transcript(&file, &agent).is_some_and(|p| p.is_file())
        {
            return Ok(None);
        }
        // From past every position, so a skill run in the session reads none of its turn.
        let page = match self.open_skill(session, job, Some(u64::MAX))? {
            SkillView::Turn(_) => return Ok(None),
            SkillView::Forked { page } => page,
        };
        let mut last = None;
        let mut said = Vec::new();
        for item in &page.items {
            let ItemBody::Reply(reply) = &item.body else {
                continue;
            };
            let text: Vec<&str> = reply
                .blocks
                .iter()
                .filter_map(|b| match b {
                    ReplyBlock::Text { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            if !text.is_empty() {
                said.push(text.join("\n\n"));
            }
            for block in &reply.blocks {
                if let ReplyBlock::Tool(call) = block
                    && let Some(detail @ ToolDetail::Findings { .. }) =
                        call.result.as_ref().and_then(|r| r.detail.as_ref())
                {
                    last = Some(detail.clone());
                }
            }
        }
        // The newest reply that holds a report: a closing word may follow it (7b.20 review finding
        // 5), and an empty list there is none, whatever an earlier reply listed (re-review 1).
        Ok(last.or_else(|| {
            said.iter()
                .rev()
                .find_map(|text| crate::render::report_in_text(text))
                .flatten()
        }))
    }

    /// Session `session`'s background task `task`'s output, from byte `from` (or its end).
    pub fn task_output(
        &self,
        session: &str,
        task: &str,
        from: Option<u64>,
    ) -> Result<TaskOutput, String> {
        let file = self.with(|s| overview::session_file(&s.index, session).map(Path::to_path_buf));
        let file = file.ok_or_else(|| format!("there is no session {session}"))?;
        side_job::read_output(&file, task, from)
            .map_err(|e| format!("cannot read the task's output: {e}"))
    }

    /// [`State::edits`], reading without the state held.
    pub fn edits(&self, id: &str, path: &str) -> Result<Vec<ToolCall>, String> {
        Ok(hold(&self.with(|s| s.session(id))?).model().edits(path))
    }

    /// An open session's tool calls, slim, as far as it has been read: its table and timeline.
    pub fn calls(&self, id: &str) -> Result<Vec<CallRecord>, String> {
        Ok(hold(&self.with(|s| s.session(id))?).model().calls())
    }

    /// One tool call of an open session, whole, for the inspector.
    pub fn call(&self, id: &str, call: &str) -> Result<ToolCall, String> {
        hold(&self.with(|s| s.session(id))?)
            .model()
            .call(call)
            .ok_or_else(|| format!("session {id} has no tool call {call} read"))
    }

    /// A shell's stdout and stderr apart, `source` being its result's preview source; `None` for
    /// a result that is not a shell's.
    pub fn shell_streams(&self, id: &str, source: PayloadRef) -> Result<Option<Streams>, String> {
        hold(&self.with(|s| s.session(id))?)
            .shell_streams(source)
            .map_err(|e| format!("cannot read the shell's output: {e}"))
    }

    /// [`State::focus`], reading the sessions without the state held.
    pub fn focus(&self, key: &str) -> Result<Focus, String> {
        Ok(self.with(|s| s.focus_plan(key))?.read())
    }

    /// A set of projects' Focus view (item 207); see [`State::focus_set_plan`].
    pub fn focus_set(&self, keys: &[String], group: Option<&str>) -> Result<Focus, String> {
        Ok(self.with(|s| s.focus_set_plan(keys, group))?.read())
    }

    /// Reads what the CLI appended to session `id`'s transcript since the last read: the chat's
    /// rows come from the file (decided at the Phase 5 open), and the session engine says when
    /// it has probably grown. A session not open yet is opened, after a rescan when the index has
    /// not seen its transcript (a new session's file appears with its first message); until the
    /// file exists this finds nothing, and only looks for the file: it runs every 100 ms until then
    /// (review R13). Reads without the state held.
    pub fn follow(&self, id: &str) -> Result<Grown, String> {
        if let Ok(shared) = self.with(|s| s.session(id)) {
            let changes = hold(&shared)
                .read_growth()
                .map_err(|e| format!("cannot read session {id}: {e}"))?;
            return Ok(Grown {
                changes,
                ..Grown::default()
            });
        }
        let (opening, overview) = self.with(|s| match s.opening(id) {
            Ok(opening) => (Some(opening), None),
            Err(_)
                if !s.root.holds_transcript(id)
                    && !s
                        .codex
                        .as_ref()
                        .is_some_and(|c| crate::codex_paths::holds_thread(c, id)) =>
            {
                (None, None)
            }
            Err(_) => {
                let overview = s.rescan();
                (s.opening(id).ok(), overview)
            }
        });
        let opened = match opening {
            Some(opening) => Some(opening.open()?.0),
            None => None,
        };
        Ok(Grown {
            changes: Vec::new(),
            opened,
            overview,
        })
    }

    /// A panic while the lock was held leaves the state as it was; keep using it.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Reads the rest of a session's history, one chunk per lock, so pages and payloads are served
/// between chunks. Returns at once when it is already read.
pub fn read_history(shared: &Shared) -> io::Result<()> {
    loop {
        let mut open = hold(shared);
        if open.history_done() {
            return Ok(());
        }
        open.read_history()?;
        // Hand the transcript to a reader waiting for it, if any, before the next chunk: a plain
        // release let this loop take it straight back, and a reader waited for the whole history
        // (F6: 1,482 ms on the 276 MB session).
        parking_lot::MutexGuard::unlock_fair(open);
    }
}

/// The transcript at `path`, kept under `id` so its rows read, grow and fetch payloads as a
/// session's do, and read whole (a subagent's transcript is short).
fn whole(cache: &MemoryCache, id: &str, path: &Path) -> Result<SessionPage, String> {
    whole_as(cache, id, path, crate::index::Engine::Claude)
}

/// [`whole`] for a session of `engine`'s.
fn whole_as(
    cache: &MemoryCache,
    id: &str,
    path: &Path,
    engine: crate::index::Engine,
) -> Result<SessionPage, String> {
    let (shared, _) = cache
        .get_or_open(id, &mut || OpenTranscript::open_as(path, engine))
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    let mut open = hold(&shared);
    let unread = |e: io::Error| format!("cannot read {}: {e}", path.display());
    // Opened before, it may have grown since: nothing followed it once its sheet closed
    // (review RV3). Read first: a file found written again is opened afresh from its tail,
    // and the history read after it makes it whole (re-review RR6).
    open.read_growth().map_err(unread)?;
    while !open.history_done() {
        open.read_history().map_err(unread)?;
    }
    let items = open.model().items();
    Ok(page(id, &open, items))
}

fn page(id: &str, open: &OpenTranscript, items: Vec<Item>) -> SessionPage {
    let model = open.model();
    let first = items.first().map(|first| first.pos);
    let earlier = first.is_some_and(|pos| !model.before(pos, 1).is_empty());
    let complete = open.history_done();
    SessionPage {
        session: id.to_owned(),
        more: earlier || !complete,
        complete,
        sent_before: first.map_or_else(Vec::new, |pos| model.sent_before(pos)),
        items,
    }
}

fn refs(keys: &[String]) -> Vec<&str> {
    keys.iter().map(String::as_str).collect()
}

/// Whether a session counts in spend: Codex sessions do not until how they are priced is decided
/// (7b.28; the plan's open question 1, before 7b.30).
fn spent(session: &crate::index::Session) -> bool {
    session.engine == crate::index::Engine::Claude
}

#[cfg(test)]
mod review_7b33 {
    use super::*;

    /// 7b.33 review finding 2: a scan that hit a problem may have missed a session still on
    /// disk, so it drops no record; a clean one drops those it did not list.
    #[test]
    fn review_f2_a_scan_with_a_problem_drops_no_record() {
        let mut settings = Settings::default();
        settings
            .agent_parents
            .insert("agent-gone".into(), "parent".into());
        settings
            .local_sessions
            .insert("local-gone".into(), "qwen".into());
        settings
            .auto_compactions
            .insert("compacted-gone".into(), Default::default());
        let mut index = Index::default();
        index.projects.push(crate::index::Project {
            folder: "E--rig".into(),
            path: None,
            sessions: Vec::new(),
        });
        index
            .problems
            .push("cannot list project E--rig: denied".into());
        assert_eq!(
            records_to_drop(&index, &settings),
            (Vec::new(), Vec::new(), Vec::new())
        );
        index.problems.clear();
        assert_eq!(
            records_to_drop(&index, &settings),
            (
                vec!["agent-gone".to_owned()],
                vec!["local-gone".to_owned()],
                vec!["compacted-gone".to_owned()]
            )
        );
        // And no project read at all drops nothing, as before.
        assert_eq!(
            records_to_drop(&Index::default(), &settings),
            (Vec::new(), Vec::new(), Vec::new())
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Item 206: each editor's word keeps the others'. The CLAUDE.md editor's state rebuilds the
    /// project's entry, and must carry the skills' and the agents' unsaved text across.
    #[test]
    fn the_claude_md_editors_word_keeps_the_agents_editors() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
        std::fs::create_dir_all(tmp.path().join("Hive")).unwrap();
        let state = State::open(
            crate::claude_paths::ClaudeRoot::at(tmp.path().join("claude")),
            &tmp.path().join("Hive"),
        );
        let draft = crate::agents::AgentDraft {
            file: crate::agents::AgentFile {
                scope: crate::skills::SkillScope::Global,
                name: "reviewer".into(),
            },
            text: "Unsaved.".into(),
        };
        state.set_agents_editor(
            "P".into(),
            Some(crate::agents::AgentsHeld {
                drafts: vec![draft.clone()],
            }),
        );
        state.set_claude_md_editor(
            "P".into(),
            Some(crate::claude_md::EditorState {
                project_draft: Some("x".into()),
                ..Default::default()
            }),
        );
        let editors = state.editors.lock();
        assert_eq!(editors["P"].agents.drafts, vec![draft]);
        assert_eq!(editors["P"].project_draft.as_deref(), Some("x"));
        drop(editors);
        state.set_agents_editor("P".into(), None);
        state.set_claude_md_editor("P".into(), None);
        assert!(
            state.editors.lock().get("P").is_none(),
            "nothing held, nothing kept"
        );
    }

    /// 7b.42, item 7: the close warning asks each editor. The agents editor's unsaved text was
    /// left out, so closing Hive lost it unasked.
    #[test]
    fn an_agents_editors_unsaved_text_is_unsaved_text() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
        std::fs::create_dir_all(tmp.path().join("Hive")).unwrap();
        let state = State::open(
            crate::claude_paths::ClaudeRoot::at(tmp.path().join("claude")),
            &tmp.path().join("Hive"),
        );
        assert!(!state.claude_md_unsaved(), "nothing open, nothing unsaved");
        let draft = crate::agents::AgentDraft {
            file: crate::agents::AgentFile {
                scope: crate::skills::SkillScope::Global,
                name: "reviewer".into(),
            },
            text: "Unsaved.".into(),
        };
        state.set_agents_editor(
            "P".into(),
            Some(crate::agents::AgentsHeld {
                drafts: vec![draft],
            }),
        );
        assert!(state.claude_md_unsaved());
        state.set_agents_editor("P".into(), None);
        assert!(!state.claude_md_unsaved());
    }

    /// 7b.53: a page that died cannot say its editors are gone, and closing Hive went on asking
    /// about text nobody could save.
    #[test]
    fn a_page_that_begins_again_leaves_no_unsaved_text_behind() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("claude/projects")).unwrap();
        std::fs::create_dir_all(tmp.path().join("Hive")).unwrap();
        let state = State::open(
            crate::claude_paths::ClaudeRoot::at(tmp.path().join("claude")),
            &tmp.path().join("Hive"),
        );
        state.set_claude_md_editor(
            "P".into(),
            Some(crate::claude_md::EditorState {
                project_draft: Some("x".into()),
                ..Default::default()
            }),
        );
        assert!(state.claude_md_unsaved());
        state.forget_editors();
        assert!(!state.claude_md_unsaved());
    }
}
