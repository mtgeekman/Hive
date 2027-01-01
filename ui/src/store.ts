// The UI's state (Zustand, ratified for P2 at the Phase 4 open): core's overview and CLI status
// as the shell last sent them, which view is showing, and the pages of each session opened this
// run. Opened sessions stay in memory, so switching back to one sends no command (pillar 2).
// From Phase 5b it also holds each live session's state from the session engine, the text
// streaming in, and the sessions started in Hive that have no transcript yet; from Phase 6, each
// project's Focus view as last read; from Phase 7, each project's terminal and the dock.

import { create } from "zustand";
import { canvasId, isCanvas } from "./chat/format";
import { processUp } from "./focus/ring";
import {
  applyChanges,
  applyDeltas,
  type Choices,
  agyOf,
  CODEX_MODES,
  codexOf,
  type Draft,
  type OtherEngine,
  HANDOFF_PROMPT,
  isHandoffPrompt,
  localOf,
  NO_CHOICES,
  needsYou,
  onWay,
  type Picked,
  renameHooks,
  targetFor,
} from "./chat/live";
import {
  type InboxMessage,
  type ToolDetail,
  type AttachmentRef,
  type Cell,
  type Choice,
  type CliStatus,
  type AgyChoices,
  type AgyUsage,
  type CodexModels,
  type ModelChoice,
  type ContextBreakdown,
  type Focus,
  type Item,
  type LiveState,
  type OutgoingAttachment,
  type Overlay,
  type Overview,
  PAGE_ITEMS,
  type Payload,
  type PayloadRef,
  type PlanUsage,
  type Preview,
  type SessionFacts,
  type SessionPage,
  type LinkClick,
  type SiteAnswer,
  type LocalServer,
  type Settings,
  type SideJob,
  type Followed,
  type LinePlace,
  type ShellChoice,
  type TerminalInfo,
  type TextDelta,
  type Whereabouts,
  type PanelPart,
  type ProjectCommand,
  type UserMessage,
  type ProjectNotes,
  type SearchHit,
  type TabsView,
  type Target,
  type ClaudeMdKind,
  type SkillFile,
  type AgentFile,
  type SavedFile,
  type GitStatus,
  type UsageGoal,
  type UsageLimits,
  type PeriodSpend,
  type SpendLimits,
  type TaskList,
  type OpenCount,
  type Features,
  type UserChange,
  type ElicitReply,
  type AutoCompact,
  type RailRecent,
  type Unasked,
} from "./generated/core";
import { openCount } from "./tasks/lists";
import { holders, isChat, isChatSession, samePath } from "./chats";
import { type FocusSet, setKey } from "./focus/sets";
import { periodStarts } from "./chrome/spendLimits";
import { goalNotice } from "./chrome/usageGoal";
import { NO_LIMITS } from "./chrome/limitShares";
import { type CloseAsked, errorText, type GrewEvent, ipc, type KeyChange, type Unsubscribe } from "./ipc";

/** The terminal dock's height when it first opens, and the least it can be dragged to. */
export const DOCK_HEIGHT = 260;
export const DOCK_MIN = 120;

/** How often at most an open session's facts are fetched again while it grows. */
export const FACTS_EVERY_MS = 500;

/** The session's calls as a table or a timeline (Phase 7b.2). */
export type CallsView = "table" | "timeline";

/**
 * What the sheet over a session's conversation shows (Phase 7b.1): a changed file's edits, or a
 * side job; and (Phase 7b.2) one tool call in the inspector, from its row or from the session's
 * calls (`back` returns there), or the session's calls. A job opened from its call's row knows
 * the call's name and reaches the call, whose Back returns to the job (item 185).
 */
export type Sheet =
  | { session: string; kind: "file"; path: string }
  // `of`: the transcript the job's rows are in, when not the session's own: a job a subagent ran (item 221).
  | { session: string; kind: "job"; job: SideJob; callName?: string; of?: string }
  /**
   * `of`: the transcript the call is read from when it is not `session`'s own, a side job's opened
   * from its sheet (item 198); the sheet stays over `session`, the conversation on screen.
   * `jobCall`: the name of the call that started `fromJob`, when this call is another, one of
   * the job's own rows, so Back restores the job's "Open the call".
   */
  | {
      session: string;
      kind: "call";
      call: string;
      name: string;
      back: CallsView | null;
      fromFile?: string;
      fromJob?: SideJob;
      of?: string;
      jobCall?: string;
    }
  | { session: string; kind: "calls"; view: CallsView }
  | { session: string; kind: "source"; root: string; path: string; line?: number };

export type View =
  | { kind: "hive" }
  /** `set`: a set of projects on one field (item 207); `project` is then its first. */
  | { kind: "focus"; project: string; set?: FocusSet }
  | { kind: "session"; project: string; session: string };

/**
 * What a skill's sheet shows: the fork's transcript, or the skill's turn, kept under `id`, with
 * its instructions, whether the turn has ended, and its last row's position (where the next read
 * starts).
 */
export type SkillShown =
  | { kind: "forked"; id: string }
  | { kind: "turn"; id: string; instructions: Preview | null; ended: boolean; last: number | null };

export type SessionState = {
  items: Item[];
  /** Items exist before the first one shown, or may once the history is read. */
  more: boolean;
  /** The whole file has been read. */
  complete: boolean;
  /**
   * The ids of messages sent whose rows are above the items, as the pages read said. One
   * loaded since may still be named: it has arrived either way.
   */
  sentBefore?: string[];
  loading: boolean;
  /** An "earlier" request came back empty while the history was still being read. */
  waiting: boolean;
  error: string | null;
};

/** Something fetched on demand: a whole payload behind a preview, or a whole patch. */
export type Fetched<T> =
  | { state: "loading" }
  | { state: "done"; value: T }
  | { state: "failed"; error: string };

/** Settings before any are read, as a missing file reads. */
/** The longest name a session goes by on claude.ai's list when Remote Control is on. */
const REMOTE_NAME_CHARS = 80;

const NO_SETTINGS: Settings = {
  version: 0,
  timelineZoom: null,
  planUsage: null,
  railOpen: false,
  railRecent: { on: false, days: 7 },
  agentsUnasked: {},
  showThinking: false,
  toolFolds: { projects: {}, sessions: {} },
  showHiveMessages: false,
  compactBanner: false,
  promptSuggestions: false,
  autoCompact: { on: false, idleMinutes: 10, claudeAt: 200000, codexAt: 180000 },
  autoCompactions: {},
  features: { notes: true, commands: true, git: true, preview: true, inbox: true },
  chatFont: null,
  chatFontSize: null,
  chatGround: null,
  projectFolder: null,
  previews: {},
  terminalKey: null,
  composerHeight: null,
  previewWidth: null,
  rightPanelWidth: null,
  filePaneHeight: null,
  chatWidth: null,
  compactAt: null,
  agentsRecent: null,
  defaultShell: null,
  hiveLinks: false,
  defaultMode: null,
  spendLimits: { day: null, week: null, month: null },
  usageGoal: null,
  usageLimits: NO_LIMITS,
  optimizePrompt: null,
  defaultModel: null,
  defaultEffort: null,
  subTabs: [],
  artifacts: false,
  linkClick: "browser",
  openSites: [],
  folded: {},
  pinnedSessions: {},
  hiddenSessions: {},
  previewTabs: {},
  previewTabCap: null,
  localServers: [],
  explainServer: null,
  localSessions: {},
  agentSessions: [],
  agentParents: {},
  taskLists: true,
  hiddenSubprojects: [],
  tasksFinishedShown: false,
  chatFolder: null,
  chatFoldersBefore: [],
};

/** A page the sheet opened whole (a subagent's transcript, a skill's turn), as a session's state. */
function opened(page: SessionPage): SessionState {
  return { items: page.items, more: page.more, complete: page.complete, sentBefore: page.sentBefore, loading: false, waiting: false, error: null };
}

/** A settings object's fields that are set, so a later read does not undo a change made since. */
/**
 * A search of the session in view (Phase 7b.4): what was asked, its matches in file order, how
 * many there are in all, and which one is shown (-1 for none).
 */
export type SessionSearch = {
  session: string;
  query: string;
  hits: SearchHit[];
  total: number;
  /** Whether the whole file had been read when the search ran. */
  complete: boolean;
  current: number;
  /** Counts each Ctrl+F, so the bar takes the focus again when it is already open. */
  asked: number;
};

/** What `gitRepos` keeps a repository by: the project's folder, or that and another worktree's (7b.50). */
export function gitKey(root: string, worktree: string | null): string {
  return worktree === null ? root : `${root}\n${worktree}`;
}

/** What a local model said of a command (7b.50), or how the asking stands; `by` is the server's name,
 * `again` why asking once more failed. */
export type Explained = { state: "working"; ask: number; by: string } | { state: "done"; text: string; by: string; again?: string } | { state: "failed"; why: string };

/** What an explanation is kept by: the command itself, and the shell it is written for. */
export function explainKey(shell: string | null, command: string): string {
  return `${shell ?? ""}\n${command}`;
}

/** The key a Skill call's fork's findings are kept under (item 196). */
export function skillKey(session: string, job: string): string {
  return `${session}\n${job}`;
}

/** The project a view shows, if it shows one. */
export function viewProject(view: View): string | null {
  return view.kind === "hive" ? null : view.project;
}

/** What a place keeps open while the user is elsewhere: its dock (item 190). */
export type Kept = { dock: boolean };

/** Which tab of the Agent Instructions room is open, kept where `roomOf` says. */
export type RoomPane = "claudeMd" | "skills" | "agents";

/**
 * Where a view keeps its terminal open or closed (item 190): a session for itself, a project's
 * Focus view for itself; the hive keeps none.
 */
export function placeOf(view: View): string | null {
  return view.kind === "session" ? `session:${view.session}` : view.kind === "focus" ? `focus:${view.project}` : null;
}

/**
 * Where a view keeps the Agent Instructions room open or closed: beside a session, its project,
 * as the other side panes are kept (7b.36, the user's decision of 2026-11-25, which replaced item
 * 193's per-session rule); a project's Focus view, whose CLAUDE.md editor is a dialog, for itself.
 */
export function roomOf(view: View): string | null {
  return view.kind === "session" ? `room:${view.project}` : view.kind === "focus" ? `focus:${view.project}` : null;
}

/** The key a payload or patch is kept under: its session and where it is on disk. */
/**
 * A project's terminal tabs (item 233): their numbers in the strip's order, the one shown, and the
 * next number, never used before this run; and the shell each tab was made with (item 243), none
 * for one made in the default.
 */
export type TermTabs = { tabs: number[]; shown: number; next: number; shells?: Record<number, string> };

/** The most tabs a project's dock holds (decided 2026-11-06): each is a shell, and the strip stays one row. */
export const TERM_TABS_MAX = 8;

const ONE_TAB: TermTabs = { tabs: [0], shown: 0, next: 1 };

/** The Settings page's sections (item 250), as `SECTIONS` in chrome/Settings.tsx lists them. */
export type SettingsSection = "conversation" | "sessions" | "local" | "preview" | "usage" | "terminal" | "projects" | "instructions" | "features" | "tools" | "about";

/** What the link card says (item 244). */
export type LinkCard =
  | { kind: "elsewhere"; session: string; machine: string | null }
  | { kind: "noLine"; session: string }
  | { kind: "refused"; text: string; why: string };

/** A link of Hive's own scheme (item 244). */
export function isHiveLink(url: string): boolean {
  return /^hive:\/\//i.test(url);
}

/** `shells` without tab `tab`'s entry. */
function withoutKey(shells: Record<number, string> | undefined, tab: number): Record<number, string> | undefined {
  if (shells === undefined || !(tab in shells)) return shells;
  const kept = { ...shells };
  delete kept[tab];
  return kept;
}

/** A project's tabs; one, tab 0, until another is made. */
export function termTabsOf(state: Pick<HiveStore, "termTabs">, project: string): TermTabs {
  return state.termTabs[project] ?? ONE_TAB;
}

/** The shell the Settings page set for new tabs, when this machine has it; else null, core's default (item 243). */
export function defaultShell(state: Pick<HiveStore, "settings" | "shells">): string | null {
  const set = state.settings?.defaultShell ?? null;
  return set !== null && state.shells.some((s) => s.id === set) ? set : null;
}

/** The shell tab `tab` starts with: the one it was made with, else the default; null is core's own default. */
export function shellToStart(state: Pick<HiveStore, "settings" | "shells" | "termTabs">, project: string, tab: number): string | null {
  return termTabsOf(state, project).shells?.[tab] ?? defaultShell(state);
}

/** The shell tab `tab` runs: what core says of its shell, else the one it will start; the first found for core's default. */
export function shellOfTab(state: Pick<HiveStore, "settings" | "shells" | "termTabs" | "terminals">, project: string, tab: number): string | null {
  return state.terminals[project]?.[tab]?.shellId ?? shellToStart(state, project, tab) ?? state.shells[0]?.id ?? null;
}

/** A shell's short name on its tab (item 243). */
export function shellShort(id: string | null): string {
  return id === "powershell" ? "ps" : (id ?? "shell");
}

/** When PATH's programs were last asked for (item 232), and how soon a miss may ask again. */
let programsAsked: number | null = null;
/** A miss's ask, waiting for the minute to be up. */
let programsRetry: ReturnType<typeof setTimeout> | null = null;
const PROGRAMS_AGAIN_MS = 60_000;

/** Forgets that PATH's programs were asked for: for tests, which start each from nothing. */
export function forgetPrograms() {
  programsAsked = null;
  if (programsRetry !== null) clearTimeout(programsRetry);
  programsRetry = null;
}

/** A question card's key in `cardPicks`: a request id is only its session's own. */
export function cardKey(session: string, requestId: string): string {
  return `${session}/${requestId}`;
}

/** `picks` without the entries of `state`'s session whose card it no longer has; `picks` itself when none goes. */
function withoutGoneCards(picks: Record<string, Picked[]>, state: LiveState): Record<string, Picked[]> {
  const prefix = `${state.session}/`;
  const waiting = new Set(state.cards.map((c) => cardKey(state.session, c.requestId)));
  const gone = Object.keys(picks).filter((k) => k.startsWith(prefix) && !waiting.has(k));
  if (gone.length === 0) return picks;
  const kept = { ...picks };
  for (const k of gone) delete kept[k];
  return kept;
}

/**
 * The tab each card's line was typed into, `${tab}:${project}`: the mark goes when that shell ends
 * (item 249). Not drawn, so not in the store's state.
 */
const typedTab = new Map<string, string>();

/** `typed` without the cards named, or `typed` itself when it has none of them. */
function withoutTyped(typed: Record<string, true>, gone: string[]): Record<string, true> {
  const drop = gone.filter((card) => typed[card] === true);
  for (const card of gone) typedTab.delete(card);
  if (drop.length === 0) return typed;
  const kept = { ...typed };
  for (const card of drop) delete kept[card];
  return kept;
}

/** The cards that have typed their line: a run not yet typed, about to be replaced or dropped, has not. */
function withoutPending(state: Pick<HiveStore, "terminalRun" | "typedCards">): Record<string, true> {
  const typedCards = { ...state.typedCards };
  const card = state.terminalRun?.card;
  if (card !== undefined) delete typedCards[card];
  return typedCards;
}

export function sourceKey(session: string, source: PayloadRef): string {
  const part = source.part === undefined ? "" : `|${source.part}`;
  return `${session}|${source.offset}|${source.block}${part}`;
}

/** An image opened whole over the window (Phase 7b.3), and its name. */
export type ViewedImage = { session: string; image: AttachmentRef; label: string } | ViewedSent;
/** A file a session sent the user (7b.52), open whole over the window: a picture, or text. */
export type ViewedSent = { sent: string; as: "picture" | "text"; label: string };

/** The key a row's expanded state is kept under, so it survives the row scrolling away. */
export function rowKey(session: string, id: string): string {
  return `${session}|${id}`;
}

/** Where the reader was in a session's conversation: at the bottom, or the row at the top. */
export type Place = { pinned: boolean; anchor: string | null };

/** A request for the Hive view to bring a tile into view and mark it (from Ctrl K). */
export type Reveal = { key: string; serial: number };

/** A session waiting on the user (a permission request). */
export type Waiting = { project: string; session: string };

