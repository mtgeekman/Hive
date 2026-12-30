//! The IPC commands (the spec's forward contract: small, and additions earn their way in).
//! Each that reads core's state waits for the startup scan, then runs off the async threads;
//! the types are core's, and their TypeScript is generated into `ui/src/generated/core.ts`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use hive_core::claude_md::{ClaudeMd, ClaudeMdKind, EditorState};
use hive_core::engine::{Choice, LiveState, Outgoing, Process, SiteAnswer, Target};
use hive_core::focus::{Focus, Placement};
use hive_core::inbox::InboxMessage;
use hive_core::layout::Cell;
use hive_core::live::Whereabouts;
use hive_core::notes::{ProjectCommand, ProjectNotes};
use hive_core::overview::{CliStatus, Overview, SessionsMoved};
use hive_core::preview_tabs::TabsView;
use hive_core::project_files::{FileShown, FolderList};
use hive_core::render::{CallRecord, PayloadRef, Search, SessionFacts, ToolCall, UserMessage};
use hive_core::settings::{LinkClick, Settings, UsageGoal};
use hive_core::side_job::TaskOutput;
use hive_core::skills::{Skill, SkillFile, SkillsHeld};
use hive_core::spend::ProjectSpends;
use hive_core::state::{Counters, SessionPage, SkillView};
use hive_core::transcript::open::{Payload, Streams};
use tauri::{AppHandle, State, Window};

use crate::hive::Hive;

type Hold<'a> = State<'a, Arc<Hive>>;

#[tauri::command]
pub async fn overview(hive: Hold<'_>) -> Result<Overview, String> {
    // The moments are the launch bench's (bench mode only): asked, computing, answered.
    crate::bench::moment("overviewAsked");
    let overview = hive
        .with_state(|state| {
            crate::bench::moment("overviewBegan");
            state.overview()
        })
        .await;
    crate::bench::moment("overviewMade");
    overview
}

#[tauri::command]
pub fn cli_status(hive: Hold<'_>) -> CliStatus {
    hive.cli_status()
}

#[tauri::command]
pub async fn counters(hive: Hold<'_>) -> Result<Counters, String> {
    hive.with_state(|state| state.counters()).await
}

#[tauri::command]
pub async fn place(hive: Hold<'_>, key: String, cell: Cell) -> Result<Overview, String> {
    hive.with_state(move |state| state.place(&key, cell)).await
}

#[tauri::command]
pub async fn set_hidden(hive: Hold<'_>, key: String, hidden: bool) -> Result<Overview, String> {
    hive.with_state(move |state| state.set_hidden(&key, hidden))
        .await
}

/// Gives a project a name of the user's choosing, or its folder's back with none (item 179).
#[tauri::command]
pub async fn set_alias(
    hive: Hold<'_>,
    key: String,
    alias: Option<String>,
) -> Result<Overview, String> {
    hive.with_state(move |state| state.set_alias(&key, alias.as_deref()))
        .await?
}

/// Shows a project inside another as a sub-project, or on its own again with none (item 178).
#[tauri::command]
pub async fn set_parent(
    hive: Hold<'_>,
    key: String,
    parent: Option<String>,
) -> Result<Overview, String> {
    hive.with_state(move |state| state.set_parent(&key, parent.as_deref()))
        .await?
}

/// Pins a project to the top of the chat's rail, or unpins it.
#[tauri::command]
pub async fn set_pinned(hive: Hold<'_>, key: String, pinned: bool) -> Result<Overview, String> {
    hive.with_state(move |state| state.set_pinned(&key, pinned))
        .await
}

/// Moves a pinned project just before another pinned one, or after the others.
#[tauri::command]
pub async fn move_pin(
    hive: Hold<'_>,
    key: String,
    before: Option<String>,
) -> Result<Overview, String> {
    hive.with_state(move |state| state.move_pin(&key, before.as_deref()))
        .await
}

/// Makes an empty group in the chat's rail (item 197).
#[tauri::command]
pub async fn create_group(hive: Hold<'_>, name: String) -> Result<Overview, String> {
    hive.with_state(move |state| state.create_group(&name))
        .await?
}

#[tauri::command]
pub async fn rename_group(hive: Hold<'_>, id: String, name: String) -> Result<Overview, String> {
    hive.with_state(move |state| state.rename_group(&id, &name))
        .await?
}

#[tauri::command]
pub async fn delete_group(hive: Hold<'_>, id: String) -> Result<Overview, String> {
    hive.with_state(move |state| state.delete_group(&id))
        .await?
}

/// Puts a project in a group of the rail, a region's moving its tile there, or out with none.
#[tauri::command]
pub async fn set_group(
    hive: Hold<'_>,
    key: String,
    group: Option<String>,
) -> Result<Overview, String> {
    hive.with_state(move |state| state.set_group(&key, group.as_deref()))
        .await?
}

/// Folds or unfolds a group in the rail, a region's included.
#[tauri::command]
pub async fn fold_group(hive: Hold<'_>, id: String, folded: bool) -> Result<Overview, String> {
    hive.with_state(move |state| state.fold_group(&id, folded))
        .await?
}

