//! The TypeScript the UI compiles against, generated from the Rust types core hands it, so the
//! two cannot drift (spec, Forward contracts). `cargo xtask ts` writes it to [`OUTPUT`]; a test
//! fails when the committed file is stale.

use ts_rs::{Config, TS};

use crate::engine::{
    Choice, CodexUsage, CodexWindow, CommandChoice, ContextBreakdown, ContextPart, Decision,
    ForegroundShell, IMAGE_MAX_BYTES, IMAGE_TYPES, LiveJob, LiveState, ModelChoice, Outgoing,
    OutgoingAttachment, Overlay, OverlayBlock, PDF_MAX_BYTES, PermissionCard, PlanUsage, Process,
    ProposalCard, Proposed, Question, QuestionOption, Refusal, Remote, SentPrompt, SessionInfo,
    SiteAnswer, SiteCard, Start, TEXT_MAX_BYTES, Target, TextDelta, Turn, UsageWindow,
};
use crate::focus::{Focus, FocusFacts, FocusSession, NEWEST, Placement, SessionCell};
use crate::home::{HomeInfo, HomeKind};
use crate::index::{Engine, Index, Project, Session, TitleFrom};
use crate::layout::{Cell, Region};
use crate::live::{Agent, Whereabouts};
use crate::notes::{ProjectCommand, ProjectNotes};
use crate::overview::{
    Chat, ChatFolder, CliStatus, HiddenProject, LiveCount, LoginState, Overview, SessionLive,
    SessionSummary, Tile, VersionState,
};
use crate::preview_tabs::{TabView, TabsView};
use crate::render::{
    Answered, AttachmentRef, Background, CallRecord, Change, ChangedFile, Command, Compaction,
    Diagnostics, Finding, Handback, Item, ItemBody, Notice, PayloadRef, Preview, Prompt,
    RECENT_CALLS, RENDER_MODEL_VERSION, Reply, ReplyBlock, Report, SEARCH_HITS_MAX, Script, Search,
    SearchHit, SentFile, SessionFacts, SideJob, SkillTurn, ToolCall, ToolDetail, ToolOutcome,
    Unreadable, UserMessage,
};
use crate::settings::{
    CHAT_WIDTHS, COMMANDS_FOLD, COMPACT_AT_DEFAULT, COMPACT_ATS, COMPOSER_HEIGHTS,
    FILE_PANE_HEIGHT_DEFAULT, FILE_PANE_HEIGHTS, LinkClick, PANEL_PARTS, PREVIEW_WIDTH_DEFAULT,
    PREVIEW_WIDTHS, PreviewTabs, RIGHT_PANEL_WIDTH_DEFAULT, RIGHT_PANEL_WIDTHS, Settings,
    TERMINAL_KEY,
};
use crate::side_job::TaskOutput;
use crate::state::{Counters, PAGE_ITEMS, SessionPage, SkillView};
use crate::tasks::{Author, Note, OpenCount, Phase, Stamp, Status, Task, TaskList, UserChange};
use crate::terminal::{ShellChoice, TerminalInfo, TerminalState};
use crate::transcript::open::{Payload, Streams};

/// Where the file goes, from the repository root.
pub const OUTPUT: &str = "ui/src/generated/core.ts";