export type HiveStore = {
  overview: Overview | null;
  loadError: string | null;
  cli: CliStatus;
  /** What Hive remembers across restarts (Phase 7b.3); `null` until read. */
  settings: Settings | null;
  /**
   * The settings changed this run (a zoom picked, the rail opened, a usage report): newer than
   * the file's when its read comes back after them.
   */
  picked: Partial<Settings>;
  /** The user's notes on each project, by key (Phase 7b.4); null until read. */
  notes: Record<string, ProjectNotes> | null;
  /**
   * Each project's proposals accepted this run, counted (Phase 7b.7): an open notes panel tells
   * a change the user accepted from the answer to its own save, and the accepted one wins over
   * what is typed there (decided 2026-10-29).
   */
  notesAccepted: Record<string, number>;
  /** Why the notes could not be read, if they could not; the panel says so and edits nothing. */
  notesFailed: string | null;
  /** The project whose notes panel is open, if one is; it closes on a move to another project. */
  notesOpen: string | null;
  openNotes(project: string): void;
  closeNotes(): void;
  /** The project whose commands dialog is open (Phase 7b.8, item 48). */
  commandsOpen: string | null;
  /** The CLAUDE.md dialog's project, whether it holds unsaved text, and whether it is asking to
   * discard that text. */
  claudeMdOpen: string | null;
  claudeMdDirty: boolean;
  claudeMdLeaving: boolean;
  /** The projects whose editor went from view with unsaved text. */
  claudeMdHeld: Record<string, true>;
  setClaudeMdHeld(project: string, held: boolean): void;
  /**
   * Changes the user accepted on cards, on their way to the editor, unsaved, oldest first: one for
   * each Accept, so a second, for another project or file, no longer takes the first's place
   * (item 215).
   */
  claudeMdEdits: WaitingEdit<ClaudeMdKind>[];
  claudeMdEditTaken(serial: number): void;
  openClaudeMd(project: string): void;
  setClaudeMdDirty(dirty: boolean): void;
  /** Closes the dialog; with unsaved text it asks first, unless `discard` says it asked. */
  closeClaudeMd(discard: boolean): void;
  openCommands(project: string): void;
  closeCommands(): void;
  /** Saves a project's notes and wiki link; what went wrong, or null. */
  saveNotes(project: string, text: string, link: string): Promise<string | null>;
  /** Saves a project's repository link (item 204); answers why it was refused, or null. */
  saveRepo(project: string, repo: string): Promise<string | null>;
  /** Saves whether the repository link is on a GitLab server (7b.47, t634); why it was refused, or null. */
  saveRepoGitlab(project: string, on: boolean): Promise<string | null>;
  /** Saves a project's commands and whether Run in terminal presses Enter (Phase 7b.7); what went wrong, or null. */
  saveCommands(project: string, commands: ProjectCommand[], pressEnter: boolean): Promise<string | null>;
  /** The search of the session in view, while its bar is open; it closes on a move to another. */
  search: SessionSearch | null;
  /** Opens the search bar on a session, or takes it the focus again. */
  openSearch(session: string): void;
  closeSearch(): void;
  /** Searches the session for `query`; the newest match is shown first. */
  findText(query: string): Promise<void>;
  /** Shows the next match (1) or the one before (-1), round the ends. */
  stepSearch(by: 1 | -1): void;
  /** Loads a session's items back to file offset `pos`, if they are not loaded yet. */
  reach(session: string, pos: number): Promise<void>;
  /** A process Hive runs reported the plan's usage this run; until then it is the last run's. */
  usageFresh: boolean;
  /** A Codex process reported Codex's limits this run (7b.30); until then they are the last run's. */
  codexUsageFresh: boolean;
  /** Whether Codex is on this machine (7b.30): its limits show in the top bar only then; `null`
   * until asked. */
  codexInstalled: boolean | null;
  /** Whether Antigravity's `agy` is on this machine (7b.38): the picker offers it only then;
   * `null` until asked. */
  agyInstalled: boolean | null;
  /**
   * Antigravity's model, thinking and mode lists (7b.38, the user's choice of 2026-12-01): as the
   * newest session read them, kept by core across runs; empty lists before any session opened,
   * `null` until read.
   */
  agyChoices: AgyChoices | null;
  /**
   * Antigravity's limits (7b.39): the last read, kept across restarts, and replaced by each read
   * the shell makes after a session's rows settle; null before any.
   */
  agyUsage: AgyUsage | null;
  /** A usage read of Antigravity's came this run; until then it is the last run's. */
  agyUsageFresh: boolean;
  /**
   * Starts a past Antigravity session's agy, which replays its conversation (7b.38): the composer's
   * Load conversation. Only this and a message sent start one; its composer's focus does not.
   */
  loadConversation(session: string): void;
  /**
   * Load again (7b.39, decided 2026-12-03): an Antigravity session's rows let go in core, its
   * chat read again, and its agy started, whose load replays agy's own record into a fresh log.
   * For a copy that fell behind (the session continued outside Hive) or a load cut short.
   */
  loadAgainAgy(session: string): Promise<void>;
  /**
   * Remove from Hive on an Antigravity session (the user's choice of 2026-12-04, option A): off
   * Hive's list, Hive's copy of its rows to the Recycle Bin; agy keeps its own conversation. The
   * project's newest session takes its place on screen.
   */
  removeAgy(project: string, session: string): Promise<void>;
  /** Remove from Hive's question, over the window while it stands (`RemoveAgyDialog`). */
  agyRemoving: { project: string; session: string } | null;
  askRemoveAgy(project: string, session: string): void;
  closeAgyRemove(): void;
  /** What fills each session's context, as its process last said (Phase 7b.3). */
  contexts: Record<string, ContextBreakdown>;
  /** The Context breakdown's list open whole in a dialog (item 184). */
  contextList: { session: string; list: ContextList } | null;
  openContextList(session: string, list: ContextList): void;
  closeContextList(): void;
  /** Asks the session's running process what fills its context; rejects with why it cannot. */
  readContext(session: string): Promise<void>;
  /** Turns Remote Control on or off for a session's running process; listed on claude.ai by its project and name. */
  setRemoteControl(session: string, enabled: boolean): Promise<void>;
  versionDismissed: boolean;
  /** The last command that failed, until dismissed. */
  error: string | null;
  view: View;
  /**
   * The session last open in each project this run, which coming back to the project opens again
   * (the user's report, 2026-12-14: coming back opened a running agent's session, the newest).
   */
  lastOpened: Record<string, string>;
  sessions: Record<string, SessionState>;
  paletteOpen: boolean;
  /** Whether the settings page is open, over whatever view is showing (Phase 7b.5). */
  settingsOpen: boolean;
  /** The setting the page opened at, which takes the focus. */
  settingsAt: "optimize" | null;
  /** The Settings page's section shown (item 250): the last one this run, Conversation at first. */
  settingsSection: SettingsSection;
  setSettingsSection(section: SettingsSection): void;
  /**
   * The side pane open beside a project's sessions, by project: the preview (Phase 7b.5) or the
   * active agents pane (item 238), which take turns in one place; none when a project is missing.
   * Each project keeps its own (the user, 2026-11-09). Read through `previewIsOpen` and
   * `agentsPaneOpen`, for the project in view.
   */
  sidePane: Record<string, SidePane>;
  /** Opens or closes the active agents pane in the project in view. */
  setActiveAgentsOpen(open: boolean): void;
  /** Opens or closes the git pane beside the shown project's chat (item 265). */
  setGitOpen(open: boolean): void;
  /** Commit… was picked from the Git button's menu (7b.34), in this project: its git pane opens on
   * its commit box once, and takes the ask with `gitCommitTaken`; a move to another project drops
   * it (review finding 3). */
  gitCommitPending: string | null;
  askGitCommit(): void;
  gitCommitTaken(): void;
  /**
   * Each repository's status as last read, by its folder (7b.36, 7b.34 review finding 5): the Git
   * button's menu, the git pane and the dock show one read, so their counts agree. None for a
   * folder never read.
   */
  gitRepos: Record<string, { status: GitStatus | null }>;
  /**
   * Reads `root`'s repository into `gitRepos`, answering why it could not, if it could not. A read
   * asked while one runs waits for a read that starts after it, so it sees what was done before it
   * was asked (a commit, a pull); asks that come together share that one.
   */
  readGit(root: string, worktree?: string | null): Promise<string | null>;
  /** Opens or closes the task list's pane beside the shown project's chat (7b.33). */
  setTasksOpen(open: boolean): void;
  /** The messages sessions left the user (7b.52): the open ones, newest first. */
  inbox: InboxMessage[];
  inboxFailed: string | null;
  inboxOpen: boolean;
  setInboxOpen(open: boolean): void;
  /** What the user has typed in reply to each, by its id, kept while the pane is closed. */
  inboxDrafts: Record<string, string>;
  /** The messages whose reply is on its way, by id. */
  inboxSending: string[];
  setInboxDraft(id: string, text: string): void;
  readInbox(): void;
  closeInbox(id: string, answered: boolean): Promise<void>;
  /** Sends a reply to the session that left a message; why a usage limit holds it, if one does. */
  replyInbox(message: InboxMessage, text: string, pastLimit?: boolean): Promise<string | null>;
  /** Opens the session at the place the message was left from. */
  showInbox(message: InboxMessage): Promise<void>;
  /** Each project's task list read this run (7b.33), by key. */
  tasks: Record<string, TaskList>;
  /** Why a project's list could not be read, by key; the pane says so. */
  tasksFailed: Record<string, string>;
  /** How many items are still to do in each project's list, by key: the Tasks button's count. */
  taskCounts: Record<string, OpenCount>;
  /** Reads a project's task list for its pane. */
  loadTasks(project: string): Promise<void>;
  /** The user's change to a project's task list; false when core refused it, which `error` says. */
  changeTasks(project: string, change: UserChange): Promise<boolean>;
  /** A Commands quick menu is open (item 241): it takes Esc before the terminal's close question. */
  quickMenu: boolean;
  setQuickMenu(open: boolean): void;
  /** Each project's preview tabs (Phase 7b.8, item 52), as core last gave them. */
  previewTabs: Record<string, TabsView>;
  /** Each tab's page's title as the page last said it, by project then tab id; this run only. */
  previewTitles: Record<string, Record<number, string>>;
  /** Each tab's page size a session asked for (7b.37), by project and tab: none at the pane's own. */
  previewViewports: Record<string, Record<number, { width: number; height: number }>>;
  /** The fonts installed on the machine, once the settings page has asked; the error if it could not. */
  fonts: string[] | null;
  fontsError: string | null;
  /** The project whose rail hex the pointer is on, in the Hive view: its tile is lifted. */
  railHover: string | null;
  reveal: Reveal | null;
  /**
   * Side jobs running in Hive's sessions, and sessions waiting on the user (a permission card),
   * from the live states (Phase 5b feeds the chips Phase 4 built).
   */
  sideJobs: number;
  waiting: Waiting[];
  /** Each session's live state, as the engine last sent it. */
  live: Record<string, LiveState>;
  /** The reply each session is writing, with the text streamed so far. */
  overlays: Record<string, Overlay | null>;
  /** Where each session viewed is live: one live elsewhere is read-only, with Fork. */
  whereabouts: Record<string, Whereabouts>;
  /** Sessions started in Hive whose transcript does not exist yet: new sessions and forks. */
  drafts: Record<string, Draft>;
  /** The composer's model and mode per session, for its next start. */
  choices: Record<string, Choices>;
  /** The user asked to close Hive while a turn ran, a card waited or a terminal ran a command. */
  closeAsked: CloseAsked | null;
  /** Each open session's messages from the user, for Up, List and Down (Phase 7b.7, item 45). */
  messages: Record<string, UserMessage[]>;
  /** Each session's row at the top of its view, by its item's file offset, as last scrolled. */
  tops: Record<string, number>;
  /** A jump to a message of the user's, for the session's transcript to scroll to. */
  jump: { session: string; item: string; serial: number } | null;
  /** The session whose list of the user's messages is open, if one is. */
  messagesOpen: string | null;
  /** Each open session's facts (model, context, branch, changed files, side jobs). */
  facts: Record<string, SessionFacts>;
  /** What the sheet over the conversation shows, for the session it was opened in. */
  sheet: Sheet | null;
  /** Whole payloads and patches fetched for rows, by `sourceKey`. */
  payloads: Record<string, Fetched<Payload>>;
  patches: Record<string, Fetched<string[]>>;
  /** Rows the user opened or closed, by `rowKey`; a row not listed shows its default. */
  expanded: Record<string, boolean>;
  /** Where the reader left each session's conversation, kept while another shows. */
  places: Record<string, Place>;
  /** Each project's Focus view as last read, by project key. */
  focus: Record<string, Focus>;
  /** The project whose Focus view is open, or was last: where Back returns from its chats. */
  focusProject: string | null;
  /** The session selected in each project's Focus view. */
  focusSelected: Record<string, string>;
  /** Where Esc and the back link go from a session: the hive, or the Focus view it came from. */
  backTo: "hive" | "focus";
  /** The Focus view's glossary is open; for the run only. */
  glossaryOpen: boolean;
  /** Each terminal this run, by project key then tab (item 233), as the shell last told. */
  terminals: Record<string, Record<number, TerminalInfo>>;
  /** The shells a terminal tab may run on this machine, the default first (item 243); none until read. */
  shells: ShellChoice[];
  setDefaultShell(shell: string | null): Promise<void>;
  /** Each project's terminal tabs in its dock, for the run only; a project not here has one, tab 0 (`termTabsOf`). */
  termTabs: Record<string, TermTabs>;
  /**
   * A new tab in the project's dock, shown, its shell started: `shell`, or the default the Settings
   * page sets (item 243); none past `TERM_TABS_MAX`. Answers the tab, or null when none was made.
   * With `start` false the shell is left for a Run to start, which starts it once.
   */
  addTermTab(project: string, shell?: string, start?: boolean): number | null;
  showTermTab(project: string, tab: number): void;
  /** Closes a tab: its shell and the console programs in it end. The dock asks first when it runs a command. */
  closeTermTab(project: string, tab: number): Promise<void>;
  /**
   * The terminal dock under the chat and the Focus view is open, in the view showing; for the run
   * only. Each other place's is in `kept`.
   */
  dockOpen: boolean;
  /** Whether each place the user left keeps its dock open, by `placeOf`, for the run (item 190). */
  kept: Record<string, Kept>;
  /** The Agent Instructions tab each place left open, by `roomOf`, for the run (7b.36). */
  rooms: Record<string, RoomPane>;
  dockHeight: number;
  /**
   * Counts the times the dock's key opened the dock: each asks it to start the project's terminal
   * if none runs, and to give it the keyboard.
   */
  terminalAsked: number;
  /**
   * A command to type into a project's terminal (Phase 7b.7, item 44), until it is typed: the dock
   * opens, starts the terminal if none runs (`started`), and types it once the shell runs. Kept
   * here, not in the dock, so a dock shown again neither starts a second shell nor types it twice.
   */
  terminalRun: { project: string; tab: number; data: string; serial: number; started: boolean; card?: string } | null;
  /** The proposal cards whose Run has typed their line (item 147), by request id. */
  typedCards: Record<string, true>;
  /** A card's line was not typed after all (its shell refused the input): Run comes back (item 249). */
  untype(card: string): void;
  /**
   * What the user picked and typed on a question card not yet answered, one entry per question, by
   * `cardKey` (item 237): held here, not in the card, so a switch of session keeps it. A card's
   * entry goes when a live state of its session comes without the card (answered, skipped or
   * withdrawn).
   */
  cardPicks: Record<string, Picked[]>;
  setCardPicks(session: string, requestId: string, picks: Picked[]): void;
  /** The programs on PATH, for a plain code block's Run (item 232); null until read. */
  programs: ReadonlySet<string> | null;
  /**
   * Reads them: at most once a minute, since core lists PATH no more often than that, and a read
   * that failed is tried again the same way. `missed` (a plain block's line named a program not
   * among them) has core list PATH again.
   */
  loadPrograms(missed: boolean): void;

  start(): Unsubscribe;
  place(key: string, cell: Cell): Promise<void>;
  setHidden(key: string, hidden: boolean): Promise<void>;
  /** Pins a project to the top of the chat's rail, or unpins it. */
  setPinned(key: string, pinned: boolean): Promise<void>;
  /** Makes a group in the rail (item 197); answers its id, or null when refused. */
  createGroup(name: string): Promise<string | null>;
  renameGroup(id: string, name: string): Promise<boolean>;
  deleteGroup(id: string): Promise<boolean>;
  setGroup(key: string, group: string | null): Promise<boolean>;
  foldGroup(id: string, folded: boolean): Promise<boolean>;
  movePin(key: string, before: string | null): Promise<void>;
  createRegion(name: string, cells: Cell[]): Promise<boolean>;
  updateRegion(id: string, name: string | null, cells: Cell[] | null): Promise<boolean>;
  deleteRegion(id: string): Promise<void>;
  /** Moves a region by `offset` with its tiles; false when refused (the reason is shown). */
  moveRegion(id: string, offset: Cell): Promise<boolean>;
  tidy(): Promise<void>;
  openProject(key: string): void;
  openSession(project: string, session: string): void;
  /** Reads a session's last page into `sessions` once this run, leaving the view as it is: an
   * agent's tab in the Active agents pane shows it (item 264). */
  loadSession(session: string): void;
  earlier(session: string): Promise<void>;
  back(): void;
  revealProject(key: string): void;
  setPaletteOpen(open: boolean): void;
  setRailHover(key: string | null): void;
  dismissVersion(): void;
  dismissError(): void;
  loadPayload(session: string, source: PayloadRef): void;
  loadPatch(session: string, source: PayloadRef): void;
  openSheet(sheet: Sheet): void;
  /** Remembers the tool calls timeline's zoom: at once for this run, and in the settings file. */
  setTimelineZoom(px: number): void;
  /** Opens the chat's rail to show each project's name, or closes it; remembered across restarts. */
  setRailOpen(open: boolean): void;
  /** The rail's recent filter (7b.47): core refuses a day count it does not offer. */
  setRailRecent(recent: RailRecent): Promise<void>;
  /** How a project's agents started with everything run: asking (`null`), sandboxed or with full access; or that the session that started one decides, whatever it was started with. */
  setAgentsUnasked(project: string, unasked: Unasked | null): Promise<void>;
  /** Hides or shows a project's sub-projects in the rail (7b.34), kept. */
  setSubprojectsHidden(key: string, hidden: boolean): void;
  /** Whether the Tasks pane shows finished phases (7b.34), kept. */
  setTasksFinishedShown(shown: boolean): void;
  /** Shows a local model's reasoning as it streams, or the Thinking row (7b.31); kept in settings. */
  setShowThinking(show: boolean): void;
  /** Folds runs of tool calls in a session, and in its project's sessions not picked in (7b.51). */
  setToolFolds(project: string, session: string, fold: boolean): void;
  setShowHiveMessages(show: boolean): void;
  /** The compact banner's switch in Settings (7b.45). */
  setCompactBanner(on: boolean): void;
  /** One of the features' switches in Settings (7b.45, t552), for the sessions that start next. */
  setFeature(name: keyof Features, on: boolean): Promise<void>;
  /** The sessions whose compact banner was dismissed, until each is under the mark again. */
  /** The compact banner hidden per session (7b.45, 7b.46): `true` by Dismiss, until the session
   * is under the mark; a context size by Compact, until the context is no longer that size. */
  compactDismissed: Record<string, true | number>;
  setCompactDismissed(session: string, dismissed: boolean | number): void;
  setSettingsOpen(open: boolean): void;
  setPreviewOpen(open: boolean): void;
  /** Reads a project's preview tabs from core. */
  loadPreviewTabs(project: string): Promise<void>;
  /** Opens a preview tab at `url` (empty for none yet), showing it when `show`; its id, or null when refused. */
  openPreviewTab(project: string, url: string, show: boolean): Promise<number | null>;
  /** Closes a preview tab; with none left the pane closes. */
  closePreviewTab(project: string, tab: number): Promise<void>;
  switchPreviewTab(project: string, tab: number): Promise<void>;
  /** Keeps a tab's address, the one its page opens at next. */
  setPreviewTabUrl(project: string, tab: number, url: string): Promise<void>;
  /** How many preview tabs a project may hold. */
  setPreviewTabCap(cap: number): Promise<void>;
  loadFonts(): void;
  /** The settings page's choices; `null` puts one back to Hive's default. */
  setChatFont(family: string | null, size: number | null): Promise<void>;
  setChatGround(colour: string | null): Promise<void>;
  setProjectFolder(folder: string | null): Promise<void>;
  /** The terminal dock's combination (Phase 7b.6): core's reason when it refuses one, else `null`. */
  setTerminalKey(combo: string | null): Promise<string | null>;
  /** The composer's height as dragged; `null` for its default. */
  setComposerHeight(px: number | null): Promise<void>;
  /** The preview pane's share of the chat's width, one for all projects; `null` for its default. */
  setPreviewWidth(share: number | null): Promise<void>;
  /** The right panel's width in pixels, one for all projects; `null` for its default. */
  setRightPanelWidth(px: number | null): Promise<void>;
  setFilePaneHeight(px: number | null): Promise<void>;
  /** How wide the conversation runs, in thousandths from its column to full width (item 189). */
  setChatWidth(share: number | null): Promise<void>;
  /** The context size past which Hive suggests compacting, or none for off (item 192). */
  setCompactAt(tokens: number | null): Promise<void>;
  setAgentsRecent(minutes: number | null): Promise<void>;
  setUsageGoal(goal: UsageGoal | null): Promise<void>;
  /** The user's usage limits, at which working sessions wind down (7b.51). */
  setUsageLimits(limits: UsageLimits): Promise<void>;
  /** Every session's spend this month and week, for the spend limits (item 211); `null` until read. */
  periodSpend: PeriodSpend | null;
  loadPeriodSpend(): Promise<void>;
  setSpendLimits(limits: SpendLimits): Promise<void>;
  /** What the daily goal on the 7-day limit last told the user, until dismissed. */
  goalNotice: string | null;
  dismissGoalNotice(): void;
  /** The file browser's open folders by project, for this run. */
  filesOpen: Record<string, string[]>;
  toggleFileFolder(project: string, folder: string): void;
  setArtifacts(on: boolean): Promise<void>;
  /** Prompt suggestions on or off (7b.47, t635), for the processes that start from now on. */
  setPromptSuggestions(on: boolean): Promise<void>;
  /** Auto compact while idle (7b.47, t721): core refuses what is out of range, and the page shows why. */
  setAutoCompact(auto: AutoCompact): Promise<void>;
  /** Turns the task lists on or off (7b.33): the Tasks button and pane, and sessions' task tools. */
  setTaskLists(on: boolean): Promise<void>;
  setOptimizePrompt(prompt: string | null): Promise<void>;
  /** What a handoff asks (item 266); `null` is the default. */
  setHandoffPrompt(prompt: string | null): Promise<void>;
  setSessionDefaults(model: string | null, effort: string | null): Promise<void>;
  /** The permission mode a new session starts in, `null` for the CLI's (item 210). */
  setDefaultMode(mode: string | null): Promise<void>;
  setSubTabs(key: string, shown: boolean): Promise<void>;
  /** Opens the Settings page at a section (item 250), or at Optimize's box in Agent Instructions (item 165). */
  openSettingsAt(at: "optimize" | SettingsSection): void;
  /** Clears the banner's notice, by its text, for this run. */
  dismissNotice(notice: string): Promise<void>;
  /** Where a plain click on a chat link opens it. */
  setLinkClick(click: LinkClick): Promise<void>;
  /** Asks for the folder Add project opens in, and keeps it. */
  chooseProjectFolder(): Promise<void>;
  /**
   * Points new chats at `folder`, one that exists, or back at the default with `null` (7b.40):
   * what core said went wrong, else `null`. Core may hold a folder it could not save, so the
   * overview and settings are read again either way: they say where chats start.
   */
  setChatFolder(folder: string | null): Promise<string | null>;
  /** The folder picker, then `setChatFolder`: its reason, or `null` once set or when cancelled. */
  chooseChatFolder(): Promise<string | null>;
  closeSheet(): void;
  /**
   * Opens the transcript of the subagent the session's call `job` started, for the sheet to show
   * as a conversation of its own; resolves to its id, and rejects with why it cannot be opened.
   */
  openAgent(session: string, job: string): Promise<string>;
  /**
   * Opens what the session's Skill call `job` ran, for the sheet: a fork's transcript (as
   * `openAgent` does), or the rows of its turn from item position `from` on, kept under the
   * view's own id with the rows read before `from`. Rejects with why it cannot be opened.
   */
  openSkill(session: string, job: string, from: number | null): Promise<SkillShown>;
  /**
   * What each forked skill's fork reported (item 196), by `skillKey`: its findings, `null` for
   * none, `"reading"` until core answers, or why it could not be read. Asked once a run, and
   * only on the user's click: never as a row is drawn, which a view switch does (pillar 2).
   */
  skillFindings: Record<string, ToolDetail | null | "reading" | { failed: string }>;
  readSkillFindings(session: string, job: string): void;
  /** The image opened whole over the window, if any. */
  image: ViewedImage | null;
  openImage(image: ViewedImage): void;
  closeImage(): void;
  setExpanded(key: string, open: boolean): void;
  setPlace(session: string, place: Place): void;
  openLink(url: string): void;
  /**
   * A link's right-click menu (Phase 7b.6, item 38), where the pointer was; one for the window,
   * since every link Markdown draws opens it.
   */
  linkMenu: { url: string; x: number; y: number } | null;
  /** A row's right-click menu (7b.45, t550): where, its name and its picks. */
  rowMenu: { x: number; y: number; label: string; items: { label: string; act: () => void }[] } | null;
  openRowMenu(menu: { x: number; y: number; label: string; items: { label: string; act: () => void }[] }): void;
  closeRowMenu(): void;
  /**
   * A hive:// link Hive could not open where it points (item 244): its session is not on this
   * disk (another machine's, or gone), its line is not in it, or it is no link of Hive's. A card
   * says so, never nothing.
   */
  linkCard: LinkCard | null;
  closeLinkCard(): void;
  /** Opens a hive:// link: its session at its line, or the card. */
  followHive(followed: Followed): Promise<void>;
  setHiveLinks(on: boolean): Promise<void>;
  /** Saves a local model server from Settings (item 258); rejects with why it was not. */
  saveLocalServer(server: LocalServer, key: KeyChange): Promise<void>;
  removeLocalServer(id: string): Promise<void>;
  /** The commands explained since Hive started (7b.50), by `explainKey`; kept nowhere else. */
  explained: Record<string, Explained>;
  /** Has the picked local server explain a command: on the user's click only. */
  explain(shell: string | null, command: string): Promise<void>;
  cancelExplain(key: string): void;
  setExplainServer(id: string | null): Promise<void>;
  openLinkMenu(url: string, x: number, y: number): void;
  closeLinkMenu(): void;
  /** Whether `url` can open in the preview pane now: a session shows and it is http or https. */
  canPreview(url: string): boolean;
  /**
   * Opens `url` in the preview pane beside the session in view, else in the browser, once the link
   * opened before it has its tab (`nextPreviewLoad`).
   */
  openInPreview(url: string): void;
  /** Opens a published artifact in a tab of its own, or the tab that holds it; at the cap, as any link. */
  openCanvas(url: string): void;
  /** Opens an empty tab (the pane's "+"), in turn with the links being opened; says whether it did. */
  newPreviewTab(project: string): Promise<boolean>;
  /**
   * A plain click on a chat link: the browser, or the preview when the settings page says so; a
   * published artifact's link (`isCanvas`) opens in the preview whatever the page says.
   */
  followLink(url: string): void;
  /** Starts the session's process unless one runs or the session is live elsewhere. */
  warm(session: string): void;
  /** Restart session (7b.47, t659): its process ends and starts again, reading its MCP servers and environment anew. */
  restartSession(session: string): void;
  /** Sends a message; false when it could not be sent (the reason is shown). */
  /** `uuid` is the message's, which its sent row carries; a new one when not given. */
  send(session: string, text: string, attachments: OutgoingAttachment[], resumeUnknown?: boolean, uuid?: string, pastLimit?: boolean): Promise<boolean>;
  /** Why a message to the session asks first, a hard stop of the user's being reached (7b.51); `null` when it goes. */
  pastLimit(session: string): Promise<string | null>;
  /** How many messages the user has sent this run: each brings the tab strip back (item 108). */
  sends: number;
  answer(session: string, requestId: string, choice: Choice): void;
  /**
   * The user's word on a preview site card (Phase 7b.6). Always allow is also kept for the session
   * across restarts (7b.6 review finding 2).
   */
  answerSite(session: string, requestId: string, answer: SiteAnswer): void;
  /** The user's word on an agent card (item 264); Always allow is kept for the session. */
  answerAgent(session: string, requestId: string, answer: SiteAnswer): void;
  setAgentSession(session: string, on: boolean): Promise<void>;
  /** The user's Accept or Decline on a proposal to change the project's notes (Phase 7b.7). */
  /** `save`: Accept & Save on a CLAUDE.md's, a skill's or an agent's card (7b.36). */
  answerProposal(session: string, requestId: string, accept: boolean, save?: boolean): void;
  /**
   * The files Accept & Save wrote lately (7b.36), each counted, newest last, for an editor holding
   * one to read it again. A list, not the last alone: two that land together each count (review
   * finding 4). The last `SAVES_KEPT`.
   */
  instructionsSaved: { serial: number; project: string; saved: SavedFile }[];
  /** Answers an MCP server's question (7b.35); a form core refuses shows why, as any command's refusal does. */
  answerElicitation(session: string, requestId: string, reply: ElicitReply): void;
  /** Lets a session's preview open any host but a closed site, or takes it back (the right panel's Stop). */
  setOpenSite(session: string, open: boolean): Promise<void>;
  /** Folds or unfolds part of the chat's right panel in a project, kept per project (Phase 7b.7). */
  setFolded(project: string, part: PanelPart | `commands:${string}`, folded: boolean): Promise<void>;
  /** Sets a project's pinned session tabs, the whole list in the strip's order (Phase 7b.8, item 46). */
  setSessionPins(project: string, sessions: string[]): Promise<void>;
  /** Hides or shows a session's tab in a project (item 47); hiding unpins it, pinning shows it. */
  setSessionHidden(project: string, session: string, hidden: boolean): Promise<void>;
  /** The skills pane's project (item 176), which shares the CLAUDE.md pane's room. */
  skillsOpen: string | null;
  skillsDirty: boolean;
  skillsLeaving: boolean;
  skillsHeld: Record<string, true>;
  setSkillsHeld(project: string, held: boolean): void;
  skillEdits: WaitingEdit<SkillFile>[];
  skillEditTaken(serial: number): void;
  openSkills(project: string): void;
  setSkillsDirty(dirty: boolean): void;
  closeSkills(discard: boolean): void;
  /** The agents pane's project (item 206), the third tab of the Agent Instructions room. */
  agentsOpen: string | null;
  agentsDirty: boolean;
  agentsLeaving: boolean;
  agentsHeld: Record<string, true>;
  setAgentsHeld(project: string, held: boolean): void;
  agentEdits: WaitingEdit<AgentFile>[];
  agentEditTaken(serial: number): void;
  openAgents(project: string): void;
  setAgentsDirty(dirty: boolean): void;
  closeAgents(discard: boolean): void;
  /** The Agent Instructions room's tab last opened, which its button opens again (item 206). */
  instructionsTab: "claudeMd" | "skills" | "agents";
  /** A project's Rename or Place dialog (items 179, 178), by project key. */
  projectDialog: { kind: "rename" | "place"; key: string } | null;
  openProjectDialog(kind: "rename" | "place", key: string): void;
  closeProjectDialog(): void;
  setAlias(key: string, alias: string | null): Promise<boolean>;
  setParent(key: string, parent: string | null): Promise<boolean>;
  /** The clean-up dialog's project, and the one session it was opened for, if it was. */
  cleanup: { project: string; session: string | null } | null;
  openCleanup(project: string, session: string | null): void;
  closeCleanup(): void;
  /** Moves sessions to the Recycle Bin (item 169); what went wrong, or `null`. */
  deleteSessions(project: string, sessions: string[]): Promise<string | null>;
  /**
   * The preview pane shows `project`'s page at `url`: answers whether `url` is a new address for
   * it, which the page is to be taken to, rather than the one shown before (7b.6 re-review RR4).
   * For a new one, until the page says a load of `url` starts, its word of an earlier page is not
   * kept (7b.5 re-review RR1).
   */
  expectPreview(project: string, tab: number, url: string): boolean;
  /** The shell found a tab's page at `url` already: no load comes, and the wait for one ends. */
  previewArrived(project: string, tab: number, url: string): void;
  interrupt(session: string): void;
  /**
   * Withdraws `session`'s waiting message `uuid` (item 256): true once the CLI took it off its
   * queue; false (said in the error banner) when the turn had already taken it in, or no word came.
   */
  withdrawSent(session: string, uuid: string): Promise<boolean>;
  /** Send now on `session`'s waiting message `uuid` (item 256). */
  sendNow(session: string, uuid: string): void;
  setModel(session: string, model: string): void;
  /** Sets the effort level: on the running process, or for the next start. */
  setEffort(session: string, level: string): void;
  setMode(session: string, mode: string): void;
  /** A tab for a new session in `project`, run in `cwd`; its id. */
  newSession(project: string, cwd: string): string;
  /** A new chat (7b.40) in the folder new chats start in, opened; null before the overview is in. */
  newChat(): string | null;
  /**
   * Codex's models for the new-session picker's Codex group (7b.29): read once a run, when a new
   * session's composer or picker takes the focus (`loadCodexModels`), from Codex's cache since
   * 7b.31, and replaced by the list a Codex session's process reads (`onCodexModels`); null until
   * then, the reason when there is none.
   */
  codexModels: CodexModels | { failed: string } | null;
  /** Reads Codex's models unless they are read or being read; a failure is asked again later. */
  loadCodexModels(): void;
  /**
   * Claude's models from Claude Code's model catalog (7b.31): the picker's Claude group until a
   * session's process names its own. Read once a run (`loadClaudeModels`); null until then, the
   * reason when there is no catalog to read.
   */
  claudeCatalog: ModelChoice[] | { failed: string } | null;
  loadClaudeModels(): void;
  /**
   * A new Codex session's draft became the thread Codex named (7b.29): its tab, the box's text,
   * the choices made and what was read of it follow to the thread's id.
   */
  renamed(from: string, to: string): void;
  /**
   * Continue on another model (item 262): the session asked for a handoff, its prompt sent as
   * `uuid`; the dialog shows the reply to edit. `error` says why there will be none.
   */
  handoff: { from: string; uuid: string; asked: string; seen: string[]; error: string | null; turns: number } | null;
  askHandoff(session: string): Promise<void>;
  closeHandoff(): void;
  /**
   * A chat's message on its way to a project (7b.40): Start in project or Save to project notes,
   * with the project picker open until `project` is chosen; for the notes, their dialog then.
   */
  chatHandoff: { action: "start" | "notes"; from: string; text: string; project: string | null } | null;
  openChatHandoff(action: "start" | "notes", from: string, text: string): void;
  closeChatHandoff(): void;
  /** The project picked: Start in project opens a new session there, Save to notes its dialog. */
  pickChatHandoff(project: string): string | null;
  /**
   * Start in project's New project (7b.39, the user's request of 2026-12-03): a folder picked as
   * Add project picks one, and the new session opens there; a folder already a project starts
   * there as picking it from the list does, and a chat's folder is refused. Null when nothing
   * opened (the picker cancelled, or refused), the dialog staying. `opened` runs with the new
   * session's id in the same step that makes it, before its composer mounts (as `prefill` needs).
   */
  pickChatHandoffFolder(opened: (session: string) => void): Promise<string | null>;
  /** The chat each session started by Start in project came from, for its banner. */
  fromChat: Record<string, string>;
  /** A new session in `from`'s folder on `model` (a picker's value), `text` its first message. */
  continueOn(from: string, text: string, model: string): Promise<boolean>;
  /** A tab for a copy of `session` under a new id, run in Hive. */
  fork(session: string): void;
  /** Asks for a folder and opens a new session there; its tile appears once it is written. */
  addProject(): Promise<void>;
  checkWhereabouts(session: string): void;
  /** Reads a session's growth now (its rows come as `session-grew`); settles once it is read, or a read under way has taken it on. */
  followSession(session: string): Promise<void>;
  /** The answer to the close dialog. */
  answerClose(close: boolean): void;
  /** Shows a project's Focus view, reading it again. */
  openFocus(project: string): void;
  /** Opens a set of projects' Focus view (item 207); one project left opens its own view. */
  openFocusSet(set: FocusSet): void;
  refreshFocusSet(set: FocusSet): Promise<void>;
  placeSetSession(set: FocusSet, session: string, cell: Cell): Promise<void>;
  /** The set the Focus view showed, for Back from a session opened there. */
  focusSet: FocusSet | null;
  /** Reads a project's Focus view again: its sessions, their cells and facts. */
  refreshFocus(project: string): Promise<void>;
  /** Moves a session in its project's Focus view; one on `cell` takes its place. */
  placeSession(project: string, session: string, cell: Cell): Promise<void>;
  selectFocusSession(project: string, session: string): void;
  setGlossaryOpen(open: boolean): void;
  setDockOpen(open: boolean): void;
  setDockHeight(height: number): void;
  /** The dock's key (Ctrl+` unless chosen otherwise): opens the dock and asks for its terminal, or hides it. */
  toggleDock(): void;
  /** Ends one of a project's terminals and the console programs running in it. */
  endTerminal(project: string, tab: number): void;
  /**
   * Run in terminal (Phase 7b.7): types `line` into the project's terminal as the keyboard would,
   * then Enter when `pressEnter`, or leaves it for the user to run. It goes to the tab shown in
   * the project's dock (item 233, decided 2026-11-06): Hive never guesses whether a shell is busy.
   * A command that names its `shell` (item 243) goes to the tab shown when it runs that shell, else
   * the first tab that does, else a new tab in it.
   */
  runCommand(project: string, line: string, pressEnter: boolean, shell?: string): void;
  /**
   * Run on a proposal's card: types `line` with no Enter, once for the card while the shell runs;
   * in a tab of the `shell` its command names, as `runCommand` (7b.24 review finding 2).
   */
  runCard(project: string, line: string, card: string, shell?: string): void;
  /** The project's shell did not start for this run: nothing was typed. */
  runFailed(serial: number): void;
  /** The row at the top of a session's view is now the item at file offset `pos`. */
  setTop(session: string, pos: number): void;
  /**
   * Goes to the item that holds a message of the user's, or a hive:// link's line (item 244): its
   * page loaded if it is above the rows shown, then its row at the top.
   */
  jumpTo(session: string, message: Pick<UserMessage, "pos" | "item">): Promise<void>;
  /** The transcript scrolled to jump `serial`'s row: it is taken, and a transcript shown later does not take it again. */
  jumpDone(serial: number): void;
  openMessages(session: string): void;
  closeMessages(): void;
  /** The dock started the terminal for run `serial`. */
  runStarted(serial: number): void;
  /** The dock typed run `serial`: it is done. */
  runDone(serial: number): void;
};