#[tauri::command]
pub async fn create_region(
    hive: Hold<'_>,
    name: String,
    cells: Vec<Cell>,
) -> Result<Overview, String> {
    let made = hive.with_state(move |state| state.create_region(&name, &cells));
    made.await?.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn update_region(
    hive: Hold<'_>,
    id: String,
    name: Option<String>,
    cells: Option<Vec<Cell>>,
) -> Result<Overview, String> {
    let updated =
        hive.with_state(move |state| state.update_region(&id, name.as_deref(), cells.as_deref()));
    updated.await?.map_err(|e| e.to_string())
}

/// Moves a region by `offset` with the projects on it, or says why it cannot.
#[tauri::command]
pub async fn move_region(hive: Hold<'_>, id: String, offset: Cell) -> Result<Overview, String> {
    let moved = hive.with_state(move |state| state.move_region(&id, offset));
    moved.await?.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_region(hive: Hold<'_>, id: String) -> Result<Overview, String> {
    let deleted = hive.with_state(move |state| state.delete_region(&id));
    deleted.await?.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn tidy(hive: Hold<'_>) -> Result<Overview, String> {
    hive.with_state(|state| state.tidy()).await
}

/// The session's last page; its history is then read in the background.
#[tauri::command]
pub async fn open_session(
    app: AppHandle,
    hive: Hold<'_>,
    session: String,
) -> Result<SessionPage, String> {
    let id = session.clone();
    let (page, shared) = hive
        .with_window(move |window| window.open_session(&id))
        .await??;
    if !page.complete {
        hive.read_history(&app, session, shared);
    }
    Ok(page)
}

#[tauri::command]
pub async fn earlier(hive: Hold<'_>, session: String, before: u64) -> Result<SessionPage, String> {
    hive.with_window(move |window| window.earlier(&session, before))
        .await?
}

/// The last `count` items of an open session: the window the UI fetches again once the
/// history is read.
#[tauri::command]
pub async fn latest(hive: Hold<'_>, session: String, count: usize) -> Result<SessionPage, String> {
    hive.with_window(move |window| window.latest(&session, count))
        .await?
}

#[tauri::command]
pub async fn payload(
    hive: Hold<'_>,
    session: String,
    source: PayloadRef,
) -> Result<Payload, String> {
    hive.with_window(move |window| window.payload(&session, source))
        .await?
}

/// The whole patch an edit's tool row heads; `source` is its result's preview source.
#[tauri::command]
pub async fn patch(
    hive: Hold<'_>,
    session: String,
    source: PayloadRef,
) -> Result<Vec<String>, String> {
    hive.with_window(move |window| window.patch(&session, source))
        .await?
}

/// What an open session's history says beside its rows: the right panel's facts.
#[tauri::command]
pub async fn facts(hive: Hold<'_>, session: String) -> Result<SessionFacts, String> {
    hive.with_window(move |window| window.facts(&session))
        .await?
}

/// The transcript of the subagent a session's tool call `job` started, under its own id, whole.
#[tauri::command]
pub async fn open_agent(
    hive: Hold<'_>,
    session: String,
    job: String,
) -> Result<SessionPage, String> {
    hive.with_window(move |window| window.open_agent(&session, &job))
        .await?
}

/// What a session's Skill call `job` ran: its fork's transcript, or its turn's rows from item
/// position `from` on (every one without it).
#[tauri::command]
pub async fn open_skill(
    hive: Hold<'_>,
    session: String,
    job: String,
    from: Option<u64>,
) -> Result<SkillView, String> {
    hive.with_window(move |window| window.open_skill(&session, &job, from))
        .await?
}

/// The Windows build Hive runs on, for the terminals' xterm.js (item 257): `None` off Windows.
#[tauri::command]
pub fn windows_build() -> Option<u32> {
    hive_platform::windows_build()
}

/// The programs on PATH, by name (item 232): listed once, and again after a miss at most once a
/// minute. Listing reads folders, so it runs off the command's thread.
#[tauri::command]
pub async fn path_programs(missed: bool) -> Result<Arc<Vec<String>>, String> {
    static PROGRAMS: std::sync::LazyLock<hive_core::path_programs::PathPrograms> =
        std::sync::LazyLock::new(Default::default);
    tauri::async_runtime::spawn_blocking(move || PROGRAMS.names(missed, std::time::Instant::now()))
        .await
        .map_err(|e| e.to_string())
}

/// A session's background task's output, from byte `from` or, without it, its end.
#[tauri::command]
pub async fn task_output(
    hive: Hold<'_>,
    session: String,
    task: String,
    from: Option<u64>,
) -> Result<TaskOutput, String> {
    hive.with_window(move |window| window.task_output(&session, &task, from))
        .await?
}

/// An open session's edits to one of its changed files, in session order: what the right
/// panel's changed file opens.
#[tauri::command]
pub async fn file_edits(
    hive: Hold<'_>,
    session: String,
    path: String,
) -> Result<Vec<ToolCall>, String> {
    hive.with_window(move |window| window.edits(&session, &path))
        .await?
}

/// What Hive remembers across restarts.
#[tauri::command]
pub async fn settings(hive: Hold<'_>) -> Result<Settings, String> {
    hive.with_state(|state| state.settings()).await
}

/// Remembers the tool calls timeline's zoom, in pixels a second.
#[tauri::command]
pub async fn set_timeline_zoom(hive: Hold<'_>, px: u32) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_timeline_zoom(px))
        .await?
}

/// The user's notes on every project, by key.
#[tauri::command]
pub async fn notes(hive: Hold<'_>) -> Result<BTreeMap<String, ProjectNotes>, String> {
    hive.with_state(|state| state.notes()).await
}

/// The messages sessions left the user (7b.52), and the taskbar badge brought up to them.
#[tauri::command]
pub async fn inbox(app: AppHandle, hive: Hold<'_>) -> Result<Vec<InboxMessage>, String> {
    let (open, on) = hive
        .with_state(|state| (state.inbox(), state.settings().features.inbox))
        .await?;
    crate::engine::messages_on(&app, on);
    crate::engine::count_inbox(&app, &open);
    Ok(open)
}

/// The user has the Messages pane in front of them (7b.52): every open one is read.
#[tauri::command]
pub async fn read_inbox(app: AppHandle, hive: Hold<'_>) -> Result<Vec<InboxMessage>, String> {
    let open = hive.with_state(|state| state.read_inbox()).await??;
    crate::engine::count_inbox(&app, &open);
    Ok(open)
}

/// The user answered or dismissed a message (7b.52): the open ones after it.
#[tauri::command]
pub async fn close_inbox(
    app: AppHandle,
    hive: Hold<'_>,
    id: String,
    answered: bool,
) -> Result<Vec<InboxMessage>, String> {
    let open = hive
        .with_state(move |state| state.close_inbox(&id, answered))
        .await??;
    crate::engine::count_inbox(&app, &open);
    Ok(open)
}

/// Where an open session's chat stood at a time (7b.52): a message's place in it.
#[tauri::command]
pub async fn locate_time(
    hive: Hold<'_>,
    session: String,
    at_ms: u64,
) -> Result<Option<hive_core::links::LinePlace>, String> {
    hive.with_window(move |window| window.locate_time(&session, at_ms))
        .await?
}

/// A project's task list (7b.33).
#[tauri::command]
pub async fn tasks(hive: Hold<'_>, key: String) -> Result<hive_core::tasks::TaskList, String> {
    hive.with_state(move |state| state.tasks(&key)).await
}

/// How many items are still to do in each project's task list that has any (7b.33).
#[tauri::command]
pub async fn task_counts(
    hive: Hold<'_>,
) -> Result<BTreeMap<String, hive_core::tasks::OpenCount>, String> {
    hive.with_state(|state| state.task_counts()).await
}

/// The user's change to a project's task list, from the pane (7b.33): the list after it.
#[tauri::command]
pub async fn change_tasks(
    hive: Hold<'_>,
    key: String,
    change: hive_core::tasks::UserChange,
) -> Result<hive_core::tasks::TaskList, String> {
    hive.with_state(move |state| state.change_tasks(&key, change))
        .await?
}

/// Replaces a project's notes and wiki link.
#[tauri::command]
pub async fn set_notes(
    hive: Hold<'_>,
    key: String,
    text: String,
    link: String,
) -> Result<ProjectNotes, String> {
    hive.with_state(move |state| state.set_notes(&key, text, &link))
        .await?
}

/// Replaces a project's repository link (item 204).
#[tauri::command]
pub async fn set_repo(hive: Hold<'_>, key: String, repo: String) -> Result<ProjectNotes, String> {
    hive.with_state(move |state| state.set_repo(&key, &repo))
        .await?
}

/// Says whether a project's repository link is on a GitLab server (7b.47, t634).
#[tauri::command]
pub async fn set_repo_gitlab(
    hive: Hold<'_>,
    key: String,
    on: bool,
) -> Result<ProjectNotes, String> {
    hive.with_state(move |state| state.set_repo_gitlab(&key, on))
        .await?
}

/// The repository page a project's folder names as its `origin` remote, read on the user's ask
/// from its `.git/config` (item 204); no network call.
#[tauri::command]
pub async fn repo_suggestion(hive: Hold<'_>, key: String) -> Result<Option<String>, String> {
    hive.with_state(move |state| state.repo_suggestion(&key))
        .await?
}

/// Replaces a project's commands and whether Run in terminal presses Enter (Phase 7b.7).
#[tauri::command]
pub async fn set_commands(
    hive: Hold<'_>,
    key: String,
    commands: Vec<ProjectCommand>,
    press_enter: bool,
) -> Result<ProjectNotes, String> {
    hive.with_state(move |state| state.set_commands(&key, commands, press_enter))
        .await?
}

/// Sets the conversation's typeface and size; `None` for Hive's default.
#[tauri::command]
pub async fn set_chat_font(
    hive: Hold<'_>,
    family: Option<String>,
    size: Option<u32>,
) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_chat_font(family, size))
        .await?
}

/// Sets the conversation's background, `#rrggbb`; `None` for Hive's default.
#[tauri::command]
pub async fn set_chat_ground(hive: Hold<'_>, colour: Option<String>) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_chat_ground(colour))
        .await?
}

/// Sets the folder Add project opens in; `None` for wherever Windows opens it.
#[tauri::command]
pub async fn set_project_folder(
    hive: Hold<'_>,
    folder: Option<String>,
) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_project_folder(folder))
        .await?
}

/// Points new chats at an existing folder of the user's, or back at the default with none (7b.40).
#[tauri::command]
pub async fn set_chat_folder(hive: Hold<'_>, folder: Option<String>) -> Result<Overview, String> {
    hive.with_state(move |state| state.set_chat_folder(folder))
        .await?
}

/// Sets the combination that opens and closes the terminal dock; `None` for Ctrl+`.
#[tauri::command]
pub async fn set_terminal_key(hive: Hold<'_>, combo: Option<String>) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_terminal_key(combo))
        .await?
}

/// Keeps the composer's height as dragged; `None` for its default.
#[tauri::command]
pub async fn set_composer_height(hive: Hold<'_>, px: Option<u32>) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_composer_height(px))
        .await?
}

/// Sets the daily goal on the 7-day limit; `None` for none.
#[tauri::command]
pub async fn set_usage_goal(hive: Hold<'_>, goal: Option<UsageGoal>) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_usage_goal(goal))
        .await?
}

/// Sets the user's usage limits (7b.51), kept across restarts; the engine holds the same at once.
/// The user's own act: no session tool reaches it.
#[tauri::command]
pub async fn set_usage_limits(
    hive: Hold<'_>,
    limits: hive_core::wind_down::UsageLimits,
) -> Result<Settings, String> {
    let _both = hive.both_copies().await;
    let (saved, held) = hive
        .with_state(move |state| {
            let saved = state.set_usage_limits(limits);
            (saved, state.settings().usage_limits)
        })
        .await?;
    hive.engine().usage_limits(held).await?;
    saved
}

