//! Hive's own settings (Phase 7b.3, decided 2026-10-24): what the UI asks Hive to remember across
//! restarts. One versioned JSON file beside the layout (`settings.json` in the directory the
//! shell passes, `%APPDATA%\Hive`).
//!
//! Loading never fails (`crate::versioned`: a missing file is the defaults, a file that cannot
//! be read is moved aside, a newer Hive's file is read and never overwritten). Writes replace
//! the file through a temporary one (`layout::write_whole`).

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::engine::{CodexUsage, PlanUsage};
use crate::layout::write_whole;
use crate::versioned::{self, Words};

/// The schema written today.
pub const SETTINGS_VERSION: u32 = 42;

/// What the CLAUDE.md pane's Optimize button asks a session, until the user says otherwise (item
/// 165). The editor's tools let it read what the user sees and propose changes on a card.
pub const DEFAULT_OPTIMIZE_PROMPT: &str = "Please optimize this CLAUDE.md. Keep what an agent cannot \
work out from the code: the map of the project, the rules that are hard to derive and the decisions \
with their reasons. Cut what the code, the tests or the docs already say, along with history and \
anything stale, and check a fact against the code before keeping it. Read the file with the \
claude_md tools and propose your changes one section at a time.";

/// The longest prompt the setting holds, in characters: the box's `maxLength` counts UTF-16 units,
/// never fewer, so what the box takes core takes.
pub const OPTIMIZE_PROMPT_MAX: usize = 8000;

/// What "Continue on another model" asks the session (item 262), until the user says otherwise
/// (item 266, the user's request of 2026-11-12): its whole reply is the handoff.
pub const DEFAULT_HANDOFF_PROMPT: &str = "Another model will continue this work in a new session \
that cannot see this conversation. Write the handoff it will start from: the goal, what has been \
done and decided, the files involved, what is unfinished, and the next steps, with anything it \
must not do. Reply with the handoff only, in Markdown, and change nothing.";

/// The longest handoff prompt the setting holds, as the Optimize prompt's.
pub const HANDOFF_PROMPT_MAX: usize = OPTIMIZE_PROMPT_MAX;
const FILE: &str = "settings.json";

