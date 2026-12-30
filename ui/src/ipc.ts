// The IPC surface between the UI and Hive's shell: one typed function per command and one
// subscription per event, over core's generated types. Tests and the browser preview swap in a
// fake with `setIpc`.

import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  InboxMessage,
  LinePlace,
  AgyChoices,
  AutoCompact,
  RailRecent,
  Unasked,
  HomeInfo,
  AgyUsage,
  CodexModels,
  ModelChoice,
  GitAct,
  GitBranch,
  GitCommit,
  GitCommitDetail,
  GitDiff,
  GitRemoval,
  GitStatus,
  GitTag,
  GitWorktree,
  CallRecord,
  Cell,
  Change,
  Choice,
  CliStatus,
  ContextBreakdown,
  Counters,
  Focus,
  LinkClick,
  SiteAnswer,
  LiveState,
  Outgoing,
  Overview,
  Payload,
  PayloadRef,
  Placement,
  PlanUsage,
  CodexUsage,
  SessionFacts,
  SessionPage,
  Settings,
  TabsView,
  SkillView,
  Streams,
  Target,
  TerminalInfo,
  TaskOutput,
  TextDelta,
  ToolCall,
  Whereabouts,
  ProjectCommand,
  ProjectNotes,
  TaskList,
  OpenCount,
  Features,
  UserChange,
  UserMessage,
  Search, SessionsMoved, ClaudeMd, ClaudeMdKind, EditorState, Skill, SkillFile, SkillsHeld, AgentEntry, AgentFile, AgentsHeld, SavedFile, FileShown, SentNow, FolderList, ProjectSpends, UsageGoal, UsageLimits, PeriodSpend, SpendLimits,
  ToolDetail,
  ElicitReply,
} from "./generated/core";
import type { ToolGroup } from "./generated/core";

/**
 * The `close-asked` event: what closing Hive now would stop that the user should agree to. A turn
 * running or a card waiting in a session, Remote Control on for one (closing ends its remote
 * session), and the projects whose terminal runs a command.
 */
/** Where the preview pane goes, in the window's CSS pixels. */
/** What Save does with a local server's key (item 258): keeps the one saved, replaces it, or removes it. */
export type KeyChange = { kind: "keep" } | { kind: "set"; key: string } | { kind: "remove" };

export type PreviewRect = { x: number; y: number; width: number; height: number };

/** A page as markdown (7b.47, t679): the page script's `markdownView`. */
export interface PageMarkdown {
  url: string;
  title: string;
  markdown: string;
  /** Whether the page ran past the most that is read. */
  cut: boolean;
  heads: { id: string; level: number; text: string }[];
}

export type CloseAsked = { sessions: boolean; remote: boolean; terminals: string[]; unsaved: boolean };

/** A project's notes as they now read, after the user accepted a session's proposal (Phase 7b.7). */
export type NotesChanged = { project: string; notes: ProjectNotes };
/** A project's task list as a session's tool left it (7b.33). */
export type TasksChanged = { project: string; list: TaskList };

/** Takes a terminal's output, in order, as it is read. */
export type TerminalOutput = (bytes: Uint8Array) => void;

/** The `session-history` event: a session's whole file has been read, or reading it failed. */
export type HistoryEvent = { session: string; error: string | null };

/**
 * The `session-grew` event: rows read from a session's transcript as the CLI wrote it, or the
 * session's last page when the read opened it (its transcript had just appeared).
 */
export type GrewEvent = {
  session: string;
  changes: Change[];
  opened: SessionPage | null;
  error: string | null;
};

export type Unsubscribe = () => void;

/** The `session-renamed` event (7b.29): what was under `from` is under `to` from now. */
export type Renamed = { from: string; to: string };