/// The whole file.
pub fn typescript() -> String {
    // Every 64-bit value core sends (offsets, sizes, times in ms, counts) is below 2^53.
    let cfg = Config::new().with_large_int("number");
    let decls = [
        Item::decl(&cfg),
        ItemBody::decl(&cfg),
        Prompt::decl(&cfg),
        AttachmentRef::decl(&cfg),
        Reply::decl(&cfg),
        ReplyBlock::decl(&cfg),
        ToolCall::decl(&cfg),
        Script::decl(&cfg),
        Report::decl(&cfg),
        CallRecord::decl(&cfg),
        ToolOutcome::decl(&cfg),
        ToolDetail::decl(&cfg),
        Answered::decl(&cfg),
        Finding::decl(&cfg),
        Preview::decl(&cfg),
        PayloadRef::decl(&cfg),
        Command::decl(&cfg),
        Compaction::decl(&cfg),
        Notice::decl(&cfg),
        Handback::decl(&cfg),
        Background::decl(&cfg),
        Unreadable::decl(&cfg),
        Change::decl(&cfg),
        SessionFacts::decl(&cfg),
        ChangedFile::decl(&cfg),
        SideJob::decl(&cfg),
        SkillTurn::decl(&cfg),
        Diagnostics::decl(&cfg),
        Payload::decl(&cfg),
        Streams::decl(&cfg),
        Settings::decl(&cfg),
        crate::local::LocalServer::decl(&cfg),
        crate::agent_runs::AgentMode::decl(&cfg),
        crate::agent_runs::AgentCard::decl(&cfg),
        crate::agent_runs::AgentRun::decl(&cfg),
        crate::agent_runs::AgentState::decl(&cfg),
        LinkClick::decl(&cfg),
        PreviewTabs::decl(&cfg),
        TabsView::decl(&cfg),
        TabView::decl(&cfg),
        ProjectNotes::decl(&cfg),
        TaskList::decl(&cfg),
        OpenCount::decl(&cfg),
        crate::inbox::Standing::decl(&cfg),
        crate::inbox::InboxMessage::decl(&cfg),
        HomeInfo::decl(&cfg),
        HomeKind::decl(&cfg),
        Phase::decl(&cfg),
        Task::decl(&cfg),
        Note::decl(&cfg),
        Stamp::decl(&cfg),
        Author::decl(&cfg),
        Status::decl(&cfg),
        UserChange::decl(&cfg),
        ProjectCommand::decl(&cfg),
        Search::decl(&cfg),
        SearchHit::decl(&cfg),
        UserMessage::decl(&cfg),
        PlanUsage::decl(&cfg),
        UsageWindow::decl(&cfg),
        CodexUsage::decl(&cfg),
        CodexWindow::decl(&cfg),
        ContextBreakdown::decl(&cfg),
        ContextPart::decl(&cfg),
        Index::decl(&cfg),
        Project::decl(&cfg),
        Session::decl(&cfg),
        TitleFrom::decl(&cfg),
        Engine::decl(&cfg),
        Agent::decl(&cfg),
        Whereabouts::decl(&cfg),
        Cell::decl(&cfg),
        Region::decl(&cfg),
        crate::layout::RailGroup::decl(&cfg),
        Overview::decl(&cfg),
        crate::overview::SessionsMoved::decl(&cfg),
        Tile::decl(&cfg),
        SessionSummary::decl(&cfg),
        SessionLive::decl(&cfg),
        Chat::decl(&cfg),
        ChatFolder::decl(&cfg),
        HiddenProject::decl(&cfg),
        LiveCount::decl(&cfg),
        CliStatus::decl(&cfg),
        VersionState::decl(&cfg),
        LoginState::decl(&cfg),
        SessionPage::decl(&cfg),
        SkillView::decl(&cfg),
        Counters::decl(&cfg),
        Target::decl(&cfg),
        Start::decl(&cfg),
        Outgoing::decl(&cfg),
        OutgoingAttachment::decl(&cfg),
        Choice::decl(&cfg),
        LiveState::decl(&cfg),
        Process::decl(&cfg),
        Refusal::decl(&cfg),
        Remote::decl(&cfg),
        Turn::decl(&cfg),
        PermissionCard::decl(&cfg),
        SiteCard::decl(&cfg),
        SiteAnswer::decl(&cfg),
        ProposalCard::decl(&cfg),
        Proposed::decl(&cfg),
        crate::elicit::ElicitationCard::decl(&cfg),
        crate::elicit::ElicitField::decl(&cfg),
        crate::elicit::FieldKind::decl(&cfg),
        crate::elicit::ChoiceOption::decl(&cfg),
        crate::elicit::ElicitReply::decl(&cfg),
        crate::elicit::FieldValue::decl(&cfg),
        crate::elicit::Value_::decl(&cfg),
        Question::decl(&cfg),
        QuestionOption::decl(&cfg),
        Decision::decl(&cfg),
        SentPrompt::decl(&cfg),
        LiveJob::decl(&cfg),
        ForegroundShell::decl(&cfg),
        crate::claude_md::EditorState::decl(&cfg),
        crate::claude_md::Highlight::decl(&cfg),
        crate::skills::SkillScope::decl(&cfg),
        crate::skills::Skill::decl(&cfg),
        crate::skills::SkillFile::decl(&cfg),
        crate::skills::SkillsHeld::decl(&cfg),
        crate::skills::SkillDraft::decl(&cfg),
        crate::skills::SkillHighlight::decl(&cfg),
        crate::agents::AgentEntry::decl(&cfg),
        crate::agents::AgentFile::decl(&cfg),
        crate::engine::SavedFile::decl(&cfg),
        crate::agents::AgentsHeld::decl(&cfg),
        crate::agents::AgentDraft::decl(&cfg),
        crate::settings::UsageGoal::decl(&cfg),
        crate::wind_down::WindowLimit::decl(&cfg),
        crate::wind_down::EngineLimit::decl(&cfg),
        crate::wind_down::UsageLimits::decl(&cfg),
        crate::settings::AutoCompact::decl(&cfg),
        crate::settings::RailRecent::decl(&cfg),
        crate::settings::Unasked::decl(&cfg),
        crate::settings::ToolFolds::decl(&cfg),
        crate::tool_catalog::Holder::decl(&cfg),
        crate::tool_catalog::ToolSwitch::decl(&cfg),
        crate::tool_catalog::ToolEntry::decl(&cfg),
        crate::tool_catalog::Asks::decl(&cfg),
        crate::tool_catalog::ToolGroup::decl(&cfg),
        crate::transcript::line::ModelSpend::decl(&cfg),
        crate::transcript::line::SessionCost::decl(&cfg),
        crate::spend::ProjectSpend::decl(&cfg),
        crate::spend::SessionSpend::decl(&cfg),
        crate::spend::ProjectSpends::decl(&cfg),
        crate::spend_period::SpendPoint::decl(&cfg),
        crate::settings::SpendLimits::decl(&cfg),
        crate::settings::Features::decl(&cfg),
        crate::spend_period::PeriodSpend::decl(&cfg),
        crate::claude_md::ClaudeMdKind::decl(&cfg),
        crate::claude_md::ClaudeMd::decl(&cfg),
        crate::project_files::EntryKind::decl(&cfg),
        crate::project_files::FolderEntry::decl(&cfg),
        crate::project_files::FolderList::decl(&cfg),
        crate::project_files::FileShown::decl(&cfg),
        SentFile::decl(&cfg),
        crate::sent_files::SentKind::decl(&cfg),
        crate::sent_files::SentNow::decl(&cfg),
        crate::git::GitFile::decl(&cfg),
        crate::git::GitStatus::decl(&cfg),
        crate::git::DiffLine::decl(&cfg),
        crate::git::GitDiff::decl(&cfg),
        crate::git::GitCommit::decl(&cfg),
        crate::git::GitCommitDetail::decl(&cfg),
        crate::git::GitTag::decl(&cfg),
        crate::git::GitAct::decl(&cfg),
        crate::git::GitBranch::decl(&cfg),
        crate::git::GitWorktree::decl(&cfg),
        crate::git::GitRemoval::decl(&cfg),
        Overlay::decl(&cfg),
        OverlayBlock::decl(&cfg),
        TextDelta::decl(&cfg),
        SessionInfo::decl(&cfg),
        ModelChoice::decl(&cfg),
        crate::engine::CodexModels::decl(&cfg),
        crate::agy_sessions::AgyChoice::decl(&cfg),
        crate::agy_sessions::AgyChoices::decl(&cfg),
        crate::agy_usage::AgyUsage::decl(&cfg),
        crate::agy_usage::AgyUsageGroup::decl(&cfg),
        CommandChoice::decl(&cfg),
        Focus::decl(&cfg),
        Placement::decl(&cfg),
        SessionCell::decl(&cfg),
        FocusSession::decl(&cfg),
        FocusFacts::decl(&cfg),
        TerminalInfo::decl(&cfg),
        ShellChoice::decl(&cfg),
        crate::links::HiveLink::decl(&cfg),
        crate::links::LinePlace::decl(&cfg),
        crate::links::Followed::decl(&cfg),
        TerminalState::decl(&cfg),
        TaskOutput::decl(&cfg),
    ];
    let mut out = String::from(
        "// Generated by `cargo xtask ts` from hive-core's types. Do not edit by hand.\n\n",
    );
    out += &format!("export const RENDER_MODEL_VERSION = {RENDER_MODEL_VERSION};\n");
    out += &format!("export const PAGE_ITEMS = {PAGE_ITEMS};\n");
    out += &format!("export const SEARCH_HITS_MAX = {SEARCH_HITS_MAX};\n");
    out += &format!(
        "export const DEFAULT_OPTIMIZE_PROMPT = {:?};\n",
        crate::settings::DEFAULT_OPTIMIZE_PROMPT
    );
    out += &format!(
        "export const DEFAULT_HANDOFF_PROMPT = {:?};\n",
        crate::settings::DEFAULT_HANDOFF_PROMPT
    );
    out += &format!(
        "export const OPTIMIZE_PROMPT_MAX = {};\n",
        crate::settings::OPTIMIZE_PROMPT_MAX
    );
    out += &format!(
        "export const HANDOFF_PROMPT_MAX = {};\n",
        crate::settings::HANDOFF_PROMPT_MAX
    );
    out += &format!("export const RECENT_CALLS = {RECENT_CALLS};\n");
    out += &format!(
        "export const RAIL_RECENT_DAYS = {:?};\n",
        crate::settings::RAIL_RECENT_DAYS
    );
    out += &format!("export const FOCUS_NEWEST = {NEWEST};\n");
    // The attachment limits the engine checks, so the composer checks the same (review R11).
    out += &format!("export const IMAGE_MAX_BYTES = {IMAGE_MAX_BYTES};\n");
    out += &format!("export const PDF_MAX_BYTES = {PDF_MAX_BYTES};\n");
    out += &format!("export const TEXT_MAX_BYTES = {TEXT_MAX_BYTES};\n");
    out += &format!(
        "export const IMAGE_TYPES: string[] = {};\n",
        serde_json::to_string(&IMAGE_TYPES).expect("strings serialize")
    );
    // The settings' defaults and limits core keeps, so the UI draws the same (Phase 7b.6).
    out += &format!("export const TERMINAL_KEY = {TERMINAL_KEY:?};\n");
    out += &format!(
        "export const COMPOSER_MIN = {};\nexport const COMPOSER_MAX = {};\n",
        COMPOSER_HEIGHTS.start(),
        COMPOSER_HEIGHTS.end()
    );
    out += &format!(
        "export const PREVIEW_WIDTH_MIN = {};\nexport const PREVIEW_WIDTH_MAX = {};\nexport const PREVIEW_WIDTH_DEFAULT = {PREVIEW_WIDTH_DEFAULT};\n",
        PREVIEW_WIDTHS.start(),
        PREVIEW_WIDTHS.end()
    );
    out += &format!(
        "export const RIGHT_PANEL_WIDTH_MIN = {};\nexport const RIGHT_PANEL_WIDTH_MAX = {};\nexport const RIGHT_PANEL_WIDTH_DEFAULT = {RIGHT_PANEL_WIDTH_DEFAULT};\n",
        RIGHT_PANEL_WIDTHS.start(),
        RIGHT_PANEL_WIDTHS.end()
    );
    out += &format!(
        "export const AGENTS_RECENT_MIN = {};\nexport const AGENTS_RECENT_MAX = {};\nexport const AGENTS_RECENT_DEFAULT = {};\n",
        crate::settings::AGENTS_RECENTS.start(),
        crate::settings::AGENTS_RECENTS.end(),
        crate::settings::AGENTS_RECENT_DEFAULT
    );
    out += &format!(
        "export const CHAT_WIDTH_MIN = {};\nexport const CHAT_WIDTH_MAX = {};\n",
        CHAT_WIDTHS.start(),
        CHAT_WIDTHS.end()
    );
    out += &format!(
        "export const COMPACT_AT_MIN = {};\nexport const COMPACT_AT_MAX = {};\nexport const COMPACT_AT_DEFAULT = {COMPACT_AT_DEFAULT};\n",
        COMPACT_ATS.start(),
        COMPACT_ATS.end()
    );
    out += &format!("export const ALIAS_MAX = {};\n", crate::layout::ALIAS_MAX);
    out += &format!(
        "export const FILE_PANE_HEIGHT_MIN = {};\nexport const FILE_PANE_HEIGHT_MAX = {};\nexport const FILE_PANE_HEIGHT_DEFAULT = {FILE_PANE_HEIGHT_DEFAULT};\n",
        FILE_PANE_HEIGHTS.start(),
        FILE_PANE_HEIGHTS.end()
    );
    out += &format!("export const COMMANDS_FOLD = {COMMANDS_FOLD:?};\n");
    out += &format!(
        "export const PANEL_PARTS = {} as const;\nexport type PanelPart = (typeof PANEL_PARTS)[number];\n",
        serde_json::to_string(&PANEL_PARTS).expect("strings serialize")
    );
    for decl in decls {
        out += "\nexport ";
        out += &decl;
        out += "\n";
    }
    out
}