/// Where the chat folds a run of tool calls to one line (7b.51): a session as last picked in it,
/// one never picked in as last picked in its project, and folded where neither was.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ToolFolds {
    #[serde(default)]
    pub projects: BTreeMap<String, bool>,
    #[serde(default)]
    pub sessions: BTreeMap<String, bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default)]
    pub version: u32,
    /// The tool calls timeline's pixels a second, as last picked.
    #[serde(default)]
    pub timeline_zoom: Option<u32>,
    /// The plan's usage limits as last reported, for the top bar until a process Hive runs
    /// reports them again.
    #[serde(default)]
    pub plan_usage: Option<PlanUsage>,
    /// Since version 23 (7b.30): Codex's limits on the ChatGPT plan as last reported, for the top
    /// bar while Codex is on this machine.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub codex_usage: Option<CodexUsage>,
    /// Since version 2: whether the chat's rail is open, showing each project's name.
    #[serde(default)]
    pub rail_open: bool,
    /// Since version 35 (7b.47, the user's request of 2026-12-13): whether the rail shows only the
    /// projects active within a number of days, and how many. All until the user switches it.
    #[serde(default)]
    pub rail_recent: RailRecent,
    /// Since version 36 (the user's request of 2026-12-15): the projects whose agents started with
    /// `everything` run without asking, by project key, and how ([`Unasked`]). Only the user sets
    /// it; no session tool does. A project not here asks, as before. Since version 37
    /// (2026-12-16): [`Unasked::Parent`], an older Hive's settings having no word for it.
    #[serde(default)]
    pub agents_unasked: BTreeMap<String, Unasked>,
    /// Since version 25 (7b.31, the user's request of 2026-11-12): whether a session or agent on a
    /// local server shows its model's reasoning as it streams, in place of the Thinking row.
    #[serde(default)]
    pub show_thinking: bool,
    /// Since version 40 (7b.51, the user's request of 2026-12-26): whether the chat folds a run of
    /// tool calls to one line, as last picked by the message box.
    #[serde(default)]
    pub tool_folds: ToolFolds,
    /// Since version 40 (7b.51): whether the list of your messages shows Hive's too.
    #[serde(default)]
    pub show_hive_messages: bool,
    /// Since version 31 (7b.45, t554, the user's request of 2026-12-04): past the compact mark, a
    /// banner over the session's composer too, beside the Context row's Compact and the tab's
    /// mark. Off until the user turns it on.
    #[serde(default)]
    pub compact_banner: bool,
    /// Since version 32 (7b.45, t552, the user's request of 2026-12-04): the notes, the
    /// commands, the git pane and the preview, each on until the user turns it off; off, its
    /// buttons and panes are hidden and new sessions are served none of its tools.
    #[serde(default)]
    pub features: Features,
    /// Since version 33 (7b.47, t635, the user's item of 2026-12-05, choices of 2026-12-12): a
    /// session's process, when it next starts, is asked for a suggested next prompt after each turn
    /// (`--prompt-suggestions`), one more model request a turn. Off until the user turns it on.
    #[serde(default)]
    pub prompt_suggestions: bool,
    /// Since version 34 (7b.47, t721, the user's item of 2026-12-10, choices of 2026-12-10 and
    /// 2026-12-12): Hive compacts a running session by itself once it has sat idle for a while past
    /// a token mark of its engine's. Off until the user turns it on.
    #[serde(default)]
    pub auto_compact: AutoCompact,
    /// Since version 34: each compaction Hive made by itself, by its session and then its row's id
    /// (`compaction:<uuid>` for Claude's, `codex:<item>` for Codex's), with the minutes the session
    /// sat idle first: the row's tag, kept across restarts, and let go with its session (7b.47
    /// close).
    #[serde(default)]
    pub auto_compactions: BTreeMap<String, BTreeMap<String, u32>>,
    /// Since version 3 (the settings page, Phase 7b.5): the conversation's typeface, a bundled
    /// face or one installed on the machine, by family name; `None` is Hive's own default.
    #[serde(default)]
    pub chat_font: Option<String>,
    /// Since version 3: the conversation's text size in pixels ([`CHAT_FONT_SIZES`]).
    #[serde(default)]
    pub chat_font_size: Option<u32>,
    /// Since version 3: the conversation's background, `#rrggbb` (decided 2026-10-27: the
    /// conversation only; the rail, panels and Hive view keep the app's ground).
    #[serde(default)]
    pub chat_ground: Option<String>,
    /// Since version 3: the folder Add project's picker opens in (decided 2026-10-27).
    #[serde(default)]
    pub project_folder: Option<String>,
    /// Version 3 to 5: the preview pane's one address in each project, by project key (Phase
    /// 7b.5). Read only, to give an older file's project its first tab (`preview_tabs`); since
    /// version 6 nothing writes it, and it is emptied when the file loads, so the next save
    /// writes none of it.
    #[serde(default)]
    pub previews: BTreeMap<String, String>,
    /// Since version 4 (Phase 7b.6, item 35): the combination that opens and closes the terminal
    /// dock, as [`key_problem`] reads it; `None` is [`TERMINAL_KEY`].
    #[serde(default)]
    pub terminal_key: Option<String>,
    /// Since version 4 (item 36): the composer's height in pixels as last dragged
    /// ([`COMPOSER_HEIGHTS`]); `None` is its own default.
    #[serde(default)]
    pub composer_height: Option<u32>,
    /// Since version 7 (Phase 7b.9, item 61): the preview pane's share of the chat's width in
    /// thousandths as last dragged ([`PREVIEW_WIDTHS`]), one for all projects; `None` is
    /// [`PREVIEW_WIDTH_DEFAULT`].
    #[serde(default)]
    pub preview_width: Option<u32>,
    /// Since version 42 (7b.52, the user's request of 2026-12-27): the width in pixels of the panel
    /// at the window's right, a session's own and the Messages pane that takes its place, as last
    /// dragged ([`RIGHT_PANEL_WIDTHS`]), one for all projects; `None` is [`RIGHT_PANEL_WIDTH_DEFAULT`].
    #[serde(default)]
    pub right_panel_width: Option<u32>,
    /// Since version 9 (item 154): the file browser's height in pixels as last dragged
    /// ([`FILE_PANE_HEIGHTS`]), one for all projects; `None` is [`FILE_PANE_HEIGHT_DEFAULT`].
    #[serde(default)]
    pub file_pane_height: Option<u32>,
    /// Since version 4 (item 38): where a plain click on a link in the chat opens it.
    #[serde(default)]
    pub link_click: LinkClick,
    /// Since version 4 (7b.6 review finding 2, decided 2026-10-28): the sessions whose preview
    /// tools may open any host but a closed site, by session id: a site card's Always allow, kept
    /// until the right panel's Stop takes it back.
    #[serde(default)]
    pub open_sites: BTreeSet<String>,
    /// Since version 5 (Phase 7b.7, items 39 and 40, decided 2026-10-28: per project): what of
    /// the chat's right panel each project keeps folded, by project key: `panel`, the whole pane,
    /// or one of its sections ([`PANEL_PARTS`]); or `commands:` and a section of the Commands
    /// dialog's name (item 145, [`folds`]). A project with nothing folded is not listed.
    #[serde(default)]
    pub folded: BTreeMap<String, BTreeSet<String>>,
    /// Since version 6 (Phase 7b.8, item 46, decided 2026-10-29): each project's pinned session
    /// tabs, by project key, session ids in the order the user pinned or dragged them. A project
    /// with none is not listed.
    #[serde(default)]
    pub pinned_sessions: BTreeMap<String, Vec<String>>,
    /// Since version 6 (item 47): each project's hidden session tabs, by project key. A project
    /// with none is not listed.
    #[serde(default)]
    pub hidden_sessions: BTreeMap<String, BTreeSet<String>>,
    /// Since version 6 (item 52, decided 2026-10-29): each project's preview tabs, by project
    /// key. A file older than version 6 has each project's `previews` address as its one tab.
    #[serde(default)]
    pub preview_tabs: BTreeMap<String, PreviewTabs>,
    /// Since version 6 (item 52): how many preview tabs a project may hold
    /// ([`PREVIEW_TAB_CAPS`]); `None` is [`PREVIEW_TAB_CAP`].
    #[serde(default)]
    pub preview_tab_cap: Option<u32>,
    /// Since version 8 (Phase 7b.10, item 62, decided 2026-10-30): whether a session's process,
    /// when it next starts, may publish to claude.ai through the CLI's `Artifact` tools. Off until
    /// the user turns it on, for all projects.
    #[serde(default)]
    pub artifacts: bool,
    /// Since version 9 (item 159): a daily goal on the 7-day limit; `None` is none.
    #[serde(default)]
    pub usage_goal: Option<UsageGoal>,
    /// Since version 39 (7b.51, the user's request of 2026-12-23): the share of each engine's
    /// limits at which working sessions wind down. Only the user sets it; no session tool does.
    #[serde(default)]
    pub usage_limits: crate::wind_down::UsageLimits,
    /// Since version 10 (item 165): what the Optimize button asks; `None` is
    /// [`DEFAULT_OPTIMIZE_PROMPT`].
    #[serde(default)]
    pub optimize_prompt: Option<String>,
    /// Since version 22 (item 266): what "Continue on another model" asks; `None` is
    /// [`DEFAULT_HANDOFF_PROMPT`].
    #[serde(default)]
    #[ts(optional = nullable)]
    pub handoff_prompt: Option<String>,
    /// Since version 12 (item 180): the model a new session starts on (`--model`); `None` is the
    /// CLI's own choice. Hive passes no model unless one is picked: a resumed or forked session
    /// keeps its model because the CLI keeps it by itself (measured 2026-11-03).
    #[serde(default)]
    pub default_model: Option<String>,
    /// Since version 12 (item 180): the effort level a new session starts with (`--effort`).
    #[serde(default)]
    pub default_effort: Option<String>,
    /// Since version 13 (item 178, the user's check): the projects, by key, whose tab bar also
    /// shows their sub-projects' session tabs.
    #[serde(default)]
    pub sub_tabs: BTreeSet<String>,
    /// Since version 14 (item 189): how wide the conversation runs, in thousandths of the way from
    /// its column (0) to the pane's full width (1000), one for every session ([`CHAT_WIDTHS`]);
    /// `None` is the column.
    #[serde(default)]
    pub chat_width: Option<u32>,
    /// Since version 15 (item 192): the tokens in a session's context past which Hive suggests
    /// Compact on it ([`COMPACT_ATS`]); `None` is off, the default. A suggestion only: Hive
    /// compacts a session itself only through [`AutoCompact`], at its own marks (7b.47).
    #[serde(default)]
    pub compact_at: Option<u32>,
    /// Since version 16 (item 210): the permission mode a new session starts in
    /// (`--permission-mode`), one of [`PERMISSION_MODES`]; `None` is the CLI's own. A resumed
    /// session starts in the mode its transcript last recorded.
    #[serde(default)]
    pub default_mode: Option<String>,
    /// Since version 17 (item 211): the spend limits for a day, a week and a month, each optional,
    /// for a login with no plan bars (an API key, an enterprise account).
    #[serde(default)]
    pub spend_limits: SpendLimits,
    /// Since version 18 (item 238): for how many minutes an ended subagent keeps its tab in the
    /// active agents pane ([`AGENTS_RECENTS`]); `None` is [`AGENTS_RECENT_DEFAULT`].
    #[serde(default)]
    pub agents_recent: Option<u32>,
    /// Since version 19 (item 243): the shell a new terminal tab runs (`pwsh`, `bash`, ...);
    /// `None`, or one not found on this machine, is the platform's default.
    #[serde(default)]
    pub default_shell: Option<String>,
    /// Since version 19 (item 244): `hive://` links open in Hive, the scheme registered for the
    /// user (`HKCU\Software\Classes\hive`, written by the shell on the switch). Off by default.
    #[serde(default)]
    pub hive_links: bool,
    /// Since version 20 (item 258): the user's own model servers, which a session can run on
    /// through Claude Code. Their keys are in the Windows Credential Manager, never here.
    #[serde(default)]
    pub local_servers: Vec<crate::local::LocalServer>,
    /// Since version 38 (7b.50, the user's request of 2026-12-22): the local server whose model
    /// explains a command on the user's click, by its id. None until the user picks one.
    #[serde(default)]
    pub explain_server: Option<String>,
    /// Since version 20 (item 260): the server each local session Hive started runs on, by
    /// session id, so it resumes there.
    #[serde(default)]
    pub local_sessions: std::collections::BTreeMap<String, String>,
    /// Since version 21 (item 264): the sessions whose agent starts go without a card, by
    /// session id: an agent card's Always allow, as `open_sites` is a site card's.
    #[serde(default)]
    pub agent_sessions: BTreeSet<String>,
    /// Since version 27 (7b.32, the user's report of 2026-11-14): each session an agent tool
    /// started, by its id, with the session that started it. The session tabs leave an agent out
    /// (the user's choice): it is watched from its parent's Active agents pane.
    #[serde(default)]
    pub agent_parents: std::collections::BTreeMap<String, String>,
    /// Since version 28 (7b.33, the user's request of 2026-11-16): the project task lists, the
    /// Tasks button and pane and a session's task tools. On until the user turns it off (7b.45,
    /// the user's choice of 2026-12-04; off by default before).
    #[serde(default)]
    #[ts(type = "boolean")]
    pub task_lists: On,
    /// Since version 29 (7b.34, the user's request): the projects whose sub-projects the rail
    /// does not list, by key, kept across restarts. The Hive view's tiles are not changed.
    #[serde(default)]
    pub hidden_subprojects: BTreeSet<String>,
    /// Since version 29 (7b.34): the Tasks pane shows finished phases (done or dropped); off,
    /// the user's choice of default, they are hidden until shown.
    #[serde(default)]
    pub tasks_finished_shown: bool,
    /// Since version 30 (7b.40): the folder new chats start in, one that already exists; `None`
    /// for [`crate::chat::DEFAULT_FOLDER`] in Hive's own folder.
    #[serde(default)]
    pub chat_folder: Option<String>,
    /// Since version 30 (7b.40): the folders chats started in before, newest first, so their
    /// sessions stay under Chat.
    #[serde(default)]
    pub chat_folders_before: Vec<String>,
}