export interface Ipc {
  overview(): Promise<Overview>;
  cliStatus(): Promise<CliStatus>;
  counters(): Promise<Counters>;
  place(key: string, cell: Cell): Promise<Overview>;
  /** Moves a region by `offset` with the tiles on it; refused when it would land on another region or a tile off it. */
  moveRegion(id: string, offset: Cell): Promise<Overview>;
  setHidden(key: string, hidden: boolean): Promise<Overview>;
  setPinned(key: string, pinned: boolean): Promise<Overview>;
  /** Moves a pinned project before another pinned one, or after the others with `null`. */
  movePin(key: string, before: string | null): Promise<Overview>;
  /** The groups of the chat's rail (item 197). */
  createGroup(name: string): Promise<Overview>;
  renameGroup(id: string, name: string): Promise<Overview>;
  deleteGroup(id: string): Promise<Overview>;
  /** Puts a project in a group, a region's moving its tile there, or out of its group with null. */
  setGroup(key: string, group: string | null): Promise<Overview>;
  foldGroup(id: string, folded: boolean): Promise<Overview>;
  createRegion(name: string, cells: Cell[]): Promise<Overview>;
  updateRegion(id: string, name: string | null, cells: Cell[] | null): Promise<Overview>;
  deleteRegion(id: string): Promise<Overview>;
  tidy(): Promise<Overview>;
  openSession(session: string): Promise<SessionPage>;
  earlier(session: string, before: number): Promise<SessionPage>;
  /** The last `count` items: the window shown, fetched again once the history is read. */
  latest(session: string, count: number): Promise<SessionPage>;
  payload(session: string, source: PayloadRef): Promise<Payload>;
  /** The whole patch an edit's row heads; `source` is its result's preview source. */
  patch(session: string, source: PayloadRef): Promise<string[]>;
  /** What an open session's history says beside its rows: the right panel's facts. */
  facts(session: string): Promise<SessionFacts>;
  /** An open session's edits to one of its changed files, in session order. */
  fileEdits(session: string, path: string): Promise<ToolCall[]>;
  /** The transcript of the subagent a session's call `job` started, whole, under its own id. */
  openAgent(session: string, job: string): Promise<SessionPage>;
  /**
   * What a session's Skill call `job` ran: its fork's transcript, or its turn's rows from item
   * position `from` on (every one when `from` is null).
   */
  openSkill(session: string, job: string, from: number | null): Promise<SkillView>;
  /** What a forked skill's fork reported (item 196): its findings, or none. */
  skillFindings(session: string, job: string): Promise<ToolDetail | null>;
  /** A session's background task's output, from byte `from`, or its end when `from` is null. */
  taskOutput(session: string, task: string, from: number | null): Promise<TaskOutput>;
  /** The programs on PATH, lowercase without their endings (item 232); `missed` lists PATH again, at most once a minute. */
  pathPrograms(missed: boolean): Promise<string[]>;
  /** The git pane (item 255): each a run of the user's own git in the repository holding project folder `root`, or in `worktree`, another of its worktrees (7b.50). */
  gitStatus(root: string, worktree?: string | null): Promise<GitStatus | null>;
  /** `oldPath` is a rename's old path, without which git shows the file as added whole. */
  gitDiff(root: string, path: string, staged: boolean, untracked: boolean, oldPath: string | null, worktree?: string | null): Promise<GitDiff>;
  gitLog(root: string, worktree?: string | null): Promise<GitCommit[]>;
  gitCommitDetail(root: string, sha: string, worktree?: string | null): Promise<GitCommitDetail>;
  gitCommitDiff(root: string, sha: string, path: string, worktree?: string | null): Promise<GitDiff>;
  gitBranches(root: string): Promise<GitBranch[]>;
  /** The repository's worktrees, with how much changed in each. */
  gitWorktrees(root: string): Promise<GitWorktree[]>;
  /** What removing the worktree at `path` deletes; rejects with why it may not go. */
  gitRemoval(root: string, path: string): Promise<GitRemoval>;
  gitTags(root: string): Promise<GitTag[]>;
  /** What the user clicked; answers what git said. */
  gitAct(root: string, act: GitAct, worktree?: string | null): Promise<string>;
  /** What Hive remembers across restarts. */
  settings(): Promise<Settings>;
  /** Remembers the tool calls timeline's zoom, in pixels a second. */
  setTimelineZoom(px: number): Promise<Settings>;
  setRailOpen(open: boolean): Promise<Settings>;
  setRailRecent(recent: RailRecent): Promise<Settings>;
  setAgentsUnasked(project: string, unasked: Unasked | null): Promise<Settings>;
  /** Hides or shows a project's sub-projects in the rail (7b.34). */
  setSubprojectsHidden(key: string, hidden: boolean): Promise<Settings>;
  /** Whether the Tasks pane shows finished phases (7b.34). */
  setTasksFinishedShown(shown: boolean): Promise<Settings>;
  setShowThinking(show: boolean): Promise<Settings>;
  setToolFolds(project: string, session: string, fold: boolean): Promise<Settings>;
  setShowHiveMessages(show: boolean): Promise<Settings>;
  setCompactBanner(on: boolean): Promise<Settings>;
  setPromptSuggestions(on: boolean): Promise<Settings>;
  setAutoCompact(auto: AutoCompact): Promise<Settings>;
  setFeatures(features: Features): Promise<Settings>;
  /** The user's notes on every project, by key. */
  notes(): Promise<Record<string, ProjectNotes>>;
  /** A project's task list (7b.33). */
  tasks(key: string): Promise<TaskList>;
  /** How many items are still to do in each project's list that has any. */
  taskCounts(): Promise<Record<string, OpenCount>>;
  /** The messages sessions left the user (7b.52): the open ones, newest first; so each answers. */
  inbox(): Promise<InboxMessage[]>;
  /** The pane is in front of the user: every open one is read. */
  readInbox(): Promise<InboxMessage[]>;
  /** The user answered or dismissed one. */
  closeInbox(id: string, answered: boolean): Promise<InboxMessage[]>;
  /** Where an open session's chat stood at a time, for a message's place in it. */
  locateTime(session: string, atMs: number): Promise<LinePlace | null>;
  /** The user's change to a project's task list: the list after it. */
  changeTasks(key: string, change: UserChange): Promise<TaskList>;
  /** Replaces a project's notes and wiki link (empty for none); refused for a link that is not http or https. */
  setNotes(key: string, text: string, link: string): Promise<ProjectNotes>;
  /** A project's repository link, an http or https address or "" for none (item 204). */
  setRepo(key: string, repo: string): Promise<ProjectNotes>;
  /** Whether a project's repository link is on a GitLab server its address does not name (7b.47, t634). */
  setRepoGitlab(key: string, on: boolean): Promise<ProjectNotes>;
  /** The page the project's folder names as its `origin` remote, read on the user's ask. */
  repoSuggestion(key: string): Promise<string | null>;
  /** Replaces a project's commands and whether Run in terminal presses Enter (Phase 7b.7). */
  setCommands(key: string, commands: ProjectCommand[], pressEnter: boolean): Promise<ProjectNotes>;
  /** Every match of `query` in an open session, as far as it has been read. */
  search(session: string, query: string): Promise<Search>;
  /** An open session's items from `from` up to `before`, with a few above: a jump to a match far above. */
  backTo(session: string, from: number, before: number): Promise<SessionPage>;
  /** The messages the user typed and sent in an open session (Phase 7b.7): what Up, List and Down step through. */
  userMessages(session: string): Promise<UserMessage[]>;
  /** The ids of the user's messages whose whole text holds `query` (7b.31). */
  userMessagesMatching(session: string, query: string): Promise<string[]>;
  /** An open session's tool calls, slim: its table and timeline. */
  toolCalls(session: string): Promise<CallRecord[]>;
  /** One tool call of an open session, whole: the inspector's. */
  toolCall(session: string, call: string): Promise<ToolCall>;
  /** A shell's stdout and stderr apart; `source` is its result's preview source. */
  shellStreams(session: string, source: PayloadRef): Promise<Streams | null>;
  /** Opens a link in the user's browser; the shell refuses anything but http, https and mailto. */
  openLink(url: string): Promise<void>;
  /** Every live session's state, for a UI that has just loaded. */
  liveStates(): Promise<LiveState[]>;
  /** Starts the session's process unless one runs (the composer got focus). */
  warm(target: Target): Promise<void>;
  /** Restart session (7b.47, t659): the process ends, and a new one starts once the old has exited. */
  restartSession(target: Target): Promise<void>;
  /**
   * The models a new session may start on in Codex (7b.29): since 7b.31 from Codex's own cache, or
   * the list a Codex session's process read this run (`onCodexModels`); rejects with why when there
   * is none (no cache on this machine, say).
   */
  codexModels(): Promise<CodexModels>;
  /** Claude's models from Claude Code's model catalog (7b.31), for the picker before a process is warm. */
  claudeModels(): Promise<ModelChoice[]>;
  /** Whether the `codex` Hive runs is on this machine (7b.30), found as a start would find it. */
  codexInstalled(): Promise<boolean>;
  /** Whether the `agy` Hive runs is on this machine (7b.38), found as a start would find it. */
  agyInstalled(): Promise<boolean>;
  /**
   * Antigravity's model, thinking and mode lists as the newest session read them (7b.38), kept in
   * Hive's own file; empty until a session has opened.
   */
  agyChoices(): Promise<AgyChoices>;
  /**
   * An image agy made for Antigravity session `session`, by its file's name, as a `data:` address
   * (the spec's amendment of 2026-12-03); rejects with why for any other file.
   */
  agyImage(session: string, name: string): Promise<string>;
  /**
   * Load again (7b.39): lets go of an Antigravity session's rows, so its next start replays agy's
   * own record; rejects with why while its process runs.
   */
  agyLoadAgain(session: string): Promise<void>;
  /** Remove from Hive on an Antigravity session (2026-12-04): off Hive's list, its copy to the Recycle Bin. */
  agyRemove(session: string): Promise<SessionsMoved>;
  /** Antigravity's last usage read (7b.39), kept across restarts; null before the first. */
  agyUsage(): Promise<AgyUsage | null>;
  /** Sends a message, starting or resuming the session's process first if none runs. */
  /** `pastLimit`: the user's Send anyway past a hard stop of their own (7b.51). */
  send(target: Target, message: Outgoing, pastLimit?: boolean): Promise<void>;
  /** Why a message to the session asks first: a hard stop of the user's is reached (7b.51). */
  pastLimit(target: Target): Promise<string | null>;
  answer(session: string, requestId: string, choice: Choice): Promise<void>;
  /** Stops the running turn. */
  interrupt(session: string): Promise<void>;
  /** The Windows build Hive runs on, for the terminals (item 257); null off Windows or unknown. */
  windowsBuild(): Promise<number | null>;
  /** Withdraws a message waiting behind the running turn (item 256): true once withdrawn, false when the turn already took it in. */
  cancelQueued(session: string, message: string): Promise<boolean>;
  /** Send now on a message waiting behind the running turn (item 256): the turn stops and the message is answered at once. */
  sendNow(session: string, message: string): Promise<void>;
  setModel(session: string, model: string): Promise<void>;
  setEffort(session: string, level: string): Promise<void>;
  /**
   * Asks the session's running process what fills its context; the answer comes as
   * `onContext`. Refused when no process runs: reading never starts one.
   */
  readContext(session: string): Promise<void>;
  /** Turns Remote Control on (listed on claude.ai as `name`) or off; refused with no process running. */
  setRemoteControl(session: string, enabled: boolean, name: string | null): Promise<void>;
  setMode(session: string, mode: string): Promise<void>;
  stopSession(session: string): Promise<void>;
  /** Where the session is live: one live elsewhere opens read-only, with Fork. */
  whereabouts(session: string): Promise<Whereabouts>;
  /**
   * Reads what a session's transcript gained; the rows come as `session-grew`. For a session
   * live in another window, whose view follows its file.
   */
  followSession(session: string): Promise<void>;
  /**
   * A project's Focus view: its shown sessions, where each sits, and what each one's transcript
   * says (a session's last page is read the first time).
   */
  focus(project: string): Promise<Focus>;
  /** Moves a session in its project's Focus view; one on `cell` takes its place. */
  placeSession(project: string, session: string, cell: Cell): Promise<Placement>;
  /** A set of projects' Focus view (item 207); `group` is the rail's group the set is, if any. */
  focusSet(projects: string[], group: string | null): Promise<Focus>;
  placeSetSession(projects: string[], group: string | null, session: string, cell: Cell): Promise<Placement>;
  /** Asks the user for a project folder; `null` when cancelled. */
  /** A folder from the picker: for Add project, or ("default") the folder Add project opens in. */
  pickFolder(purpose?: "default" | "chat"): Promise<string | null>;
  setChatFont(family: string | null, size: number | null): Promise<Settings>;
  setChatGround(colour: string | null): Promise<Settings>;
  setProjectFolder(folder: string | null): Promise<Settings>;
  /** The folder new chats start in (7b.40), one that exists; `null` for the default. */
  setChatFolder(folder: string | null): Promise<Overview>;
  /** The terminal dock's combination (Phase 7b.6); `null` for Ctrl+`. */
  setTerminalKey(combo: string | null): Promise<Settings>;
  /** The composer's height as dragged, in pixels; `null` for its default. */
  setComposerHeight(px: number | null): Promise<Settings>;
  setPreviewWidth(share: number | null): Promise<Settings>;
  /** The right panel's width as dragged, in pixels; `null` for its default. */
  setRightPanelWidth(px: number | null): Promise<Settings>;
  setFilePaneHeight(px: number | null): Promise<Settings>;
  setChatWidth(share: number | null): Promise<Settings>;
  setCompactAt(tokens: number | null): Promise<Settings>;
  /** For how many minutes an ended subagent keeps its tab in the active agents pane (item 238). */
  setAgentsRecent(minutes: number | null): Promise<Settings>;
  setUsageGoal(goal: UsageGoal | null): Promise<Settings>;
  setUsageLimits(limits: UsageLimits): Promise<Settings>;
  /** Flashes the taskbar for a notice, unless the window has the focus. */
  flashWindow(): Promise<void>;
  /** What a project's editor now holds, so a session's tools read what the user sees; null as it closes. */
  claudeMdEditor(project: string, editor: EditorState | null): Promise<void>;
  claudeMdRead(kind: ClaudeMdKind, root: string | null): Promise<ClaudeMd>;
  /** The user's Save; refused when the file changed since `version` was read. */
  claudeMdSave(kind: ClaudeMdKind, root: string | null, text: string, version: string | null): Promise<ClaudeMd>;
  skillsEditor(project: string, held: SkillsHeld | null): Promise<void>;
  skillsList(root: string | null): Promise<Skill[]>;
  skillRead(file: SkillFile, root: string | null): Promise<ClaudeMd>;
  /** The user's Save in the skills editor; only it writes a skill's file (item 176). */
  skillSave(file: SkillFile, root: string | null, text: string, version: string | null): Promise<ClaudeMd>;
  /** What a project's sessions have spent, by the CLI's figures in their transcripts. */
  projectSpend(project: string): Promise<ProjectSpends>;
  /** Every session's spend since a time, for the spend limits (item 211). */
  spendSince(sinceMs: number): Promise<PeriodSpend>;
  setSpendLimits(limits: SpendLimits): Promise<Settings>;
  /** One folder of a project; `relative` is empty for the project's own. */
  listFolder(root: string, relative: string): Promise<FolderList>;
  /** One file of a project, read-only. */
  readFile(root: string, relative: string): Promise<FileShown>;
  /** The file pane's writes (item 220), each the user's own act, in a listed project's folder only. */
  makeFolder(root: string, parent: string, name: string): Promise<string>;
  renameEntry(root: string, relative: string, name: string): Promise<string>;
  moveEntry(root: string, relative: string, into: string): Promise<string>;
  /** To the Recycle Bin. */
  deleteEntries(root: string, relatives: string[]): Promise<void>;
  saveFile(root: string, relative: string, text: string, version: string): Promise<FileShown>;
  /** Shows a project's file or folder in Explorer; an empty `relative` is the project's own. */
  revealInExplorer(root: string, relative: string): Promise<void>;
  /** What is at each path a session sent the user now (7b.52), in the order asked. */
  sentFiles(paths: string[]): Promise<SentNow[]>;
  /** A sent picture, as a `data:` address. */
  sentPicture(path: string): Promise<string>;
  /** A sent text file, from its start. */
  sentText(path: string): Promise<FileShown>;
  /** Shows a sent file in Explorer. */
  revealSent(path: string): Promise<void>;
  setArtifacts(on: boolean): Promise<Settings>;
  /** Turns the task lists on or off (7b.33). */
  setTaskLists(on: boolean): Promise<Settings>;
  setOptimizePrompt(prompt: string | null): Promise<Settings>;
  /** What a handoff asks (item 266); `null` is the default. */
  setHandoffPrompt(prompt: string | null): Promise<Settings>;
  setSessionDefaults(model: string | null, effort: string | null): Promise<Settings>;
  /** The permission mode a new session starts in, `null` for the CLI's (item 210). */
  setDefaultMode(mode: string | null): Promise<Settings>;
  setSubTabs(key: string, shown: boolean): Promise<Settings>;
  thirdPartyNotices(): Promise<string>;
  /** Every tool Hive serves its sessions, for Settings' Hive's tools (2026-12-19). */
  toolCatalog(): Promise<ToolGroup[]>;
  dismissNotice(notice: string): Promise<Overview>;
  /** Where a plain click on a chat link opens it. */
  setLinkClick(click: LinkClick): Promise<Settings>;
  installedFonts(): Promise<string[]>;
  /** A project's preview tabs (Phase 7b.8, item 52). */
  previewTabs(project: string): Promise<TabsView>;
  /** Opens a preview tab at `url` (empty for none yet), showing it when `show`; refused at the cap. */
  previewOpenTab(project: string, url: string, show: boolean): Promise<{ tab: number; tabs: TabsView }>;
  /** Closes a preview tab and its page. */
  previewCloseTab(project: string, tab: number): Promise<TabsView>;
  previewSwitchTab(project: string, tab: number): Promise<TabsView>;
  /** Keeps a tab's address: the user's Go, or where its page loaded. */
  previewTabUrl(project: string, tab: number, url: string): Promise<TabsView>;
  /** How many preview tabs a project may hold (1 to 20). */
  setPreviewTabCap(cap: number): Promise<Settings>;
  /**
   * Shows a tab's page over `at` (the window's CSS pixels), made at `url` on first use, and hides
   * every other; with `go`, takes it to `url` unless it is there or on its way, and otherwise only
   * shows it, where it is (7b.6 re-review RR4). Answers whether a load of `url` is to come.
   */
  previewShow(project: string, tab: number, url: string, at: PreviewRect, go: boolean): Promise<boolean>;
  previewPlace(project: string, tab: number, at: PreviewRect): Promise<void>;
  /** Hides `project`'s pages, keeping them: a session's calls still reach them. */
  previewHide(project: string): Promise<void>;
  /** Closes `project`'s pages (the pane's close button), keeping its tabs. */
  previewClose(project: string): Promise<void>;
  previewGo(project: string, tab: number, to: "back" | "forward" | "reload"): Promise<void>;
  /** A tab's page as markdown, as a session's markdown read gets it, and its headings (7b.47, t679). */
  previewMarkdown(project: string, tab: number): Promise<PageMarkdown>;
  /**
   * The address a tab's page starts loading, each time it does, with the address the shell last
   * asked that page to load (7b.6 review finding 5): a load that came of an earlier ask, or of
   * none, says so.
   */
  onPreviewUrl(handler: (project: string, tab: number, url: string, asked: string | null) => void): Promise<Unsubscribe>;
  /** A session's preview call took a tab's page to `url` (Phase 7b.6). */
  onPreviewDriven(handler: (project: string, tab: number, url: string) => void): Promise<Unsubscribe>;
  /** The shell changed a project's tabs (a session's call); `reveal`, the call was switch_tab. */
  onPreviewTabs(handler: (project: string, tabs: TabsView, reveal: boolean) => void): Promise<Unsubscribe>;
  /** A tab's page's title changed (Phase 7b.8). */
  onPreviewTitle(handler: (project: string, tab: number, title: string) => void): Promise<Unsubscribe>;
  /** A tab's page size a session asked for (7b.37), or none since a reset. */
  onPreviewViewport(handler: (project: string, tab: number, size: { width: number; height: number } | null) => void): Promise<Unsubscribe>;
  /** Resets a tab's page size to the pane's own (7b.37). */
  previewViewportReset(project: string, tab: number): Promise<void>;
  /** The user's word on a preview site card. */
  answerSite(session: string, requestId: string, answer: SiteAnswer): Promise<void>;
  /** The user's word on an agent card (item 264). */
  answerAgent(session: string, requestId: string, answer: SiteAnswer): Promise<void>;
  /** Lets a session's agent starts go without a card, kept across restarts, or takes it back. */
  setAgentSession(session: string, on: boolean): Promise<Settings>;
  /**
   * The user's Accept or Decline on a proposal card (Phase 7b.7): refused, with nothing written,
   * when the notes changed since the session proposed it. A change arrives as `onNotes`.
   */
  /** `save`: Accept & Save on a CLAUDE.md's, a skill's or an agent's card (7b.36). */
  answerProposal(session: string, requestId: string, accept: boolean, save?: boolean): Promise<void>;
  /** The user's answer to an MCP server's question (7b.35). */
  answerElicitation(session: string, requestId: string, reply: ElicitReply): Promise<void>;
  /** A project's notes changed as the user accepted a session's proposal (Phase 7b.7). */
  onNotes(handler: (change: NotesChanged) => void): Promise<Unsubscribe>;
  /** A session's task tool changed a project's list (7b.33). */
  onTasks(handler: (change: TasksChanged) => void): Promise<Unsubscribe>;
  /** A session left the user a message, or changed one (7b.52): the open ones now. */
  onInbox(handler: (open: InboxMessage[]) => void): Promise<Unsubscribe>;
  /** The user accepted a session's change to a CLAUDE.md: the text the editor is to hold, unsaved. */
  onClaudeMdEdit(handler: (edit: { project: string; file: ClaudeMdKind; text: string }) => void): Promise<Unsubscribe>;
  onSkillEdit(handler: (edit: { project: string; file: SkillFile; text: string }) => void): Promise<Unsubscribe>;
  /** An agent's change or a new agent the user accepted on a card (item 206). */
  onAgentEdit(handler: (edit: { project: string; file: AgentFile; text: string }) => void): Promise<Unsubscribe>;
  /** The user's Accept & Save wrote a session's change to a file (7b.36). */
  onInstructionsSaved(handler: (saved: { project: string; saved: SavedFile }) => void): Promise<Unsubscribe>;
  agentsList(root: string | null): Promise<AgentEntry[]>;
  agentRead(file: AgentFile, root: string | null): Promise<ClaudeMd>;
  /** The user's Save: an existing agent's file as read (`version`), or a new agent (`version` null). */
  agentSave(file: AgentFile, root: string | null, text: string, version: string | null): Promise<ClaudeMd>;
  agentsEditor(project: string, held: AgentsHeld | null): Promise<void>;
  /** Lets a session's preview open any host but a closed site, kept across restarts, or takes it back (7b.6 review). */
  setOpenSite(session: string, open: boolean): Promise<Settings>;
  /** Folds or unfolds part of the chat's right panel in a project (Phase 7b.7). */
  setFolded(key: string, part: string, folded: boolean): Promise<Settings>;
  /** A project's pinned session tabs, the whole list in the strip's order (Phase 7b.8, item 46). */
  setSessionPins(key: string, sessions: string[]): Promise<Settings>;
  /** Hides or shows a session's tab in a project (item 47); hiding unpins it. */
  setSessionHidden(key: string, session: string, hidden: boolean): Promise<Settings>;
  deleteSessions(key: string, sessions: string[]): Promise<SessionsMoved>;
  setAlias(key: string, alias: string | null): Promise<Overview>;
  setParent(key: string, parent: string | null): Promise<Overview>;
  /** The close question is drawn, so the shell need not ask it in a box of its own (7b.53). */
  closeShown(): Promise<void>;
  /** Closes Hive, after the user agreed to stop what runs. */
  quit(): Promise<void>;
  /** Where Hive keeps its files, and whether Make portable is offered (7b.46). */
  homeInfo(): Promise<HomeInfo | null>;
  /** Settings' Make portable (7b.46): Hive closes, copies its folder beside the exe and starts again. */
  makePortable(): Promise<void>;
  /**
   * Starts a project's terminal in `cwd` (the user asked: a view switch never starts one); its
   * output goes to `output`. Refused while one runs; an ended one is replaced.
   */
  /** `shell` names one of `terminalShells` (item 243); null is the default. */
  terminalStart(project: string, tab: number, shell: string | null, cwd: string, cols: number, rows: number, output: TerminalOutput): Promise<void>;
  /** The shells a tab may run on this machine, the default first (item 243). */
  terminalShells(): Promise<import("./generated/core").ShellChoice[]>;
  setDefaultShell(shell: string | null): Promise<Settings>;
  /**
   * Sends a terminal's output, from what the shell kept, to `output` instead (after a reload);
   * answers how many bytes of kept output it replayed first.
   */
  terminalAttach(project: string, tab: number, output: TerminalOutput): Promise<number>;
  /** Types into a terminal; one write at a time, so input keeps its order. */
  terminalWrite(project: string, tab: number, data: string): Promise<void>;
  /** Types for the user's Run: in place of a line left unsent at the prompt (core's `run`). */
  terminalRun(project: string, tab: number, data: string): Promise<void>;
  terminalResize(project: string, tab: number, cols: number, rows: number): Promise<void>;
  /** Ends a terminal and the console programs running in it. */
  terminalEnd(project: string, tab: number): Promise<void>;
  /** Closes a terminal tab: ends it as terminalEnd does, then core forgets it (item 233). */
  terminalClose(project: string, tab: number): Promise<void>;
  /** Whether a tab's shell runs a command, which closing it would end (item 233). */
  terminalBusy(project: string, tab: number): Promise<boolean>;
  /** Every terminal of this run, for a UI that has just loaded. */
  terminals(): Promise<TerminalInfo[]>;
  /**
   * Each subscription resolves once the listener is registered: an event sent before then is
   * lost, so a snapshot fetched after it is the first state the UI can trust.
   */
  onOverview(handler: (overview: Overview) => void): Promise<Unsubscribe>;
  onCliStatus(handler: (status: CliStatus) => void): Promise<Unsubscribe>;
  onHistory(handler: (event: HistoryEvent) => void): Promise<Unsubscribe>;
  onLive(handler: (state: LiveState) => void): Promise<Unsubscribe>;
  /** A new Codex session's draft became the thread Codex named (7b.29), before the thread's first state. */
  onRenamed(handler: (renamed: Renamed) => void): Promise<Unsubscribe>;
  onText(handler: (delta: TextDelta) => void): Promise<Unsubscribe>;
  onGrew(handler: (event: GrewEvent) => void): Promise<Unsubscribe>;
  /** The user asked to close Hive while a turn ran, a card waited, Remote Control was on or a terminal ran a command. */
  onCloseAsked(handler: (asked: CloseAsked) => void): Promise<Unsubscribe>;
  /** A terminal started or ended. */
  onTerminalState(handler: (info: TerminalInfo) => void): Promise<Unsubscribe>;
  /** A hive:// link was followed (item 244): `takeLinks` has it. */
  onLink(handler: () => void): Promise<Unsubscribe>;
  /** The hive:// links followed since last asked, each placed in its project when it is here. */
  takeLinks(): Promise<import("./generated/core").Followed[]>;
  /** A hive:// link from the chat, read and placed as a followed one is. */
  readLink(text: string): Promise<import("./generated/core").Followed>;
  /** Where a line of an open session shows; its history is read whole first. */
  locateLine(session: string, uuid: string): Promise<LinePlace | null>;
  /** hive:// links on (the scheme's key written for this program) or off (taken away). */
  setHiveLinks(on: boolean): Promise<Settings>;
  /** The program hive:// links start, when registered. */
  hiveLinksProgram(): Promise<string | null>;
  /** Hive's own version, as its program was built (the Settings page's About). */
  hiveVersion(): Promise<string>;
  /** Saves a local model server, its key kept, replaced or removed (item 258). */
  saveLocalServer(server: import("./generated/core").LocalServer, key: KeyChange): Promise<Settings>;
  /** Removes a local server and its key; its sessions' records stay, so they are refused, never resumed on the login. */
  removeLocalServer(id: string): Promise<Settings>;
  /** Whether a local server has a key saved; the key itself never comes back. */
  localKeySaved(id: string): Promise<boolean>;
  /** Asks a saved server one question through Claude Code: its reply, or rejects with why not. */
  testLocalServer(id: string): Promise<string>;
  /** Picks the local server that explains commands (7b.50), or none. */
  setExplainServer(id: string | null): Promise<Settings>;
  /** Has that server explain `command`; `ask` is the page's own number for it, which cancels it. */
  explainCommand(ask: number, shell: string | null, command: string): Promise<string>;
  cancelExplain(ask: number): Promise<void>;
  /** A process Hive runs reported the plan's usage limits. */
  onPlanUsage(handler: (usage: PlanUsage) => void): Promise<Unsubscribe>;
  /** Codex's limits on the ChatGPT plan, as a Codex process reported them (7b.30). */
  onCodexUsage(handler: (usage: CodexUsage) => void): Promise<Unsubscribe>;
  /** A Codex session's process listed Codex's models (7b.31): the picker's Codex list from now on. */
  onCodexModels(handler: (models: CodexModels) => void): Promise<Unsubscribe>;
  /** An Antigravity session read agy's lists (7b.38): the pickers' from now on. */
  onAgyChoices(handler: (choices: AgyChoices) => void): Promise<Unsubscribe>;
  /** A usage read of Antigravity's (7b.39): the top bar's from now on. */
  onAgyUsage(handler: (usage: AgyUsage) => void): Promise<Unsubscribe>;
  /** A session's process said what fills its context, as `readContext` asked. */
  onContext(handler: (breakdown: ContextBreakdown) => void): Promise<Unsubscribe>;
}