/// Flashes the taskbar for a notice, unless the window has the focus.
#[tauri::command]
pub fn flash_window(window: Window) {
    if !window.is_focused().unwrap_or(false) {
        let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
    }
}

/// The findings a forked skill reported in its own transcript (item 196), if any.
#[tauri::command]
pub async fn skill_findings(
    hive: Hold<'_>,
    session: String,
    job: String,
) -> Result<Option<hive_core::render::ToolDetail>, String> {
    hive.with_window(move |window| window.skill_findings(&session, &job))
        .await?
}

/// Keeps the shell a new terminal tab runs (item 243); `None` for the platform's default.
#[tauri::command]
pub async fn set_default_shell(hive: Hold<'_>, shell: Option<String>) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_default_shell(shell))
        .await?
}

/// Keeps how many minutes an ended subagent keeps its tab in the active agents pane (item 238);
/// `None` for the default.
#[tauri::command]
pub async fn set_agents_recent(hive: Hold<'_>, minutes: Option<u32>) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_agents_recent(minutes))
        .await?
}

/// Keeps the context size past which Hive suggests compacting (item 192); `None` for off.
#[tauri::command]
pub async fn set_compact_at(hive: Hold<'_>, tokens: Option<u32>) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_compact_at(tokens))
        .await?
}

/// Keeps how wide the conversation runs (item 189); `None` for its column.
#[tauri::command]
pub async fn set_chat_width(hive: Hold<'_>, share: Option<u32>) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_chat_width(share))
        .await?
}

/// Keeps the file browser's height as dragged; `None` for its default.
#[tauri::command]
pub async fn set_file_pane_height(hive: Hold<'_>, px: Option<u32>) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_file_pane_height(px))
        .await?
}

/// What a project's CLAUDE.md editor now holds, or nothing as it closes.
#[tauri::command]
pub async fn claude_md_editor(
    hive: Hold<'_>,
    project: String,
    editor: Option<EditorState>,
) -> Result<(), String> {
    hive.with_state(move |state| state.set_claude_md_editor(project, editor))
        .await
}

/// What a project's sessions have spent.
#[tauri::command]
pub async fn project_spend(hive: Hold<'_>, project: String) -> Result<ProjectSpends, String> {
    hive.with_window(move |window| window.project_spend(&project))
        .await
}

/// Sets the spend limits (item 211).
#[tauri::command]
pub async fn set_spend_limits(
    hive: Hold<'_>,
    limits: hive_core::settings::SpendLimits,
) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_spend_limits(limits))
        .await?
}

/// Every session's spend since `since_ms`, for the spend limits (item 211).
#[tauri::command]
pub async fn spend_since(
    hive: Hold<'_>,
    since_ms: u64,
) -> Result<hive_core::spend_period::PeriodSpend, String> {
    hive.with_window(move |window| window.spend_since(since_ms))
        .await
}