/// Spend limits (item 211), each in millionths of a dollar, `None` for none. Past one the bar says
/// so and each new turn asks first; a running turn is never stopped. Days, weeks (from Monday) and
/// months (from the 1st) are local time, which the UI keeps.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SpendLimits {
    #[ts(type = "number | null")]
    pub day: Option<u64>,
    #[ts(type = "number | null")]
    pub week: Option<u64>,
    #[ts(type = "number | null")]
    pub month: Option<u64>,
}

/// The largest spend limit Hive takes: a million dollars, in millionths of one.
pub const SPEND_LIMIT_MAX: u64 = 1_000_000 * 1_000_000;

/// The permission modes the composer offers and a new session may start in (item 210).
pub const PERMISSION_MODES: [&str; 4] = ["default", "acceptEdits", "plan", "auto"];

/// A daily goal on the 7-day limit (item 159). It only shows and warns: nothing is stopped by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UsageGoal {
    /// The share of the limit for each day, in percent ([`GOAL_PER_DAY`]).
    pub per_day: u32,
    /// Whether to tell the user when usage comes close to today's goal.
    pub notify: bool,
    /// How close counts, in percentage points ([`GOAL_WITHIN`]).
    pub within: u32,
}

/// A project's preview tabs (Phase 7b.8, item 52): each tab's address, left to right, and which
/// one shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PreviewTabs {
    /// Each tab's address, an http or https address, left to right.
    #[serde(default)]
    pub pages: Vec<String>,
    /// The index in `pages` of the tab that shows.
    #[serde(default)]
    pub shown: u32,
}

/// The preview tab caps the settings page offers (decided 2026-10-29: 1 to 20).
pub const PREVIEW_TAB_CAPS: std::ops::RangeInclusive<u32> = 1..=20;

/// The preview tab cap when none is chosen.
pub const PREVIEW_TAB_CAP: u32 = 8;

/// What of the chat's right panel folds (Phase 7b.7): the whole pane, then each of its sections
/// (This session, Side jobs, Tool calls, Changed files).
pub const PANEL_PARTS: &[&str] = &["panel", "session", "jobs", "calls", "files", "browser"];

/// What starts a Commands dialog's section in [`Settings::folded`] (item 145).
pub const COMMANDS_FOLD: &str = "commands:";

/// The longest section name [`folds`] takes: past what the form allows, since a name typed by hand
/// in `notes.json` shows a header too, and short of filling the settings file.
const FOLD_NAME_MAX_CHARS: usize = 500;