/** A channel that hands each raw message (an `ArrayBuffer`) to `output` as bytes. */
function outputChannel(output: TerminalOutput): Channel<ArrayBuffer> {
  const channel = new Channel<ArrayBuffer>();
  channel.onmessage = (buffer) => output(new Uint8Array(buffer));
  return channel;
}

function subscribe<T>(event: string, handler: (payload: T) => void): Promise<Unsubscribe> {
  return listen<T>(event, (e) => handler(e.payload));
}

export const tauriIpc: Ipc = {
  overview: () => invoke("overview"),
  cliStatus: () => invoke("cli_status"),
  counters: () => invoke("counters"),
  place: (key, cell) => invoke("place", { key, cell }),
  moveRegion: (id, offset) => invoke("move_region", { id, offset }),
  setHidden: (key, hidden) => invoke("set_hidden", { key, hidden }),
  setPinned: (key, pinned) => invoke("set_pinned", { key, pinned }),
  movePin: (key, before) => invoke("move_pin", { key, before }),
  createGroup: (name) => invoke("create_group", { name }),
  renameGroup: (id, name) => invoke("rename_group", { id, name }),
  deleteGroup: (id) => invoke("delete_group", { id }),
  setGroup: (key, group) => invoke("set_group", { key, group }),
  foldGroup: (id, folded) => invoke("fold_group", { id, folded }),
  createRegion: (name, cells) => invoke("create_region", { name, cells }),
  updateRegion: (id, name, cells) => invoke("update_region", { id, name, cells }),
  deleteRegion: (id) => invoke("delete_region", { id }),
  tidy: () => invoke("tidy"),
  openSession: (session) => invoke("open_session", { session }),
  earlier: (session, before) => invoke("earlier", { session, before }),
  latest: (session, count) => invoke("latest", { session, count }),
  payload: (session, source) => invoke("payload", { session, source }),
  patch: (session, source) => invoke("patch", { session, source }),
  facts: (session) => invoke("facts", { session }),
  fileEdits: (session, path) => invoke("file_edits", { session, path }),
  openAgent: (session, job) => invoke("open_agent", { session, job }),
  openSkill: (session, job, from) => invoke("open_skill", { session, job, from }),
  skillFindings: (session, job) => invoke("skill_findings", { session, job }),
  taskOutput: (session, task, from) => invoke("task_output", { session, task, from }),
  pathPrograms: (missed) => invoke("path_programs", { missed }),
  gitStatus: (root, worktree = null) => invoke("git_status", { root, worktree }),
  gitDiff: (root, path, staged, untracked, oldPath, worktree = null) => invoke("git_diff", { root, worktree, path, oldPath, staged, untracked }),
  gitLog: (root, worktree = null) => invoke("git_log", { root, worktree }),
  gitCommitDetail: (root, sha, worktree = null) => invoke("git_commit_detail", { root, worktree, sha }),
  gitCommitDiff: (root, sha, path, worktree = null) => invoke("git_commit_diff", { root, worktree, sha, path }),
  gitBranches: (root) => invoke("git_branches", { root }),
  gitWorktrees: (root) => invoke("git_worktrees", { root }),
  gitRemoval: (root, path) => invoke("git_removal", { root, path }),
  gitTags: (root) => invoke("git_tags", { root }),
  gitAct: (root, act, worktree = null) => invoke("git_act", { root, worktree, act }),
  settings: () => invoke("settings"),
  setTimelineZoom: (px) => invoke("set_timeline_zoom", { px }),
  setRailOpen: (open) => invoke("set_rail_open", { open }),
  setRailRecent: (recent) => invoke("set_rail_recent", { recent }),
  setAgentsUnasked: (project, unasked) => invoke("set_agents_unasked", { project, unasked }),
  setSubprojectsHidden: (key, hidden) => invoke("set_subprojects_hidden", { key, hidden }),
  setTasksFinishedShown: (shown) => invoke("set_tasks_finished_shown", { shown }),
  setShowThinking: (show) => invoke("set_show_thinking", { show }),
  setToolFolds: (project, session, fold) => invoke("set_tool_folds", { project, session, fold }),
  setShowHiveMessages: (show) => invoke("set_show_hive_messages", { show }),
  setCompactBanner: (on) => invoke("set_compact_banner", { on }),
  setPromptSuggestions: (on) => invoke("set_prompt_suggestions", { on }),
  setAutoCompact: (auto) => invoke("set_auto_compact", { auto }),
  setFeatures: (features) => invoke("set_features", { features }),
  notes: () => invoke("notes"),
  tasks: (key) => invoke("tasks", { key }),
  taskCounts: () => invoke("task_counts"),
  inbox: () => invoke("inbox"),
  readInbox: () => invoke("read_inbox"),
  closeInbox: (id, answered) => invoke("close_inbox", { id, answered }),
  locateTime: (session, atMs) => invoke("locate_time", { session, atMs }),
  changeTasks: (key, change) => invoke("change_tasks", { key, change }),
  setNotes: (key, text, link) => invoke("set_notes", { key, text, link }),
  setRepo: (key, repo) => invoke("set_repo", { key, repo }),
  setRepoGitlab: (key, on) => invoke("set_repo_gitlab", { key, on }),
  repoSuggestion: (key) => invoke("repo_suggestion", { key }),
  setCommands: (key, commands, pressEnter) => invoke("set_commands", { key, commands, pressEnter }),
  search: (session, query) => invoke("search", { session, query }),
  backTo: (session, from, before) => invoke("back_to", { session, from, before }),
  toolCalls: (session) => invoke("tool_calls", { session }),
  toolCall: (session, call) => invoke("tool_call", { session, call }),
  shellStreams: (session, source) => invoke("shell_streams", { session, source }),
  openLink: (url) => invoke("open_link", { url }),
  liveStates: () => invoke("live_states"),
  warm: (target) => invoke("warm", { target }),
  restartSession: (target) => invoke("restart_session", { target }),
  codexModels: () => invoke("codex_models"),
  claudeModels: () => invoke("claude_models"),
  codexInstalled: () => invoke("codex_installed"),
  agyInstalled: () => invoke("agy_installed"),
  agyChoices: () => invoke("agy_choices"),
  agyImage: (session, name) => invoke("agy_image", { session, name }),
  agyLoadAgain: (session) => invoke("agy_load_again", { session }),
  agyRemove: (session) => invoke("agy_remove", { session }),
  agyUsage: () => invoke("agy_usage"),
  send: (target, message, pastLimit = false) => invoke("send", { target, message, pastLimit }),
  pastLimit: (target) => invoke("past_limit", { target }),
  answer: (session, requestId, choice) => invoke("answer", { session, requestId, choice }),
  interrupt: (session) => invoke("interrupt", { session }),
  windowsBuild: () => invoke("windows_build"),
  cancelQueued: (session, message) => invoke("cancel_queued", { session, message }),
  sendNow: (session, message) => invoke("send_now", { session, message }),
  setModel: (session, model) => invoke("set_model", { session, model }),
  setEffort: (session, level) => invoke("set_effort", { session, level }),
  readContext: (session) => invoke("read_context", { session }),
  setRemoteControl: (session, enabled, name) => invoke("set_remote_control", { session, enabled, name }),
  setMode: (session, mode) => invoke("set_mode", { session, mode }),
  stopSession: (session) => invoke("stop_session", { session }),
  whereabouts: (session) => invoke("whereabouts", { session }),
  followSession: (session) => invoke("follow_session", { session }),
  focus: (project) => invoke("focus", { project }),
  placeSession: (project, session, cell) => invoke("place_session", { project, session, cell }),
  focusSet: (projects, group) => invoke("focus_set", { projects, group }),
  placeSetSession: (projects, group, session, cell) => invoke("place_set_session", { projects, group, session, cell }),
  pickFolder: (purpose) => invoke("pick_folder", { purpose: purpose ?? null }),
  setChatFont: (family, size) => invoke("set_chat_font", { family, size }),
  setChatGround: (colour) => invoke("set_chat_ground", { colour }),
  setProjectFolder: (folder) => invoke("set_project_folder", { folder }),
  setChatFolder: (folder) => invoke("set_chat_folder", { folder }),
  setTerminalKey: (combo) => invoke("set_terminal_key", { combo }),
  setComposerHeight: (px) => invoke("set_composer_height", { px }),
  setPreviewWidth: (share) => invoke("set_preview_width", { share }),
  setRightPanelWidth: (px) => invoke("set_right_panel_width", { px }),
  setFilePaneHeight: (px) => invoke("set_file_pane_height", { px }),
  setChatWidth: (share) => invoke("set_chat_width", { share }),
  setCompactAt: (tokens) => invoke("set_compact_at", { tokens }),
  setAgentsRecent: (minutes) => invoke("set_agents_recent", { minutes }),
  setUsageGoal: (goal) => invoke("set_usage_goal", { goal }),
  setUsageLimits: (limits) => invoke("set_usage_limits", { limits }),
  flashWindow: () => invoke("flash_window"),
  claudeMdEditor: (project, editor) => invoke("claude_md_editor", { project, editor }),
  claudeMdRead: (kind, root) => invoke("claude_md_read", { kind, root }),
  claudeMdSave: (kind, root, text, version) => invoke("claude_md_save", { kind, root, text, version }),
  skillsEditor: (project, held) => invoke("skills_editor", { project, held }),
  skillsList: (root) => invoke("skills_list", { root }),
  skillRead: (file, root) => invoke("skill_read", { file, root }),
  skillSave: (file, root, text, version) => invoke("skill_save", { file, root, text, version }),
  projectSpend: (project) => invoke("project_spend", { project }),
  spendSince: (sinceMs) => invoke("spend_since", { sinceMs }),
  setSpendLimits: (limits) => invoke("set_spend_limits", { limits }),
  listFolder: (root, relative) => invoke("list_folder", { root, relative }),
  readFile: (root, relative) => invoke("read_file", { root, relative }),
  makeFolder: (root, parent, name) => invoke("make_folder", { root, parent, name }),
  renameEntry: (root, relative, name) => invoke("rename_entry", { root, relative, name }),
  moveEntry: (root, relative, into) => invoke("move_entry", { root, relative, into }),
  deleteEntries: (root, relatives) => invoke("delete_entries", { root, relatives }),
  saveFile: (root, relative, text, version) => invoke("save_file", { root, relative, text, version }),
  revealInExplorer: (root, relative) => invoke("reveal_in_explorer", { root, relative }),
  sentFiles: (paths) => invoke("sent_files", { paths }),
  sentPicture: (path) => invoke("sent_picture", { path }),
  sentText: (path) => invoke("sent_text", { path }),
  revealSent: (path) => invoke("reveal_sent", { path }),
  setArtifacts: (on) => invoke("set_artifacts", { on }),
  setTaskLists: (on) => invoke("set_task_lists", { on }),
  setOptimizePrompt: (prompt) => invoke("set_optimize_prompt", { prompt }),
  setHandoffPrompt: (prompt) => invoke("set_handoff_prompt", { prompt }),
  setSessionDefaults: (model, effort) => invoke("set_session_defaults", { model, effort }),
  setDefaultMode: (mode) => invoke("set_default_mode", { mode }),
  setSubTabs: (key, shown) => invoke("set_sub_tabs", { key, shown }),
  thirdPartyNotices: () => invoke("third_party_notices"),
  toolCatalog: () => invoke("tool_catalog"),
  dismissNotice: (notice) => invoke("dismiss_notice", { notice }),
  setLinkClick: (click) => invoke("set_link_click", { click }),
  installedFonts: () => invoke("installed_fonts"),
  previewTabs: (project) => invoke("preview_tabs", { project }),
  previewOpenTab: (project, url, show) => invoke("preview_open_tab", { project, url, show }),
  previewCloseTab: (project, tab) => invoke("preview_close_tab", { project, tab }),
  previewSwitchTab: (project, tab) => invoke("preview_switch_tab", { project, tab }),
  previewTabUrl: (project, tab, url) => invoke("preview_tab_url", { project, tab, url }),
  setPreviewTabCap: (cap) => invoke("set_preview_tab_cap", { cap }),
  previewShow: (project, tab, url, at, go) => invoke("preview_show", { project, tab, url, at, go }),
  previewPlace: (project, tab, at) => invoke("preview_place", { project, tab, at }),
  previewHide: (project) => invoke("preview_hide", { project }),
  previewClose: (project) => invoke("preview_close", { project }),
  previewGo: (project, tab, to) => invoke("preview_go", { project, tab, to }),
  previewMarkdown: (project, tab) => invoke("preview_markdown", { project, tab }),
  onPreviewUrl: (handler) =>
    subscribe<{ project: string; tab: number; url: string; asked: string | null }>("preview-url", (e) =>
      handler(e.project, e.tab, e.url, e.asked),
    ),
  onPreviewDriven: (handler) =>
    subscribe<{ project: string; tab: number; url: string }>("preview-driven", (e) => handler(e.project, e.tab, e.url)),
  onPreviewTabs: (handler) =>
    subscribe<{ project: string; tabs: TabsView; reveal: boolean }>("preview-tabs", (e) => handler(e.project, e.tabs, e.reveal)),
  onPreviewTitle: (handler) =>
    subscribe<{ project: string; tab: number; title: string }>("preview-title", (e) => handler(e.project, e.tab, e.title)),
  onPreviewViewport: (handler) =>
    subscribe<{ project: string; tab: number; size: { width: number; height: number } | null }>("preview-viewport", (e) => handler(e.project, e.tab, e.size)),
  previewViewportReset: (project, tab) => invoke("preview_viewport_reset", { project, tab }),
  answerSite: (session, requestId, answer) => invoke("answer_site", { session, requestId, answer }),
  answerAgent: (session, requestId, answer) => invoke("answer_agent", { session, requestId, answer }),
  setAgentSession: (session, on) => invoke("set_agent_session", { session, on }),
  answerProposal: (session, requestId, accept, save = false) => invoke("answer_proposal", { session, requestId, accept, save }),
  answerElicitation: (session, requestId, reply) => invoke("answer_elicitation", { session, requestId, reply }),
  onNotes: (handler) => subscribe("notes-changed", handler),
  onTasks: (handler) => subscribe("tasks-changed", handler),
  onInbox: (handler) => subscribe("inbox-changed", handler),
  onClaudeMdEdit: (handler) => subscribe("claude-md-edit", handler),
  onSkillEdit: (handler) => subscribe("skill-edit", handler),
  onAgentEdit: (handler) => subscribe("agent-edit", handler),
  onInstructionsSaved: (handler) => subscribe("instructions-saved", handler),
  agentsList: (root) => invoke("agents_list", { root }),
  agentRead: (file, root) => invoke("agent_read", { file, root }),
  agentSave: (file, root, text, version) => invoke("agent_save", { file, root, text, version }),
  agentsEditor: (project, held) => invoke("agents_editor", { project, held }),
  setOpenSite: (session, open) => invoke("set_open_site", { session, open }),
  setFolded: (key, part, folded) => invoke("set_folded", { key, part, folded }),
  setSessionPins: (key, sessions) => invoke("set_session_pins", { key, sessions }),
  setSessionHidden: (key, session, hidden) => invoke("set_session_hidden", { key, session, hidden }),
  deleteSessions: (key, sessions) => invoke("delete_sessions", { key, sessions }),
  setAlias: (key, alias) => invoke("set_alias", { key, alias }),
  setParent: (key, parent) => invoke("set_parent", { key, parent }),
  userMessages: (session) => invoke("user_messages", { session }),
  userMessagesMatching: (session, query) => invoke("user_messages_matching", { session, query }),
  closeShown: () => invoke("close_shown"),
  quit: () => invoke("quit"),
  homeInfo: () => invoke("home_info"),
  makePortable: () => invoke("make_portable"),
  terminalStart: (project, tab, shell, cwd, cols, rows, output) =>
    invoke("terminal_start", { project, tab, shell, cwd, size: { cols, rows }, output: outputChannel(output) }),
  terminalShells: () => invoke("terminal_shells"),
  setDefaultShell: (shell) => invoke("set_default_shell", { shell }),
  terminalAttach: (project, tab, output) => invoke("terminal_attach", { project, tab, output: outputChannel(output) }),
  terminalWrite: (project, tab, data) => invoke("terminal_write", { project, tab, data }),
  terminalRun: (project, tab, data) => invoke("terminal_run", { project, tab, data }),
  terminalResize: (project, tab, cols, rows) => invoke("terminal_resize", { project, tab, cols, rows }),
  terminalEnd: (project, tab) => invoke("terminal_end", { project, tab }),
  terminalClose: (project, tab) => invoke("terminal_close", { project, tab }),
  terminalBusy: (project, tab) => invoke("terminal_busy", { project, tab }),
  terminals: () => invoke("terminals"),
  onOverview: (handler) => subscribe("overview", handler),
  onCliStatus: (handler) => subscribe("cli-status", handler),
  onHistory: (handler) => subscribe("session-history", handler),
  onLive: (handler) => subscribe("live-state", handler),
  onRenamed: (handler) => subscribe("session-renamed", handler),
  onPlanUsage: (handler) => subscribe("plan-usage", handler),
  onCodexUsage: (handler) => subscribe("codex-usage", handler),
  onCodexModels: (handler) => subscribe("codex-models", handler),
  onAgyChoices: (handler) => subscribe("agy-choices", handler),
  onAgyUsage: (handler) => subscribe("agy-usage", handler),
  onContext: (handler) => subscribe("context-usage", handler),
  onText: (handler) => subscribe("live-text", handler),
  onGrew: (handler) => subscribe("session-grew", handler),
  onCloseAsked: (handler) => subscribe("close-asked", handler),
  onTerminalState: (handler) => subscribe("terminal-state", handler),
  onLink: (handler) => subscribe("hive-link", handler),
  takeLinks: () => invoke("take_links"),
  readLink: (text) => invoke("read_link", { text }),
  locateLine: (session, uuid) => invoke("locate_line", { session, uuid }),
  setHiveLinks: (on) => invoke("set_hive_links", { on }),
  hiveLinksProgram: () => invoke("hive_links_program"),
  hiveVersion: () => invoke("hive_version"),
  saveLocalServer: (server, key) => invoke("save_local_server", { server, key }),
  removeLocalServer: (id) => invoke("remove_local_server", { id }),
  localKeySaved: (id) => invoke("local_key_saved", { id }),
  testLocalServer: (id) => invoke("test_local_server", { id }),
  setExplainServer: (id) => invoke("set_explain_server", { id }),
  explainCommand: (ask, shell, command) => invoke("explain_command", { ask, shell, command }),
  cancelExplain: (ask) => invoke("cancel_explain", { ask }),
};

let current: Ipc = tauriIpc;

export function ipc(): Ipc {
  return current;
}

export function setIpc(next: Ipc): void {
  current = next;
}

/** Whether the page runs inside Hive's window rather than a plain browser. */
export function inTauri(): boolean {
  return "__TAURI_INTERNALS__" in window;
}

/** A command's failure as text: the shell answers with a string. */
export function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