/**
 * The folder a project's terminal runs in: its tile's path, or the folder a session was started
 * in there (a project added this run, with no transcript yet).
 */
export function projectFolder(state: HiveStore, project: string): string | null {
  // A chat folder holds no project (7b.40): no terminal, and the editors show the global files only.
  if (isChat(state.overview, project)) return null;
  const tile = state.overview?.tiles.find((t) => t.key === project);
  if (tile) return tile.path;
  return Object.values(state.drafts).find((d) => d.project === project)?.cwd ?? null;
}

/**
 * What the user typed or a link named, as the address the preview loads, or null when it is none:
 * http or https with something after the scheme and no spaces, as typed; or a file (item 251), as a
 * `file:` address, a path on one of this machine's drives (`F:\\jobs\\a.html`) or on a network
 * share (`\\\\server\\share\\a.html`), as the `file:` address the page reports, which core keeps
 * too (`preview_tools::preview_address`). A path's `%`, `#` and `?` are its own characters.
 */
export function previewAddress(address: string): string | null {
  const text = address.trim();
  if (/^https?:\/\/\S+$/i.test(text)) return text;
  const path = (p: string) => p.replace(/%/g, "%25").replace(/#/g, "%23").replace(/\?/g, "%3F").replace(/\\/g, "/");
  let asUrl: string;
  if (/^file:/i.test(text)) asUrl = text;
  else if (/^[A-Za-z]:[\\/]./.test(text)) asUrl = "file:///" + path(text);
  else if (/^\\\\[^\\/]+[\\/]./.test(text)) asUrl = "file://" + path(text.slice(2));
  else return null;
  try {
    const url = new URL(asUrl);
    // A file's path names something past the drive or the share, and the address names a share's
    // server or a drive, as core's rule has it (7b.42): one with neither is no address core opens.
    const placed = url.hostname !== "" || /^\/[A-Za-z]:(\/|$)/.test(url.pathname);
    return url.protocol === "file:" && /[^/:]/.test(url.pathname) && placed ? url.href : null;
  } catch {
    return null;
  }
}

/** Whether an address is a file on a network share: a `file:` address with a server. */
function onAShare(address: string): boolean {
  const kept = previewAddress(address);
  if (kept === null || !kept.startsWith("file:")) return false;
  return new URL(kept).hostname !== "";
}

/** Whether an address can be kept: see `previewAddress`. */
export function previewable(address: string): boolean {
  return previewAddress(address) !== null;
}

/** An address as a page reports it (`http://localhost:3000` loads as `.../`), or null. */
export function href(address: string): string | null {
  try {
    return new URL(address).href;
  } catch {
    return null;
  }
}

/** Each tab's page's address as it last said it was loading, by `pageKey`. */
const previewLoaded = new Map<string, string | null>();

/** A tab's page's key in the maps below: its project and its id (Phase 7b.8). */
const pageKey = (project: string, tab: number) => `${project}\n${tab}`;
/**
 * Each tab's address on its way to core, the newest asked. It stands over whatever core answers
 * meanwhile: an address going back and forth would take the page with it (re-review RR1).
 */
const addressSaves = new Map<string, string>();

/** A tab's kept address, as core last gave it; empty for a tab given none, `undefined` for no tab. */
export function tabUrl(state: Pick<HiveStore, "previewTabs">, project: string, tab: number): string | undefined {
  return state.previewTabs[project]?.tabs.find((t) => t.id === tab)?.url;
}

/** The tab that shows in a project, and its address (`null` for none given); `null` with no tabs. */
export function shownTab(state: Pick<HiveStore, "previewTabs">, project: string): { tab: number; url: string | null } | null {
  const view = state.previewTabs[project];
  const tab = view?.tabs.find((t) => t.id === view.shown);
  return tab ? { tab: tab.id, url: tab.url === "" ? null : tab.url } : null;
}
/** The address each tab's page is being taken to, until it says it is loading it. */
const previewAwaiting = new Map<string, string | null>();
/**
 * The address each tab's page was last shown at or reached by itself (a load, a session's
 * call): a show at it again only shows the page (7b.6 re-review RR4, third round T1).
 */
const previewShown = new Map<string, string>();

/** How many of Accept & Save's writes the store keeps for the editors (`instructionsSaved`). */
const SAVES_KEPT = 20;

/** A pane beside a project's sessions (see `sidePane`). */
export type SidePane = "preview" | "agents" | "git" | "tasks";

/** `counts` with `project`'s set from `list`: none listed when nothing is left to do. */
function withCount(counts: Record<string, OpenCount>, project: string, list: TaskList): Record<string, OpenCount> {
  const open = openCount(list);
  const was = counts[project];
  if ((was?.phases ?? 0) === open.phases && (was?.tasks ?? 0) === open.tasks) return counts;
  const rest = { ...counts };
  delete rest[project];
  return open.tasks > 0 ? { ...rest, [project]: open } : rest;
}

/** `sidePane` with `project`'s set to `pane`, or taken away for `null`. */
function withPane(panes: Record<string, SidePane>, project: string, pane: SidePane | null): Record<string, SidePane> {
  if ((panes[project] ?? null) === pane) return panes;
  const next = { ...panes };
  if (pane === null) delete next[project];
  else next[project] = pane;
  return next;
}

/** What decides which side pane shows beside the session in view. */
type Room = Pick<HiveStore, "view" | "sidePane" | "claudeMdOpen" | "skillsOpen" | "agentsOpen">;

/** The Agent Instructions room (CLAUDE.md, skills or agents) is open in `project`. */
export function instructionsShown(s: Pick<HiveStore, "claudeMdOpen" | "skillsOpen" | "agentsOpen">, project: string): boolean {
  return s.claudeMdOpen === project || s.skillsOpen === project || s.agentsOpen === project;
}

/**
 * `pane` shows beside the session in view: its project keeps it, and the Agent Instructions room is
 * not open there. The room is one of the side panes since 7b.36 (the user's request of 2026-11-24):
 * one shows at a time, so a pane a session opened under it waits for the room to close.
 */
function paneShown(s: Room, pane: SidePane): boolean {
  return s.view.kind === "session" && s.sidePane[s.view.project] === pane && !instructionsShown(s, s.view.project);
}

/** Whether the preview pane is open beside the session in view, as its project keeps it. */
export function previewIsOpen(s: Room & Pick<HiveStore, "settings">): boolean {
  return paneShown(s, "preview") && featureOn(s, "preview");
}

/** The most of a message a reply quotes, in characters. */
const QUOTE_CHARS = 600;

/** What a reply to a session's message is sent as (7b.52): the message quoted, then the words. */
export function replyText(message: Pick<InboxMessage, "title" | "text">, text: string): string {
  const chars = [...message.text];
  const quoted = chars.length > QUOTE_CHARS ? `${chars.slice(0, QUOTE_CHARS).join("").trimEnd()}…` : message.text;
  const lines = [message.title, ...quoted.split("\n")].map((line) => `> ${line}`.trimEnd());
  return `In reply to the message you left me:\n\n${lines.join("\n")}\n\n${text.trim()}`;
}

const NO_MESSAGES: InboxMessage[] = [];

/** The messages the tiles and the rail count: none while the user has them turned off (7b.52). */
export function inboxShown(s: Pick<HiveStore, "settings" | "inbox">): InboxMessage[] {
  return featureOn(s, "inbox") ? s.inbox : NO_MESSAGES;
}

/** The Messages pane shows (7b.52). */
export function inboxOpen(s: Pick<HiveStore, "settings" | "inboxOpen">): boolean {
  return s.inboxOpen && featureOn(s, "inbox");
}

/** Whether a feature the user may turn off is on in Settings (7b.45, t552); on until read. */
export function featureOn(s: Pick<HiveStore, "settings">, name: keyof Features): boolean {
  return s.settings?.features?.[name] ?? true;
}

/** Whether the active agents pane is open beside the session in view, as its project keeps it. */
export function agentsPaneOpen(s: Room): boolean {
  return paneShown(s, "agents");
}

/** The task list's pane is open beside the shown project's chat (7b.33). */
export function tasksPaneOpen(s: Room & Pick<HiveStore, "settings">): boolean {
  return paneShown(s, "tasks") && tasksOn(s);
}

/** The task lists are on in Settings (7b.33; on by default since 7b.45); off until the settings are read. */
export function tasksOn(s: Pick<HiveStore, "settings">): boolean {
  return s.settings?.taskLists ?? false;
}

/** The git pane is open beside the shown project's chat (item 265). */
export function gitPaneOpen(s: Room & Pick<HiveStore, "settings">): boolean {
  return paneShown(s, "git") && featureOn(s, "git");
}

/**
 * The Agent Instructions room closed, keeping what its editor held: as a switch of its tabs, the
 * editor going keeps unsaved text in its `away` and stars the button (items 190, 193).
 */
const ROOM_CLOSED = {
  claudeMdOpen: null,
  claudeMdDirty: false,
  claudeMdLeaving: false,
  skillsOpen: null,
  skillsDirty: false,
  skillsLeaving: false,
  agentsOpen: null,
  agentsDirty: false,
  agentsLeaving: false,
} as const;

/**
 * Whether something Hive draws over the window hides the preview's page, a native surface nothing
 * can be drawn over: the settings page, Ctrl K, the close dialog, an image, a link's menu (7b.6
 * review finding 9), the commands dialog, the CLAUDE.md dialog, or a chat's handoff dialogs,
 * which open beside a chat's own preview (7b.42).
 */
export function previewCovered(s: HiveStore): boolean {
  // A quick menu (Commands, the header's More, the terminal's shell picker) drops down over the
  // preview too (the user's report, 2026-11-11).
  return s.settingsOpen || s.paletteOpen || s.closeAsked !== null || s.image !== null || s.linkMenu !== null || s.rowMenu !== null || s.commandsOpen !== null || s.claudeMdOpen !== null || s.skillsOpen !== null || s.agentsOpen !== null || s.cleanup !== null || s.contextList !== null || s.projectDialog !== null || s.handoff !== null || s.chatHandoff !== null || s.linkCard !== null || s.quickMenu;
}

/** A list of the Context breakdown that opens whole (item 184). */
export type ContextList = "skills" | "memoryFiles" | "mcpTools" | "agents";

/** The changes to a CLAUDE.md accepted this run, counted. */
/**
 * A change the user accepted on a card, waiting for its editor (items 215 to 217). `version` is the
 * file's as it read when the change arrived, a moment after core built it: `undefined` while that
 * read is on its way, `null` when it failed (a new agent's file, not written yet, has none). An
 * editor that reads its file only after the change arrived keeps that version, so its Save is
 * refused when the file changed in between, rather than writing over that change.
 */
export type WaitingEdit<F> = { project: string; file: F; text: string; serial: number; arrivedMs: number; version?: string | null };

function waiting<F>(project: string, file: F, text: string, serial: number): WaitingEdit<F> {
  return { project, file, text, serial, arrivedMs: Date.now() };
}

/** Reads the file's version for a waiting change, then hands the change back with it. */
function versionOf<F>(edit: WaitingEdit<F>, read: () => Promise<{ version: string | null }>, done: (edit: WaitingEdit<F>) => void) {
  read().then(
    (file) => done({ ...edit, version: file.version }),
    () => done({ ...edit, version: null }),
  );
}

let claudeMdEdits = 0;
let skillEdits = 0;
let agentEdits = 0;

/** A project's name: its tile's, else its key's last folder. */
export function projectName(state: HiveStore, project: string): string {
  const tile = holders(state.overview).find((t) => t.key === project);
  return tile?.name ?? project.split(/[\\/]/).filter(Boolean).pop() ?? project;
}

/**
 * Whose session it is: `codex` for a Codex session (7b.28), `antigravity` for an Antigravity one
 * (7b.38), else Claude's (`null`). An agent of Hive's tools is told by its run's model: the
 * overview may not list it, and its card then said Claude asked (the user's report, 2026-12-27).
 */
export function sessionEngine(state: HiveStore, session: string): OtherEngine | null {
  const drafted = state.drafts[session]?.engine;
  if (drafted) return drafted;
  for (const { agents } of Object.values(state.live)) {
    const model = agents.find((run) => run.session === session)?.model;
    if (model !== undefined) return model.startsWith("codex:") ? "codex" : model.startsWith("agy:") ? "antigravity" : null;
  }
  const tile = holders(state.overview).find((t) => t.sessions.some((s) => s.id === session));
  const engine = tile?.sessions.find((s) => s.id === session)?.engine;
  return engine === "codex" || engine === "antigravity" ? engine : null;
}

const CHECKING: CliStatus = { version: { kind: "checking" }, login: { kind: "checking" } };

/** How long a call to the shell holds the ones after it in a queue, as long as the engine waits on the CLI. */
export const PANE_CALL_MS = 30_000;
export const PANE_STUCK = "The preview pane did not answer Hive within 30 s. Its later steps went ahead.";
export const LOAD_STUCK = "A link in the preview pane did not answer Hive within 30 s. Its later steps went ahead.";
export const SESSION_STUCK = "Reading a session did not answer within 30 s. Its later steps went ahead.";

/** Where a link opened in the preview takes the pane. */
type LoadPlace = { project: string; url: string };

/** Whether the pane's address is where a load went; a redirect may have moved a published artifact's. */
export function samePlace(shown: string | null | undefined, wanted: string): boolean {
  if (shown === wanted) return true;
  const artifact = canvasId(wanted);
  return artifact !== null && !!shown && canvasId(shown) === artifact;
}

/**
 * Whether the newest link goes again once a load has answered late: only when what the pane shows is
 * where that load went, so it overtook the link, and in that load's own project (7b.14 re-review 3).
 */
export function goesAgain(late: LoadPlace | null, shown: string | null | undefined, newest: LoadPlace): boolean {
  return late !== null && newest.project === late.project && samePlace(shown, late.url);
}

/** Settles when `call` has, or once it has held its queue for `PANE_CALL_MS`, which the banner says. */
export function overOrStuck(call: Promise<unknown>, stuck = PANE_STUCK): Promise<void> {
  return new Promise((done) => {
    const timer = setTimeout(() => {
      useHive.setState({ error: stuck });
      done();
    }, PANE_CALL_MS);
    const over = () => {
      clearTimeout(timer);
      done();
    };
    call.then(over, over);
  });
}

/** Whether a process runs a session now, in Hive or elsewhere, as far as Hive can tell. */
export function processRuns(s: Pick<HiveStore, "live" | "overview">, session: string): boolean {
  const live = s.live[session];
  for (const tile of holders(s.overview)) {
    const found = tile.sessions.find((one) => one.id === session);
    if (found) return processUp(found, live);
  }
  const kind = live?.process.kind;
  return kind === "live" || kind === "starting";
}

export const useHive = create<HiveStore>()((set, get) => {
  /**
   * Each project's notes saves, counted: those sent, and the latest whose answer was taken, so an
   * earlier one's late answer never replaces a later one's (review RV13), yet is taken when the
   * later one failed (re-review RR7).
   */
  const noteSaves = new Map<string, { sent: number; taken: number }>();
  /** Run in terminal's runs, counted, so each is told from the next (Phase 7b.7). */
  let runs = 0;
  /** Jumps to a message, counted, so the same message can be jumped to twice. */
  let jumps = 0;
  /** The last explanation's number, and what each one asked again had before it (7b.50). */
  let explainAsks = 0;
  const explainedBefore = new Map<number, Explained>();
  /** Each repository's read running, and the one asked after it started (see `readGit`). */
  const gitReading = new Map<string, { now: Promise<string | null>; next: Promise<string | null> | null }>();

  /**
   * Saves a project's notes or its commands, either answering with the whole of what is kept: in
   * one count per project, so a late answer never replaces a later save's (review RV13).
   */
  async function saveNotesWith(project: string, save: () => Promise<ProjectNotes>): Promise<string | null> {
    const saves = noteSaves.get(project) ?? { sent: 0, taken: 0 };
    noteSaves.set(project, saves);
    const serial = ++saves.sent;
    try {
      const kept = await save();
      if (serial > saves.taken) {
        saves.taken = serial;
        set({ notes: { ...get().notes, [project]: kept } });
      }
      return null;
    } catch (e) {
      return errorText(e);
    }
  }

  /** Each setting's choices sent so far, so an older answer knows a newer choice was made. */
  const choices = new Map<keyof Settings, number>();

  /**
   * Sends a choice already shown (`pick`) to the shell; when the shell answers with an error,
   * shows it and puts the settings back to what core holds (review RV5): a refused choice was not
   * kept and must not show as chosen, while one core kept for the run but could not save stays.
   * When a newer choice of the same setting has been sent since, its own answer decides, so an
   * older failure reads nothing back over it (re-review RR3). Answers the error's text, or
   * `null` when the shell kept the choice. A caller that shows the error where the choice was made
   * says `inPlace`, and the window's banner does not say it again (7b.6 review finding 13).
   */
  async function kept(keys: (keyof Settings)[], send: () => Promise<Settings>, inPlace = false): Promise<string | null> {
    const mine = keys.map((k) => {
      const n = (choices.get(k) ?? 0) + 1;
      choices.set(k, n);
      return n;
    });
    try {
      await send();
      return null;
    } catch (e) {
      if (!inPlace) set({ error: errorText(e) });
      if (keys.some((k, i) => choices.get(k) !== mine[i])) return errorText(e);
      try {
        const held = await ipc().settings();
        const picked = { ...get().picked };
        for (const k of keys) delete picked[k];
        set({ picked, settings: { ...held, ...picked } });
      } catch (again) {
        set({ error: `${errorText(e)}; and the settings could not be read back: ${errorText(again)}` });
      }
      return errorText(e);
    }
  }

  /** Changes the settings shown, and keeps the change over the file's read. */
  function pick(change: Partial<Settings>) {
    set({ picked: { ...get().picked, ...change }, settings: { ...(get().settings ?? NO_SETTINGS), ...change } });
  }

  /**
   * Takes an overview unless a newer one is already shown: command answers and the shell's
   * events travel separately and can arrive out of order.
   */
  function takeOverview(overview: Overview) {
    const shown = get().overview;
    // For the launch bench's breakdown: the first overview is here, before anything is drawn of it.
    if (!shown) performance.mark("hive-overview");
    if (!shown || overview.revision >= shown.revision) set({ overview });
  }

  /** Runs a command that answers with the overview; a failure is shown, never thrown. */
  async function overviewCommand(command: () => Promise<Overview>): Promise<boolean> {
    try {
      takeOverview(await command());
      return true;
    } catch (e) {
      set({ error: errorText(e) });
      return false;
    }
  }

  function patchSession(session: string, patch: Partial<SessionState>) {
    const current = get().sessions[session];
    if (!current) return;
    set({ sessions: { ...get().sessions, [session]: { ...current, ...patch } } });
  }

  /**
   * Per session, the last fetch queued. The fetches that change a session's items (its first
   * page, the window fetched again after the history, each earlier page) run one after another,
   * so none answers onto items another has just replaced, and each reads the session as it is
   * when it runs. Every task handles its own failure.
   */
  const queues = new Map<string, Promise<void>>();

  function queued(session: string, task: () => Promise<void>): Promise<void> {
    const before = queues.get(session) ?? Promise.resolve();
    const run = before.then(task);
    // A call that never answers holds what follows for 30 s at most, from when it begins (item 113).
    queues.set(
      session,
      before.then(() => overOrStuck(run, SESSION_STUCK)),
    );
    return run;
  }

  /** The project a session belongs to: its tile's key, or the project it was started in. */
  function projectOf(session: string): string | null {
    const tile = holders(get().overview).find((t) => t.sessions.some((s) => s.id === session));
    return tile?.key ?? get().drafts[session]?.project ?? null;
  }

  /** Starts the session's process unless one runs, or the engine would refuse it. */
  function start(session: string) {
    const where = get().whereabouts[session];
    // Never for a session live elsewhere, or with live status unknown (the engine would refuse).
    if (where?.kind === "elsewhere" || where?.kind === "unknown") return;
    const process = get().live[session]?.process.kind;
    if (process === "live" || process === "starting") return;
    const cwd = cwdOf(session);
    if (cwd === null) return;
    const target = sendTarget(session, cwd);
    engineCommand(() => ipc().warm(target));
  }

  /**
   * Whose session it is: `codex` for a Codex session (7b.28), `antigravity` for an Antigravity one
   * (7b.38), else Claude's (`null`).
   */
  function engineOf(session: string): OtherEngine | null {
    return sessionEngine(get(), session);
  }

  /** The folder a session runs in: its project's path. */
  function cwdOf(session: string): string | null {
    const draft = get().drafts[session];
    if (draft) return draft.cwd;
    const tile = holders(get().overview).find((t) => t.sessions.some((s) => s.id === session));
    return tile?.path ?? null;
  }

  /**
   * Waits for `session`, just sent a message, to take it: `null` once it does, or why it was refused
   * or failed to start. A Claude process that runs has it. Codex and Antigravity still have their
   * session to open then, which can fail: their turn says it went, and a process that ended or was
   * restarted before one dropped it. `uuid`: the message's. `before`: the state seen before the
   * send, whose refusal is an older one's.
   */
  function started(session: string, uuid: string, before: LiveState | undefined): Promise<string | null> {
    const since = before?.revision ?? -1;
    const took = (live: LiveState) => live.process.kind === "live" && (engineOf(session) === null || live.turn.kind === "working" || live.turns > (before?.turns ?? 0));
    return new Promise((resolve) => {
      let stop = () => {};
      /** Its process has been seen up since the send, and the message on its way. */
      let up = false;
      let held = false;
      const look = (): boolean => {
        const live = get().live[session];
        if (!live) return false;
        const asleep = live.process.kind === "asleep";
        const waits = live.sent.some((m) => m.uuid === uuid);
        if (took(live)) resolve(null);
        else if (live.revision > since && ((asleep && (live.refused || up)) || (held && !waits))) resolve(live.notice ?? "The session did not take it.");
        else {
          up ||= !asleep && live.revision > since;
          held ||= waits;
          return false;
        }
        stop();
        return true;
      };
      if (!look()) stop = useHive.subscribe(look);
    });
  }

  /** Sends the user's reply to a session's message (7b.52), and closes the message once it went. */
  async function sendReply(message: InboxMessage, text: string, pastLimit: boolean): Promise<string | null> {
    const { session } = message;
    // A session not opened this run is read first: its transcript says the model and mode it
    // goes on with, as the composer's send has them.
    get().loadSession(session);
    await queued(session, async () => {});
    if (!pastLimit) {
      const why = await get().pastLimit(session);
      if (why !== null) return why;
    }
    const before = get().live[session];
    const uuid = crypto.randomUUID();
    if (!(await get().send(session, replyText(message, text), [], false, uuid, pastLimit))) return null;
    // The engine takes a send to a sleeping session before it looks whether it may start it: the
    // message and what was typed go only once a process has the reply.
    const refused = await started(session, uuid, before);
    if (refused === null) await get().closeInbox(message.id, true);
    else set({ error: `Your reply did not go, and is still in Messages. ${refused}` });
    return null;
  }

  /** What a start or a send names of a session: as its draft, its picks and its transcript have it. */
  function sendTarget(session: string, cwd: string, resumeUnknown = false): Target {
    const { drafts, choices, facts } = get();
    const start = drafts[session]?.start;
    // A fork goes on with the model its source ran on, which its limits are checked for.
    const model = facts[session]?.model ?? (start?.kind === "fork" ? facts[start.from]?.model : null) ?? null;
    return targetFor(session, cwd, drafts[session], choices[session], resumeUnknown, facts[session]?.mode ?? null, engineOf(session), model);
  }

  /**
   * A tab's page says it is loading `url` (a link followed, a redirect, a session's call): the
   * tab keeps the address, so its pane opens there next, unless the pane is taking the page
   * elsewhere and this is the page before (re-review RR1). Each page names its project and tab
   * (Phase 7b.6, 7b.8), so the address goes to that tab, shown or not (7b.5 review RV4).
   */
  function previewLoading(project: string, tab: number, url: string, asked: string | null) {
    const key = pageKey(project, tab);
    const at = href(url);
    const waiting = previewAwaiting.get(key);
    if (waiting !== undefined) {
      // The start says the address its load was asked for, and names itself by where the load
      // went: one asked before is dropped, and the first of the address awaited ends the wait,
      // a redirect's included (7b.6 review finding 5).
      if ((asked === null ? null : href(asked)) !== waiting) return;
      previewAwaiting.delete(key);
    }
    previewLoaded.set(key, at);
    // The page is there by itself: showing the pane at it later takes it nowhere (third round T1).
    previewShown.set(key, url);
    // A load heard after its tab closed is nobody's (review F9); a project whose tabs are not read
    // yet may hold it.
    const read = get().previewTabs[project];
    if (read && !read.tabs.some((t) => t.id === tab)) return;
    if (previewable(url) && tabUrl(get(), project, tab) !== url) void get().setPreviewTabUrl(project, tab, url);
  }

  /** Closes `project`'s preview pane, leaving its active agents pane, if that is the one open. */
  function closePreviewIn(project: string) {
    const panes = get().sidePane;
    if (panes[project] === "preview") set({ sidePane: withPane(panes, project, null) });
  }

  /**
   * The user opened `pane` beside the session in view (7b.36): it takes the room, from the Agent
   * Instructions room too, whose editor keeps its unsaved text for its return.
   */
  function showPane(project: string, pane: SidePane) {
    set({ sidePane: withPane(get().sidePane, project, pane), ...(instructionsShown(get(), project) ? ROOM_CLOSED : {}) });
  }

  /**
   * The Agent Instructions room opens in `project` (7b.36): beside the session in view it takes the
   * room from the other side panes, as each of them does from the rest. In the Focus view, where the
   * CLAUDE.md editor is a dialog, nothing beside a session changes.
   */
  function roomTaken(project: string): Pick<HiveStore, "sidePane"> | Record<string, never> {
    const view = get().view;
    return view.kind === "session" && view.project === project ? { sidePane: withPane(get().sidePane, project, null) } : {};
  }

  /**
   * A session's call took a tab's page to `url` (Phase 7b.6): the tab keeps the address at once, so a pane opening now shows the page where the session took it, and its
   * project's pane opens, shown now if that project is in view and when it next shows if not
   * (each project keeps its own pane, the user 2026-11-09).
   */
  function previewDriven(project: string, tab: number, url: string) {
    const key = pageKey(project, tab);
    previewAwaiting.set(key, href(url));
    // The session took the page there: the pane showing it later takes it nowhere, where the
    // page's own routes may have moved it since (third round T1).
    previewShown.set(key, url);
    if (tabUrl(get(), project, tab) !== url) void get().setPreviewTabUrl(project, tab, url);
    // A session started with the preview on keeps its tools; switched off since, the pane in
    // view stays (7b.45 re-review).
    if (featureOn(get(), "preview")) set({ sidePane: withPane(get().sidePane, project, "preview") });
  }

  /**
   * Core's word on a project's tabs. Each call runs as a task of its own, so an answer can land
   * after a newer one: the highest revision stands (review F4). A change that holds only for this
   * run says so (review F3).
   */
  function takeTabs(project: string, tabs: TabsView) {
    if (tabs.unsaved) set({ error: tabs.unsaved });
    const now = get().previewTabs[project];
    if (now && tabs.revision < now.revision) return;
    const held = tabs.tabs.map((t) => {
      const saving = addressSaves.get(pageKey(project, t.id));
      return saving === undefined ? t : { ...t, url: saving };
    });
    set({ previewTabs: { ...get().previewTabs, [project]: { ...tabs, tabs: held } } });
  }

  /** The chips' counts, from every live state. */
  function counts(live: Record<string, LiveState>) {
    const waiting: Waiting[] = [];
    let sideJobs = 0;
    for (const state of Object.values(live)) {
      if (needsYou(state)) waiting.push({ project: projectOf(state.session) ?? "", session: state.session });
      sideJobs += state.jobs.filter((job) => job.state === "started").length;
    }
    return { waiting, sideJobs };
  }

  /** What the daily goal has told the user this run. */
  const goalTold = new Set<string>();

  /** Takes the plan's usage a process reported: newer than any kept, and kept for the next run by core. */
  function takeUsage(usage: PlanUsage) {
    // As core kept it, the last Fable window merged in (7b.32 review finding 6).
    pick({ planUsage: usage });
    set({ usageFresh: true });
    const notice = goalNotice(usage.sevenDay, get().settings?.usageGoal, Date.now(), goalTold);
    if (notice !== null) {
      set({ goalNotice: notice });
      // A flash that cannot be made loses nothing: the banner says it.
      ipc().flashWindow().catch(() => undefined);
    }
  }

  /** Takes a live state unless a newer one is shown; its overlay is the reply as of then. */
  /**
   * The tab a command naming `shell` runs in (item 243): the one shown when it runs that shell, else
   * the first that does, shown now, else a new tab in it. Null, with a notice, when no tab runs it
   * and the dock holds no more, or the shell is not on this machine.
   */
  function tabForShell(project: string, shell: string): number | null {
    const state = get();
    const found = state.shells.find((s) => s.id === shell);
    if (state.shells.length > 0 && found === undefined) {
      set({ error: `This command runs in ${shell}, which is not on this machine.` });
      return null;
    }
    const tabs = termTabsOf(state, project);
    if (shellOfTab(state, project, tabs.shown) === shell) return tabs.shown;
    const other = tabs.tabs.find((t) => shellOfTab(state, project, t) === shell);
    if (other !== undefined) {
      get().showTermTab(project, other);
      return other;
    }
    // The Run starts the new tab's shell; the tab itself starts none (one start, not two).
    const made = get().addTermTab(project, shell, false);
    if (made === null) set({ error: `No terminal runs ${found?.label ?? shell}, and the dock holds ${TERM_TABS_MAX}: close one to run this.` });
    return made;
  }

  /** The links followed and not yet opened, each opened in turn (item 244). */
  async function takeLinks() {
    let all: Followed[];
    try {
      all = await ipc().takeLinks();
    } catch (e) {
      set({ error: errorText(e) });
      return;
    }
    for (const followed of all) await get().followHive(followed);
  }

  /**
   * Takes what the shell says of a terminal. A tab not in the strip comes back to it (a reload:
   * core still runs it), unless it is below the project's next number, a tab closed this run, whose
   * end is late news and is let go (item 233).
   */
  function takeTerminal(info: TerminalInfo) {
    const tabs = termTabsOf(get(), info.project);
    if (!tabs.tabs.includes(info.tab)) {
      if (info.tab < tabs.next) return;
      const all = [...tabs.tabs, info.tab].sort((a, b) => a - b);
      set({ termTabs: { ...get().termTabs, [info.project]: { ...tabs, tabs: all, next: Math.max(tabs.next, info.tab + 1) } } });
    }
    // A tab keeps the shell it first ran: a Restart starts that one again, whatever the default
    // says by then, as a command routed to it by that shell expects (7b.24 review finding 1).
    const now = termTabsOf(get(), info.project);
    // Running or already ended (a reload's snapshot, re-review RR4): either way, the shell it ran.
    if (now.shells?.[info.tab] === undefined) {
      set({ termTabs: { ...get().termTabs, [info.project]: { ...now, shells: { ...now.shells, [info.tab]: info.shellId } } } });
    }
    const terminals = get().terminals;
    set({ terminals: { ...terminals, [info.project]: { ...terminals[info.project], [info.tab]: info } } });
    // A line left unsent in a shell that ended is gone with it: its card may type it again (item 249).
    if (info.state.kind === "exited") {
      const tab = `${info.tab}:${info.project}`;
      const gone = [...typedTab].filter(([, at]) => at === tab).map(([card]) => card);
      const typed = withoutTyped(get().typedCards, gone);
      if (typed !== get().typedCards) set({ typedCards: typed });
    }
  }

  function takeLive(state: LiveState) {
    const shown = get().live[state.session];
    if (shown && shown.revision > state.revision) return;
    // The deltas this state's overlay holds are those numbered up to its textSeq: one at or below it
    // is dropped as it comes, and one past it, sent after the state was taken, is kept (item 222).
    textSeq.set(state.session, state.textSeq);
    // The process a draft left reads ended: picks reach the session again (7b.29 re-review RR1).
    if (state.process.kind !== "live" && state.process.kind !== "starting") stopping.delete(state.session);
    // The message reached a process, in the view or not: a later refusal must not bring it back.
    if (state.process.kind === "live") onWay.delete(state.session);
    const live = { ...get().live, [state.session]: state };
    set({ live, overlays: { ...get().overlays, [state.session]: state.overlay }, ...counts(live) });
    // A question card no longer waiting lets its picks go (item 237).
    const picks = withoutGoneCards(get().cardPicks, state);
    if (picks !== get().cardPicks) set({ cardPicks: picks });
    // So does a proposal's Typed mark, once no session holds its card (item 249).
    const held = new Set(Object.values(live).flatMap((l) => l.proposals.map((p) => p.requestId)));
    const typed = withoutTyped(get().typedCards, Object.keys(get().typedCards).filter((card) => !held.has(card)));
    if (typed !== get().typedCards) set({ typedCards: typed });
    // A level chosen for the session follows a level its process newly reports, a typed /effort
    // included, so the next start keeps it (review RV10). With none chosen, the CLI's own stays.
    // A level reported as before is not news: it may be the old one, still reported while a
    // level just picked is on its way (re-review RR2).
    const chosen = get().choices[state.session];
    const news = state.effort !== shown?.effort;
    if (news && chosen?.effort && state.effort && state.effort !== chosen.effort) {
      set({ choices: { ...get().choices, [state.session]: { ...chosen, effort: state.effort } } });
    }
    // A typed /model is kept for the next start whatever was picked or not (7b.9, item 55): the
    // pool stops the process, and a start without it would run the picker's model or the CLI's.
    if (state.typedModel && state.typedModel !== shown?.typedModel) {
      const now = get().choices[state.session] ?? NO_CHOICES;
      set({ choices: { ...get().choices, [state.session]: { ...now, model: state.typedModel } } });
    }
  }

  /**
   * Streamed text, batched once per animation frame (D5's render discipline): every delta that
   * arrived since the last frame is applied in one store change.
   */
  let pending: TextDelta[] = [];
  let frame: number | null = null;
  /** Per session, the number of the last delta its overlay holds ([`LiveState.textSeq`]). */
  const textSeq = new Map<string, number>();
  function takeText(delta: TextDelta) {
    pending.push(delta);
    if (frame !== null) return;
    const flush = () => {
      frame = null;
      const deltas = pending;
      pending = [];
      if (deltas.length === 0) return;
      const overlays = { ...get().overlays };
      const bySession = new Map<string, TextDelta[]>();
      for (const delta of deltas) {
        const held = textSeq.get(delta.session) ?? 0;
        if (delta.seq <= held) continue;
        textSeq.set(delta.session, delta.seq);
        bySession.set(delta.session, [...(bySession.get(delta.session) ?? []), delta]);
      }
      for (const [session, list] of bySession) overlays[session] = applyDeltas(overlays[session], list);
      set({ overlays });
    };
    frame = typeof requestAnimationFrame === "function" ? requestAnimationFrame(flush) : (setTimeout(flush, 16) as unknown as number);
  }

  /** Rows read from a session's transcript as it grew. */
  function grew(event: GrewEvent) {
    const { session } = event;
    return queued(session, async () => {
      const state = get().sessions[session];
      if (!state) {
        // Not open in the chat: its Focus view's ring and panel still follow it.
        if (event.error === null && inFocus(session)) factsSoon(session);
        return;
      }
      if (event.error !== null) {
        patchSession(session, { error: event.error });
        return;
      }
      if (event.opened) {
        // Its transcript has just appeared: it is no longer a draft, and resumes from now on.
        const drafts = { ...get().drafts };
        delete drafts[session];
        set({ drafts });
        if (state.items.length === 0) {
          patchSession(session, {
            items: event.opened.items,
            more: event.opened.more,
            complete: event.opened.complete,
            sentBefore: event.opened.sentBefore,
            loading: false,
          });
        }
      }
      if (event.changes.length > 0) {
        const now = get().sessions[session]!;
        patchSession(session, { items: applyChanges(now.items, event.changes) });
      }
      factsSoon(session);
    });
  }

  /**
   * Per project, the last Focus request made (a read or a move). A read answered after a newer
   * request began is dropped: its cells may be from before a move (review RV4).
   */
  const focusAsked = new Map<string, number>();
  function askFocus(project: string): number {
    const n = (focusAsked.get(project) ?? 0) + 1;
    focusAsked.set(project, n);
    return n;
  }

  /** Whether a session shows in the open Focus view. */
  function inFocus(session: string): boolean {
    const project = get().focusProject;
    const focus = project ? get().focus[project] : undefined;
    return focus?.sessions.some((s) => s.summary.id === session) ?? false;
  }

  /** Fetches a growing session's facts at most every `FACTS_EVERY_MS`. */
  const factsTimers = new Map<string, ReturnType<typeof setTimeout>>();
  function factsSoon(session: string) {
    if (factsTimers.has(session)) return;
    factsTimers.set(
      session,
      setTimeout(() => {
        factsTimers.delete(session);
        void fetchFacts(session);
      }, FACTS_EVERY_MS),
    );
  }

  /**
   * Whether the engine takes a model or mode for the session now: its process runs, or is
   * starting, when the choice goes with the start (third round T2). Asleep, the choice waits in
   * `choices` for the next start's target.
   */
  function reachable(session: string): boolean {
    // A draft's process of the engine it left is going: nothing is sent to it (7b.29 review 2).
    if (stopping.has(session)) return false;
    const process = get().live[session]?.process.kind;
    return process === "live" || process === "starting";
  }

  /** A command to the engine; a failure is shown, never thrown. */
  function engineCommand(command: () => Promise<void>) {
    command().catch((e: unknown) => set({ error: errorText(e) }));
  }

  /** The events on the messages (7b.52) so far: an answer one came before may be older than it. */
  let inboxEvents = 0;
  /** The calls on the messages, one after another, so their answers come in order. */
  let inboxCalls: Promise<void> = Promise.resolve();
  function inboxCall(call: () => Promise<InboxMessage[]>, failed = (why: string) => set({ error: why })): Promise<void> {
    inboxCalls = inboxCalls.then(async () => {
      try {
        let events = inboxEvents;
        let inbox = await call();
        while (events !== inboxEvents) {
          events = inboxEvents;
          inbox = await ipc().inbox();
        }
        set({ inbox, inboxFailed: null });
      } catch (e) {
        failed(errorText(e));
      }
    });
    return inboxCalls;
  }

  /** A read of Codex's models is under way (7b.29): a second asking waits for it. */
  let codexReading = false;
  /** A Codex session's process listed the models this run (7b.31), which no read of the cache replaces. */
  let codexListed = false;
  /** An Antigravity session's lists came (7b.38): a read of the kept ones answered later is older. */
  let agyListed = false;
  /** Claude Code's model catalog was asked for this run (7b.31): once is enough. */
  let claudeReading = false;

  /** Drafts whose warm process of the engine they left is being stopped (7b.29 review 2). */
  const stopping = new Set<string>();

  /** A tab for a session Hive starts, with nothing read yet. */
  function draftTab(project: string, session: string, draft: Draft) {
    set({
      drafts: { ...get().drafts, [session]: draft },
      sessions: {
        ...get().sessions,
        [session]: { items: [], more: false, complete: true, loading: false, waiting: false, error: null },
      },
      view: { kind: "session", project, session },
      lastOpened: { ...get().lastOpened, [project]: session },
    });
  }

  /** The last link being opened in the preview, which the next waits for. */
  let previewLoads: Promise<unknown> = Promise.resolve();

  /** How many links have been opened in the preview, and the newest that says where to end up. */
  let previewLoadCount = 0;
  let newestPlace: { load: () => Promise<void>; place: LoadPlace } | null = null;

  /**
   * Runs `load` after the one before, whose tab it may want: a double click opens one (item 70).
   * One the shell never answers holds the rest only for a while, as the pane's queue does. When it
   * does answer, late, the banner that said it had not is over, and if what shows now is where it
   * went, it overtook a newer link, which goes again (item 134). Where the pane shows anything else,
   * the user has moved on since, and it stays (review 4). `place` says where `load` takes the pane,
   * which also says it may run twice: it does nothing more if the pane is there. A double click on a
   * stalled shell can still leave two tabs: which of them it asked for cannot be told by then.
   */
  function nextPreviewLoad(load: () => Promise<void>, place: LoadPlace | null = null) {
    const order = ++previewLoadCount;
    newestPlace = place && { load, place };
    const run = previewLoads.then(load);
    void run.catch((e: unknown) => set({ error: errorText(e) }));
    let answered = false;
    let late = false;
    const settle = () => {
      answered = true;
      if (!late) return;
      if (get().error === LOAD_STUCK) set({ error: null });
      const shown = place && shownTab(get(), place.project)?.url;
      if (order !== previewLoadCount && newestPlace && goesAgain(place, shown, newestPlace.place)) {
        nextPreviewLoad(newestPlace.load, newestPlace.place);
      }
    };
    run.then(settle, settle);
    previewLoads = previewLoads.then(() =>
      overOrStuck(run, LOAD_STUCK).then(() => {
        late = !answered;
      }),
    );
  }

  /** Takes the tab showing in `project` to `url`, or opens one there when none shows. */
  async function loadInPreview(project: string, url: string) {
    if (!get().previewTabs[project]) await get().loadPreviewTabs(project);
    const shown = shownTab(get(), project);
    if (shown === null) await get().openPreviewTab(project, url, true);
    else if (shown.url !== url.trim()) await get().setPreviewTabUrl(project, shown.tab, url);
  }

  /** An open session's facts, fetched again whenever its items are, and the user's messages with them. */
  async function fetchFacts(session: string) {
    void fetchMessages(session);
    try {
      const facts = await ipc().facts(session);
      set({ facts: { ...get().facts, [session]: facts } });
    } catch (e) {
      // A session shown only in the Focus view has no chat to say it in (review RV9).
      if (get().sessions[session]) patchSession(session, { error: errorText(e) });
      else set({ error: errorText(e) });
    }
  }

  /** An open session's messages from the user (Phase 7b.7, item 45). */
  async function fetchMessages(session: string) {
    try {
      const messages = await ipc().userMessages(session);
      set({ messages: { ...get().messages, [session]: messages } });
    } catch (e) {
      if (get().sessions[session]) patchSession(session, { error: errorText(e) });
      else set({ error: errorText(e) });
    }
  }

  /**
   * Fetches something a row asked for once, keeping it for the run; one that failed is asked
   * for again the next time.
   */
  function fetchOnce<T>(
    read: () => Record<string, Fetched<T>>,
    write: (all: Record<string, Fetched<T>>) => void,
    key: string,
    fetch: () => Promise<T>,
  ) {
    const known = read()[key];
    if (known && known.state !== "failed") return;
    write({ ...read(), [key]: { state: "loading" } });
    fetch().then(
      (value) => write({ ...read(), [key]: { state: "done", value } }),
      (e: unknown) => write({ ...read(), [key]: { state: "failed", error: errorText(e) } }),
    );
  }

  /** The page before the first item shown, added above it. */
  /** Loads the page above a session's first item. */
  function fetchEarlier(session: string) {
    return prepend(session, (first) => ipc().earlier(session, first));
  }

  /**
   * Adds a page `load` reads above a session's first item (given its file offset) to the items
   * shown; `load` answers null when there is nothing to read.
   */
  async function prepend(session: string, load: (first: number) => Promise<SessionPage> | null) {
    const first = get().sessions[session]?.items[0];
    if (!first) {
      patchSession(session, { loading: false });
      return;
    }
    const reading = load(first.pos);
    if (!reading) return;
    patchSession(session, { loading: true, waiting: false });
    try {
      const page = await reading;
      const now = get().sessions[session]!;
      // An item read while the history was still coming in can turn up again; show it once.
      const shown = new Set(now.items.map((item) => item.id));
      const fresh = page.items.filter((item) => !shown.has(item.id));
      patchSession(session, {
        items: [...fresh, ...now.items],
        more: page.more,
        complete: page.complete || now.complete,
        // What it says has arrived above it may have been read since the page before it.
        sentBefore: page.sentBefore ? [...new Set([...(now.sentBefore ?? []), ...page.sentBefore])] : now.sentBefore,
        loading: false,
        waiting: page.items.length === 0 && !page.complete,
      });
    } catch (e) {
      patchSession(session, { loading: false, error: errorText(e) });
    }
  }

  /**
   * A session's whole file has been read (or reading it failed). Reading it can drop or move
   * items the first page showed, so the window shown is fetched again from the finished model;
   * an earlier page that came back empty while it was being read is asked for again.
   */
  function historyRead(session: string, error: string | null) {
    return queued(session, async () => {
      const state = get().sessions[session];
      if (!state) return;
      if (error !== null) {
        patchSession(session, { error });
        return;
      }
      try {
        const page = await ipc().latest(session, Math.max(state.items.length, PAGE_ITEMS));
        patchSession(session, {
          items: page.items,
          more: page.more,
          complete: page.complete,
          sentBefore: page.sentBefore,
          error: null,
        });
      } catch (e) {
        patchSession(session, { error: errorText(e) });
        return;
      }
      await fetchFacts(session);
      if (get().sessions[session]?.waiting) await fetchEarlier(session);
      // A search run while the history was read is run again over all of it.
      const search = get().search;
      if (search?.session === session && search.query) void get().findText(search.query);
    });
  }

  return {
    overview: null,
    loadError: null,
    cli: CHECKING,
    settings: null,
    picked: {},
    notes: null,
    notesAccepted: {},
    notesFailed: null,
    tasks: {},
    tasksFailed: {},
    taskCounts: {},
    async loadTasks(project) {
      try {
        const list = await ipc().tasks(project);
        const failed = { ...get().tasksFailed };
        delete failed[project];
        set({ tasks: { ...get().tasks, [project]: list }, tasksFailed: failed, taskCounts: withCount(get().taskCounts, project, list) });
      } catch (e) {
        set({ tasksFailed: { ...get().tasksFailed, [project]: errorText(e) } });
      }
    },
    async changeTasks(project, change) {
      try {
        const list = await ipc().changeTasks(project, change);
        set({ tasks: { ...get().tasks, [project]: list }, taskCounts: withCount(get().taskCounts, project, list) });
        return true;
      } catch (e) {
        set({ error: errorText(e) });
        return false;
      }
    },
    notesOpen: null,
    commandsOpen: null,
    cleanup: null,
    agyRemoving: null,
    projectDialog: null,
    openProjectDialog(kind, key) {
      set({ projectDialog: { kind, key } });
    },
    closeProjectDialog() {
      set({ projectDialog: null });
    },
    setAlias: (key, alias) => overviewCommand(() => ipc().setAlias(key, alias)),
    setParent: (key, parent) => overviewCommand(() => ipc().setParent(key, parent)),
    skillsOpen: null,
    skillsDirty: false,
    skillsLeaving: false,
    skillsHeld: {},
    setSkillsHeld(project, held) {
      const { [project]: was, ...others } = get().skillsHeld;
      if (held === (was === true)) return;
      set({ skillsHeld: held ? { ...others, [project]: true } : others });
    },
    skillEdits: [],
    skillEditTaken(serial) {
      set({ skillEdits: get().skillEdits.filter((e) => e.serial !== serial) });
    },
    openSkills(project) {
      // One room, three tabs (item 206): what another pane held waits in its `away`, as on leaving a project.
      set({ skillsOpen: project, skillsLeaving: false, claudeMdOpen: null, claudeMdDirty: false, claudeMdLeaving: false, agentsOpen: null, agentsDirty: false, agentsLeaving: false, instructionsTab: "skills", ...roomTaken(project) });
    },
    agentsOpen: null,
    agentsDirty: false,
    agentsLeaving: false,
    agentsHeld: {},
    setAgentsHeld(project, held) {
      const { [project]: was, ...others } = get().agentsHeld;
      if (held === (was === true)) return;
      set({ agentsHeld: held ? { ...others, [project]: true } : others });
    },
    agentEdits: [],
    agentEditTaken(serial) {
      set({ agentEdits: get().agentEdits.filter((e) => e.serial !== serial) });
    },
    openAgents(project) {
      set({ agentsOpen: project, agentsLeaving: false, claudeMdOpen: null, claudeMdDirty: false, claudeMdLeaving: false, skillsOpen: null, skillsDirty: false, skillsLeaving: false, instructionsTab: "agents", ...roomTaken(project) });
    },
    setAgentsDirty(agentsDirty) {
      set({ agentsDirty });
    },
    closeAgents(discard) {
      if (get().agentsDirty && !discard) set({ agentsLeaving: true });
      else set({ agentsOpen: null, agentsDirty: false, agentsLeaving: false });
    },
    instructionsTab: "claudeMd",
    setSkillsDirty(skillsDirty) {
      set({ skillsDirty });
    },
    closeSkills(discard) {
      if (get().skillsDirty && !discard) set({ skillsLeaving: true });
      else set({ skillsOpen: null, skillsDirty: false, skillsLeaving: false });
    },
    claudeMdOpen: null,
    claudeMdDirty: false,
    claudeMdLeaving: false,
    claudeMdHeld: {},
    setClaudeMdHeld(project, held) {
      const { [project]: was, ...others } = get().claudeMdHeld;
      if (held === (was === true)) return;
      set({ claudeMdHeld: held ? { ...others, [project]: true } : others });
    },
    claudeMdEdits: [],
    claudeMdEditTaken(serial) {
      set({ claudeMdEdits: get().claudeMdEdits.filter((e) => e.serial !== serial) });
    },
    search: null,
    versionDismissed: false,
    sends: 0,
    error: null,
    view: { kind: "hive" },
    lastOpened: {},
    sessions: {},
    paletteOpen: false,
    settingsOpen: false,
    settingsAt: null,
    sidePane: {},
    quickMenu: false,
    setQuickMenu(quickMenu) {
      if (get().quickMenu !== quickMenu) set({ quickMenu });
    },
    setActiveAgentsOpen(open) {
      const view = get().view;
      if (view.kind !== "session") return;
      const panes = get().sidePane;
      // One side pane at a time: the agents pane takes the preview's place (item 238).
      if (open) showPane(view.project, "agents");
      else if (panes[view.project] === "agents") set({ sidePane: withPane(panes, view.project, null) });
    },
    setGitOpen(open) {
      const view = get().view;
      if (view.kind !== "session") return;
      const panes = get().sidePane;
      // One side pane at a time, as the others (item 265).
      if (open) showPane(view.project, "git");
      else if (panes[view.project] === "git") set({ sidePane: withPane(panes, view.project, null) });
    },
    gitCommitPending: null,
    gitRepos: {},
    readGit(root, worktree = null) {
      const key = gitKey(root, worktree);
      const start = (): Promise<string | null> =>
        ipc()
          .gitStatus(root, worktree)
          .then(
            (status) => {
              set({ gitRepos: { ...get().gitRepos, [key]: { status } } });
              return null;
            },
            (e: unknown) => errorText(e),
          );
      // The read that runs now; gone from the map when it ends with none asked after it.
      const begin = (): Promise<string | null> => {
        const now = start();
        gitReading.set(key, { now, next: null });
        void now.then(() => {
          const held = gitReading.get(key);
          if (held?.now === now && held.next === null) gitReading.delete(key);
        });
        return now;
      };
      const going = gitReading.get(key);
      if (!going) return begin();
      // One more read, after the one running: every ask made meanwhile shares it.
      going.next ??= going.now.then(begin);
      return going.next;
    },
    askGitCommit() {
      const view = get().view;
      if (view.kind !== "session") return;
      // The git pane takes the room from Agent Instructions too (7b.36), so it shows and takes the
      // ask at once.
      get().setGitOpen(true);
      set({ gitCommitPending: view.project });
    },
    gitCommitTaken() {
      set({ gitCommitPending: null });
    },
    inbox: [],
    inboxFailed: null,
    inboxOpen: false,
    inboxDrafts: {},
    inboxSending: [],
    setInboxOpen: (inboxOpen) => set({ inboxOpen }),
    setInboxDraft(id, text) {
      set({ inboxDrafts: { ...get().inboxDrafts, [id]: text } });
    },
    readInbox() {
      void inboxCall(() => ipc().readInbox());
    },
    async closeInbox(id, answered) {
      await inboxCall(() => ipc().closeInbox(id, answered));
      if (get().inbox.some((m) => m.id === id)) return;
      set({ inboxDrafts: Object.fromEntries(Object.entries(get().inboxDrafts).filter(([k]) => k !== id)) });
    },
    async replyInbox(message, text, pastLimit = false) {
      // One reply at a time, whichever pane it was typed in: the words stay until it has gone.
      if (get().inboxSending.includes(message.id)) return null;
      set({ inboxSending: [...get().inboxSending, message.id] });
      try {
        return await sendReply(message, text, pastLimit);
      } finally {
        set({ inboxSending: get().inboxSending.filter((id) => id !== message.id) });
      }
    },
    async showInbox({ project, session, atMs }) {
      get().openSession(project, session);
      // After the open, in the session's own queue: core has it open by then.
      await queued(session, async () => {});
      let place: LinePlace | null;
      try {
        place = await ipc().locateTime(session, atMs);
      } catch (e) {
        set({ error: errorText(e) });
        return;
      }
      const view = get().view;
      if (place === null || view.kind !== "session" || view.session !== session) return;
      await get().jumpTo(session, place);
    },
    setTasksOpen(open) {
      const view = get().view;
      if (view.kind !== "session") return;
      const panes = get().sidePane;
      // One side pane at a time, as the others (7b.33).
      if (open) showPane(view.project, "tasks");
      else if (panes[view.project] === "tasks") set({ sidePane: withPane(panes, view.project, null) });
    },
    previewTabs: {},
    previewTitles: {},
    previewViewports: {},
    linkMenu: null,
    rowMenu: null,
    openRowMenu(menu) {
      set({ rowMenu: menu });
    },
    closeRowMenu() {
      set({ rowMenu: null });
    },
    linkCard: null,
    closeLinkCard: () => set({ linkCard: null }),
    async followHive(followed) {
      if (followed.kind === "refused") {
        set({ linkCard: { kind: "refused", text: followed.text, why: followed.why } });
        return;
      }
      const { session, uuid, machine, project } = followed.link;
      if (project === null) {
        set({ linkCard: { kind: "elsewhere", session, machine } });
        return;
      }
      get().openSession(project, session);
      if (uuid === null) return;
      // After the open, in the session's own queue: core has it open by then.
      await queued(session, async () => {});
      let place: LinePlace | null;
      try {
        place = await ipc().locateLine(session, uuid);
      } catch (e) {
        set({ error: errorText(e) });
        return;
      }
      if (place === null) {
        set({ linkCard: { kind: "noLine", session } });
        return;
      }
      const view = get().view;
      if (view.kind !== "session" || view.session !== session) return;
      await get().jumpTo(session, place);
    },
    async setHiveLinks(on) {
      try {
        set({ settings: await ipc().setHiveLinks(on) });
      } catch (e) {
        set({ error: errorText(e) });
      }
    },
    async saveLocalServer(server, key) {
      try {
        set({ settings: await ipc().saveLocalServer(server, key) });
      } catch (e) {
        // The server may have been saved with its key refused: Settings shows what is kept.
        void ipc()
          .settings()
          .then((settings) => set({ settings }))
          .catch(() => {});
        throw errorText(e);
      }
    },
    explained: {},
    async explain(shell, command) {
      const key = explainKey(shell, command);
      const before = get().explained[key];
      const settings = get().settings;
      const server = settings?.localServers.find((s) => s.id === settings.explainServer);
      if (before?.state === "working" || !server) return;
      const ask = ++explainAsks;
      const by = server.name;
      set({ explained: { ...get().explained, [key]: { state: "working", ask, by } } });
      // A cancelled one is put back at the click; its answer, if one still comes, is dropped.
      const settle = (now: Explained) => {
        const held = get().explained[key];
        if (held?.state === "working" && held.ask === ask) set({ explained: { ...get().explained, [key]: now } });
      };
      if (before?.state === "done") explainedBefore.set(ask, before);
      try {
        settle({ state: "done", text: await ipc().explainCommand(ask, shell, command), by });
      } catch (e) {
        const why = errorText(e);
        settle(before?.state === "done" ? { ...before, again: why } : { state: "failed", why });
      } finally {
        explainedBefore.delete(ask);
      }
    },
    cancelExplain(key) {
      const held = get().explained[key];
      if (held?.state !== "working") return;
      const explained = { ...get().explained };
      const before = explainedBefore.get(held.ask);
      if (before) explained[key] = before;
      else delete explained[key];
      set({ explained });
      ipc()
        .cancelExplain(held.ask)
        .catch(() => undefined);
    },
    async setExplainServer(id) {
      try {
        set({ settings: await ipc().setExplainServer(id) });
      } catch (e) {
        set({ error: errorText(e) });
      }
    },
    async removeLocalServer(id) {
      try {
        set({ settings: await ipc().removeLocalServer(id) });
      } catch (e) {
        set({ error: errorText(e) });
      }
    },
    fonts: null,
    fontsError: null,
    railHover: null,
    reveal: null,
    sideJobs: 0,
    waiting: [],
    live: {},
    overlays: {},
    whereabouts: {},
    drafts: {},
    choices: {},
    codexModels: null,
    claudeCatalog: null,
    closeAsked: null,
    facts: {},
    payloads: {},
    sheet: null,
    image: null,
    usageFresh: false,
    codexUsageFresh: false,
    codexInstalled: null,
    agyInstalled: null,
    agyChoices: null,
    agyUsage: null,
    agyUsageFresh: false,
    contexts: {},
    contextList: null,
    openContextList(session, list) {
      set({ contextList: { session, list } });
    },
    closeContextList() {
      set({ contextList: null });
    },
    patches: {},
    expanded: {},
    places: {},
    focus: {},
    focusProject: null,
    focusSet: null,
    focusSelected: {},
    backTo: "hive",
    glossaryOpen: true,
    terminals: {},
    termTabs: {},
    shells: [],
    async setDefaultShell(shell) {
      try {
        set({ settings: await ipc().setDefaultShell(shell) });
      } catch (e) {
        set({ error: errorText(e) });
      }
    },
    addTermTab(project, shell, start = true) {
      const tabs = termTabsOf(get(), project);
      if (tabs.tabs.length >= TERM_TABS_MAX) return null;
      const tab = tabs.next;
      // A tab made in no named shell starts in the default as it starts (shellToStart).
      const shells = shell === undefined ? tabs.shells : { ...tabs.shells, [tab]: shell };
      set({
        termTabs: { ...get().termTabs, [project]: { tabs: [...tabs.tabs, tab], shown: tab, next: tab + 1, ...(shells === undefined ? {} : { shells }) } },
        // The dock starts the shown tab's shell when asked and it has none, as the dock's key does.
        dockOpen: true,
        ...(start ? { terminalAsked: get().terminalAsked + 1 } : {}),
      });
      return tab;
    },
    showTermTab(project, tab) {
      const tabs = termTabsOf(get(), project);
      if (tabs.tabs.includes(tab) && tabs.shown !== tab) set({ termTabs: { ...get().termTabs, [project]: { ...tabs, shown: tab } } });
    },
    async closeTermTab(project, tab) {
      const tabs = termTabsOf(get(), project);
      if (tabs.tabs.length < 2 || !tabs.tabs.includes(tab)) return;
      try {
        await ipc().terminalClose(project, tab);
      } catch (e) {
        set({ error: errorText(e) });
        return;
      }
      const now = termTabsOf(get(), project);
      const at = now.tabs.indexOf(tab);
      const left = now.tabs.filter((t) => t !== tab);
      // The tab to its right shows, or the one to its left at the end.
      const shown = now.shown === tab ? (left[at] ?? left[left.length - 1]!) : now.shown;
      const rest = { ...get().terminals[project] };
      delete rest[tab];
      set({
        // A closed tab's shell goes with it (7b.24 review, finding 1's sibling).
        termTabs: { ...get().termTabs, [project]: { ...now, tabs: left, shown, shells: withoutKey(now.shells, tab) } },
        terminals: { ...get().terminals, [project]: rest },
      });
    },
    dockOpen: false,
    kept: {},
    rooms: {},
    dockHeight: DOCK_HEIGHT,
    terminalAsked: 0,
    terminalRun: null,
    typedCards: {},
    cardPicks: {},
    setCardPicks(session, requestId, picks) {
      set({ cardPicks: { ...get().cardPicks, [cardKey(session, requestId)]: picks } });
    },
    programs: null,
    loadPrograms(missed) {
      const now = Date.now();
      if (programsAsked !== null && now - programsAsked < PROGRAMS_AGAIN_MS) {
        // A miss within the minute asks once it is up: the block that missed draws no new effect
        // to ask again (7b.23 review finding 7).
        if (missed && programsRetry === null) {
          programsRetry = setTimeout(() => {
            programsRetry = null;
            get().loadPrograms(true);
          }, programsAsked + PROGRAMS_AGAIN_MS - now);
        }
        return;
      }
      programsAsked = now;
      // No list leaves plain blocks without Run, as before item 232; a block drawn a minute on asks
      // again, since the list is still null.
      void (async () => {
        try {
          const names = await ipc().pathPrograms(missed);
          // The same names keep the same set: a new one would draw every block again, and one
          // still missing a program would ask again, every minute (7b.23 re-review RR1).
          const was = get().programs;
          if (was && was.size === names.length && names.every((n) => was.has(n))) return;
          set({ programs: new Set(names) });
        } catch {
          /* kept as it was */
        }
      })();
    },
    messages: {},
    tops: {},
    jump: null,
    messagesOpen: null,

    start() {
      let stopped = false;
      const offs: Unsubscribe[] = [];
      // What the preview pages said belongs to the run that heard it: a start has no pages yet.
      previewLoaded.clear();
      previewAwaiting.clear();
      previewShown.clear();
      addressSaves.clear();
      // For the launch bench's breakdown: React has mounted and the store starts.
      performance.mark("hive-start");
      // Listen first, then take the snapshots: an event sent before a listener is registered is
      // lost, and the shell sends each change once.
      void Promise.allSettled([
        ipc().onOverview(takeOverview),
        ipc().onCliStatus((cli) => set({ cli })),
        ipc().onHistory(({ session, error }) => void historyRead(session, error)),
        ipc().onLive(takeLive),
        ipc().onRenamed(({ from, to }) => get().renamed(from, to)),
        ipc().onText(takeText),
        ipc().onGrew((event) => void grew(event)),
        ipc().onCloseAsked((closeAsked) => set({ closeAsked })),
        ipc().onTerminalState(takeTerminal),
        ipc().onLink(() => void takeLinks()),
        ipc().onPlanUsage(takeUsage),
        // Kept by core for the next run, as Claude's plan usage is (7b.30).
        // A report proves Codex is here, though the check at start missed it (review finding 10).
        ipc().onCodexUsage((codexUsage) => {
          pick({ codexUsage });
          set({ codexUsageFresh: true, codexInstalled: true });
        }),
        // A Codex session's process read the list (7b.31): it replaces the cache's, and a read
        // of the cache answered after it does not take it back.
        ipc().onCodexModels((codexModels) => {
          codexListed = true;
          set({ codexModels });
        }),
        // An Antigravity session read agy's lists (7b.38): they replace the kept ones, and a read
        // of those answered after does not take them back.
        ipc().onAgyChoices((agyChoices) => {
          agyListed = true;
          set({ agyChoices });
        }),
        // A read this run replaces the kept one, and a read of that answered after does not take
        // it back (7b.39).
        ipc().onAgyUsage((agyUsage) => set({ agyUsage, agyUsageFresh: true })),
        ipc().onContext((breakdown) => set({ contexts: { ...get().contexts, [breakdown.session]: breakdown } })),
        // A session's task tool changed a project's list (7b.33): at once, with no card.
        ipc().onTasks(({ project, list }) => set({ tasks: { ...get().tasks, [project]: list }, taskCounts: withCount(get().taskCounts, project, list) })),
        // A session left the user a message (7b.52).
        ipc().onInbox((inbox) => {
          inboxEvents++;
          set({ inbox, inboxFailed: null });
        }),
        // An accepted proposal changed a project's notes (Phase 7b.7).
        ipc().onNotes(({ project, notes }) =>
          set({
            notes: { ...get().notes, [project]: notes },
            notesAccepted: { ...get().notesAccepted, [project]: (get().notesAccepted[project] ?? 0) + 1 },
          }),
        ),
        // The user accepted a session's change to a CLAUDE.md: to the editor, unsaved (item 161).
        // In another project's view it opens nothing: the button says so, and it waits for a visit.
        ipc().onClaudeMdEdit(({ project, file, text }) => {
          const edit = waiting(project, file, text, ++claudeMdEdits);
          const edits = [...get().claudeMdEdits, edit];
          if (viewProject(get().view) === project) {
            // One room, two panes, as `openClaudeMd` has it.
            set({ claudeMdOpen: project, claudeMdLeaving: false, claudeMdEdits: edits, skillsOpen: null, skillsDirty: false, skillsLeaving: false, agentsOpen: null, agentsDirty: false, agentsLeaving: false, instructionsTab: "claudeMd", ...roomTaken(project) });
          }
          else {
            set({ claudeMdEdits: edits });
            get().setClaudeMdHeld(project, true);
          }
          versionOf(edit, () => ipc().claudeMdRead(file, projectFolder(get(), project)), (versioned) =>
            set({ claudeMdEdits: get().claudeMdEdits.map((e) => (e.serial === versioned.serial ? versioned : e)) }),
          );
        }),
        // The same for a skill's file (item 176).
        ipc().onSkillEdit(({ project, file, text }) => {
          const edit = waiting(project, file, text, ++skillEdits);
          const edits = [...get().skillEdits, edit];
          // Only beside a session: the Focus view draws no skills pane, so it waits as elsewhere.
          if (get().view.kind === "session" && viewProject(get().view) === project) {
            set({ skillsOpen: project, skillsLeaving: false, claudeMdOpen: null, claudeMdDirty: false, claudeMdLeaving: false, agentsOpen: null, agentsDirty: false, agentsLeaving: false, instructionsTab: "skills", skillEdits: edits, ...roomTaken(project) });
          } else {
            set({ skillEdits: edits });
            get().setSkillsHeld(project, true);
          }
          versionOf(edit, () => ipc().skillRead(file, projectFolder(get(), project)), (versioned) =>
            set({ skillEdits: get().skillEdits.map((e) => (e.serial === versioned.serial ? versioned : e)) }),
          );
        }),
        // The same for an agent's file, or a new agent (item 206).
        // Accept & Save wrote a file (7b.36): an editor holding it, unchanged, reads it again.
        ipc().onInstructionsSaved(({ project, saved }) =>
          set({
            instructionsSaved: [...get().instructionsSaved, { serial: (get().instructionsSaved.at(-1)?.serial ?? 0) + 1, project, saved }].slice(-SAVES_KEPT),
          }),
        ),
        ipc().onAgentEdit(({ project, file, text }) => {
          const edit = waiting(project, file, text, ++agentEdits);
          const edits = [...get().agentEdits, edit];
          if (get().view.kind === "session" && viewProject(get().view) === project) {
            set({ agentsOpen: project, agentsLeaving: false, claudeMdOpen: null, claudeMdDirty: false, claudeMdLeaving: false, skillsOpen: null, skillsDirty: false, skillsLeaving: false, instructionsTab: "agents", agentEdits: edits, ...roomTaken(project) });
          } else {
            set({ agentEdits: edits });
            get().setAgentsHeld(project, true);
          }
          versionOf(edit, () => ipc().agentRead(file, projectFolder(get(), project)), (versioned) =>
            set({ agentEdits: get().agentEdits.map((e) => (e.serial === versioned.serial ? versioned : e)) }),
          );
        }),
        ipc().onPreviewUrl(previewLoading),
        ipc().onPreviewDriven(previewDriven),
        ipc().onPreviewTabs((project, tabs, reveal) => {
          takeTabs(project, tabs);
          // A session's switch_tab shows its tab, and its close_tab of the last one closes the
          // pane, as the user's does (review F7), in the session's project, which keeps its own.
          if (reveal && featureOn(get(), "preview")) set({ sidePane: withPane(get().sidePane, project, "preview") });
          else if (get().previewTabs[project]?.tabs.length === 0) closePreviewIn(project);
        }),
        ipc().onPreviewViewport((project, tab, size) => {
          const held = { ...get().previewViewports[project] };
          if (size === null) delete held[tab];
          else held[tab] = size;
          set({ previewViewports: { ...get().previewViewports, [project]: held } });
        }),
        ipc().onPreviewTitle((project, tab, title) =>
          set({ previewTitles: { ...get().previewTitles, [project]: { ...get().previewTitles[project], [tab]: title } } }),
        ),
      ]).then((settled) => {
        // For the launch bench's breakdown: the shell has answered every listener.
        performance.mark("hive-listening");
        for (const result of settled) {
          if (result.status === "fulfilled") offs.push(result.value);
        }
        // Without its listeners the hive still loads, but nothing it shows will update.
        const refused = settled.find((r): r is PromiseRejectedResult => r.status === "rejected");
        if (refused) set({ error: `Live updates are off: ${errorText(refused.reason)}` });
        if (stopped) {
          offs.forEach((off) => off());
          return;
        }
        ipc()
          .overview()
          .then((overview) => {
            takeOverview(overview);
            set({ loadError: null });
          })
          .catch((e) => set({ loadError: errorText(e) }));
        ipc()
          .cliStatus()
          .then((cli) => set({ cli }))
          .catch((e) => set({ error: errorText(e) }));
        // Not found is not shown: Codex's limits are left out of the top bar.
        ipc()
          .codexInstalled()
          // A report that came first proved it here; the check never takes that back (RR2).
          .then((codexInstalled) => {
            if (get().codexInstalled === null) set({ codexInstalled });
          })
          .catch(() => {
            if (get().codexInstalled === null) set({ codexInstalled: false });
          });
        // Not found, the picker offers no Antigravity (7b.38); nothing is started to ask.
        ipc()
          .agyInstalled()
          .then((agyInstalled) => set({ agyInstalled }))
          .catch(() => set({ agyInstalled: false }));
        ipc()
          .agyChoices()
          .then((agyChoices) => agyListed || set({ agyChoices }))
          .catch((e: unknown) => set({ error: errorText(e) }));
        ipc()
          .agyUsage()
          .then((agyUsage) => get().agyUsageFresh || set({ agyUsage }))
          .catch((e: unknown) => set({ error: errorText(e) }));
        ipc()
          .settings()
          // A setting changed before the read came back is newer.
          .then((settings) => set({ settings: { ...settings, ...get().picked } }))
          .catch((e) => set({ error: errorText(e) }));
        ipc()
          .notes()
          .then((notes) => set({ notes: { ...notes, ...get().notes } }))
          .catch((e) => set({ error: errorText(e), notesFailed: errorText(e) }));
        // The messages sessions left (7b.52).
        void inboxCall(
          () => ipc().inbox(),
          (inboxFailed) => set({ inboxFailed }),
        );
        // The Tasks buttons' counts (7b.33); a list read since is newer.
        ipc()
          .taskCounts()
          // A list read since says its own count, and a cleared one has none (review finding 8).
          .then((counts) => {
            const read = get().tasks;
            const unread = Object.fromEntries(Object.entries(counts).filter(([project]) => !(project in read)));
            set({ taskCounts: { ...unread, ...get().taskCounts } });
          })
          .catch((e) => set({ error: errorText(e) }));
        offs.push(
          // The notes panel belongs to its project: a move to another one (or the hive) closes it.
          useHive.subscribe((now, before) => {
            if (now.notesOpen !== null && now.view !== before.view && viewProject(now.view) !== now.notesOpen) set({ notesOpen: null });
            if (now.gitCommitPending !== null && now.view !== before.view && viewProject(now.view) !== now.gitCommitPending) set({ gitCommitPending: null });
            if (now.commandsOpen !== null && now.view !== before.view && viewProject(now.view) !== now.commandsOpen) set({ commandsOpen: null });
            // The terminal is each place's own (item 190), and the Agent Instructions room each
            // project's beside its sessions, as the other side panes (7b.36): what was left open is
            // kept, and the view shown gets back what it had, or nothing. Leaving asks nothing: an
            // editor's unsaved text waits in its `away` for the pane's return. The skills and agents
            // tabs stand only beside a session.
            const from = placeOf(before.view);
            const to = placeOf(now.view);
            const fromRoom = roomOf(before.view);
            const toRoom = roomOf(now.view);
            if (now.view !== before.view && (from !== to || fromRoom !== toRoom)) {
              const left = viewProject(before.view);
              const kept = { ...now.kept };
              if (from !== null) kept[from] = { dock: now.dockOpen };
              const rooms = { ...now.rooms };
              if (fromRoom !== null) {
                const pane: RoomPane | null =
                  now.claudeMdOpen !== null && now.claudeMdOpen === left
                    ? "claudeMd"
                    : now.skillsOpen !== null && now.skillsOpen === left
                      ? "skills"
                      : now.agentsOpen !== null && now.agentsOpen === left
                        ? "agents"
                        : null;
                if (pane === null) delete rooms[fromRoom];
                else rooms[fromRoom] = pane;
              }
              const back = to === null ? undefined : kept[to];
              const room = toRoom === null ? null : (rooms[toRoom] ?? null);
              const project = viewProject(now.view);
              const claudeMdOpen = room === "claudeMd" ? project : null;
              const skillsOpen = room === "skills" && now.view.kind === "session" ? project : null;
              const agentsOpen = room === "agents" && now.view.kind === "session" ? project : null;
              // A pane open on both sides stays mounted and tells its unsaved state only when that
              // changes, so what it told is kept; any other is a new pane (7b.20 review finding 3).
              const claudeMdStays = claudeMdOpen !== null && claudeMdOpen === now.claudeMdOpen;
              const skillsStay = skillsOpen !== null && skillsOpen === now.skillsOpen;
              const agentsStay = agentsOpen !== null && agentsOpen === now.agentsOpen;
              set({
                kept,
                rooms,
                dockOpen: back?.dock ?? false,
                claudeMdOpen,
                claudeMdDirty: claudeMdStays && now.claudeMdDirty,
                claudeMdLeaving: false,
                skillsOpen,
                skillsDirty: skillsStay && now.skillsDirty,
                skillsLeaving: false,
                agentsOpen,
                agentsDirty: agentsStay && now.agentsDirty,
                agentsLeaving: false,
              });
            }
            // So does a context list's dialog, with its session.
            if (now.contextList !== null && now.view !== before.view && (now.view.kind !== "session" || now.view.session !== now.contextList.session)) set({ contextList: null });
            // The clean-up dialog goes with its project, or it would hold the next one's preview hidden.
            if (now.cleanup !== null && now.view !== before.view && (now.view.kind !== "session" || viewProject(now.view) !== now.cleanup.project)) set({ cleanup: null });
            // So does a session's search, when another view shows.
            const search = now.search;
            if (search !== null && now.view !== before.view && (now.view.kind !== "session" || now.view.session !== search.session)) set({ search: null });
          }),
        );
        ipc()
          .liveStates()
          .then((states) => states.forEach(takeLive))
          .catch((e) => set({ error: errorText(e) }));
        // A link this start was given, or one followed before the page listened.
        void takeLinks();
        ipc()
          .terminalShells()
          .then((shells) => set({ shells }))
          .catch((e) => set({ error: errorText(e) }));
        ipc()
          .terminals()
          // An event that came first is newer than the snapshot.
          .then((list) => list.filter((info) => !get().terminals[info.project]?.[info.tab]).forEach(takeTerminal))
          .catch((e) => set({ error: errorText(e) }));
      });
      return () => {
        stopped = true;
        offs.forEach((off) => off());
      };
    },

    place: async (key, cell) => {
      await overviewCommand(() => ipc().place(key, cell));
    },
    setHidden: async (key, hidden) => {
      await overviewCommand(() => ipc().setHidden(key, hidden));
    },
    setPinned: async (key, pinned) => {
      await overviewCommand(() => ipc().setPinned(key, pinned));
    },
    movePin: async (key, before) => {
      await overviewCommand(() => ipc().movePin(key, before));
    },
    createGroup: async (name) => {
      const before = new Set((get().overview?.groups ?? []).map((g) => g.id));
      if (!(await overviewCommand(() => ipc().createGroup(name)))) return null;
      return (get().overview?.groups ?? []).find((g) => !before.has(g.id))?.id ?? null;
    },
    renameGroup: (id, name) => overviewCommand(() => ipc().renameGroup(id, name)),
    deleteGroup: (id) => overviewCommand(() => ipc().deleteGroup(id)),
    setGroup: (key, group) => overviewCommand(() => ipc().setGroup(key, group)),
    foldGroup: (id, folded) => overviewCommand(() => ipc().foldGroup(id, folded)),
    createRegion: (name, cells) => overviewCommand(() => ipc().createRegion(name, cells)),
    updateRegion: (id, name, cells) => overviewCommand(() => ipc().updateRegion(id, name, cells)),
    moveRegion: (id, offset) => overviewCommand(() => ipc().moveRegion(id, offset)),
    deleteRegion: async (id) => {
      await overviewCommand(() => ipc().deleteRegion(id));
    },
    tidy: async () => {
      await overviewCommand(() => ipc().tidy());
    },

    openProject(key) {
      const tile = get().overview?.tiles.find((t) => t.key === key);
      // The session last open here this run, while it is still the project's or a draft of it;
      // else the newest.
      const kept = get().lastOpened[key];
      const draft = kept === undefined ? undefined : get().drafts[kept];
      if (tile && kept !== undefined && (tile.sessions.some((s) => s.id === kept) || draft?.project === key)) {
        get().openSession(tile.key, kept);
        return;
      }
      const latest = tile?.sessions[0];
      if (tile && latest) get().openSession(tile.key, latest.id);
      // A project kept with no sessions (item 219) opens where New session is.
      else if (tile) get().openFocus(tile.key);
    },

    openSession(asked, session) {
      // A chat opens under the folder that holds it, whichever chat folder's tab it was opened
      // from, so its key is the one core and Cleanup know it by (7b.40 review finding 5).
      const overview = get().overview;
      const holder = isChat(overview, asked) ? holders(overview).find((h) => h.chat && h.sessions.some((s) => s.id === session)) : undefined;
      const project = holder?.key ?? asked;
      const from = get().view.kind;
      const backTo = from === "focus" ? "focus" : from === "hive" ? "hive" : get().backTo;
      set({ view: { kind: "session", project, session }, backTo, lastOpened: { ...get().lastOpened, [project]: session } });
      get().loadSession(session);
    },
    loadSession(session) {
      const known = get().sessions[session];
      // Open once per run; only an open that failed outright is tried again.
      if (known && !(known.error !== null && known.items.length === 0 && !known.loading)) return;
      set({
        sessions: {
          ...get().sessions,
          [session]: { items: [], more: false, complete: false, loading: true, waiting: false, error: null },
        },
      });
      void queued(session, async () => {
        try {
          const page = await ipc().openSession(session);
          patchSession(session, {
            items: page.items,
            more: page.more,
            complete: page.complete,
            sentBefore: page.sentBefore,
            loading: false,
          });
        } catch (e) {
          patchSession(session, { loading: false, error: errorText(e) });
          return;
        }
        await fetchFacts(session);
      });
    },

    async earlier(session) {
      const state = get().sessions[session];
      if (!state || state.items.length === 0 || state.loading) return;
      // Marked at once, so the button cannot queue a second page behind this one.
      patchSession(session, { loading: true, waiting: false });
      await queued(session, () => fetchEarlier(session));
    },

    back() {
      const { view, backTo, focusProject, focusSet } = get();
      if (view.kind === "session" && backTo === "focus" && focusProject !== null) {
        // Back to the set the session was opened from, when it was one (item 207).
        set({ view: focusSet ? { kind: "focus", project: focusProject, set: focusSet } : { kind: "focus", project: focusProject } });
      } else {
        set({ view: { kind: "hive" } });
      }
    },

    revealProject(key) {
      set({ view: { kind: "hive" }, reveal: { key, serial: (get().reveal?.serial ?? 0) + 1 } });
    },

    setPaletteOpen: (paletteOpen) => set({ paletteOpen }),
    setRailHover: (railHover) => set({ railHover }),
    dismissVersion: () => set({ versionDismissed: true }),
    dismissError: () => set({ error: null }),

    loadPayload(session, source) {
      fetchOnce(
        () => get().payloads,
        (payloads) => set({ payloads }),
        sourceKey(session, source),
        () => ipc().payload(session, source),
      );
    },
    openSheet(sheet) {
      set({ sheet });
    },
    setTimelineZoom(px) {
      pick({ timelineZoom: px });
      // The zoom holds for this run even when it cannot be saved; the reason is not worth a notice.
      ipc()
        .setTimelineZoom(px)
        .catch(() => undefined);
    },
    setCompactBanner(on) {
      pick({ compactBanner: on });
      // As the rail: it holds for this run even when it cannot be saved.
      ipc()
        .setCompactBanner(on)
        .catch(() => undefined);
    },
    compactDismissed: {},
    setCompactDismissed(session, dismissed) {
      const others = Object.fromEntries(Object.entries(get().compactDismissed).filter(([id]) => id !== session)) as Record<string, true | number>;
      set({ compactDismissed: dismissed === false ? others : { ...others, [session]: dismissed } });
    },
    setShowThinking(show) {
      pick({ showThinking: show });
      // As the rail: it holds for this run even when it cannot be saved.
      ipc()
        .setShowThinking(show)
        .catch(() => undefined);
    },
    setToolFolds(project, session, fold) {
      const was = get().settings?.toolFolds;
      pick({ toolFolds: { projects: { ...was?.projects, [project]: fold }, sessions: { ...was?.sessions, [session]: fold } } });
      // Each group opened or closed by hand starts over, so the switch folds them all.
      const groups = rowKey(session, "fold:");
      set({ expanded: Object.fromEntries(Object.entries(get().expanded).filter(([key]) => !key.startsWith(groups))) });
      ipc()
        .setToolFolds(project, session, fold)
        .catch(() => undefined);
    },
    setShowHiveMessages(show) {
      pick({ showHiveMessages: show });
      ipc()
        .setShowHiveMessages(show)
        .catch(() => undefined);
    },
    setSubprojectsHidden(key, hidden) {
      const was = get().settings?.hiddenSubprojects ?? [];
      const others = was.filter((k) => k !== key);
      pick({ hiddenSubprojects: hidden ? [...others, key].sort() : others });
      // A change core refuses is taken back, its own project only (review finding 9, re-review
      // RR3: another change made meanwhile stands), and says why.
      ipc()
        .setSubprojectsHidden(key, hidden)
        .catch((e: unknown) => {
          const now = (get().settings?.hiddenSubprojects ?? []).filter((k) => k !== key);
          pick({ hiddenSubprojects: hidden ? now : [...now, key].sort() });
          set({ error: errorText(e) });
        });
    },
    setTasksFinishedShown(shown) {
      pick({ tasksFinishedShown: shown });
      ipc()
        .setTasksFinishedShown(shown)
        .catch(() => undefined);
    },
    async setRailRecent(recent) {
      pick({ railRecent: recent });
      await kept(["railRecent"], () => ipc().setRailRecent(recent));
    },
    async setAgentsUnasked(project, unasked) {
      const projects = { ...(get().settings?.agentsUnasked ?? {}) };
      if (unasked === null) delete projects[project];
      else projects[project] = unasked;
      pick({ agentsUnasked: projects });
      await kept(["agentsUnasked"], () => ipc().setAgentsUnasked(project, unasked));
    },
    setRailOpen(open) {
      pick({ railOpen: open });
      // As the zoom: it holds for this run even when it cannot be saved.
      ipc()
        .setRailOpen(open)
        .catch(() => undefined);
    },
    setPreviewOpen(open) {
      const view = get().view;
      if (view.kind !== "session") return;
      // One side pane at a time: the preview takes the active agents pane's place (item 238).
      if (open) showPane(view.project, "preview");
      else closePreviewIn(view.project);
    },
    async loadPreviewTabs(project) {
      try {
        takeTabs(project, await ipc().previewTabs(project));
      } catch (e) {
        set({ error: errorText(e) });
      }
    },
    async openPreviewTab(project, url, show) {
      try {
        const opened = await ipc().previewOpenTab(project, url.trim(), show);
        takeTabs(project, opened.tabs);
        return opened.tab;
      } catch (e) {
        set({ error: errorText(e) });
        return null;
      }
    },
    async closePreviewTab(project, tab) {
      // Its address has nowhere to go now.
      addressSaves.delete(pageKey(project, tab));
      try {
        const tabs = await ipc().previewCloseTab(project, tab);
        previewShown.delete(pageKey(project, tab));
        previewLoaded.delete(pageKey(project, tab));
        previewAwaiting.delete(pageKey(project, tab));
        takeTabs(project, tabs);
        // Closing the last tab closes the pane (decided 2026-10-29), unless an answer newer than
        // this one has brought another.
        if (get().previewTabs[project]?.tabs.length === 0) closePreviewIn(project);
      } catch (e) {
        set({ error: errorText(e) });
      }
    },
    async switchPreviewTab(project, tab) {
      try {
        takeTabs(project, await ipc().previewSwitchTab(project, tab));
      } catch (e) {
        set({ error: errorText(e) });
      }
    },
    async setPreviewTabUrl(project, tab, url) {
      const trimmed = url.trim();
      // At once, so the pane shows the address while core keeps it.
      const view = get().previewTabs[project];
      if (view) {
        const tabs = view.tabs.map((t) => (t.id === tab ? { ...t, url: trimmed } : t));
        set({ previewTabs: { ...get().previewTabs, [project]: { ...view, tabs } } });
      }
      // One save at a time for a tab, the newest asked next, so core ends on the newest.
      const key = pageKey(project, tab);
      const running = addressSaves.has(key);
      addressSaves.set(key, trimmed);
      if (running) return;
      for (let sent = addressSaves.get(key); sent !== undefined; sent = addressSaves.get(key)) {
        const saving = sent;
        const saved = ipc()
          .previewTabUrl(project, tab, saving)
          .then(
            (tabs) => {
              if (addressSaves.get(key) === saving) addressSaves.delete(key);
              takeTabs(project, tabs);
            },
            async (e: unknown) => {
              // Past the limit a newer save may hold the tab's turn, which this one has no say in.
              if (addressSaves.get(key) === saving) addressSaves.delete(key);
              // What was shown at once was refused: the tabs go back to what core holds. A tab
              // closed meanwhile refuses its save, and there is nothing to say.
              await get().loadPreviewTabs(project);
              if (tabUrl(get(), project, tab) !== undefined) set({ error: errorText(e) });
            },
          );
        // A save that never answers holds the tab's later ones for 30 s at most (item 113); a late
        // answer is still taken, `takeTabs` keeping the newest.
        await overOrStuck(saved);
        if (addressSaves.get(key) === saving) addressSaves.delete(key);
      }
    },
    async setPreviewTabCap(cap) {
      pick({ previewTabCap: cap });
      await kept(["previewTabCap"], () => ipc().setPreviewTabCap(cap));
      for (const project of Object.keys(get().previewTabs)) void get().loadPreviewTabs(project);
    },
    settingsSection: "conversation",
    setSettingsSection(settingsSection) {
      if (get().settingsSection !== settingsSection) set({ settingsSection });
    },
    openSettingsAt(at) {
      if (at === "optimize") set({ settingsAt: at, settingsSection: "instructions" });
      else set({ settingsSection: at });
      get().setSettingsOpen(true);
    },
    setSettingsOpen(settingsOpen) {
      set(settingsOpen ? { settingsOpen } : { settingsOpen, settingsAt: null });
      if (settingsOpen) get().loadFonts();
    },
    loadFonts() {
      // Read once a run: installing a font while Hive runs shows after a restart.
      if (get().fonts !== null) return;
      ipc()
        .installedFonts()
        .then((fonts) => set({ fonts, fontsError: null }))
        .catch((e: unknown) => set({ fonts: [], fontsError: errorText(e) }));
    },
    // The settings page's choices show at once; one core refuses, or cannot save, says why.
    async setChatFont(family, size) {
      pick({ chatFont: family, chatFontSize: size });
      await kept(["chatFont", "chatFontSize"], () => ipc().setChatFont(family, size));
    },
    async setCompactAt(tokens) {
      pick({ compactAt: tokens });
      await kept(["compactAt"], () => ipc().setCompactAt(tokens));
    },
    async setAgentsRecent(minutes) {
      pick({ agentsRecent: minutes });
      await kept(["agentsRecent"], () => ipc().setAgentsRecent(minutes));
    },
    async setChatWidth(share) {
      pick({ chatWidth: share });
      await kept(["chatWidth"], () => ipc().setChatWidth(share));
    },
    async setChatGround(colour) {
      pick({ chatGround: colour });
      await kept(["chatGround"], () => ipc().setChatGround(colour));
    },
    async setProjectFolder(folder) {
      pick({ projectFolder: folder });
      await kept(["projectFolder"], () => ipc().setProjectFolder(folder));
    },
    async setTerminalKey(combo) {
      pick({ terminalKey: combo });
      // The settings page shows the reason under the row.
      return kept(["terminalKey"], () => ipc().setTerminalKey(combo), true);
    },
    async setComposerHeight(px) {
      pick({ composerHeight: px });
      await kept(["composerHeight"], () => ipc().setComposerHeight(px));
    },
    goalNotice: null,
    dismissGoalNotice() {
      set({ goalNotice: null });
    },
    async setUsageGoal(goal) {
      pick({ usageGoal: goal });
      await kept(["usageGoal"], () => ipc().setUsageGoal(goal));
    },
    async setUsageLimits(usageLimits) {
      pick({ usageLimits });
      await kept(["usageLimits"], () => ipc().setUsageLimits(usageLimits));
    },
    periodSpend: null,
    async loadPeriodSpend() {
      try {
        set({ periodSpend: await ipc().spendSince(periodStarts(Date.now()).since) });
      } catch (e) {
        set({ error: errorText(e) });
      }
    },
    async setSpendLimits(limits) {
      pick({ spendLimits: limits });
      await kept(["spendLimits"], () => ipc().setSpendLimits(limits));
    },
    filesOpen: {},
    toggleFileFolder(project, folder) {
      const was = get().filesOpen[project] ?? [];
      const now = was.includes(folder) ? was.filter((f) => f !== folder) : [...was, folder];
      set({ filesOpen: { ...get().filesOpen, [project]: now } });
    },
    async setFilePaneHeight(px) {
      pick({ filePaneHeight: px });
      await kept(["filePaneHeight"], () => ipc().setFilePaneHeight(px));
    },
    async setRightPanelWidth(px) {
      pick({ rightPanelWidth: px });
      await kept(["rightPanelWidth"], () => ipc().setRightPanelWidth(px));
    },
    async setPreviewWidth(share) {
      pick({ previewWidth: share });
      await kept(["previewWidth"], () => ipc().setPreviewWidth(share));
    },
    async setSubTabs(key, shown) {
      const was = get().settings?.subTabs ?? [];
      pick({ subTabs: shown ? [...was.filter((k) => k !== key), key] : was.filter((k) => k !== key) });
      await kept(["subTabs"], () => ipc().setSubTabs(key, shown));
    },
    async setSessionDefaults(model, effort) {
      pick({ defaultModel: model, defaultEffort: effort });
      await kept(["defaultModel", "defaultEffort"], () => ipc().setSessionDefaults(model, effort));
    },
    async setDefaultMode(mode) {
      pick({ defaultMode: mode });
      await kept(["defaultMode"], () => ipc().setDefaultMode(mode));
    },
    async setOptimizePrompt(prompt) {
      pick({ optimizePrompt: prompt });
      await kept(["optimizePrompt"], () => ipc().setOptimizePrompt(prompt));
    },
    async setHandoffPrompt(prompt) {
      pick({ handoffPrompt: prompt });
      await kept(["handoffPrompt"], () => ipc().setHandoffPrompt(prompt));
    },
    async setArtifacts(on) {
      pick({ artifacts: on });
      await kept(["artifacts"], () => ipc().setArtifacts(on));
    },
    async setPromptSuggestions(on) {
      pick({ promptSuggestions: on });
      await kept(["promptSuggestions"], () => ipc().setPromptSuggestions(on));
    },
    async setAutoCompact(auto) {
      pick({ autoCompact: auto });
      await kept(["autoCompact"], () => ipc().setAutoCompact(auto));
    },
    async setFeature(name, on) {
      const features = { ...(get().settings?.features ?? { notes: true, commands: true, git: true, preview: true, inbox: true }), [name]: on };
      pick({ features });
      // Its panel goes with it, or Esc would close the hidden one first (7b.45 review finding 4).
      if (!on && name === "notes") set({ notesOpen: null });
      if (!on && name === "commands") set({ commandsOpen: null });
      await kept(["features"], () => ipc().setFeatures(features));
    },
    async setTaskLists(on) {
      pick({ taskLists: on });
      // Off, the pane goes with the button.
      if (!on) {
        const panes = { ...get().sidePane };
        for (const [project, pane] of Object.entries(panes)) if (pane === "tasks") delete panes[project];
        set({ sidePane: panes });
      }
      await kept(["taskLists"], () => ipc().setTaskLists(on));
    },
    async dismissNotice(notice) {
      await overviewCommand(() => ipc().dismissNotice(notice));
    },
    async setLinkClick(click) {
      pick({ linkClick: click });
      await kept(["linkClick"], () => ipc().setLinkClick(click));
    },
    async setChatFolder(folder) {
      let problem: string | null = null;
      try {
        takeOverview(await ipc().setChatFolder(folder));
      } catch (e) {
        problem = errorText(e);
        // A change core holds but could not save still holds for this run (7b.40 review
        // finding 4): read where chats start now, whatever the answer was.
        try {
          takeOverview(await ipc().overview());
        } catch (again) {
          set({ error: errorText(again) });
        }
      }
      // Core moved the folder chats left into the earlier ones: read what it kept.
      try {
        set({ settings: await ipc().settings() });
      } catch (e) {
        set({ error: errorText(e) });
      }
      return problem;
    },
    async chooseChatFolder() {
      let folder: string | null;
      try {
        folder = await ipc().pickFolder("chat");
      } catch (e) {
        return errorText(e);
      }
      return folder === null ? null : get().setChatFolder(folder);
    },
    async chooseProjectFolder() {
      try {
        const folder = await ipc().pickFolder("default");
        if (folder !== null) await get().setProjectFolder(folder);
      } catch (e) {
        set({ error: errorText(e) });
      }
    },
    closeSheet() {
      set({ sheet: null });
    },
    async openAgent(session, job) {
      const page = await ipc().openAgent(session, job);
      set({ sessions: { ...get().sessions, [page.session]: opened(page) } });
      return page.session;
    },
    skillFindings: {},
    readSkillFindings(session, job) {
      const key = skillKey(session, job);
      if (key in get().skillFindings) return;
      const put = (value: ToolDetail | null | "reading" | { failed: string }) => set({ skillFindings: { ...get().skillFindings, [key]: value } });
      put("reading");
      ipc()
        .skillFindings(session, job)
        .then(put, (e: unknown) => put({ failed: errorText(e) }));
    },
    async openSkill(session, job, from) {
      const view = await ipc().openSkill(session, job, from);
      if (view.kind === "forked") {
        set({ sessions: { ...get().sessions, [view.page.session]: opened(view.page) } });
        return { kind: "forked", id: view.page.session };
      }
      const id = `skill:${session}:${job}`;
      // Read on from `from`: the rows before it stay as they were read.
      const before = from === null ? [] : (get().sessions[id]?.items ?? []).filter((i) => i.pos < from);
      const items = [...before, ...view.items];
      set({ sessions: { ...get().sessions, [id]: opened({ session: id, items, more: false, complete: true }) } });
      return { kind: "turn", id, instructions: view.instructions, ended: view.ended, last: items.at(-1)?.pos ?? null };
    },
    async setRemoteControl(session, enabled) {
      const tile = holders(get().overview).find((t) => t.sessions.some((s) => s.id === session));
      const summary = tile?.sessions.find((s) => s.id === session);
      const title = summary?.title ?? summary?.lastPrompt ?? session;
      const name = enabled ? `${tile?.name ?? "Hive"}: ${title}`.slice(0, REMOTE_NAME_CHARS) : null;
      try {
        await ipc().setRemoteControl(session, enabled, name);
      } catch (e) {
        set({ error: errorText(e) });
      }
    },
    readContext(session) {
      return ipc().readContext(session);
    },
    openImage(image) {
      set({ image });
    },
    closeImage() {
      set({ image: null });
    },
    openNotes(project) {
      set({ notesOpen: project });
    },
    closeNotes() {
      set({ notesOpen: null });
    },
    openClaudeMd(project) {
      set({ claudeMdOpen: project, claudeMdLeaving: false, skillsOpen: null, skillsDirty: false, skillsLeaving: false, agentsOpen: null, agentsDirty: false, agentsLeaving: false, instructionsTab: "claudeMd", ...roomTaken(project) });
    },
    setClaudeMdDirty(claudeMdDirty) {
      set({ claudeMdDirty });
    },
    closeClaudeMd(discard) {
      if (get().claudeMdDirty && !discard) set({ claudeMdLeaving: true });
      else set({ claudeMdOpen: null, claudeMdDirty: false, claudeMdLeaving: false });
    },
    openCleanup(project, session) {
      set({ cleanup: { project, session } });
    },
    closeCleanup() {
      set({ cleanup: null });
    },
    async deleteSessions(project, sessions) {
      let problem: string | null;
      try {
        const moved = await ipc().deleteSessions(project, sessions);
        takeOverview(moved.overview);
        problem = moved.problem;
      } catch (e) {
        // Refused before anything moved.
        return errorText(e);
      }
      // The one on screen went: the project's newest takes its place, or the hive.
      const view = get().view;
      const left = holders(get().overview).find((t) => t.key === project)?.sessions ?? [];
      if (view.kind === "session" && sessions.includes(view.session) && !left.some((s) => s.id === view.session)) {
        const next = left[0];
        if (next) get().openSession(project, next.id);
        else set({ view: { kind: "hive" } });
      }
      // The dialog says it while it stands; a move to another view, or Esc, may have taken it.
      if (problem !== null && get().cleanup === null) set({ error: problem });
      return problem;
    },
    openCommands(project) {
      set({ commandsOpen: project });
    },
    closeCommands() {
      set({ commandsOpen: null });
    },
    openSearch(session) {
      const search = get().search;
      if (search?.session === session) set({ search: { ...search, asked: search.asked + 1 } });
      else set({ search: { session, query: "", hits: [], total: 0, complete: true, current: -1, asked: 1 } });
    },
    closeSearch() {
      set({ search: null });
    },
    async findText(query) {
      const asked = get().search;
      if (!asked) return;
      if (!query) {
        set({ search: { ...asked, query, hits: [], total: 0, complete: true, current: -1 } });
        return;
      }
      set({ search: { ...asked, query } });
      try {
        const found = await ipc().search(asked.session, query);
        const now = get().search;
        // A newer query, or the bar closed, while this one ran.
        if (now?.session !== asked.session || now.query !== query) return;
        // The match shown stays shown when it is still found (a search run again as the
        // session grows); otherwise the newest is, the one nearest the reader.
        const shown = now.hits[now.current];
        const same = shown ? found.hits.findIndex((h) => h.item === shown.item && h.before === shown.before && h.found === shown.found) : -1;
        set({ search: { ...now, hits: found.hits, total: found.total, complete: found.complete, current: same >= 0 ? same : found.hits.length - 1 } });
      } catch (e) {
        set({ error: errorText(e) });
      }
    },
    stepSearch(by) {
      const search = get().search;
      if (!search || search.hits.length === 0) return;
      const n = search.hits.length;
      set({ search: { ...search, current: (search.current + by + n) % n } });
    },
    async reach(session, pos) {
      await queued(session, () => prepend(session, (first) => (pos < first ? ipc().backTo(session, pos, first) : null)));
    },
    saveNotes(project, text, link) {
      return saveNotesWith(project, () => ipc().setNotes(project, text, link));
    },
    saveRepo(project, repo) {
      return saveNotesWith(project, () => ipc().setRepo(project, repo));
    },
    saveRepoGitlab(project, on) {
      return saveNotesWith(project, () => ipc().setRepoGitlab(project, on));
    },
    saveCommands(project, commands, pressEnter) {
      return saveNotesWith(project, () => ipc().setCommands(project, commands, pressEnter));
    },
    loadPatch(session, source) {
      fetchOnce(
        () => get().patches,
        (patches) => set({ patches }),
        sourceKey(session, source),
        () => ipc().patch(session, source),
      );
    },
    setExpanded(key, open) {
      set({ expanded: { ...get().expanded, [key]: open } });
    },
    setPlace(session, place) {
      set({ places: { ...get().places, [session]: place } });
    },
    openLink(url) {
      ipc()
        .openLink(url)
        .catch((e: unknown) => set({ error: errorText(e) }));
    },
    openLinkMenu(url, x, y) {
      set({ linkMenu: { url, x, y } });
    },
    closeLinkMenu() {
      set({ linkMenu: null });
    },
    canPreview(url) {
      // A link's, from a reply: a file on a network share is left out (7b.42, decided with the
      // user 2026-11-30), since opening it connects to a server the reply named, on one click.
      // The address bar takes a share's path the user types (`previewAddress`).
      // Nor while the preview is switched off (7b.45 review finding 2).
      return get().view.kind === "session" && featureOn(get(), "preview") && previewable(url) && !onAShare(url);
    },
    openInPreview(given) {
      const view = get().view;
      const url = previewAddress(given);
      if (view.kind !== "session" || url === null || !featureOn(get(), "preview")) {
        get().openLink(given);
        return;
      }
      showPane(view.project, "preview");
      const project = view.project;
      nextPreviewLoad(() => loadInPreview(project, url), { project, url });
    },
    openCanvas(url) {
      const view = get().view;
      if (view.kind !== "session") return;
      // The preview switched off: the browser (7b.45 review finding 2).
      if (!featureOn(get(), "preview")) {
        get().openLink(url);
        return;
      }
      showPane(view.project, "preview");
      const project = view.project;
      const wanted = url.trim();
      nextPreviewLoad(async () => {
        if (!get().previewTabs[project]) await get().loadPreviewTabs(project);
        const held = get().previewTabs[project];
        const artifact = canvasId(wanted);
        const there = artifact === null ? undefined : held?.tabs.find((t) => canvasId(t.url) === artifact);
        if (there) await get().switchPreviewTab(project, there.id);
        else if (held && shownTab(get(), project)?.url && held.tabs.length < held.cap) await get().openPreviewTab(project, wanted, true);
        else await loadInPreview(project, wanted);
      }, canvasId(wanted) === null ? null : { project, url: wanted });
    },
    newPreviewTab(project) {
      return new Promise((opened) => {
        nextPreviewLoad(async () => opened((await get().openPreviewTab(project, "", true)) !== null));
      });
    },
    followLink(url) {
      // Hive's own scheme opens a session in Hive, never a browser (item 244).
      if (isHiveLink(url)) {
        void ipc()
          .readLink(url)
          .then((followed) => get().followHive(followed))
          .catch((e) => set({ error: errorText(e) }));
        return;
      }
      // A published artifact opens beside the session whatever the setting says (decided
      // 2026-10-30); the right-click menu still offers the browser.
      if (isCanvas(url) && get().canPreview(url)) get().openCanvas(url);
      else if (get().settings?.linkClick === "preview" && get().canPreview(url)) get().openInPreview(url);
      else get().openLink(url);
    },

    warm(session) {
      // A past Antigravity session starts on Load conversation or a message only (7b.38): a start
      // replays its whole conversation.
      if (engineOf(session) === "antigravity" && !get().drafts[session]) return;
      start(session);
    },
    loadConversation(session) {
      if (engineOf(session) === "antigravity") start(session);
    },
    restartSession(session) {
      const cwd = cwdOf(session);
      if (cwd === null) return;
      const target = sendTarget(session, cwd);
      engineCommand(() => ipc().restartSession(target));
    },
    askRemoveAgy(project, session) {
      set({ agyRemoving: { project, session } });
    },
    closeAgyRemove() {
      set({ agyRemoving: null });
    },
    async removeAgy(project, session) {
      let problem: string | null;
      try {
        const moved = await ipc().agyRemove(session);
        takeOverview(moved.overview);
        problem = moved.problem;
      } catch (e) {
        set({ error: errorText(e) });
        return;
      }
      const view = get().view;
      const left = holders(get().overview).find((t) => t.key === project)?.sessions ?? [];
      if (view.kind === "session" && view.session === session) {
        const next = left[0];
        if (next) get().openSession(project, next.id);
        else set({ view: { kind: "hive" } });
      }
      if (problem !== null) set({ error: problem });
    },
    async loadAgainAgy(session) {
      if (engineOf(session) !== "antigravity") return;
      try {
        await ipc().agyLoadAgain(session);
      } catch (e) {
        set({ error: errorText(e) });
        return;
      }
      // Its rows as read go, so the chat reads the fresh log.
      set({ sessions: Object.fromEntries(Object.entries(get().sessions).filter(([id]) => id !== session)) });
      get().loadSession(session);
      start(session);
    },

    async pastLimit(session) {
      const cwd = cwdOf(session);
      if (cwd === null) return null;
      try {
        return await ipc().pastLimit(sendTarget(session, cwd));
      } catch {
        // Not known: the send goes, and core refuses it past a stop.
        return null;
      }
    },
    async send(session, text, attachments, resumeUnknown = false, uuid = crypto.randomUUID(), pastLimit = false) {
      const cwd = cwdOf(session);
      if (cwd === null) {
        set({ error: "Hive does not know this project's folder, so it cannot start a session there." });
        return false;
      }
      const target = sendTarget(session, cwd, resumeUnknown);
      set({ sends: get().sends + 1 });
      try {
        await ipc().send(target, { uuid, text, attachments }, pastLimit);
        return true;
      } catch (e) {
        set({ error: errorText(e) });
        return false;
      }
    },

    answer(session, requestId, choice) {
      engineCommand(() => ipc().answer(session, requestId, choice));
    },
    answerSite(session, requestId, answer) {
      // Always allow is kept only once the engine took the answer: a card it withdrew (the turn
      // ended as the user clicked) keeps nothing (7b.6 re-review RR6).
      engineCommand(async () => {
        await ipc().answerSite(session, requestId, answer);
        if (answer === "always") await get().setOpenSite(session, true);
      });
    },
    answerAgent(session, requestId, answer) {
      // As a site card's: Always allow is kept only once the engine took the answer.
      engineCommand(async () => {
        await ipc().answerAgent(session, requestId, answer);
        if (answer === "always") await get().setAgentSession(session, true);
      });
    },
    async setAgentSession(session, on) {
      const others = (get().settings?.agentSessions ?? []).filter((s) => s !== session);
      pick({ agentSessions: on ? [...others, session].sort() : others });
      await kept(["agentSessions"], () => ipc().setAgentSession(session, on));
    },
    answerElicitation(session, requestId, reply) {
      engineCommand(() => ipc().answerElicitation(session, requestId, reply));
    },
    answerProposal(session, requestId, accept, save = false) {
      // A refusal (the notes changed since the proposal) shows as any engine command's does, and so
      // does why Accept & Save put the change in the editor instead (7b.36).
      engineCommand(() => ipc().answerProposal(session, requestId, accept, save));
    },
    instructionsSaved: [],
    async setOpenSite(session, open) {
      const others = (get().settings?.openSites ?? []).filter((s) => s !== session);
      pick({ openSites: open ? [...others, session].sort() : others });
      await kept(["openSites"], () => ipc().setOpenSite(session, open));
    },
    async setFolded(project, part, folded) {
      const { [project]: was = [], ...others } = get().settings?.folded ?? {};
      const parts = was.filter((p) => p !== part);
      if (folded) parts.push(part);
      pick({ folded: parts.length > 0 ? { ...others, [project]: parts.sort() } : others });
      await kept(["folded"], () => ipc().setFolded(project, part, folded));
    },
    async setSessionPins(project, sessions) {
      const { pinnedSessions = {}, hiddenSessions = {} } = get().settings ?? {};
      const pins = Object.fromEntries(Object.entries(pinnedSessions).filter(([k]) => k !== project));
      const { [project]: hid = [], ...hidden } = hiddenSessions;
      const still = hid.filter((id) => !sessions.includes(id));
      pick({
        pinnedSessions: sessions.length > 0 ? { ...pins, [project]: sessions } : pins,
        hiddenSessions: still.length > 0 ? { ...hidden, [project]: still } : hidden,
      });
      await kept(["pinnedSessions", "hiddenSessions"], () => ipc().setSessionPins(project, sessions));
    },
    async setSessionHidden(project, session, hide) {
      const { pinnedSessions = {}, hiddenSessions = {} } = get().settings ?? {};
      const { [project]: hid = [], ...hidden } = hiddenSessions;
      const ids = hid.filter((id) => id !== session);
      if (hide) ids.push(session);
      const { [project]: was = [], ...pins } = pinnedSessions;
      const left = hide ? was.filter((id) => id !== session) : was;
      pick({
        hiddenSessions: ids.length > 0 ? { ...hidden, [project]: ids.sort() } : hidden,
        pinnedSessions: left.length > 0 ? { ...pins, [project]: left } : pins,
      });
      await kept(["pinnedSessions", "hiddenSessions"], () => ipc().setSessionHidden(project, session, hide));
    },
    expectPreview(project, tab, url) {
      const key = pageKey(project, tab);
      if (previewShown.get(key) === url) return false;
      previewShown.set(key, url);
      const target = href(url);
      if (target !== previewLoaded.get(key)) previewAwaiting.set(key, target);
      return true;
    },
    previewArrived(project, tab, url) {
      const key = pageKey(project, tab);
      if (previewAwaiting.get(key) === href(url)) previewAwaiting.delete(key);
    },
    interrupt(session) {
      engineCommand(() => ipc().interrupt(session));
    },
    async withdrawSent(session, uuid) {
      try {
        if (await ipc().cancelQueued(session, uuid)) return true;
        set({ error: "That message already reached Claude, so it was not withdrawn." });
      } catch (e) {
        set({ error: errorText(e) });
      }
      return false;
    },
    sendNow(session, uuid) {
      engineCommand(() => ipc().sendNow(session, uuid));
    },
    setModel(session, value) {
      // A picker's first entry is no choice: the CLI's own, which nothing is sent for (review RV2).
      // A local server is a start's choice only, never sent to a running process (item 259).
      const server = localOf(value);
      const codexModel = codexOf(value);
      const agyModel = agyOf(value);
      const draft = get().drafts[session];
      // A chat is a Claude session (7b.40 review finding 2): Codex would be offered tools a chat
      // refuses, and would leave plan mode; so would Antigravity (7b.38).
      if ((codexModel !== null || agyModel !== null) && isChat(get().overview, draft?.project ?? projectOf(session) ?? "")) {
        set({ error: `A chat runs on Claude. Start a session in a project to use ${codexModel !== null ? "Codex" : "Antigravity"}.` });
        return;
      }
      if (draft?.start.kind === "new") {
        // A new session's engine is the model's (7b.29): a Codex model makes it Codex's, an
        // Antigravity one Antigravity's (7b.38), any other Claude's, and a mode of the other
        // engine's goes with the switch.
        const was: OtherEngine | null = draft.engine ?? null;
        const to: OtherEngine | null = codexModel !== null ? "codex" : agyModel !== null ? "antigravity" : null;
        if (was !== to) {
          // Once a message has gone the engine is the session's own, as core holds it (7b.29
          // review finding 3): a turn may be under way, or a thread starting.
          const now = get().live[session];
          if (onWay.has(session) || (now && (now.sent.length > 0 || now.turns > 0 || now.turn.kind === "working"))) {
            set({ error: "This session's engine is its own once a message has gone. Continue on another model to change it." });
            return;
          }
          const claude: Draft = { project: draft.project, cwd: draft.cwd, start: draft.start };
          const was = get().choices[session];
          const switched: Draft = to ? { ...draft, engine: to } : claude;
          set({
            drafts: { ...get().drafts, [session]: switched },
            choices: { ...get().choices, [session]: { ...(was ?? NO_CHOICES), mode: null, effort: null } },
          });
          // The other engine's warm process goes, and no pick reaches it until it reads ended (review
          // finding 2, re-review RR1: `takeLive` lets go then): the next warm or send starts this
          // engine's. A stop that fails leaves the draft on the engine it had.
          if (reachable(session)) {
            stopping.add(session);
            ipc()
              .stopSession(session)
              .catch((e: unknown) => {
                stopping.delete(session);
                // Only a draft still as the switch left it goes back: one renamed to its thread, or
                // switched again, has moved on (7b.29 third round T1).
                if (get().drafts[session] !== switched || onWay.has(session)) {
                  set({ error: errorText(e) });
                  return;
                }
                const others = Object.fromEntries(Object.entries(get().choices).filter(([k]) => k !== session));
                set({
                  error: errorText(e),
                  drafts: { ...get().drafts, [session]: draft },
                  choices: was ? { ...get().choices, [session]: was } : others,
                });
              });
          }
        }
      }
      if (codexModel !== null) {
        // Another Codex model starts at its own default effort, as core has it (review finding 6).
        const was = get().choices[session] ?? NO_CHOICES;
        // The model it runs on when none was picked counts as its own (re-review RR3).
        // With a process, its model alone, as core compares (third round T2): the rollout's counts
        // only for a session asleep.
        const process = get().live[session]?.process.kind;
        const up = process === "live" || process === "starting";
        const on = was.model ?? (up ? (get().live[session]?.model ?? null) : (get().facts[session]?.model ?? null));
        const effort = on === codexModel ? was.effort : null;
        const choices = { ...get().choices, [session]: { ...was, model: codexModel, effort, local: null } };
        set({ choices });
        if (reachable(session) && engineOf(session) === "codex") engineCommand(() => ipc().setModel(session, codexModel));
        return;
      }
      if (agyModel !== null) {
        // Antigravity's default model is none picked (7b.38); its thinking level is the model's
        // own setting in agy, and stays.
        const model = agyModel === "" ? null : agyModel;
        const choices = { ...get().choices, [session]: { ...(get().choices[session] ?? NO_CHOICES), model, local: null } };
        set({ choices });
        if (model !== null && reachable(session) && engineOf(session) === "antigravity") engineCommand(() => ipc().setModel(session, model));
        return;
      }
      const model = value === "" || server !== null ? null : value;
      const choices = { ...get().choices, [session]: { ...(get().choices[session] ?? NO_CHOICES), model, local: server } };
      set({ choices });
      // A process on a local server never hears a Claude model: the next start takes it, on the
      // login (7b.26 review finding 4).
      const onServer = (get().live[session]?.local ?? null) !== null;
      if (model !== null && reachable(session) && !onServer) engineCommand(() => ipc().setModel(session, model));
    },
    setEffort(session, value) {
      const effort = value === "" ? null : value;
      const choices = { ...get().choices, [session]: { ...(get().choices[session] ?? NO_CHOICES), effort } };
      set({ choices });
      if (effort !== null && reachable(session)) engineCommand(() => ipc().setEffort(session, effort));
    },
    setMode(session, mode) {
      const choices = { ...get().choices, [session]: { ...(get().choices[session] ?? NO_CHOICES), mode } };
      set({ choices });
      // A Codex session takes a preset, a Claude one a Claude mode (7b.29), an Antigravity one a
      // mode of agy's list (7b.38).
      const engine = engineOf(session);
      const preset = CODEX_MODES.some((m) => m.value === mode);
      if (engine !== "antigravity" && preset !== (engine === "codex")) return;
      if (reachable(session)) engineCommand(() => ipc().setMode(session, mode));
    },

    newSession(project, cwd) {
      const id = crypto.randomUUID();
      const { defaultModel = null, defaultEffort = null, defaultMode = null } = get().settings ?? {};
      // A chat (7b.40) is a Claude session that starts in plan mode, whatever the defaults say.
      const chat = isChat(get().overview, project);
      // A Codex model as the default makes the draft Codex's (7b.31), on Codex's default preset:
      // the mode kept is a Claude mode.
      const codexModel = defaultModel === null || chat ? null : codexOf(defaultModel);
      const model = chat && defaultModel !== null && codexOf(defaultModel) !== null ? null : (codexModel ?? defaultModel);
      const mode = chat ? "plan" : codexModel !== null ? null : defaultMode;
      if (model !== null || defaultEffort !== null || mode !== null) {
        set({ choices: { ...get().choices, [id]: { ...NO_CHOICES, model, effort: defaultEffort, mode } } });
      }
      draftTab(project, id, { project, cwd, start: { kind: "new" }, ...(codexModel !== null ? { engine: "codex" as const } : {}) });
      return id;
    },
    newChat() {
      const folder = get().overview?.chat.folder;
      return folder === undefined ? null : get().newSession(folder, folder);
    },
    loadClaudeModels() {
      if (claudeReading || get().claudeCatalog !== null) return;
      claudeReading = true;
      ipc()
        .claudeModels()
        .then((claudeCatalog) => set({ claudeCatalog }))
        .catch((e: unknown) => set({ claudeCatalog: { failed: errorText(e) } }))
        .finally(() => {
          claudeReading = false;
        });
    },

    loadCodexModels() {
      const had = get().codexModels;
      if (codexReading || (had !== null && !("failed" in had))) return;
      codexReading = true;
      ipc()
        .codexModels()
        .then((codexModels) => codexListed || set({ codexModels }))
        .catch((e: unknown) => codexListed || set({ codexModels: { failed: errorText(e) } }))
        .finally(() => {
          codexReading = false;
        });
    },
    renamed(from, to) {
      const s = get();
      const move = <T,>(all: Record<string, T>): Record<string, T> => {
        if (!(from in all)) return all;
        const { [from]: kept, ...rest } = all;
        return { ...rest, [to]: kept as T };
      };
      const { [from]: draft, ...drafts } = s.drafts;
      set({
        // The thread runs: its tab's next start resumes it, until its rollout is read.
        // A Codex thread's or an Antigravity session's (7b.38): only those are renamed.
        drafts: draft ? { ...drafts, [to]: { ...draft, start: { kind: "resume" }, engine: draft.engine ?? "codex" } } : drafts,
        sessions: move(s.sessions),
        choices: move(s.choices),
        live: move(s.live),
        overlays: move(s.overlays),
        whereabouts: move(s.whereabouts),
        messages: move(s.messages),
        tops: move(s.tops),
        facts: move(s.facts),
        places: move(s.places),
        view: s.view.kind === "session" && s.view.session === from ? { ...s.view, session: to } : s.view,
        lastOpened: Object.fromEntries(Object.entries(s.lastOpened).map(([project, open]) => [project, open === from ? to : open])),
      });
      const way = onWay.get(from);
      if (way) {
        onWay.delete(from);
        onWay.set(to, way);
      }
      for (const hook of renameHooks) hook(from, to);
    },
    chatHandoff: null,
    fromChat: {},
    openChatHandoff(action, from, text) {
      set({ chatHandoff: { action, from, text, project: null } });
    },
    closeChatHandoff() {
      set({ chatHandoff: null });
    },
    pickChatHandoff(project) {
      const asked = get().chatHandoff;
      const tile = get().overview?.tiles.find((t) => t.key === project);
      if (!asked || !tile) return null;
      if (asked.action === "notes") {
        set({ chatHandoff: { ...asked, project } });
        return null;
      }
      // Nothing is sent: the message waits in the new session's box for the user's Send.
      set({ chatHandoff: null });
      const id = get().newSession(tile.key, tile.path ?? tile.key);
      set({ fromChat: { ...get().fromChat, [id]: asked.from } });
      return id;
    },
    async pickChatHandoffFolder(opened) {
      const asked = get().chatHandoff;
      if (!asked || asked.action !== "start") return null;
      let folder: string | null;
      try {
        folder = await ipc().pickFolder();
      } catch (e) {
        set({ error: errorText(e) });
        return null;
      }
      // Cancelled, or the dialog closed while the picker was open.
      if (folder === null || get().chatHandoff !== asked) return null;
      const known = get().overview?.tiles.find((t) => samePath(t.path ?? t.key, folder));
      if (known) {
        const id = get().pickChatHandoff(known.key);
        if (id !== null) opened(id);
        return id;
      }
      if (isChat(get().overview, folder)) {
        set({ error: "That folder holds Hive's chats, and a chat is no project. Pick another folder." });
        return null;
      }
      // Nothing is sent: the message waits in the new session's box for the user's Send.
      set({ chatHandoff: null });
      const id = get().newSession(folder, folder);
      opened(id);
      set({ fromChat: { ...get().fromChat, [id]: asked.from } });
      return id;
    },
    handoff: null,
    async askHandoff(session) {
      const uuid = crypto.randomUUID();
      // The turns that end before the handoff's own: those ended, and the one running (re-review
      // RR4), so the dialog knows when the handoff's turn has ended.
      const now = get().live[session];
      const turns = (now?.turns ?? 0) + (now?.turn.kind === "working" ? 1 : 0);
      // What Settings holds, or the default (item 266).
      const asking = get().settings?.handoffPrompt ?? HANDOFF_PROMPT;
      // The prompts holding its text as it is asked: none of them is this asking's (review finding
      // 1, re-review RR-A).
      const seen = (get().sessions[session]?.items ?? []).filter((i) => isHandoffPrompt(i, asking)).map((i) => i.id);
      set({ handoff: { from: session, uuid, asked: asking, seen, error: null, turns } });
      const sent = await get().send(session, asking, [], false, uuid);
      if (!sent && get().handoff?.uuid === uuid) {
        set({ handoff: { from: session, uuid, asked: asking, seen, error: get().error ?? "The session could not be asked for a handoff.", turns } });
      }
    },
    closeHandoff() {
      set({ handoff: null });
    },
    async continueOn(from, text, model) {
      const project = projectOf(from);
      const cwd = cwdOf(from);
      if (project === null || cwd === null) {
        set({ error: "Hive does not know this session's folder, so it cannot start another there." });
        return false;
      }
      // A chat stays on Claude (7b.40 re-review RR1): no new chat is started for a Codex model.
      if (codexOf(model) !== null && isChatSession(get().overview, get().drafts, from)) {
        set({ error: "A chat runs on Claude. Start a session in a project to use Codex." });
        return false;
      }
      const id = get().newSession(project, cwd);
      get().setModel(id, model);
      return get().send(id, text, []);
    },
    fork(session) {
      // Claude's fork takes a Claude transcript; a Codex thread has none (7b.28 review finding 5).
      if (engineOf(session) === "codex") {
        set({ error: "A Codex session cannot be forked in this version of Hive." });
        return;
      }
      const project = projectOf(session);
      const cwd = cwdOf(session);
      if (project === null || cwd === null) {
        set({ error: "Hive does not know this session's folder, so it cannot fork it." });
        return;
      }
      // An Antigravity session forks on Antigravity, through session/fork (7b.39, agy 1.5.23+).
      const agy = engineOf(session) === "antigravity";
      draftTab(project, crypto.randomUUID(), { project, cwd, start: { kind: "fork", from: session }, ...(agy ? { engine: "antigravity" as const } : {}) });
    },
    async addProject() {
      try {
        const folder = await ipc().pickFolder();
        if (folder !== null) get().newSession(folder, folder);
      } catch (e) {
        set({ error: errorText(e) });
      }
    },
    checkWhereabouts(session) {
      if (get().drafts[session]) return;
      ipc()
        .whereabouts(session)
        .then((where) => set({ whereabouts: { ...get().whereabouts, [session]: where } }))
        .catch((e: unknown) => set({ error: errorText(e) }));
    },
    followSession(session) {
      return ipc()
        .followSession(session)
        .catch((e: unknown) => set({ error: errorText(e) }));
    },
    answerClose(close) {
      if (close) engineCommand(() => ipc().quit());
      else set({ closeAsked: null });
    },

    openFocus(project) {
      set({ view: { kind: "focus", project }, focusProject: project, focusSet: null });
      void get().refreshFocus(project);
    },
    openFocusSet(focusSet) {
      if (focusSet.projects.length === 1) {
        get().openFocus(focusSet.projects[0]!);
        return;
      }
      if (focusSet.projects.length === 0) return;
      const project = focusSet.projects[0]!;
      set({ view: { kind: "focus", project, set: focusSet }, focusProject: project, focusSet });
      void get().refreshFocusSet(focusSet);
    },
    async refreshFocusSet(focusSet) {
      const key = setKey(focusSet);
      const asked = askFocus(key);
      try {
        const focus = await ipc().focusSet(focusSet.projects, focusSet.group);
        if (focusAsked.get(key) !== asked) return;
        set({ focus: { ...get().focus, [key]: focus } });
      } catch (e) {
        set({ error: errorText(e) });
      }
    },
    async placeSetSession(focusSet, session, cell) {
      const key = setKey(focusSet);
      askFocus(key);
      try {
        const placement = await ipc().placeSetSession(focusSet.projects, focusSet.group, session, cell);
        const focus = get().focus[key];
        if (focus) set({ focus: { ...get().focus, [key]: { ...focus, placement } } });
      } catch (e) {
        set({ error: errorText(e) });
      }
      await get().refreshFocusSet(focusSet);
    },
    async refreshFocus(project) {
      const asked = askFocus(project);
      try {
        const focus = await ipc().focus(project);
        if (focusAsked.get(project) !== asked) return;
        set({ focus: { ...get().focus, [project]: focus } });
      } catch (e) {
        set({ error: errorText(e) });
      }
    },
    async placeSession(project, session, cell) {
      askFocus(project);
      try {
        const placement = await ipc().placeSession(project, session, cell);
        const focus = get().focus[project];
        if (focus) set({ focus: { ...get().focus, [project]: { ...focus, placement } } });
      } catch (e) {
        set({ error: errorText(e) });
      }
      // A read the move overtook was dropped, and two moves can answer out of order: read the
      // view again from core, which holds every move (third round RR2).
      await get().refreshFocus(project);
    },
    selectFocusSession(project, session) {
      set({ focusSelected: { ...get().focusSelected, [project]: session } });
    },
    setGlossaryOpen: (glossaryOpen) => set({ glossaryOpen }),
    setDockOpen: (dockOpen) => set({ dockOpen }),
    setDockHeight: (dockHeight) => set({ dockHeight: Math.max(DOCK_MIN, Math.round(dockHeight)) }),
    toggleDock() {
      if (get().dockOpen) set({ dockOpen: false });
      else set({ dockOpen: true, terminalAsked: get().terminalAsked + 1 });
    },
    endTerminal(project, tab) {
      ipc()
        .terminalEnd(project, tab)
        .catch((e: unknown) => set({ error: errorText(e) }));
    },
    runCommand(project, line, pressEnter, shell) {
      const data = pressEnter ? `${line}\r` : line;
      const tab = shell === undefined ? termTabsOf(get(), project).shown : tabForShell(project, shell);
      if (tab === null) return;
      set({
        dockOpen: true,
        terminalRun: { project, tab, data, serial: ++runs, started: false },
        typedCards: withoutPending(get()),
      });
    },
    setTop(session, pos) {
      if (get().tops[session] !== pos) set({ tops: { ...get().tops, [session]: pos } });
    },
    async jumpTo(session, message) {
      set({ messagesOpen: null });
      await get().reach(session, message.pos);
      // Left while its page loaded: no transcript is there to take it, and a later visit must
      // not jump (re-review RR4).
      const view = get().view;
      if (view.kind !== "session" || view.session !== session) return;
      // A page that did not load (its error is shown) leaves no row to jump to: a jump kept would
      // fire when the user later scrolls there (third round T2).
      if (!get().sessions[session]?.items.some((i) => i.id === message.item)) return;
      set({ jump: { session, item: message.item, serial: ++jumps } });
    },
    jumpDone(serial) {
      if (get().jump?.serial === serial) set({ jump: null });
    },
    openMessages(session) {
      set({ messagesOpen: session });
    },
    closeMessages() {
      set({ messagesOpen: null });
    },
    runStarted(serial) {
      const run = get().terminalRun;
      if (run?.serial === serial) set({ terminalRun: { ...run, started: true } });
    },
    runDone(serial) {
      if (get().terminalRun?.serial === serial) set({ terminalRun: null });
    },
    runCard(project, line, card, shell) {
      const tab = shell === undefined ? termTabsOf(get(), project).shown : tabForShell(project, shell);
      if (tab === null) return;
      typedTab.set(card, `${tab}:${project}`);
      set({
        dockOpen: true,
        terminalRun: { project, tab, data: line, serial: ++runs, started: false, card },
        typedCards: { ...withoutPending(get()), [card]: true },
      });
    },
    untype(card) {
      const typed = withoutTyped(get().typedCards, [card]);
      if (typed !== get().typedCards) set({ typedCards: typed });
    },
    runFailed(serial) {
      const run = get().terminalRun;
      if (run?.serial !== serial) return;
      set({ terminalRun: null, typedCards: withoutPending(get()) });
    },
  };
});

// A sheet belongs to the session it was opened over: once that session leaves the view (back to
// the hive, another tab, the Focus view), it closes, so coming back shows the conversation
// (review RV9).
useHive.subscribe((state, before) => {
  const sheet = state.sheet;
  if (!sheet || state.view === before.view) return;
  if (state.view.kind !== "session" || state.view.session !== sheet.session) useHive.setState({ sheet: null });
});