/// Whether a project's `folded` may hold `part`: a part of the panel, or any section's name.
pub fn folds(part: &str) -> bool {
    PANEL_PARTS.contains(&part)
        || part.strip_prefix(COMMANDS_FOLD).is_some_and(|section| {
            !section.is_empty() && section.chars().count() <= FOLD_NAME_MAX_CHARS
        })
}

/// Where a plain click on a link in the chat opens it (Phase 7b.6, item 38; decided 2026-10-28:
/// the browser unless the settings page says otherwise). The link's menu offers both either way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum LinkClick {
    /// The project's preview pane, where the chat has one; elsewhere the browser.
    Preview,
    /// The user's browser.
    #[default]
    Browser,
}

// By hand rather than `#[serde(other)]`, which ts-rs cannot read: a value a newer Hive wrote
// reads as the browser instead of setting the whole file aside.
impl<'de> Deserialize<'de> for LinkClick {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(d)?.as_str() {
            "preview" => Self::Preview,
            _ => Self::Browser,
        })
    }
}

/// The conversation's text sizes the settings page offers, in pixels.
pub const CHAT_FONT_SIZES: std::ops::RangeInclusive<u32> = 11..=24;

/// How wide the conversation can run, in thousandths of the way from its column to the pane's
/// full width (item 189).
pub const CHAT_WIDTHS: std::ops::RangeInclusive<u32> = 0..=1000;

/// The context sizes past which Hive may suggest compacting, in tokens (item 192).
pub const COMPACT_ATS: std::ops::RangeInclusive<u32> = 50_000..=2_000_000;
/// What the suggestion starts at when the user turns it on: past 400k to 500k tokens is when
/// people report compacting does better than waiting for a full context (the user, 2026-11-04).
pub const COMPACT_AT_DEFAULT: u32 = 400_000;

/// The day counts the rail's recent filter offers (7b.47, the user's choice of 2026-12-13).
pub const RAIL_RECENT_DAYS: [u32; 5] = [1, 3, 7, 14, 30];

/// The rail's recent filter (7b.47): on, the rail shows only the projects active within `days`,
/// besides the pinned, the running or waiting and the current one, which always show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
pub struct RailRecent {
    pub on: bool,
    /// One of [`RAIL_RECENT_DAYS`]; 7 until the user picks another.
    pub days: u32,
}

impl Default for RailRecent {
    fn default() -> Self {
        Self { on: false, days: 7 }
    }
}

/// How a project's agents started with `everything` run without asking (the user's request of
/// 2026-12-15), or who answers them. A Codex agent runs [`Preset::Sandboxed`](hive_protocol::codex::Preset)
/// or with Full access; an Antigravity agent runs in Auto, as it already did, Hive allowing what
/// agy still asks under Full (2026-12-16). Under Parent, every agent asks on its cards, which the
/// session that started it may answer, one started with `edits` included (2026-12-24), a
/// read-only one not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Unasked {
    /// In its sandbox, which writes only in its folder; what reaches past it fails (probe c23).
    Sandboxed,
    /// With no sandbox.
    Full,
    /// As one that asks, each request on its card, which the session that started it may answer
    /// as the user may (`message_agent`'s answer; the user's request of 2026-12-16).
    Parent,
}

/// The minutes a session may sit idle before Hive compacts it by itself (7b.47, t721): under the
/// warm pool's 30, which would stop the process first.
pub const AUTO_COMPACT_IDLES: std::ops::RangeInclusive<u32> = 1..=29;

/// Auto compact while idle (7b.47, t721): a running Claude or Codex session that has sat idle for
/// `idle_minutes`, its context past its engine's mark, is compacted by Hive, once until the user
/// sends it another message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
pub struct AutoCompact {
    pub on: bool,
    /// [`AUTO_COMPACT_IDLES`]; 10 until the user sets it.
    pub idle_minutes: u32,
    /// A Claude session's mark, in tokens ([`COMPACT_ATS`]): under the CLI's own compaction, near
    /// 400k on 2.1.346.
    pub claude_at: u32,
    /// A Codex session's mark ([`COMPACT_ATS`]): about 70% of the 258k window 0.177.3 reports.
    pub codex_at: u32,
}

impl Default for AutoCompact {
    fn default() -> Self {
        Self {
            on: false,
            idle_minutes: 10,
            claude_at: 200_000,
            codex_at: 180_000,
        }
    }
}

impl AutoCompact {
    /// Why `self` may not be kept, if it may not.
    pub fn refused(&self) -> Option<String> {
        if !AUTO_COMPACT_IDLES.contains(&self.idle_minutes) {
            return Some(format!(
                "Auto compact waits {} to {} minutes, under the 30 after which an idle session's process stops.",
                AUTO_COMPACT_IDLES.start(),
                AUTO_COMPACT_IDLES.end()
            ));
        }
        [self.claude_at, self.codex_at]
            .iter()
            .any(|at| !COMPACT_ATS.contains(at))
            .then(|| {
                format!(
                    "Auto compact's marks are {} to {} tokens.",
                    COMPACT_ATS.start(),
                    COMPACT_ATS.end()
                )
            })
    }
}

/// How many minutes an ended subagent may keep its tab in the active agents pane (decided
/// 2026-11-06: 10 to 30, 15 until the user sets it).
pub const AGENTS_RECENTS: std::ops::RangeInclusive<u32> = 10..=30;
pub const AGENTS_RECENT_DEFAULT: u32 = 15;

/// The composer heights the chat keeps, in pixels: its smallest drawn height up to a tall screen.
pub const COMPOSER_HEIGHTS: std::ops::RangeInclusive<u32> = 52..=2000;

/// The preview pane's shares of the chat's width Hive keeps, in thousandths.
pub const PREVIEW_WIDTHS: std::ops::RangeInclusive<u32> = 100..=900;
/// The preview pane's share until the user drags it.
pub const PREVIEW_WIDTH_DEFAULT: u32 = 450;
/// The right panel's widths Hive keeps, in pixels.
pub const RIGHT_PANEL_WIDTHS: std::ops::RangeInclusive<u32> = 260..=900;
/// The right panel's width until the user drags it.
pub const RIGHT_PANEL_WIDTH_DEFAULT: u32 = 320;
/// A daily goal's share, and how close to it a notice comes, in percent and points.
pub const GOAL_PER_DAY: std::ops::RangeInclusive<u32> = 1..=100;
pub const GOAL_WITHIN: std::ops::RangeInclusive<u32> = 1..=50;