/// Reads the project's or the global CLAUDE.md.
#[tauri::command]
pub async fn claude_md_read(kind: ClaudeMdKind, root: Option<String>) -> Result<ClaudeMd, String> {
    tauri::async_runtime::spawn_blocking(move || {
        hive_core::claude_md::read(kind, root.as_deref().map(Path::new))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// An editor's Save names its project's folder only when Hive lists it (7b.42): pillar 1 lets
/// these saves write in a listed project's folder, so the UI cannot name another to write in,
/// as the file pane's cannot (`State::writable`). Only a save `in_project` is asked: a global
/// one writes in no project's folder, whatever folder the pane was opened beside (7b.42 review
/// finding 1).
async fn editors_folder(
    hive: &Hold<'_>,
    root: &Option<String>,
    in_project: bool,
) -> Result<(), String> {
    let Some(root) = root.clone().filter(|_| in_project) else {
        return Ok(());
    };
    hive.with_state(move |state| state.editors_folder(&root))
        .await?
}

/// The user's Save in the CLAUDE.md editor: a pillar 1 exception (amendment 2026-11-02).
#[tauri::command]
pub async fn claude_md_save(
    hive: Hold<'_>,
    kind: ClaudeMdKind,
    root: Option<String>,
    text: String,
    version: Option<String>,
) -> Result<ClaudeMd, String> {
    editors_folder(&hive, &root, kind == ClaudeMdKind::Project).await?;
    tauri::async_runtime::spawn_blocking(move || {
        hive_core::claude_md::save(
            kind,
            root.as_deref().map(Path::new),
            &text,
            version.as_deref(),
        )
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// What a project's skills editor now holds, or nothing as it closes.
#[tauri::command]
pub async fn skills_editor(
    hive: Hold<'_>,
    project: String,
    held: Option<SkillsHeld>,
) -> Result<(), String> {
    hive.with_state(move |state| state.set_skills_editor(project, held))
        .await
}

/// What a project's agents editor now holds, or nothing as it closes (item 206).
#[tauri::command]
pub async fn agents_editor(
    hive: Hold<'_>,
    project: String,
    held: Option<hive_core::agents::AgentsHeld>,
) -> Result<(), String> {
    hive.with_state(move |state| state.set_agents_editor(project, held))
        .await
}

/// The agents, this project's, global and plugins'.
#[tauri::command]
pub async fn agents_list(
    root: Option<String>,
) -> Result<Vec<hive_core::agents::AgentEntry>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        hive_core::agents::list(root.as_deref().map(Path::new))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// Reads an agent's file.
#[tauri::command]
pub async fn agent_read(
    file: hive_core::agents::AgentFile,
    root: Option<String>,
) -> Result<ClaudeMd, String> {
    tauri::async_runtime::spawn_blocking(move || {
        hive_core::agents::read(&file, root.as_deref().map(Path::new))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// The user's Save in the agents editor (pillar 1's amendment of 2026-11-05, item 206): an
/// existing agent's file as read (`version`), or a new agent (`version` none).
#[tauri::command]
pub async fn agent_save(
    hive: Hold<'_>,
    file: hive_core::agents::AgentFile,
    root: Option<String>,
    text: String,
    version: Option<String>,
) -> Result<ClaudeMd, String> {
    let in_project = file.scope == hive_core::skills::SkillScope::Project;
    editors_folder(&hive, &root, in_project).await?;
    tauri::async_runtime::spawn_blocking(move || {
        hive_core::agents::save(
            &file,
            root.as_deref().map(Path::new),
            &text,
            version.as_deref(),
        )
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// The skills, this project's, global and plugins'.
#[tauri::command]
pub async fn skills_list(root: Option<String>) -> Result<Vec<Skill>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        hive_core::skills::list(root.as_deref().map(Path::new))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// Reads a skill's file.
#[tauri::command]
pub async fn skill_read(file: SkillFile, root: Option<String>) -> Result<ClaudeMd, String> {
    tauri::async_runtime::spawn_blocking(move || {
        hive_core::skills::read(&file, root.as_deref().map(Path::new))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// The user's Save in the skills editor (pillar 1's amendment of 2026-11-02, item 176).
#[tauri::command]
pub async fn skill_save(
    hive: Hold<'_>,
    file: SkillFile,
    root: Option<String>,
    text: String,
    version: Option<String>,
) -> Result<ClaudeMd, String> {
    let in_project = file.scope == hive_core::skills::SkillScope::Project;
    editors_folder(&hive, &root, in_project).await?;
    tauri::async_runtime::spawn_blocking(move || {
        hive_core::skills::save(
            &file,
            root.as_deref().map(Path::new),
            &text,
            version.as_deref(),
        )
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// One folder of a project, for the file browser; `relative` is empty for the project's own.
#[tauri::command]
pub async fn list_folder(root: String, relative: String) -> Result<FolderList, String> {
    tauri::async_runtime::spawn_blocking(move || {
        hive_core::project_files::list_folder(Path::new(&root), &relative)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// One file of a project, for the sheet.
#[tauri::command]
pub async fn read_file(root: String, relative: String) -> Result<FileShown, String> {
    tauri::async_runtime::spawn_blocking(move || {
        hive_core::project_files::read_file(Path::new(&root), &relative)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// The file pane's writes (item 220, pillar 1 amendment 2026-11-05), each on the user's own act:
/// only in the folder of a project Hive lists (`State::writable`), each path inside it and outside
/// the Claude data directory. Nothing here is open to a session's tools.
async fn writable(
    hive: &Hold<'_>,
    root: String,
) -> Result<hive_core::project_files::Writable, String> {
    hive.with_state(move |state| state.writable(&root)).await?
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// The git pane (item 255, pillar 1 and 3 amendments 2026-11-11): every read and act a run of the
/// user's own git, off the command's thread, in the repository holding a listed project's folder
/// (`State::git_folder`), never one holding the Claude data directory. Nothing here is open to a
/// session's tools.
async fn git_repo(hive: &Hold<'_>, root: String) -> Result<Option<hive_core::git::Repo>, String> {
    let (folder, data) = hive
        .with_state(move |state| state.git_folder(&root))
        .await??;
    tauri::async_runtime::spawn_blocking(move || hive_core::git::Repo::holding(&folder, &data))
        .await
        .map_err(|e| e.to_string())?
}

/// `work` in the repository, or in the one of its worktrees the pane shows.
async fn in_repo<T: Send + 'static>(
    hive: &Hold<'_>,
    root: String,
    worktree: Option<String>,
    work: impl FnOnce(&hive_core::git::Repo) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let repo = git_repo(hive, root)
        .await?
        .ok_or("The project's folder is not in a git repository.")?;
    tauri::async_runtime::spawn_blocking(move || match worktree {
        Some(path) => work(&repo.worktree(&path)?),
        None => work(&repo),
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The repository's status; none when the project's folder is in no repository.
#[tauri::command]
pub async fn git_status(
    hive: Hold<'_>,
    root: String,
    worktree: Option<String>,
) -> Result<Option<hive_core::git::GitStatus>, String> {
    let Some(repo) = git_repo(&hive, root).await? else {
        return Ok(None);
    };
    tauri::async_runtime::spawn_blocking(move || match worktree {
        Some(path) => repo.worktree(&path)?.status(),
        None => repo.status(),
    })
    .await
    .map_err(|e| e.to_string())?
    .map(Some)
}

/// A changed file's diff: the working tree's, the staged one, or an untracked file whole.
/// `old_path` is a rename's old path.
#[tauri::command]
pub async fn git_diff(
    hive: Hold<'_>,
    root: String,
    worktree: Option<String>,
    path: String,
    old_path: Option<String>,
    staged: bool,
    untracked: bool,
) -> Result<hive_core::git::GitDiff, String> {
    in_repo(&hive, root, worktree, move |r| {
        r.diff(&path, old_path.as_deref(), staged, untracked)
    })
    .await
}

#[tauri::command]
pub async fn git_log(
    hive: Hold<'_>,
    root: String,
    worktree: Option<String>,
) -> Result<Vec<hive_core::git::GitCommit>, String> {
    in_repo(&hive, root, worktree, |r| r.log()).await
}

#[tauri::command]
pub async fn git_commit_detail(
    hive: Hold<'_>,
    root: String,
    worktree: Option<String>,
    sha: String,
) -> Result<hive_core::git::GitCommitDetail, String> {
    in_repo(&hive, root, worktree, move |r| r.commit_detail(&sha)).await
}

#[tauri::command]
pub async fn git_commit_diff(
    hive: Hold<'_>,
    root: String,
    worktree: Option<String>,
    sha: String,
    path: String,
) -> Result<hive_core::git::GitDiff, String> {
    in_repo(&hive, root, worktree, move |r| r.commit_diff(&sha, &path)).await
}

#[tauri::command]
pub async fn git_branches(
    hive: Hold<'_>,
    root: String,
) -> Result<Vec<hive_core::git::GitBranch>, String> {
    in_repo(&hive, root, None, |r| r.branches()).await
}

/// The tags, newest first (the Tags tab, 2026-11-11).
#[tauri::command]
pub async fn git_tags(hive: Hold<'_>, root: String) -> Result<Vec<hive_core::git::GitTag>, String> {
    in_repo(&hive, root, None, |r| r.tags()).await
}

/// The repository's worktrees (7b.50), with how much changed in each.
#[tauri::command]
pub async fn git_worktrees(
    hive: Hold<'_>,
    root: String,
) -> Result<Vec<hive_core::git::GitWorktree>, String> {
    in_repo(&hive, root, None, |r| r.worktrees()).await
}

/// What removing the worktree at `path` deletes and how many sessions run in it, for the
/// confirmation; or why it may not go.
#[tauri::command]
pub async fn git_removal(
    hive: Hold<'_>,
    root: String,
    path: String,
) -> Result<hive_core::git::GitRemoval, String> {
    let folder = path.clone();
    let mut removal = in_repo(&hive, root, None, move |r| r.removal(&path)).await?;
    let awake: Vec<String> = hive
        .engine()
        .states()
        .into_iter()
        .filter(|s| !matches!(s.process, Process::Asleep))
        .map(|s| s.session)
        .collect();
    removal.running = hive
        .with_state(move |state| state.running_in(&folder, &awake))
        .await?;
    Ok(removal)
}

/// What the user clicked in the pane; answers what git said.
#[tauri::command]
pub async fn git_act(
    hive: Hold<'_>,
    root: String,
    worktree: Option<String>,
    act: hive_core::git::GitAct,
) -> Result<String, String> {
    in_repo(&hive, root, worktree, move |r| r.act(&act)).await
}

/// Makes a folder in the project; answers its path.
#[tauri::command]
pub async fn make_folder(
    hive: Hold<'_>,
    root: String,
    parent: String,
    name: String,
) -> Result<String, String> {
    let w = writable(&hive, root).await?;
    blocking(move || w.make_folder(&parent, &name)).await
}

/// Renames a file or folder in its own folder; answers its new path.
#[tauri::command]
pub async fn rename_entry(
    hive: Hold<'_>,
    root: String,
    relative: String,
    name: String,
) -> Result<String, String> {
    let w = writable(&hive, root).await?;
    blocking(move || w.rename(&relative, &name)).await
}

/// Moves a file or folder into another folder of the project; answers its new path.
#[tauri::command]
pub async fn move_entry(
    hive: Hold<'_>,
    root: String,
    relative: String,
    into: String,
) -> Result<String, String> {
    let w = writable(&hive, root).await?;
    blocking(move || w.move_into(&relative, &into)).await
}

/// Moves files or folders of the project to the Recycle Bin.
#[tauri::command]
pub async fn delete_entries(
    hive: Hold<'_>,
    root: String,
    relatives: Vec<String>,
) -> Result<(), String> {
    let w = writable(&hive, root).await?;
    blocking(move || {
        let paths = w.to_recycle(&relatives)?;
        hive_platform::recycle(&paths)
    })
    .await
}

/// Saves a text file the pane edited, read at `version`.
#[tauri::command]
pub async fn save_file(
    hive: Hold<'_>,
    root: String,
    relative: String,
    text: String,
    version: String,
) -> Result<FileShown, String> {
    let w = writable(&hive, root).await?;
    blocking(move || w.save(&relative, &text, &version)).await
}

/// Shows a project's file or folder in Explorer (item 182), which writes nothing.
#[tauri::command]
pub async fn reveal_in_explorer(root: String, relative: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = hive_core::project_files::whole_path(Path::new(&root), &relative)?;
        hive_platform::reveal(&path)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// What is at each path a session sent the user now (7b.52), for its card in the chat. Core's
/// `sent_files` decides which open; none is written or run.
#[tauri::command]
pub async fn sent_files(paths: Vec<String>) -> Result<Vec<hive_core::sent_files::SentNow>, String> {
    blocking(move || {
        Ok(paths
            .iter()
            .map(|p| hive_core::sent_files::look(p))
            .collect())
    })
    .await
}

/// A picture a session sent the user, as a `data:` address.
#[tauri::command]
pub async fn sent_picture(path: String) -> Result<String, String> {
    use base64::Engine as _;
    blocking(move || {
        let (bytes, media_type) =
            hive_core::sent_files::picture(&path).map_err(std::io::Error::other)?;
        Ok(format!(
            "data:{media_type};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ))
    })
    .await
}

/// A text file a session sent the user, from its start.
#[tauri::command]
pub async fn sent_text(path: String) -> Result<FileShown, String> {
    blocking(move || hive_core::sent_files::text(&path).map_err(std::io::Error::other)).await
}

/// Shows a file a session sent the user in Explorer, selected and not opened.
#[tauri::command]
pub async fn reveal_sent(path: String) -> Result<(), String> {
    blocking(move || {
        let path = hive_core::sent_files::place(&path).map_err(std::io::Error::other)?;
        hive_platform::reveal(&path)
    })
    .await
}

/// Keeps the preview pane's width as dragged; `None` for its default.
#[tauri::command]
pub async fn set_preview_width(hive: Hold<'_>, share: Option<u32>) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_preview_width(share))
        .await?
}

/// Keeps the right panel's width as dragged, in pixels; `None` for its default.
#[tauri::command]
pub async fn set_right_panel_width(hive: Hold<'_>, px: Option<u32>) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_right_panel_width(px))
        .await?
}

/// Clears the banner's notice the user dismissed, by its text.
#[tauri::command]
pub async fn dismiss_notice(hive: Hold<'_>, notice: String) -> Result<Overview, String> {
    hive.with_state(move |state| state.dismiss_notice(&notice))
        .await
}

/// Sets where a plain click on a chat link opens it.
#[tauri::command]
pub async fn set_link_click(hive: Hold<'_>, click: LinkClick) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_link_click(click))
        .await?
}

/// A project's preview tabs (Phase 7b.8, item 52).
#[tauri::command]
pub async fn preview_tabs(hive: Hold<'_>, project: String) -> Result<TabsView, String> {
    hive.with_state(move |state| state.preview_tabs(&project))
        .await
}

/// A tab opened, with the project's tabs after.
#[derive(serde::Serialize)]
pub struct Opened {
    tab: u32,
    tabs: TabsView,
}

/// Opens a preview tab at `url` (empty for none yet), showing it when `show`.
#[tauri::command]
pub async fn preview_open_tab(
    hive: Hold<'_>,
    project: String,
    url: String,
    show: bool,
) -> Result<Opened, String> {
    hive.with_state(move |state| state.open_preview_tab(&project, &url, show))
        .await?
        .map(|(tab, tabs)| Opened { tab, tabs })
}

/// Shows preview tab `tab`.
#[tauri::command]
pub async fn preview_switch_tab(
    hive: Hold<'_>,
    project: String,
    tab: u32,
) -> Result<TabsView, String> {
    hive.with_state(move |state| state.switch_preview_tab(&project, tab))
        .await?
}

/// Keeps preview tab `tab`'s address: the user's Go, or where its page loaded.
#[tauri::command]
pub async fn preview_tab_url(
    hive: Hold<'_>,
    project: String,
    tab: u32,
    url: String,
) -> Result<TabsView, String> {
    hive.with_state(move |state| state.set_preview_tab_url(&project, tab, &url))
        .await?
}

/// Sets how many preview tabs a project may hold (1 to 20).
#[tauri::command]
pub async fn set_preview_tab_cap(hive: Hold<'_>, cap: u32) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_preview_tab_cap(cap))
        .await?
}

/// The font families installed on the machine, for the settings page.
#[tauri::command]
pub async fn installed_fonts() -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(hive_platform::installed_fonts)
        .await
        .map_err(|e| format!("reading the fonts stopped: {e}"))?
        .map_err(|e| format!("the installed fonts could not be read: {e}"))
}

/// Remembers whether a session past the compact mark shows a banner over its composer (7b.45).
#[tauri::command]
pub async fn set_compact_banner(hive: Hold<'_>, on: bool) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_compact_banner(on))
        .await?
}

/// Remembers whether a local model's reasoning shows as it streams (7b.31).
#[tauri::command]
pub async fn set_show_thinking(hive: Hold<'_>, show: bool) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_show_thinking(show))
        .await?
}

/// Remembers whether the chat folds a run of tool calls (7b.51).
#[tauri::command]
pub async fn set_tool_folds(
    hive: Hold<'_>,
    project: String,
    session: String,
    fold: bool,
) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_tool_folds(&project, &session, fold))
        .await?
}

/// Remembers whether the list of your messages shows Hive's too (7b.51).
#[tauri::command]
pub async fn set_show_hive_messages(hive: Hold<'_>, show: bool) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_show_hive_messages(show))
        .await?
}

/// Hides or shows a project's sub-projects in the rail (7b.34).
#[tauri::command]
pub async fn set_subprojects_hidden(
    hive: Hold<'_>,
    key: String,
    hidden: bool,
) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_subprojects_hidden(&key, hidden))
        .await?
}

/// Whether the Tasks pane shows finished phases (7b.34).
#[tauri::command]
pub async fn set_tasks_finished_shown(hive: Hold<'_>, shown: bool) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_tasks_finished_shown(shown))
        .await?
}

/// Remembers whether the chat's rail is open.
#[tauri::command]
pub async fn set_rail_open(hive: Hold<'_>, open: bool) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_rail_open(open))
        .await?
}

/// Sets the rail's recent filter (7b.47), refused for a day count it does not offer.
#[tauri::command]
pub async fn set_rail_recent(
    hive: Hold<'_>,
    recent: hive_core::settings::RailRecent,
) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_rail_recent(recent))
        .await?
}

/// The messages the user typed and sent in an open session (Phase 7b.7): what the composer's Up,
/// List and Down step through.
#[tauri::command]
pub async fn user_messages(hive: Hold<'_>, session: String) -> Result<Vec<UserMessage>, String> {
    hive.with_window(move |window| window.user_messages(&session))
        .await?
}

/// Claude's models from Claude Code's model catalog (7b.31): the picker's Claude group before a
/// process is warm.
#[tauri::command]
pub async fn claude_models(hive: Hold<'_>) -> Result<Vec<hive_core::engine::ModelChoice>, String> {
    hive.with_window(move |window| window.claude_models())
        .await?
}

/// The ids of the user's messages in an open session whose whole text holds `query` (7b.31):
/// the message list's search box.
#[tauri::command]
pub async fn user_messages_matching(
    hive: Hold<'_>,
    session: String,
    query: String,
) -> Result<Vec<String>, String> {
    hive.with_window(move |window| window.user_messages_matching(&session, &query))
        .await?
}

/// Every match of `query` in an open session, as far as it has been read.
#[tauri::command]
pub async fn search(hive: Hold<'_>, session: String, query: String) -> Result<Search, String> {
    hive.with_window(move |window| window.search(&session, &query))
        .await?
}

/// An open session's items from `from` up to `before`, for a jump to a search's match.
#[tauri::command]
pub async fn back_to(
    hive: Hold<'_>,
    session: String,
    from: u64,
    before: u64,
) -> Result<SessionPage, String> {
    hive.with_window(move |window| window.back_to(&session, from, before))
        .await?
}

/// An open session's tool calls, slim: its table and timeline of calls.
#[tauri::command]
pub async fn tool_calls(hive: Hold<'_>, session: String) -> Result<Vec<CallRecord>, String> {
    hive.with_window(move |window| window.calls(&session))
        .await?
}

/// One tool call of an open session, whole: the inspector's.
#[tauri::command]
pub async fn tool_call(hive: Hold<'_>, session: String, call: String) -> Result<ToolCall, String> {
    hive.with_window(move |window| window.call(&session, &call))
        .await?
}

/// A shell's stdout and stderr apart; `source` is its result's preview source.
#[tauri::command]
pub async fn shell_streams(
    hive: Hold<'_>,
    session: String,
    source: PayloadRef,
) -> Result<Option<Streams>, String> {
    hive.with_window(move |window| window.shell_streams(&session, source))
        .await?
}

/// A project's Focus view: its shown sessions, where each sits, and what each one's transcript
/// says (its last page is read the first time; the rest is what the chat has read).
#[tauri::command]
pub async fn focus(hive: Hold<'_>, project: String) -> Result<Focus, String> {
    hive.with_window(move |window| window.focus(&project))
        .await?
}

/// Moves a session in its project's Focus view; one on `cell` takes its place.
#[tauri::command]
pub async fn place_session(
    hive: Hold<'_>,
    project: String,
    session: String,
    cell: Cell,
) -> Result<Placement, String> {
    hive.with_state(move |state| state.place_session(&project, &session, cell))
        .await?
}

/// A set of projects' Focus view (item 207): `group` is the rail's group the set is, if any.
#[tauri::command]
pub async fn focus_set(
    hive: Hold<'_>,
    projects: Vec<String>,
    group: Option<String>,
) -> Result<Focus, String> {
    hive.with_window(move |window| window.focus_set(&projects, group.as_deref()))
        .await?
}

/// Moves a session in a set's Focus view; one on `cell` takes its place.
#[tauri::command]
pub async fn place_set_session(
    hive: Hold<'_>,
    projects: Vec<String>,
    group: Option<String>,
    session: String,
    cell: Cell,
) -> Result<Placement, String> {
    hive.with_state(move |state| {
        state.place_set_session(&projects, group.as_deref(), &session, cell)
    })
    .await?
}

/// Opens a link from a transcript in the user's browser; only http, https and mailto links.
#[tauri::command]
pub async fn open_link(url: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || hive_platform::open_link(&url))
        .await
        .map_err(|e| format!("opening the link stopped: {e}"))?
        .map_err(|e| format!("cannot open that link: {e}"))
}

/// Every session's live state, for a UI that has just loaded; changes come as `live-state`.
#[tauri::command]
pub fn live_states(hive: Hold<'_>) -> Vec<LiveState> {
    hive.engine().states()
}

/// A session's start with its project's key, by core's rule (`State::project_key_at`), which the
/// UI never sends: the project's tools read and propose that project's notes (Phase 7b.7).
async fn with_project(hive: &Hold<'_>, mut target: Target) -> Result<Target, String> {
    let cwd = target.cwd.clone();
    // An Antigravity fork copies its source's rows, which may be Hive's copy on disk alone
    // (7b.39 review finding 6).
    let source = match (&target.engine, &target.start) {
        (Some(hive_core::index::Engine::Antigravity), hive_core::engine::Start::Fork { from }) => {
            Some(from.clone())
        }
        _ => None,
    };
    let (key, chat) = hive
        .with_state(move |state| {
            if let Some(from) = &source {
                state.agy_log(from);
            }
            Ok::<_, String>((state.project_key_at(&cwd), state.chat_at(&cwd)?))
        })
        .await??;
    target.project = Some(key);
    // A chat (7b.40) is told by its folder: the UI never says so itself.
    target.chat = chat;
    // On a local server, by core's rule (item 260); its key comes from the Credential Manager.
    hive.with_window(move |window| window.place_local(target, hive_platform::read_key))
        .await?
}

/// Starts the session's process unless one runs: the composer got focus (pre-warm).
#[tauri::command]
pub async fn warm(hive: Hold<'_>, target: Target) -> Result<(), String> {
    let target = with_project(&hive, target).await?;
    hive.login_told().await;
    hive.engine().warm(target.clone()).await?;
    record_local(&hive, target).await
}

/// Restart session on a session tab (7b.47, t659): its process ends and a new one starts once the
/// old has exited, reading its MCP servers and environment again.
#[tauri::command]
pub async fn restart_session(hive: Hold<'_>, target: Target) -> Result<(), String> {
    let target = with_project(&hive, target).await?;
    hive.login_told().await;
    hive.engine().restart(target).await
}

/// Records a local session's server once the engine took its target (7b.26 review finding 1).
async fn record_local(hive: &Hold<'_>, target: Target) -> Result<(), String> {
    if target.local.is_none() && target.start != hive_core::engine::Start::New {
        return Ok(());
    }
    hive.with_window(move |window| window.record_local(&target))
        .await?
}

/// The models a new session may start on in Codex, for the picker's Codex group (7b.29): since
/// 7b.31 from Codex's own cache, or the list a Codex session's process read this run.
#[tauri::command]
pub async fn codex_models(hive: Hold<'_>) -> Result<hive_core::engine::CodexModels, String> {
    hive.engine().codex_models().await
}

/// Load again on an Antigravity session (7b.39, task t513): its rows are let go so its next start
/// replays agy's own record into a fresh log. Refused while its process runs; the UI then starts
/// it.
#[tauri::command]
pub async fn agy_load_again(hive: Hold<'_>, session: String) -> Result<(), String> {
    let running = hive.engine().state(&session).is_some_and(|s| {
        matches!(
            s.process,
            hive_core::engine::Process::Live { .. } | hive_core::engine::Process::Starting
        )
    });
    if running {
        return Err("This Antigravity session is running: stop it first to load it again.".into());
    }
    hive.with_state(move |state| state.load_again_agy(&session))
        .await?
}

/// Remove from Hive on Antigravity session `session` (the user's choice of 2026-12-04, option
/// A): off Hive's list, Hive's copy of its rows to the Recycle Bin (both Hive's own files; agy's
/// conversation is agy's and stays). Refused while its process runs.
#[tauri::command]
pub async fn agy_remove(hive: Hold<'_>, session: String) -> Result<SessionsMoved, String> {
    if agy_running(&hive, &session) {
        return Err("This Antigravity session is running: stop it first to remove it.".into());
    }
    // Its Antigravity agents go with it (2026-12-04, option A).
    let agents = {
        let session = session.clone();
        hive.with_state(move |state| state.agy_agents_of(&[session]))
            .await?
    };
    if agents.iter().any(|a| agy_running(&hive, a)) {
        return Err(
            "An agent this Antigravity session started is running: stop it first to \
                    remove the session."
                .into(),
        );
    }
    // Its agents first, the session last: a removal that fails partway leaves the session
    // listed, through which the rest can be removed again (review of b91e3de, finding 2).
    let mut ids = agents;
    ids.push(session);
    let overview = remove_agys(&hive, ids).await?;
    Ok(SessionsMoved {
        overview,
        problem: None,
    })
}

/// Whether Antigravity session `id`'s process runs or is starting.
fn agy_running(hive: &Hold<'_>, id: &str) -> bool {
    hive.engine().state(id).is_some_and(|s| {
        matches!(
            s.process,
            hive_core::engine::Process::Live { .. } | hive_core::engine::Process::Starting
        )
    })
}

/// Removes Antigravity sessions `ids` from Hive: their copies of the rows to the Recycle Bin
/// first, so a move that fails leaves every one listed, to remove again; then each off the list,
/// in order (a parent after its agents). The overview after.
async fn remove_agys(hive: &Hold<'_>, ids: Vec<String>) -> Result<Overview, String> {
    let copies = {
        let ids = ids.clone();
        hive.with_state(move |state| state.agy_copies(&ids))
            .await??
    };
    if !copies.is_empty() {
        tauri::async_runtime::spawn_blocking(move || hive_platform::recycle(&copies))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| {
                format!(
                    "Hive's copy of the rows was not moved, so the sessions are still listed: {e}"
                )
            })?;
    }
    hive.with_state(move |state| {
        let mut overview = None;
        for id in &ids {
            overview = Some(state.remove_agy(id)?.1);
        }
        overview.ok_or_else(|| "no session was named".to_owned())
    })
    .await?
}

/// An image agy made for Antigravity session `session`, by its file's name, as a `data:` address
/// its chat shows (the spec's amendment of 2026-12-03). Core checks where it is; it is read here,
/// off the state.
#[tauri::command]
pub async fn agy_image(hive: Hold<'_>, session: String, name: String) -> Result<String, String> {
    use base64::Engine as _;
    let (path, media_type) = hive
        .with_state(move |state| state.agy_image(&session, &name))
        .await??;
    let bytes = tauri::async_runtime::spawn_blocking(move || std::fs::read(path))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Hive could not read the image: {e}"))?;
    Ok(format!(
        "data:{media_type};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

/// Antigravity's model, thinking and mode lists as the newest session read them (7b.38, the
/// user's choice of 2026-12-01): empty until a session has opened.
#[tauri::command]
pub async fn agy_choices(hive: Hold<'_>) -> Result<hive_core::agy_sessions::AgyChoices, String> {
    hive.with_state(|state| state.agy_choices()).await
}

/// Antigravity's last usage read (7b.39), kept across restarts; none before the first.
#[tauri::command]
pub async fn agy_usage(hive: Hold<'_>) -> Result<Option<hive_core::agy_usage::AgyUsage>, String> {
    hive.with_state(|state| state.agy_usage()).await
}

/// Whether the `agy` Hive runs is on this machine (7b.38): the picker offers Antigravity only
/// then. Nothing is started.
#[tauri::command]
pub fn agy_installed(hive: Hold<'_>) -> bool {
    hive.engine().agy_installed()
}

/// Whether the `codex` Hive runs is on this machine (7b.30): the top bar shows Codex's limits only
/// then. Found on the `PATH` as a start would find it; nothing is started.
#[tauri::command]
pub fn codex_installed(hive: Hold<'_>) -> bool {
    hive.engine().codex_installed()
}

/// Sends a message, starting or resuming the session's process first if none runs.
#[tauri::command]
pub async fn send(
    hive: Hold<'_>,
    target: Target,
    message: Outgoing,
    past_limit: Option<bool>,
) -> Result<(), String> {
    let target = with_project(&hive, target).await?;
    hive.login_told().await;
    // The user's Send anyway past a hard stop of their own (7b.51).
    if past_limit == Some(true) {
        hive.engine().allow_past_limit(target.clone()).await?;
    }
    hive.engine().send(target.clone(), message).await?;
    record_local(&hive, target).await
}

/// Why a message to a session asks first: a hard stop of the user's is reached (7b.51).
#[tauri::command]
pub async fn past_limit(hive: Hold<'_>, target: Target) -> Result<Option<String>, String> {
    let target = with_project(&hive, target).await?;
    hive.engine().past_limit(target).await
}

/// The user's answer on a permission card.
#[tauri::command]
pub async fn answer(
    hive: Hold<'_>,
    session: String,
    request_id: String,
    choice: Choice,
) -> Result<(), String> {
    hive.engine().answer(&session, &request_id, choice).await
}

/// The user's word on a preview site card (Phase 7b.6): allowed, the page opens and its host is
/// allowed for the rest of the process's run; always allowed, any host but a closed site is, for
/// the session, which the UI then keeps with `set_open_site` (7b.6 review finding 2).
#[tauri::command]
pub async fn answer_site(
    hive: Hold<'_>,
    session: String,
    request_id: String,
    answer: SiteAnswer,
) -> Result<(), String> {
    hive.engine()
        .answer_site(&session, &request_id, answer)
        .await
}

/// The user's word on an agent card (item 264): allowed, the agent starts; always allowed, it
/// and the session's later starts go, which the UI then keeps with `set_agent_session`.
#[tauri::command]
pub async fn answer_agent(
    hive: Hold<'_>,
    session: String,
    request_id: String,
    answer: SiteAnswer,
) -> Result<(), String> {
    hive.engine()
        .answer_agent(&session, &request_id, answer)
        .await
}

/// Lets a session's agent starts go without a card, kept across restarts, or takes it back; the
/// engine holds the same set at once.
#[tauri::command]
pub async fn set_agent_session(
    hive: Hold<'_>,
    session: String,
    on: bool,
) -> Result<Settings, String> {
    let _both = hive.both_copies().await;
    let (saved, sessions) = hive
        .with_state(move |state| {
            let saved = state.set_agent_session(&session, on);
            (saved, state.settings().agent_sessions)
        })
        .await?;
    hive.engine().agent_sessions(sessions).await?;
    saved
}

/// Lets a project's agents started with `everything` run without asking, and how, or makes them
/// ask again (the user's request of 2026-12-15), kept across restarts; the engine holds the same
/// choices at once. The user's own act: no session tool reaches it.
#[tauri::command]
pub async fn set_agents_unasked(
    hive: Hold<'_>,
    project: String,
    unasked: Option<hive_core::settings::Unasked>,
) -> Result<Settings, String> {
    let _both = hive.both_copies().await;
    let (saved, projects) = hive
        .with_state(move |state| {
            let saved = state.set_agents_unasked(&project, unasked);
            (saved, state.settings().agents_unasked)
        })
        .await?;
    hive.engine().agents_unasked(projects).await?;
    saved
}

/// The user's Accept or Decline on a proposal card (Phase 7b.7): accepted, the session's change
/// to its project's notes is written, unless the notes changed since it was proposed, which the
/// refusal says. Either way the session is told; a change reaches the UI as `notes-changed`.
#[tauri::command]
pub async fn answer_proposal(
    hive: Hold<'_>,
    session: String,
    request_id: String,
    accept: bool,
    save: Option<bool>,
) -> Result<(), String> {
    // Accept & Save on a CLAUDE.md's, a skill's or an agent's card (7b.36); absent, Accept.
    hive.engine()
        .answer_proposal(&session, &request_id, accept, save.unwrap_or(false))
        .await
}

/// The user's answer to an MCP server's question on its card (7b.35): an accepted form is
/// checked in core first, and a refusal says what to put right.
#[tauri::command]
pub async fn answer_elicitation(
    hive: Hold<'_>,
    session: String,
    request_id: String,
    reply: hive_core::elicit::ElicitReply,
) -> Result<(), String> {
    hive.engine()
        .answer_elicitation(&session, &request_id, reply)
        .await
}

/// Sets a project's pinned session tabs, the whole list in the strip's order (Phase 7b.8,
/// item 46).
#[tauri::command]
pub async fn set_session_pins(
    hive: Hold<'_>,
    key: String,
    sessions: Vec<String>,
) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_session_pins(&key, sessions))
        .await?
}

/// Hides or shows a session's tab in a project (Phase 7b.8, item 47).
#[tauri::command]
pub async fn set_session_hidden(
    hive: Hold<'_>,
    key: String,
    session: String,
    hidden: bool,
) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_session_hidden(&key, &session, hidden))
        .await?
}

/// Folds or unfolds part of the chat's right panel in a project (Phase 7b.7): `panel`, the whole
/// pane, or a section; kept per project across restarts.
#[tauri::command]
pub async fn set_folded(
    hive: Hold<'_>,
    key: String,
    part: String,
    folded: bool,
) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_folded(&key, &part, folded))
        .await?
}

/// Lets a session's preview open any host but a closed site, kept across restarts, or takes it
/// back (the right panel's Stop); the engine holds the same set at once. The change holds for this run even when
/// the file cannot be written, which the error says.
#[tauri::command]
pub async fn set_open_site(
    hive: Hold<'_>,
    session: String,
    open: bool,
) -> Result<Settings, String> {
    let _both = hive.both_copies().await;
    let (saved, sessions) = hive
        .with_state(move |state| {
            let saved = state.set_open_site(&session, open);
            (saved, state.settings().open_sites)
        })
        .await?;
    hive.engine().open_sites(sessions).await?;
    saved
}

/// The licences of what ships in this exe (item 166), for the settings page. Read only on request,
/// though held in the exe, since a single portable file has to carry them.
#[tauri::command]
pub fn third_party_notices() -> &'static str {
    include_str!("../../THIRD-PARTY-NOTICES.md")
}

/// Every tool Hive serves its sessions, for Settings' Hive's tools (the user's request of
/// 2026-12-19).
#[tauri::command]
pub fn tool_catalog() -> Vec<hive_core::tool_catalog::ToolGroup> {
    hive_core::tool_catalog::catalog()
}

/// Shows or hides a project's sub-projects' session tabs in its tab bar (item 178).
#[tauri::command]
pub async fn set_sub_tabs(hive: Hold<'_>, key: String, shown: bool) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_sub_tabs(&key, shown))
        .await?
}

/// Sets the model and effort a new session starts with, each `None` for the CLI's (item 180).
#[tauri::command]
pub async fn set_session_defaults(
    hive: Hold<'_>,
    model: Option<String>,
    effort: Option<String>,
) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_session_defaults(model, effort))
        .await?
}

/// Sets the permission mode a new session starts in, `None` for the CLI's (item 210).
#[tauri::command]
pub async fn set_default_mode(hive: Hold<'_>, mode: Option<String>) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_default_mode(mode))
        .await?
}

/// Sets what "Continue on another model" asks, or `None` for the default (item 266).
#[tauri::command]
pub async fn set_handoff_prompt(
    hive: Hold<'_>,
    prompt: Option<String>,
) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_handoff_prompt(prompt))
        .await?
}

/// Sets what the CLAUDE.md pane's Optimize button asks, or `None` for the default (item 165).
#[tauri::command]
pub async fn set_optimize_prompt(
    hive: Hold<'_>,
    prompt: Option<String>,
) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_optimize_prompt(prompt))
        .await?
}

/// Turns the task lists on or off (7b.33), kept across restarts; the engine holds it at once, for
/// the processes that start from now on.
#[tauri::command]
pub async fn set_task_lists(hive: Hold<'_>, on: bool) -> Result<Settings, String> {
    let _both = hive.both_copies().await;
    let saved = hive.with_state(move |state| state.set_task_lists(on)).await;
    hive.engine().task_lists(on).await?;
    saved?
}

/// The features' switches (7b.45, t552), kept across restarts; the engine holds them at once, for
/// the sessions that start from now on. The change holds for this run even when the file cannot be
/// written, which the error says.
#[tauri::command]
pub async fn set_features(
    app: AppHandle,
    hive: Hold<'_>,
    features: hive_core::settings::Features,
) -> Result<Settings, String> {
    let _both = hive.both_copies().await;
    let saved = hive
        .with_state(move |state| state.set_features(features))
        .await;
    crate::engine::messages_on(&app, features.inbox);
    hive.engine().features(features).await?;
    saved?
}

/// Turns the artifacts switch on or off, kept across restarts; the engine holds it at once, for
/// the processes that start from now on. The change holds for this run even when the file cannot
/// be written, which the error says.
#[tauri::command]
pub async fn set_artifacts(hive: Hold<'_>, on: bool) -> Result<Settings, String> {
    let _both = hive.both_copies().await;
    let saved = hive.with_state(move |state| state.set_artifacts(on)).await;
    hive.engine().artifacts(on).await?;
    saved?
}

/// Turns prompt suggestions on or off (7b.47, t635), kept across restarts; the engine holds it at
/// once, for the processes that start from now on. The change holds for this run even when the
/// file cannot be written, which the error says.
#[tauri::command]
pub async fn set_prompt_suggestions(hive: Hold<'_>, on: bool) -> Result<Settings, String> {
    let _both = hive.both_copies().await;
    let saved = hive
        .with_state(move |state| state.set_prompt_suggestions(on))
        .await;
    hive.engine().prompt_suggestions(on).await?;
    saved?
}

/// Sets auto compact while idle (7b.47, t721), kept across restarts and refused with why outside its
/// ranges; the engine holds it at once. The change holds for this run even when the file cannot be
/// written, which the error says.
#[tauri::command]
pub async fn set_auto_compact(
    hive: Hold<'_>,
    auto: hive_core::settings::AutoCompact,
) -> Result<Settings, String> {
    if let Some(why) = auto.refused() {
        return Err(why);
    }
    let _both = hive.both_copies().await;
    let saved = hive
        .with_state(move |state| state.set_auto_compact(auto))
        .await;
    hive.engine().auto_compact(auto).await?;
    saved?
}

/// Stops the running turn (Stop, or Esc while the session in view works).
#[tauri::command]
pub async fn interrupt(hive: Hold<'_>, session: String) -> Result<(), String> {
    hive.engine().interrupt(&session).await
}

/// Withdraws a message waiting behind the running turn (item 256): true once the CLI took it off
/// its queue, false when the turn had already taken it in.
#[tauri::command]
pub async fn cancel_queued(
    hive: Hold<'_>,
    session: String,
    message: String,
) -> Result<bool, String> {
    hive.engine().cancel_queued(&session, &message).await
}

/// Send now on a message waiting behind the running turn (item 256): the turn stops, and the
/// message is answered at once.
#[tauri::command]
pub async fn send_now(hive: Hold<'_>, session: String, message: String) -> Result<(), String> {
    hive.engine().send_now(&session, &message).await
}

#[tauri::command]
pub async fn set_model(hive: Hold<'_>, session: String, model: String) -> Result<(), String> {
    hive.engine().set_model(&session, &model).await
}

#[tauri::command]
pub async fn set_effort(hive: Hold<'_>, session: String, level: String) -> Result<(), String> {
    hive.engine().set_effort(&session, &level).await
}

/// Asks the session's running process what fills its context; the answer comes as the
/// `context-usage` event. Refused when no process runs: reading never starts one.
#[tauri::command]
pub async fn read_context(hive: Hold<'_>, session: String) -> Result<(), String> {
    hive.engine().read_context(&session).await
}

/// Turns Remote Control on (listed on claude.ai as `name`) or off for the session's running
/// process. Refused when no process runs: it never starts one.
#[tauri::command]
pub async fn set_remote_control(
    hive: Hold<'_>,
    session: String,
    enabled: bool,
    name: Option<String>,
) -> Result<(), String> {
    hive.engine()
        .set_remote_control(&session, enabled, name)
        .await
}

#[tauri::command]
pub async fn set_mode(hive: Hold<'_>, session: String, mode: String) -> Result<(), String> {
    hive.engine().set_mode(&session, &mode).await
}

/// Ends the session's process.
#[tauri::command]
pub async fn stop_session(hive: Hold<'_>, session: String) -> Result<(), String> {
    hive.engine().stop(&session).await
}

/// Moves sessions to the Recycle Bin, on the user's own click (item 169). A session whose process
/// Hive holds, or is starting, is refused here, since a listing can lag it; core refuses the rest.
#[tauri::command]
pub async fn delete_sessions(
    hive: Hold<'_>,
    key: String,
    sessions: Vec<String>,
) -> Result<SessionsMoved, String> {
    for id in &sessions {
        let up = hive
            .engine()
            .state(id)
            .is_some_and(|live| !matches!(live.process, Process::Asleep));
        if up {
            return Err(format!("the session {id} is live, so none were moved"));
        }
    }
    // Hive's own processes, for each session asked about (item 213).
    let pids: std::collections::HashMap<String, std::collections::HashSet<u32>> = sessions
        .iter()
        .map(|id| (id.clone(), hive.engine().pids_for(id)))
        .collect();
    let files = {
        let (key, sessions) = (key.clone(), sessions.clone());
        hive.with_state(move |state| {
            state.sessions_to_move(&key, &sessions, &|id| {
                pids.get(id).cloned().unwrap_or_default()
            })
        })
        .await??
    };
    let moved = tauri::async_runtime::spawn_blocking(move || hive_platform::recycle(&files))
        .await
        .map_err(|e| e.to_string())?;
    // Read again whether or not it all went: some may have, and a later rescan would see no change.
    let (mut overview, agents) = hive
        .with_state(move |state| {
            let overview = state.sessions_moved(&key, &sessions);
            // The Antigravity agents of the sessions that went, which are no tabs, go with them
            // (2026-12-04, option A); one still running stays.
            let gone = state.unlisted(&sessions);
            (overview, state.agy_agents_of(&gone))
        })
        .await?;
    let mut problem = moved.err().map(|e| e.to_string());
    let agents: Vec<String> = agents
        .into_iter()
        .filter(|a| !agy_running(&hive, a))
        .collect();
    if !agents.is_empty() {
        match remove_agys(&hive, agents).await {
            Ok(after) => overview = after,
            Err(e) => problem = Some(problem.map_or(e.clone(), |p| format!("{p}; {e}"))),
        }
    }
    Ok(SessionsMoved { overview, problem })
}

/// Where the session is live by the last listing: the chat opens one live elsewhere read-only,
/// with Fork.
#[tauri::command]
pub async fn whereabouts(hive: Hold<'_>, session: String) -> Result<Whereabouts, String> {
    let pids = hive.engine().pids_for(&session);
    hive.with_state(move |state| state.whereabouts(&session, &pids))
        .await
}

/// Asks for a folder; `None` when the user cancelled. For Add project (the default), or with
/// `purpose` "default" for the settings page's choice of where Add project opens. Either opens in
/// that remembered folder while it still exists (Phase 7b.5).
#[tauri::command]
pub async fn pick_folder(
    window: Window,
    hive: Hold<'_>,
    purpose: Option<String>,
) -> Result<Option<String>, String> {
    let start = hive
        .with_state(|state| state.settings().project_folder)
        .await?;
    let title = match purpose.as_deref() {
        Some("default") => "Choose the folder Add project opens in",
        Some("chat") => "Choose the folder new chats start in",
        _ => "Add a project folder",
    };
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let start = start.map(std::path::PathBuf::from);
        hive_platform::pick_folder(&window, title, start.as_deref())
    })
    .await
    .map_err(|e| format!("the folder picker stopped: {e}"))?
    .map(|picked| picked.map(|path| path.to_string_lossy().into_owned()))
    .map_err(|e| format!("the folder picker failed: {e}"))?;
    // Core is told: a folder the user picked for Add project is a project's for its editors'
    // saves, before it has a transcript to be listed by (7b.42 review finding 1). One picked
    // for another purpose (where Add project opens, where chats start) is no project.
    if let Some(folder) = picked.clone().filter(|_| purpose.is_none()) {
        hive.with_state(move |state| state.picked_folder(&folder))
            .await?;
    }
    Ok(picked)
}

/// Reads what a session's transcript gained since the last read and sends it as `session-grew`:
/// the chat asks every second while a session live in another window is in view and Hive has
/// focus, so its read-only view follows the file (spec D9). A size check when nothing grew. A read
/// of the session already under way takes this one on, and this answers at once.
#[tauri::command]
pub async fn follow_session(app: AppHandle, hive: Hold<'_>, session: String) -> Result<(), String> {
    crate::engine::follow(&app, &hive, session).await;
    Ok(())
}

/// The page shows the question `close-asked` asks for, so the shell need not (7b.53).
#[tauri::command]
pub fn close_shown() {
    crate::page_health::close_shown();
}

/// Closes Hive once the user has agreed to stop what runs (`close-asked`), its processes ended
/// first (item 252).
#[tauri::command]
pub fn quit(app: AppHandle) {
    crate::hive::close(&app);
}

/// Where Hive keeps its files, and whether Make portable is offered (7b.46).
#[tauri::command]
pub fn home_info() -> Option<hive_core::home::HomeInfo> {
    crate::home::info()
}

/// Settings' Make portable (7b.46): checked, then Hive closes, copies its folder beside the exe
/// and starts again on it. An error leaves everything as it was.
#[tauri::command]
pub fn make_portable(app: AppHandle) -> Result<(), String> {
    crate::hive::make_portable(&app)
}