/// The file browser's height in pixels.
pub const FILE_PANE_HEIGHTS: std::ops::RangeInclusive<u32> = 80..=1200;
pub const FILE_PANE_HEIGHT_DEFAULT: u32 = 240;

/// The terminal dock's combination when none is chosen: Ctrl+`.
pub const TERMINAL_KEY: &str = "Ctrl+Backquote";

/// Punctuation keys a combination may use, by `KeyboardEvent.code`.
const PUNCTUATION: &[&str] = &[
    "Backquote",
    "Minus",
    "Equal",
    "BracketLeft",
    "BracketRight",
    "Backslash",
    "Semicolon",
    "Quote",
    "Comma",
    "Period",
    "Slash",
];

/// Why `combo` cannot open the terminal dock (Phase 7b.6, item 35, decided 2026-10-28: any
/// combination the user presses, less the keys already taken). `None` when it can.
///
/// A combination is written `Ctrl+Alt+Shift+<code>`: the modifiers held, each once and in that
/// order, then the key as the browser's `KeyboardEvent.code` names it (`Ctrl+Backquote`,
/// `Alt+KeyT`, `F9`). The key is a letter, a digit, a punctuation key or F1 to F12, and needs
/// Ctrl or Alt unless it is a function key. Refused: what Hive's own window keys take (Ctrl+K,
/// Ctrl+F), WebView2's (its zoom, F3, F5, F7, F12), Windows' Alt+F4, and what the terminal's
/// shell reads (Ctrl with a letter alone, a control character; Ctrl+[ and Ctrl+\, Esc and the
/// quit signal; Ctrl+Shift+V, the terminal's paste). Another program's system-wide hotkey cannot
/// be seen from here.
pub fn key_problem(combo: &str) -> Option<String> {
    let parts: Vec<&str> = combo.split('+').collect();
    let (&code, modifiers) = parts.split_last()?;
    let (mut ctrl, mut alt, mut shift, mut last) = (false, false, false, 0);
    for &m in modifiers {
        let rank = match m {
            "Ctrl" => 1,
            "Alt" => 2,
            "Shift" => 3,
            _ => return Some(format!("{m:?} is not a modifier (Ctrl, Alt or Shift)")),
        };
        if rank <= last {
            return Some("write each modifier once, in the order Ctrl, Alt, Shift".to_owned());
        }
        last = rank;
        (ctrl, alt, shift) = (ctrl || rank == 1, alt || rank == 2, shift || rank == 3);
    }
    let letter =
        code.len() == 4 && code.starts_with("Key") && code.as_bytes()[3].is_ascii_uppercase();
    let digit = code.len() == 6 && code.starts_with("Digit") && code.as_bytes()[5].is_ascii_digit();
    let function = code
        .strip_prefix('F')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=12).contains(&n))
        && !code[1..].starts_with('0');
    if !(letter || digit || function || PUNCTUATION.contains(&code)) {
        return Some(format!(
            "{code:?} is not a key the terminal's shortcut can use: a letter, a digit, a \
             punctuation key or F1 to F12"
        ));
    }
    let why = if !function && !ctrl && !alt {
        "a key that types text needs Ctrl or Alt"
    } else if ctrl && code == "KeyK" {
        "Ctrl+K opens Hive's search"
    } else if ctrl && !alt && code == "KeyF" {
        "Ctrl+F searches the session"
    } else if ctrl && !alt && ["Digit0", "Equal", "Minus"].contains(&code) {
        "Ctrl with 0, = or - zooms the window"
    } else if (!ctrl && !alt && ["F3", "F5", "F7", "F12"].contains(&code)) || code == "F5" {
        "WebView2 uses that key (find, reload, caret browsing or developer tools)"
    } else if alt && !ctrl && code == "F4" {
        "Alt+F4 closes the window"
    } else if ctrl && !alt && !shift && letter {
        "Ctrl with a letter alone is a control character the terminal's shell reads"
    } else if ctrl && !alt && !shift && ["BracketLeft", "Backslash"].contains(&code) {
        "Ctrl+[ and Ctrl+\\ are Esc and the quit signal in the terminal"
    } else if ctrl && !alt && shift && code == "KeyV" {
        "Ctrl+Shift+V pastes in the terminal"
    } else {
        return None;
    };
    Some(why.to_owned())
}

/// Why a font family name cannot be kept: empty, too long, or holding a quote, a backslash or a
/// control character (the name goes into a CSS `font-family` in quotes). `None` when it can.
pub fn font_problem(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("a font needs a name")
    } else if name.chars().count() > 200 {
        Some("that font name is too long")
    } else if name
        .chars()
        .any(|c| c == '"' || c == '\\' || c.is_control())
    {
        Some("a font name cannot hold quotes, backslashes or control characters")
    } else {
        None
    }
}

/// Whether `colour` is `#` and six hexadecimal digits.
pub fn is_colour(colour: &str) -> bool {
    colour.len() == 7
        && colour.starts_with('#')
        && colour[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// The features the user may turn off (7b.45, t552), each on by default: a file from before them,
/// or one missing a field, reads with it on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct Features {
    /// The project's notes and its wiki and repository links, and the session tools on them.
    pub notes: bool,
    /// The project's commands (kept in the notes' file, a switch of their own), and their tools.
    pub commands: bool,
    /// The git pane and menu; they have no session tools.
    pub git: bool,
    /// The preview pane, and the preview tool server.
    pub preview: bool,
    /// The messages sessions leave the user (7b.52), and the tool that leaves them.
    pub inbox: bool,
}

impl Default for Features {
    fn default() -> Self {
        Self {
            notes: true,
            commands: true,
            git: true,
            preview: true,
            inbox: true,
        }
    }
}

/// A switch that is on until the user turns it off (7b.45): its default, for a new install and a
/// file from before it, is on; it is kept as a plain `true` or `false`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct On(pub bool);

impl Default for On {
    fn default() -> Self {
        Self(true)
    }
}

impl On {
    pub fn is_on(self) -> bool {
        self.0
    }
}

pub struct SettingsStore {
    dir: PathBuf,
    settings: Settings,
    /// Why saving is refused: the file is a newer Hive's, or could not be read or moved aside.
    read_only: Option<String>,
}

/// A file older than version 6 kept one preview address a project: it becomes that project's
/// one tab, showing (item 52). A project already holding tabs keeps them.
fn upgrade_previews(settings: &mut Settings) {
    for (project, address) in &settings.previews {
        settings
            .preview_tabs
            .entry(project.clone())
            .or_insert_with(|| PreviewTabs {
                pages: vec![address.clone()],
                shown: 0,
            });
    }
}

impl SettingsStore {
    /// Loads `dir/settings.json`, and anything the user should be told about how it was found.
    pub fn load(dir: &Path) -> (Self, Option<String>) {
        let words = Words {
            what: "settings",
            fresh: "from its default settings",
        };
        let loaded = versioned::load::<Settings>(&dir.join(FILE), SETTINGS_VERSION, &words);
        let mut settings = loaded.value;
        if settings.version < 6 {
            upgrade_previews(&mut settings);
        }
        // A tab by now, or a project's that has gone; the next save writes none of it (item 118).
        settings.previews.clear();
        let store = SettingsStore {
            dir: dir.to_owned(),
            settings,
            read_only: loaded.read_only,
        };
        (store, loaded.notice)
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Changes the settings and writes them; the change holds for this run even when the write
    /// is refused or fails, which the error says.
    pub fn change(&mut self, edit: impl FnOnce(&mut Settings)) -> io::Result<()> {
        edit(&mut self.settings);
        self.settings.version = SETTINGS_VERSION;
        if let Some(why) = &self.read_only {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, why.clone()));
        }
        write_whole(&self.dir, FILE, &self.settings)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// 7b.45 (t552): every feature is on in a new install, in a file from before them and for a
    /// field a file lacks; one turned off stays off.
    #[test]
    fn the_features_are_on_unless_turned_off() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = SettingsStore::load(dir.path());
        assert_eq!(store.settings().features, Features::default());
        assert!(Features::default().notes && Features::default().preview);
        fs::write(dir.path().join(FILE), r#"{"version": 31}"#).unwrap();
        let (old, _) = SettingsStore::load(dir.path());
        assert_eq!(old.settings().features, Features::default());
        fs::write(
            dir.path().join(FILE),
            r#"{"version": 32, "features": {"git": false}}"#,
        )
        .unwrap();
        let (some, _) = SettingsStore::load(dir.path());
        let f = some.settings().features;
        assert!(!f.git && f.notes && f.commands && f.preview);
    }

    /// 7b.50: no server explains commands until the user picks one.
    #[test]
    fn no_server_explains_until_one_is_picked_and_the_pick_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = SettingsStore::load(dir.path());
        assert_eq!(store.settings().explain_server, None);
        store
            .change(|s| s.explain_server = Some("qwen".into()))
            .unwrap();
        let (again, notice) = SettingsStore::load(dir.path());
        assert_eq!(notice, None);
        assert_eq!(again.settings().explain_server.as_deref(), Some("qwen"));
    }

    /// 7b.47 (t635): prompt suggestions are off until the user turns them on, and kept; a version
    /// 32 file reads with them off.
    #[test]
    fn prompt_suggestions_are_off_until_turned_on_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = SettingsStore::load(dir.path());
        assert!(!store.settings().prompt_suggestions);
        store.change(|s| s.prompt_suggestions = true).unwrap();
        let (again, _) = SettingsStore::load(dir.path());
        assert!(again.settings().prompt_suggestions);
        let old = tempfile::tempdir().unwrap();
        fs::write(old.path().join(FILE), r#"{"version": 32}"#).unwrap();
        let (before, notice) = SettingsStore::load(old.path());
        assert_eq!(notice, None);
        assert!(!before.settings().prompt_suggestions);
    }

    /// 7b.47 (t721): auto compact is off at 10 minutes, 200k for Claude and 180k for Codex until
    /// the user sets it, and kept with its tags; a version 33 file reads as the defaults.
    #[test]
    fn auto_compact_is_off_until_turned_on_and_kept_with_its_tags() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = SettingsStore::load(dir.path());
        let first = store.settings().auto_compact;
        assert_eq!(
            (
                first.on,
                first.idle_minutes,
                first.claude_at,
                first.codex_at
            ),
            (false, 10, 200_000, 180_000)
        );
        let set = AutoCompact {
            on: true,
            idle_minutes: 15,
            claude_at: 300_000,
            codex_at: 150_000,
        };
        store
            .change(|s| {
                s.auto_compact = set;
                s.auto_compactions
                    .insert("s1".into(), BTreeMap::from([("compaction:u1".into(), 15)]));
            })
            .unwrap();
        let (again, _) = SettingsStore::load(dir.path());
        assert_eq!(again.settings().auto_compact, set);
        assert_eq!(
            again.settings().auto_compactions["s1"].get("compaction:u1"),
            Some(&15)
        );
        let old = tempfile::tempdir().unwrap();
        fs::write(old.path().join(FILE), r#"{"version": 33}"#).unwrap();
        let (before, notice) = SettingsStore::load(old.path());
        assert_eq!(notice, None);
        assert_eq!(before.settings().auto_compact, AutoCompact::default());
    }

    /// 7b.47 (the user's request of 2026-12-13): the rail's recent filter is off at 7 days until
    /// the user switches it, and kept; a version 34 file reads as the default.
    #[test]
    fn the_rails_recent_filter_is_all_at_seven_days_until_switched_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = SettingsStore::load(dir.path());
        assert_eq!(
            store.settings().rail_recent,
            RailRecent { on: false, days: 7 }
        );
        let set = RailRecent { on: true, days: 14 };
        store.change(|s| s.rail_recent = set).unwrap();
        let (again, _) = SettingsStore::load(dir.path());
        assert_eq!(again.settings().rail_recent, set);
        let old = tempfile::tempdir().unwrap();
        fs::write(old.path().join(FILE), r#"{"version": 34}"#).unwrap();
        let (before, notice) = SettingsStore::load(old.path());
        assert_eq!(notice, None);
        assert_eq!(before.settings().rail_recent, RailRecent::default());
    }

    /// 7b.47 (t721): the idle minutes stay under the warm pool's 30, and each mark in the range
    /// the compact suggestion takes.
    #[test]
    fn auto_compact_refuses_an_idle_past_the_pool_and_a_mark_out_of_range() {
        let ok = AutoCompact::default();
        assert_eq!(ok.refused(), None);
        assert_eq!(
            AutoCompact {
                idle_minutes: 29,
                ..ok
            }
            .refused(),
            None
        );
        assert_eq!(
            AutoCompact {
                idle_minutes: 1,
                ..ok
            }
            .refused(),
            None
        );
        assert!(
            AutoCompact {
                idle_minutes: 30,
                ..ok
            }
            .refused()
            .is_some()
        );
        assert!(
            AutoCompact {
                idle_minutes: 0,
                ..ok
            }
            .refused()
            .is_some()
        );
        assert!(
            AutoCompact {
                claude_at: 49_999,
                ..ok
            }
            .refused()
            .is_some()
        );
        assert!(
            AutoCompact {
                codex_at: 2_000_001,
                ..ok
            }
            .refused()
            .is_some()
        );
        assert_eq!(
            AutoCompact {
                codex_at: 50_000,
                ..ok
            }
            .refused(),
            None
        );
    }

    /// 7b.45 (t554, the user's request of 2026-12-04): the compact banner is off until the user
    /// turns it on, and kept; a version 30 file reads with it off.
    #[test]
    fn the_compact_banner_is_off_until_turned_on_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = SettingsStore::load(dir.path());
        assert!(!store.settings().compact_banner);
        store.change(|s| s.compact_banner = true).unwrap();
        let (again, _) = SettingsStore::load(dir.path());
        assert!(again.settings().compact_banner);
        assert_eq!(again.settings().version, SETTINGS_VERSION);
        fs::write(dir.path().join(FILE), r#"{"version": 30}"#).unwrap();
        let (old, notice) = SettingsStore::load(dir.path());
        assert!(!old.settings().compact_banner);
        assert_eq!(notice, None);
    }

    /// 7b.45 (the user, 2026-12-04): the task lists are on until the user turns them off: in a
    /// new install, and in a file from before they existed; a saved value stays, either way.
    #[test]
    fn the_task_lists_are_on_unless_turned_off() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = SettingsStore::load(dir.path());
        assert!(store.settings().task_lists.is_on(), "a new install");
        fs::write(dir.path().join(FILE), r#"{"version": 27}"#).unwrap();
        let (store, _) = SettingsStore::load(dir.path());
        assert!(
            store.settings().task_lists.is_on(),
            "a file from before them"
        );
        fs::write(
            dir.path().join(FILE),
            r#"{"version": 30, "taskLists": false}"#,
        )
        .unwrap();
        let (mut store, _) = SettingsStore::load(dir.path());
        assert!(!store.settings().task_lists.is_on(), "turned off stays off");
        store.change(|s| s.timeline_zoom = Some(5)).unwrap();
        let text = fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(
            text.contains("\"taskLists\": false"),
            "saved as a plain bool: {text}"
        );
    }

    #[test]
    fn a_missing_file_is_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let (store, notice) = SettingsStore::load(dir.path());
        assert_eq!(store.settings(), &Settings::default());
        assert_eq!(notice, None);
    }

    #[test]
    fn a_change_is_written_and_read_back_by_the_next_run() {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, _) = SettingsStore::load(dir.path());
        store.change(|s| s.timeline_zoom = Some(50)).unwrap();
        let (again, notice) = SettingsStore::load(dir.path());
        assert_eq!(again.settings().timeline_zoom, Some(50));
        assert_eq!(again.settings().version, SETTINGS_VERSION);
        assert_eq!(notice, None);
        assert!(!dir.path().join("settings.json.tmp").exists());
    }

    #[test]
    fn a_file_that_cannot_be_read_is_set_aside_and_the_defaults_used() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FILE), "{ not json").unwrap();
        let (mut store, notice) = SettingsStore::load(dir.path());
        assert_eq!(store.settings(), &Settings::default());
        assert!(notice.unwrap().contains("default settings"));
        let names: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names.iter().any(|n| n.starts_with("settings.json.bad-")),
            "{names:?}"
        );
        // And the next change writes a good file.
        store.change(|s| s.timeline_zoom = Some(2)).unwrap();
        assert_eq!(
            SettingsStore::load(dir.path()).0.settings().timeline_zoom,
            Some(2)
        );
    }

    #[test]
    fn a_newer_hives_file_is_read_and_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let newer = r#"{"version": 99, "timelineZoom": 10, "somethingNew": true}"#;
        fs::write(dir.path().join(FILE), newer).unwrap();
        let (mut store, notice) = SettingsStore::load(dir.path());
        assert_eq!(store.settings().timeline_zoom, Some(10));
        assert!(notice.unwrap().contains("newer Hive"));
        assert!(store.change(|s| s.timeline_zoom = Some(50)).is_err());
        assert_eq!(
            store.settings().timeline_zoom,
            Some(50),
            "this run keeps the change"
        );
        assert_eq!(fs::read_to_string(dir.path().join(FILE)).unwrap(), newer);
    }

    #[test]
    fn a_version_3_file_reads_with_the_new_fields_at_their_defaults() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(FILE),
            r##"{"version": 3, "chatGround": "#141a21"}"##,
        )
        .unwrap();
        let (store, notice) = SettingsStore::load(dir.path());
        assert_eq!(notice, None);
        assert_eq!(store.settings().chat_ground.as_deref(), Some("#141a21"));
        assert_eq!(store.settings().terminal_key, None);
        assert_eq!(store.settings().composer_height, None);
        assert_eq!(store.settings().link_click, LinkClick::Browser);
    }

    #[test]
    fn a_version_5_files_preview_address_becomes_the_projects_one_tab() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(FILE),
            r#"{"version": 5, "previews": {"E:\\dev\\atlas": "http://localhost:5173/"},
                "folded": {"E:\\dev\\atlas": ["calls"]}}"#,
        )
        .unwrap();
        let (store, notice) = SettingsStore::load(dir.path());
        assert_eq!(notice, None);
        assert_eq!(SETTINGS_VERSION, 42);
        let s = store.settings();
        let tabs = &s.preview_tabs["E:\\dev\\atlas"];
        assert_eq!(tabs.pages, vec!["http://localhost:5173/".to_owned()]);
        assert_eq!(tabs.shown, 0);
        // What version 5 kept reads as it was, and the new fields at their defaults.
        assert!(s.folded["E:\\dev\\atlas"].contains("calls"));
        assert!(s.pinned_sessions.is_empty());
        assert!(s.hidden_sessions.is_empty());
        assert_eq!(s.preview_tab_cap, None);
        assert_eq!(s.codex_usage, None);
    }

    #[test]
    fn a_version_6_file_keeps_its_tabs_and_is_not_upgraded_again() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(FILE),
            r#"{"version": 6, "previews": {"p": "http://localhost:1/", "q": "http://localhost:3/"},
                "previewTabs": {"p": {"pages": ["http://localhost:2/", "http://localhost:4/"], "shown": 1}},
                "pinnedSessions": {"p": ["s2", "s1"]}, "hiddenSessions": {"p": ["s3"]},
                "previewTabCap": 12}"#,
        )
        .unwrap();
        let (store, _) = SettingsStore::load(dir.path());
        let s = store.settings();
        assert_eq!(s.preview_tabs["p"].pages.len(), 2);
        assert_eq!(s.preview_tabs["p"].shown, 1);
        // A version 6 file's tabs are its own: `q`'s old address is not made a tab.
        assert!(!s.preview_tabs.contains_key("q"));
        assert_eq!(
            s.pinned_sessions["p"],
            vec!["s2".to_owned(), "s1".to_owned()]
        );
        assert!(s.hidden_sessions["p"].contains("s3"));
        assert_eq!(s.preview_tab_cap, Some(12));
    }

    /// 7b.13, item 118: what the old map held is a tab by now, or a project's that has gone, so it
    /// is not kept, and the next save writes none of it.
    #[test]
    fn the_old_preview_addresses_go_once_read() {
        for (version, kept) in [(5, 1), (6, 0), (8, 0)] {
            let dir = tempfile::tempdir().unwrap();
            fs::write(
                dir.path().join(FILE),
                format!(r#"{{"version": {version}, "previews": {{"p": "http://localhost:1/"}}}}"#),
            )
            .unwrap();
            let (mut store, _) = SettingsStore::load(dir.path());
            assert!(store.settings().previews.is_empty(), "version {version}");
            assert_eq!(
                store.settings().preview_tabs.len(),
                kept,
                "version {version}"
            );
            store.change(|s| s.rail_open = true).unwrap();
            let file: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(dir.path().join(FILE)).unwrap()).unwrap();
            assert_eq!(file["previews"], serde_json::json!({}), "version {version}");
            assert_eq!(file["previewTabs"].as_object().unwrap().len(), kept);
        }
    }

    #[test]
    fn the_upgrade_keeps_tabs_a_project_already_holds() {
        let mut s = Settings {
            previews: BTreeMap::from([("p".to_owned(), "http://localhost:1/".to_owned())]),
            preview_tabs: BTreeMap::from([(
                "p".to_owned(),
                PreviewTabs {
                    pages: vec!["http://localhost:2/".to_owned()],
                    shown: 0,
                },
            )]),
            ..Settings::default()
        };
        upgrade_previews(&mut s);
        assert_eq!(
            s.preview_tabs["p"].pages,
            vec!["http://localhost:2/".to_owned()]
        );
    }

    #[test]
    fn a_link_click_a_newer_hive_wrote_reads_as_the_browser() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(FILE),
            r#"{"version": 9, "linkClick": "newTab", "composerHeight": 120}"#,
        )
        .unwrap();
        let (store, _) = SettingsStore::load(dir.path());
        assert_eq!(store.settings().link_click, LinkClick::Browser);
        assert_eq!(store.settings().composer_height, Some(120));
        let preview: Settings = serde_json::from_str(r#"{"linkClick": "preview"}"#).unwrap();
        assert_eq!(preview.link_click, LinkClick::Preview);
    }

    #[test]
    fn combinations_the_terminal_can_take() {
        for ok in [
            TERMINAL_KEY,
            "Ctrl+Shift+Backquote",
            "Alt+Backquote",
            "Ctrl+Alt+KeyT",
            "Ctrl+Shift+KeyJ",
            "Alt+KeyJ",
            "Ctrl+Digit1",
            "F9",
            "Shift+F2",
            "Ctrl+F12",
            "Ctrl+Alt+F10",
            "Ctrl+Period",
        ] {
            assert_eq!(key_problem(ok), None, "{ok}");
        }
    }

    #[test]
    fn combinations_refused_and_why() {
        for (combo, why) in [
            ("", "not a key"),
            ("Ctrl+", "not a key"),
            ("Ctrl+Enter", "not a key"),
            ("Ctrl+ArrowUp", "not a key"),
            ("Ctrl+F13", "not a key"),
            ("Ctrl+F0", "not a key"),
            ("F05", "not a key"),
            ("Meta+KeyT", "not a modifier"),
            ("Shift+Ctrl+KeyT", "in the order"),
            ("Ctrl+Ctrl+KeyT", "in the order"),
            ("Backquote", "needs Ctrl or Alt"),
            ("Shift+KeyT", "needs Ctrl or Alt"),
            ("Ctrl+Shift+KeyK", "Hive's search"),
            ("Ctrl+Alt+KeyK", "Hive's search"),
            ("Ctrl+Shift+KeyF", "searches the session"),
            ("Ctrl+Digit0", "zooms"),
            ("Ctrl+Shift+Equal", "zooms"),
            ("Ctrl+Minus", "zooms"),
            ("F5", "WebView2"),
            ("Ctrl+F5", "WebView2"),
            ("Shift+F3", "WebView2"),
            ("F7", "WebView2"),
            ("F12", "WebView2"),
            ("Alt+F4", "closes the window"),
            ("Ctrl+KeyC", "control character"),
            ("Ctrl+KeyJ", "control character"),
            ("Ctrl+BracketLeft", "Esc"),
            ("Ctrl+Backslash", "quit signal"),
            ("Ctrl+Shift+KeyV", "pastes"),
        ] {
            let problem = key_problem(combo);
            assert!(
                problem.as_deref().is_some_and(|p| p.contains(why)),
                "{combo}: {problem:?}"
            );
        }
    }

    #[test]
    fn a_field_of_another_shape_sets_the_file_aside() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(FILE),
            r#"{"version": 1, "timelineZoom": "wide"}"#,
        )
        .unwrap();
        let (store, notice) = SettingsStore::load(dir.path());
        assert_eq!(store.settings().timeline_zoom, None);
        assert!(notice.is_some());
    }
}
