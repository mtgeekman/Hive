// An in-memory stand-in for Hive's shell, for the UI tests and for previewing the UI in a plain
// browser (`npm run dev`, outside Tauri). It follows core's rules only as far as the UI needs:
// placing on a tile swaps, painting a region takes its cells from others, tidy orders regions by
// activity. It records every call, so tests can check which commands a view sent.

import { samePath } from "./chat/format";
import { NO_LIMITS } from "./chrome/limitShares";
import { setKey } from "./focus/sets";
import { MODES } from "./chat/live";
import type {
  InboxMessage,
  CallRecord,
  ElicitReply,
  HomeInfo,
  AgyChoices,
  AgyUsage,
  CodexModels,
  ModelChoice,
  GitCommit,
  GitCommitDetail,
  GitFile,
  GitStatus,
  GitTag,
  GitRemoval,
  GitWorktree,
  Followed,
  LinePlace,
  PeriodSpend,
  Cell,
  ChangedFile,
  CliStatus,
  Focus,
  FocusSession,
  Item,
  Overview,
  Payload,
  Region,
  SessionFacts,
  SessionPage,
  Settings,
  SideJob,
  Tile,
  ToolCall,
  ToolDetail,
  ProjectNotes,
  TaskList,
  OpenCount,
  Search,
  SearchHit,
} from "./generated/core";
import { PANEL_PARTS, RIGHT_PANEL_WIDTH_MAX, RIGHT_PANEL_WIDTH_MIN, RECENT_CALLS, SEARCH_HITS_MAX, COMMANDS_FOLD } from "./generated/core";
import type { AgentEntry, AgentFile, ClaudeMd, ClaudeMdKind, FolderEntry, Holder, ProjectSpends, SavedFile, Skill, SkillFile, TabsView, SentNow } from "./generated/core";
import { createFakeLive, type FakeLive } from "./fake-live";
import { createFakeTerminals, type FakeTerminals } from "./fake-terminal";
import { moved, place, shownIds } from "./focus/field";
import type { HistoryEvent, Ipc, NotesChanged, PageMarkdown, PreviewRect, TasksChanged } from "./ipc";
import { applyChange, fakeTasks, openCount, type FakeTasks } from "./tasks/lists";

const DIRECTIONS: Cell[] = [
  { q: 1, r: 0 },
  { q: 0, r: 1 },
  { q: -1, r: 1 },
  { q: -1, r: 0 },
  { q: 0, r: -1 },
  { q: 1, r: -1 },
];

/** The default chat folder (7b.40), as core makes it in Hive's own folder. */
export const CHAT_DEFAULT = "C:\\Users\\you\\AppData\\Roaming\\Hive\\chat";

/** Cells nearest (0, 0) first, as core's first launch places tiles. */
export function spiral(count: number): Cell[] {
  const out: Cell[] = [{ q: 0, r: 0 }];
  for (let k = 1; out.length < count; k++) {
    let cell = { q: DIRECTIONS[4]!.q * k, r: DIRECTIONS[4]!.r * k };
    for (const step of DIRECTIONS) {
      for (let i = 0; i < k; i++) {
        out.push(cell);
        cell = { q: cell.q + step.q, r: cell.r + step.r };
      }
    }
  }
  return out.slice(0, count);
}

const NAMES = [
  "atlas", "beacon", "cinder", "delta-api", "ember", "fjord", "garnet", "harbor", "iris-ui",
  "juniper", "kestrel", "lumen", "meridian", "nimbus", "orchard", "pylon", "quarry", "rivet",
  "sable", "tundra", "umber", "vortex", "willow", "zephyr-mod",
];

const DAY = 86_400_000;

/** Codex's models as c09 recorded them (7b.29), its sandbox not set up. */
export const SAMPLE_CODEX: CodexModels = {
  models: [
    { value: "gpt-6-luna", label: "GPT-6-Luna", description: null, resolved: "gpt-6-luna", efforts: ["low", "medium", "high", "xhigh", "max"] },
    { value: "gpt-5.6-terra", label: "GPT-5.6-Terra", description: null, resolved: "gpt-5.6-terra", efforts: ["low", "medium", "high", "xhigh", "max", "ultra"] },
    { value: "gpt-5.6-luna", label: "GPT-5.6-Luna", description: null, resolved: "gpt-5.6-luna", efforts: ["low", "medium", "high", "xhigh", "max"] },
  ],
  defaultModel: "gpt-6-luna",
  sandboxReady: false,
};

export type FakeOptions = {
  now?: number;
  projects?: number;
  cli?: CliStatus;
  /** Items in each session; the newest page is the last `PAGE_ITEMS` of them. */
  items?: number;
  /** Sessions open with their history still being read, until `finishHistory`. */
  pendingHistory?: boolean;
  /** Event listeners register only once this settles, as Tauri's take a round trip. */
  listenGate?: Promise<void>;
  /** The engine plays each turn by itself after a send (the browser preview). */
  autoReply?: boolean;
};

export type Fake = Ipc & {
  /** Every answer to an MCP server's question, as the card sent it (7b.35). */
  elicitReplies: ElicitReply[];
  calls: string[];
  /** What `homeInfo` answers (7b.46): AppData, Make portable offered, by default. */
  home: HomeInfo | null;
  /** Why `makePortable` refuses, when it does (7b.46). */
  portableRefused: string | null;
  /** What `codexModels` answers (7b.29): the list, or the reason it could not be read. */
  codex: CodexModels | { failed: string };
  /** What `claudeModels` answers (7b.31): none by default, as on a machine with no catalog. */
  claudeCatalog: ModelChoice[] | { failed: string };
  /** What `codexInstalled` answers (7b.30). */
  codexOnMachine: boolean;
  /** What `agyInstalled` answers (7b.38). */
  agyOnMachine: boolean;
  /** What `agyChoices` answers (7b.38): none, as before any Antigravity session has opened. */
  agyLists: AgyChoices;
  /** The images `agyImage` answers, by `session/name`; any other is refused, as core does. */
  agyImages: Record<string, string>;
  /** The files sessions sent the user, by path: what is there now, and what it holds. Any other is gone. */
  sent: Record<string, { now: SentNow; holds?: string }>;
  /** What `agyUsage` answers (7b.39): none before any read. */
  agyKeptUsage: AgyUsage | null;
  /** Links followed and not yet taken (item 244); `follow` adds one as a later start would. */
  links: Followed[];
  follow(text: string): void;
  /** Where a session's line shows, by `session/uuid`, for locateLine; any other is not found. */
  linePlaces: Record<string, LinePlace>;
  /** The program the scheme's key starts, as registry would hold it. */
  schemeProgram: string | null;
  /** Each local server's key as the fake's Credential Manager holds it (item 258). */
  localKeys: Record<string, string>;
  /** What a Test of each server answers: its reply, or an Error it fails with. */
  localTests: Record<string, string | Error>;
  /** What a local model says of a command (7b.50), or fails with. */
  explanations: Record<string, string | Error | Promise<string | Error>>;
  state: Overview;
  /** Hive's settings as the shell would have them on disk. */
  settingsState: Settings;
  /** The fonts the machine has installed, as the settings page lists them. */
  fonts: string[];
  /**
   * The preview page that shows or last showed, as the shell would have it: shown or not, its
   * project, its address and where it sits. Each project's page is in `pages` (Phase 7b.6).
   */
  preview: { shown: boolean; project: string | null; tab?: number | null; url: string | null; at: PreviewRect | null };
  /**
   * Each tab's preview page, by `pageOf(project, tab)`: its address, whether it shows, and the
   * address the shell last asked it to load, which each load's start says (7b.6 review finding 5).
   */
  pages: Record<string, { url: string; shown: boolean; asked?: string | null }>;
  /**
   * Each project's preview tabs as core keeps them (Phase 7b.8), read at first from the settings'
   * `previewTabs`, else from their `previews` address, as core's upgrade from version 5 does.
   */
  tabsState: Record<string, { tabs: { id: number; url: string }[]; shown: number | null }>;
  /** Set: each tab change holds for the run and says this, as core when its file cannot be written. */
  tabsUnsaved: string | null;
  /** The page of the tab that shows in `project`, if it has one. */
  shownPage(project: string): { url: string; shown: boolean; asked?: string | null } | undefined;
  /** The address the tab that shows in `project` keeps; `undefined` with no tabs. */
  keptUrl(project: string): string | undefined;
  /** Addresses that redirect when the pane loads them: a load's start says only where it went. */
  redirects: Record<string, string>;
  /**
   * A page starting to load `url` (a link followed, a redirect, the pane's own load): `project`'s,
   * or else the one that last showed; `asked` is the shell's last ask, the page's own by default.
   */
  emitPreviewUrl(url: string, project?: string, asked?: string | null, tab?: number): void;
  /** A session's preview call taking `project`'s shown tab's page to `url` (Phase 7b.6). */
  emitPreviewDriven(project: string, url: string): void;
  /** A tab's page saying its title (Phase 7b.8). */
  emitPreviewTitle(project: string, tab: number, title: string): void;
  emitPreviewViewport(project: string, tab: number, size: { width: number; height: number } | null): void;
  /** A page asking for a new window at `url`, as the shell answers it: a new tab, or the page
   * itself at the cap (Phase 7b.8). */
  emitNewWindow(project: string, from: number, url: string): void;
  /** A session's switch_tab, as the shell answers it. */
  emitSwitchTab(project: string, tab: number): void;
  /** A session's close_tab, as the shell answers it. */
  emitCloseTab(project: string, tab: number): void;
  /** The notes file, by project key. */
  notesState: Record<string, ProjectNotes>;
  /** The task lists (7b.33), as core keeps them. */
  tasksState: FakeTasks;
  /** A session's task tool changing `project`'s list, as the engine sends it. */
  emitTasks(project: string, list: TaskList): void;
  /** The messages sessions left, open and closed (7b.52). */
  inboxState: InboxMessage[];
  /** A session leaves the user this message. */
  leaveMessage(message: InboxMessage): void;
  /** Where a session's chat stood when a message was left, for locateTime. */
  timePlace: LinePlace | null;
  /** Each project folder's origin remote as its web page, for the repository Suggest (item 204). */
  origins: Record<string, string>;
  /** What the preview's Markdown view reads from a page (7b.47); null as a tab with no page. */
  pageMarkdown: PageMarkdown | null;
  emitOverview(overview: Overview): void;
  emitCliStatus(status: CliStatus): void;
  emitHistory(event: HistoryEvent): void;
  /**
   * Ends a pending history read, as the shell's `session-history` event does. `moveToStart`
   * names an item the read moved to the start of the session, as core's first-copy rule does to
   * a late copy of an early line.
   */
  finishHistory(session: string, moveToStart?: string): void;
  /** What each project's sessions have spent. */
  spends: Record<string, ProjectSpends>;
  /** What spendSince answers (item 211). */
  periodSpend: PeriodSpend;
  /** The programs on PATH pathPrograms answers (item 232). */
  programs: string[];
  /** The git pane's repository (item 255): its status, history and branches; null for a folder in none. */
  git: {
    status: GitStatus | null;
    log: GitCommit[];
    details: Record<string, GitCommitDetail>;
    branches: string[];
    tags: GitTag[];
    fail: string | null;
    /** The repository's worktrees (7b.50), what is in each but the project's, and what removing one says. */
    worktrees: GitWorktree[];
    trees: Record<string, { status: GitStatus; log: GitCommit[] }>;
    removals: Record<string, GitRemoval>;
  };
  /** The two CLAUDE.md files by which they are; a missing one has `version` null. */
  claudeMd: Record<ClaudeMdKind, ClaudeMd>;
  /** The user accepted a session's change to a CLAUDE.md, as the shell says so. */
  emitClaudeMdEdit(edit: { project: string; file: ClaudeMdKind; text: string }): void;
  skills: Skill[];
  /** A skill's files' text and version, by `scope/skill/path`. */
  skillFiles: Record<string, ClaudeMd>;
  emitSkillEdit(edit: { project: string; file: SkillFile; text: string }): void;
  /** The agents (item 206), and each one's text and version by `scope/name`. */
  agents: AgentEntry[];
  agentFiles: Record<string, ClaudeMd>;
  emitAgentEdit(edit: { project: string; file: AgentFile; text: string }): void;
  emitInstructionsSaved(saved: { project: string; saved: SavedFile }): void;
  /** The file browser's folders, by their path from the project's folder; "" is its own. */
  projectFiles: Record<string, FolderEntry[]>;
  /** The session engine's half: live states, streamed text, growth, and controls for tests. */
  live: FakeLive;
  /** The projects' terminals: a toy shell, and controls for tests. */
  terminal: FakeTerminals;
};

/** A project's notes, as core keeps them: no commands and Enter on unless said otherwise. */
export function projectNotes(text: string, link: string | null = null, more: Partial<ProjectNotes> = {}): ProjectNotes {
  return { text, link, commands: [], pressEnter: true, ...more, repo: more.repo ?? null };
}

/** A tab's page's key in `Fake.pages`. */
export const pageOf = (project: string, tab: number) => `${project}#${tab}`;

/** What core says when a proposal is accepted after what it replaces changed. */
const STALE = "The project's notes changed after the session proposed this, so nothing was written; the session was told.";

function hue(name: string): number {
  let hash = 0x811c9dc5;
  for (let i = 0; i < name.length; i++) {
    hash ^= name.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return hash % 360;
}

/** The text the chat shows of an item, as core's search takes it (Phase 7b.4): never the thinking. */
function searchTexts(item: Item): string[] {
  const body = item.body;
  switch (body.kind) {
    case "prompt":
      return [body.text];
    case "reply":
      return body.blocks.flatMap((b) =>
        b.kind === "text"
          ? [b.text]
          : b.kind === "tool"
            ? [b.name, ...(b.subject ? [b.subject] : []), b.input.text, ...(b.result ? [b.result.text.text] : []), ...b.reports.map((r) => r.text)]
            : [],
      );
    case "command":
      return [body.name, body.args, ...(body.output ? [body.output.text] : [])];
    case "compaction":
      return body.summary ? [body.summary] : [];
    case "notice":
    case "background":
      return [body.text];
    case "handback":
      return body.call === null ? [body.report] : [];
    default:
      return [];
  }
}

/** As core's page: the ids the messages above the item at `start` were sent with, newest first. */
function sentBefore(items: Item[], start: number): string[] {
  return items
    .slice(0, start)
    .flatMap(({ body }) => ((body.kind === "prompt" || body.kind === "command") && body.source ? [body.source] : []))
    .reverse();
}

/** Core's search over sample items: case aside, in file order, the first `SEARCH_HITS_MAX` kept. */
export function searchItems(items: Item[], query: string, complete: boolean): Search {
  const hits: SearchHit[] = [];
  let total = 0;
  if (query) {
    // In the text as it is, never in a lowercased copy, whose offsets differ where a character's
    // lowercase is longer (review RV1).
    const pattern = new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "giu");
    for (const item of items) {
      for (const text of searchTexts(item)) {
        for (const match of text.matchAll(pattern)) {
          total += 1;
          if (hits.length < SEARCH_HITS_MAX) {
            const at = match.index;
            const end = at + match[0].length;
            const from = Math.max(0, at - 40);
            const to = Math.min(text.length, end + 80);
            const line = (s: string) => s.replace(/\s/g, " ");
            hits.push({
              item: item.id,
              pos: item.pos,
              before: (from > 0 ? "\u2026" : "") + line(text.slice(from, at)),
              found: text.slice(at, end),
              whole: null,
              after: line(text.slice(end, to)) + (to < text.length ? "\u2026" : ""),
            });
          }
        }
      }
    }
  }
  return { hits, total, complete };
}

export function sampleOverview(now: number, count: number): Overview {
  const cells = spiral(count);
  const tiles: Tile[] = [];
  for (let i = 0; i < count; i++) {
    const name = NAMES[i % NAMES.length]! + (i >= NAMES.length ? `-${Math.floor(i / NAMES.length)}` : "");
    const lastActiveMs = now - Math.round(i * i * 0.12 * DAY + i * 3_600_000);
    const sessions = Array.from({ length: 1 + (i % 5) }, (_, s) => ({
      id: `${name}-s${s}`,
      title: `${name} session ${s + 1}`,
      lastPrompt: `continue the ${name} work`,
      modifiedMs: lastActiveMs - s * 7_200_000,
      live: (i === 0 && s === 0 ? "busy" : i === 1 && s === 0 ? "idle" : "notLive") as Tile["sessions"][number]["live"],
    }));
    tiles.push({
      key: `E:\\dev\\${name}`,
      name,
      alias: null,
      parent: null,
      path: `E:\\dev\\${name}`,
      cell: cells[i]!,
      hue: hue(name),
      lastActiveMs,
      sessions,
      live: i < 2 ? 1 : 0,
      busy: i === 0 ? 1 : 0,
      unsaved: 0,
    });
  }
  const regions: Region[] =
    count >= 7 ? [{ id: "r1", name: "Active dev", tint: 0, cells: sortCells(cells.slice(0, 7)) }] : [];
  return {
    revision: 1,
    tiles,
    regions,
    chat: { folder: CHAT_DEFAULT, folders: [] },
    hidden: [],
    pinned: [],
    groups: [],
    folded: [],
    live: { sessions: count >= 2 ? 2 : 0, busy: count >= 1 ? 1 : 0, unavailable: null },
    layoutNotice: null,
  };
}

function sortCells(cells: Cell[]): Cell[] {
  const unique = new Map(cells.map((c) => [`${c.q},${c.r}`, c]));
  return [...unique.values()].sort((a, b) => a.r - b.r || a.q - b.q);
}

/** The lines of the sample patch every sample edit heads. */
const PATCH: string[] = [
  "@@ -1,4 +1,12 @@",
  " use crate::repo::PyRepo;",
  "+",
  "+#[pyfunction]",
  "+pub fn stash_list(repo: &PyRepo) -> PyResult<Vec<StashEntry>> {",
  "+    let mut out = Vec::new();",
  "+    repo.inner.lock().stash_foreach(|i, msg, oid| {",
  "+        out.push(StashEntry::new(i, msg, *oid));",
  "+        true",
  "+    })?;",
  "+    Ok(out)",
  "+}",
  ...Array.from({ length: 30 }, (_, n) => `+// line ${n + 13}`),
];

type ToolCallBlock = { kind: "tool" } & ToolCall;

/** A one-pixel PNG. */
const PIXEL = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

/** One sample tool call, varied by `i` so the preview shows each kind of row. */
function sampleTool(session: string, i: number, pos: number, time: (s: number) => string): ToolCallBlock {
  const base = {
    kind: "tool" as const,
    id: `t${i}`,
    agent: null,
    background: false,
    job: null,
    jobState: null,
    time: time(0),
    input: { text: '{"command":"ls"}', fullLen: 16, source: { offset: pos, len: 10, block: 1 } },
    reports: [],
  };
  const result = (text: string, detail: ToolDetail | null, seconds = 1) => ({
    text: { text, fullLen: text.length, source: { offset: pos + 500, len: 10, block: 0 } },
    isError: false,
    images: [],
    time: time(seconds),
    detail,
    launched: false,
    task: null,
  });
  switch (i % 10) {
    case 1:
      return {
        ...base,
        name: "Edit",
        subject: `E:\\dev\\${session.split("-s")[0]}\\core\\src\\bindings\\stash.rs`,
        result: result("The file was updated.", {
          kind: "patch",
          added: PATCH.filter((l) => l.startsWith("+")).length,
          removed: 0,
          created: false,
          head: PATCH.slice(0, 10),
          more: PATCH.length - 10,
        }),
      };
    case 3:
      return {
        ...base,
        name: "Read",
        subject: `E:\\dev\\${session.split("-s")[0]}\\core\\src\\bindings\\branch.rs`,
        result: result("1\tuse crate::repo;", { kind: "lines", lines: 186, total: 186 }),
      };
    case 5:
      return {
        ...base,
        name: "Bash",
        subject: "cargo test -p core stash",
        result: result(
          "running 6 tests\ntest stash::list_empty_repo ... ok\ntest stash::list_two_entries ... ok\ntest stash::apply_restores_index ... ok\ntest stash::drop_by_index ... ok\ntest result: ok. 6 passed; 0 failed",
          null,
          4,
        ),
      };
    case 9:
      if (i % 20 !== 9) break;
      return {
        ...base,
        name: "mcp__Claude_Browser__computer",
        subject: null,
        result: {
          ...result("Took a screenshot.", null),
          images: [{ kind: "image", mediaType: "image/png", title: null, source: { offset: pos + 500, len: 10, block: 0, part: 1 } }],
        },
      };
    case 7:
      return {
        ...base,
        name: "Agent",
        subject: "map every caller of layout_lanes",
        agent: "Explore",
        job: "agent",
        jobState: "done",
        ...(i % 20 === 7
          ? {
              result: result("This agent's report was delivered to you as a message.", null, 41),
              reports: [{ time: time(43), text: "Found **23** callers of `layout_lanes` in 6 files.\n\n- `grid.rs`: 9\n- `focus.rs`: 6" }],
            }
          : { result: result("Found 23 callers.", null, 41) }),
      };
  }
  return { ...base, name: "Bash", subject: "ls", result: result("file.txt", null) };
}

function sessionItems(session: string, count: number, now: number): Item[] {
  const items: Item[] = [];
  for (let i = 0; i < count; i++) {
    const pos = i * 1000;
    const at = (seconds: number) => new Date(now - (count - i) * 60_000 + seconds * 1000).toISOString();
    if (i % 2 === 0) {
      items.push({
        id: `line:${session}-p${i}`,
        pos,
        time: at(0),
        abandoned: false,
        body: { kind: "prompt", text: `Prompt ${i} in ${session}`, attachments: [], queued: false, source: `${session}-p${i}` },
      });
    } else {
      const text = i % 10 === 9 ? `Reply ${i}\n\nThe stash commands now go through \`GitError::into_py\`:\n\n\`\`\`rust\nfn stash_drop(repo: &PyRepo, index: usize) -> PyResult<()> {\n    repo.inner.lock().stash_drop(index).map_err(GitError::into_py)\n}\n\`\`\`` : `Reply ${i}`;
      items.push({
        id: `reply:${session}-r${i}`,
        pos,
        time: at(0),
        abandoned: false,
        body: {
          kind: "reply",
          model: "claude-test",
          apiError: null,
          blocks: [{ kind: "text", text }, sampleTool(session, i, pos, at)],
        },
      });
    }
  }
  return items;
}

/**
 * The side jobs a sample session shows, by its place in its project (`-s0` the newest), so the
 * Focus view's preview and tests meet every kind and state: a skill and a shell still running, a
 * subagent done; a subagent running; none; a skill done; and eight, which overflow the ring.
 */
export function sampleJobs(session: string, now: number): SideJob[] | null {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * 60_000).toISOString();
  const job = (id: string, kind: string, name: string, state: string, started: number, ended: number | null, detail: string | null = null): SideJob => ({
    id: `${session}-${id}`,
    kind,
    name,
    detail,
    state,
    started: at(started),
    ended: ended === null ? null : at(ended),
    task: kind === "shell" ? `task-${id}` : null,
  });
  switch (session.slice(session.lastIndexOf("-s"))) {
    case "-s0":
      return [
        job("j1", "skill", "doc-reconcile", "started", 3, null),
        job("j2", "agent", "Explore", "done", 6, 5, "Found 23 #[pyfunction] exports in 6 files"),
        job("j3", "shell", "cargo test --watch", "started", 9, null),
      ];
    case "-s1":
      return [
        job("j1", "agent", "Explore", "started", 1, null, "Mapping every caller of layout_lanes"),
        job("j2", "shell", "cargo bench", "done", 30, 28),
      ];
    case "-s2":
      return [];
    case "-s3":
      return [job("j1", "skill", "code-review", "done", 300, null)];
    case "-s4":
      return [
        job("j1", "skill", "test-prune", "failed", 2880, null),
        ...Array.from({ length: 7 }, (_, i) => job(`k${i}`, "agent", "general-purpose", "done", 2900 + i * 10, 2895 + i * 10, `pass ${i + 1}`)),
      ];
    default:
      return null;
  }
}

/** What core's `facts` would say of the sample rows. */
function sampleFacts(items: Item[]): SessionFacts {
  const files = new Map<string, ChangedFile>();
  const jobs: SideJob[] = [];
  let lastReply: string | null = null;
  // As core reads it, bar a background job's notice (the sample rows have none): once a prompt or a
  // command is passed, earlier skills' turns have ended.
  let turnOver = false;
  for (const item of [...items].reverse()) {
    if ((item.body.kind === "prompt" && !item.body.queued) || item.body.kind === "command") turnOver = true;
    if (item.body.kind !== "reply") continue;
    if (lastReply === null) {
      const text = item.body.blocks.flatMap((b) => (b.kind === "text" && b.text.trim() ? [b.text.trim()] : [])).join("\n\n");
      if (text) lastReply = text.slice(0, 600);
    }
    for (const block of [...item.body.blocks].reverse()) {
      if (block.kind !== "tool") continue;
      const detail = block.result?.detail;
      if (detail?.kind === "patch" && block.subject) {
        const file = files.get(block.subject);
        if (file) {
          file.added += detail.added;
          file.removed += detail.removed;
        } else {
          files.set(block.subject, { path: block.subject, added: detail.added, removed: detail.removed, created: detail.created });
        }
      }
      if (block.job !== null) {
        const agent = block.job === "agent";
        const state = block.jobState ?? "started";
        jobs.push({
          id: block.id,
          kind: block.job,
          name: agent ? (block.agent ?? block.name) : (block.subject ?? ""),
          detail: agent ? block.subject : null,
          state,
          started: block.time,
          ended: state === "started" ? null : (block.result?.time ?? null),
          task: agent ? null : `task-${block.id}`,
        });
      } else if (block.name === "Skill") {
        const state = block.result?.isError ? "failed" : turnOver ? "done" : "started";
        jobs.push({ id: block.id, kind: "skill", name: block.subject ?? "", detail: null, state, started: block.time, ended: null, task: null });
      }
    }
  }
  const calls = callRecords(items).reverse().slice(0, RECENT_CALLS);
  return { model: "claude-opus-5-5", context: 41_000, branch: "main", mode: null, files: [...files.values()], jobs, lastReply, calls, codeMode: false };
}

/** As core lists them: every call of the replies read, slim, in order. */
function callRecords(items: Item[]): CallRecord[] {
  return items.flatMap((item) =>
    item.body.kind === "reply" && !item.abandoned
      ? item.body.blocks.flatMap((b) =>
          b.kind === "tool"
            ? [
                {
                  id: b.id,
                  name: b.name,
                  subject: b.subject,
                  item: item.id,
                  started: b.time,
                  ended: b.result?.time ?? null,
                  failed: b.result?.isError ?? false,
                  error: b.result?.isError ? (b.result.text.text.split("\n").find((l) => l.trim() !== "") ?? "") : null,
                  job: b.job,
                  inputBytes: b.input.fullLen,
                  outputBytes: b.result?.text.fullLen ?? null,
                },
              ]
            : [],
        )
      : [],
  );
}

export function createFake(options: FakeOptions = {}): Fake {
  const now = options.now ?? Date.now();
  const itemCount = options.items ?? 120;
  const pageSize = 50;
  let cli: CliStatus = options.cli ?? {
    version: { kind: "tested", version: "2.1.296" },
    login: { kind: "loggedIn", method: "claude.ai", keySource: null, plan: "max" },
  };
  const overviewHandlers = new Set<(o: Overview) => void>();
  const previewHandlers = new Set<(e: { project: string; tab: number; url: string; asked: string | null }) => void>();
  let nextTab = 0;
  let tabRevision = 0;
  /** A project's tabs, read from the settings the first time (as core gives ids to kept tabs). */
  const tabsOf = (project: string) => {
    let held = fake.tabsState[project];
    if (!held) {
      const kept = fake.settingsState.previewTabs[project];
      const pages = kept ? kept.pages : fake.settingsState.previews[project] ? [fake.settingsState.previews[project]!] : [];
      const tabs = pages.map((url) => ({ id: ++nextTab, url }));
      held = { tabs, shown: tabs[Math.min(kept?.shown ?? 0, tabs.length - 1)]?.id ?? null };
      fake.tabsState = { ...fake.tabsState, [project]: held };
    }
    return held;
  };
  const tabCap = () => fake.settingsState.previewTabCap ?? 8;
  const tabsView = (project: string): TabsView => {
    const held = tabsOf(project);
    return { tabs: held.tabs.map((t) => ({ ...t })), shown: held.shown, cap: tabCap(), revision: tabRevision, unsaved: null };
  };
  /** The tabs after a change, as core answers them. */
  const changedView = (project: string): TabsView => {
    tabRevision += 1;
    return { ...tabsView(project), unsaved: fake.tabsUnsaved };
  };
  const knownProject = (key: string) => {
    if (!fake.state.tiles.some((t) => t.key === key) && !hiddenTiles.has(key)) throw `there is no project ${key}`;
  };
  const checkedUrl = (url: string) => {
    const trimmed = url.trim();
    if (trimmed && !/^https?:\/\/\S+$/i.test(trimmed)) throw `${trimmed} is not an http or https address`;
    return trimmed;
  };
  const shownTabOf = (project: string) => tabsOf(project).shown;
  const drivenHandlers = new Set<(e: { project: string; tab: number; url: string }) => void>();
  const tabsHandlers = new Set<(e: { project: string; tabs: TabsView; reveal?: boolean }) => void>();
  const titleHandlers = new Set<(e: { project: string; tab: number; title: string }) => void>();
  const viewportHandlers = new Set<(e: { project: string; tab: number; size: { width: number; height: number } | null }) => void>();
  const notesHandlers = new Set<(e: NotesChanged) => void>();
  const tasksHandlers = new Set<(e: TasksChanged) => void>();
  const inboxHandlers = new Set<(open: InboxMessage[]) => void>();
  const openInbox = () => structuredClone(fake.inboxState.filter((m) => m.standing === "open").sort((a, b) => b.atMs - a.atMs));
  const linkHandlers = new Set<(e: null) => void>();
  /** A hive:// link read and placed as core does: the project whose tile lists its session. */
  const readLink = (text: string): Followed => {
    const m = /^hive:\/\/session\/([A-Za-z0-9-]+)\/?(?:\?(.*))?$/i.exec(text.trim());
    if (!m) return { kind: "refused", text, why: `${text} names no session Hive can open` };
    const query = new URLSearchParams(m[2] ?? "");
    const session = m[1]!.toLowerCase();
    const tile = fake.state.tiles.find((t) => t.sessions.some((x) => x.id === session));
    return { kind: "link", link: { link: text, session, uuid: query.get("uuid"), machine: query.get("machine"), project: tile?.key ?? null } };
  };
  const claudeMdEditHandlers = new Set<(e: { project: string; file: ClaudeMdKind; text: string }) => void>();
  const skillEditHandlers = new Set<(e: { project: string; file: SkillFile; text: string }) => void>();
  const agentEditHandlers = new Set<(e: { project: string; file: AgentFile; text: string }) => void>();
  const savedHandlers = new Set<(e: { project: string; saved: SavedFile }) => void>();
  const skillKey = (file: SkillFile) => `${file.scope}/${file.skill}/${file.path}`;

  /** Keeps a project's notes as core does, none kept when nothing is in them; what was kept. */
  function keepNotes(key: string, kept: ProjectNotes): ProjectNotes {
    if (!kept.text && !kept.link && kept.commands.length === 0 && kept.pressEnter) delete fake.notesState[key];
    else fake.notesState[key] = kept;
    return structuredClone(kept);
  }
  const cliHandlers = new Set<(s: CliStatus) => void>();
  const historyHandlers = new Set<(e: HistoryEvent) => void>();
  const open = new Map<string, Item[]>();
  /** Each project's session cells, as layout v3 keeps them. */
  const focusCells = new Map<string, Record<string, Cell>>();

  /** A sample session's facts, with its sample side jobs when it has some. */
  function factsOf(session: string, items: Item[]): SessionFacts {
    const facts = sampleFacts(items);
    return { ...facts, jobs: sampleJobs(session, now) ?? facts.jobs };
  }

  /** Core's rules: the newest twelve and every live session show, placed and stored. */
  function focusPlacement(project: string) {
    const tile = served().tiles.find((t) => t.key === project);
    if (!tile) throw `there is no project ${project} in the hive`;
    const shown = shownIds(tile.sessions);
    const placement = place(shown, focusCells.get(project) ?? {});
    focusCells.set(project, { ...focusCells.get(project), ...Object.fromEntries(placement.cells.map((c) => [c.session, c.cell])) });
    return { tile, placement };
  }
  /** A set's shown sessions, each project's in turn, on one field kept under the set's key (item 207). */
  function setPlacement(projects: string[], key: string) {
    const sessions: FocusSession[] = [];
    for (const project of projects) {
      const tile = served().tiles.find((t) => t.key === project);
      if (!tile) throw `there is no project ${project} in the hive`;
      const shown = new Set(shownIds(tile.sessions));
      for (const summary of tile.sessions.filter((s) => shown.has(s.id))) {
        const items = open.get(summary.id) ?? sessionItems(summary.id, itemCount, now);
        open.set(summary.id, items);
        const facts = factsOf(summary.id, items);
        sessions.push({ project, summary, facts: { model: facts.model, context: facts.context, jobs: facts.jobs, lastReply: facts.lastReply }, problem: null });
      }
    }
    const placement = place(sessions.map((s) => s.summary.id), focusCells.get(key) ?? {});
    focusCells.set(key, { ...focusCells.get(key), ...Object.fromEntries(placement.cells.map((c) => [c.session, c.cell])) });
    return { placement, sessions };
  }
  const pending = new Set<string>();
  let revision = 1;
  const calls: string[] = [];
  const live = createFakeLive({
    now,
    calls,
    open,
    listed: (session) =>
      fake.state.tiles.some((t) => t.sessions.some((s) => s.id === session && s.live !== "notLive")),
    autoReply: options.autoReply,
    listenGate: options.listenGate,
  });
  const terminal = createFakeTerminals({ calls, listenGate: options.listenGate });

  /** The overview as the shell would answer: stamped with the next revision. */
  function served(): Overview {
    fake.state.revision = ++revision;
    // As core lists them: the shown ones only, in the order pinned or moved, and the groups.
    const isGroup = (id: string) => fake.state.groups.some((g) => g.id === id) || fake.state.regions.some((r) => r.id === id);
    fake.state.pinned = pins.filter((key) => fake.state.tiles.some((t) => t.key === key) || isGroup(key));
    return structuredClone(fake.state);
  }
  /** Pinned projects, hidden ones too, in the order pinned or moved. */
  const pins: string[] = [];

  /** Registers a listener once the gate (if any) opens, as Tauri's take a round trip. */
  async function listener<T>(handlers: Set<(value: T) => void>, handler: (value: T) => void) {
    await options.listenGate;
    // One entry per subscription, as Tauri's `listen` registers each call apart: the same
    // function subscribed twice (React's strict mode starts the store twice) stays subscribed
    // once the first subscription ends.
    const entry = (value: T) => handler(value);
    handlers.add(entry);
    return () => {
      handlers.delete(entry);
    };
  }

  const inTree = (worktree?: string | null) => (worktree ? ` in ${worktree}` : "");
  /** The repository's own state, or that of one of its other worktrees (7b.50). */
  const treeOf = (worktree?: string | null): { status: GitStatus | null; log: GitCommit[] } => {
    if (!worktree) return fake.git;
    const tree = fake.git.trees[worktree];
    if (!tree) throw `${worktree} is not a worktree of this repository`;
    return tree;
  };
  const fake: Fake = {
    spends: {},
    periodSpend: { points: [], lastTotals: {} },
    programs: ["cargo", "git", "npm", "python"],
    git: fakeGit(now),
    skills: [
      { scope: "project", name: "local", description: "A project's own", folder: "E:\\p\\.claude\\skills\\local", files: ["SKILL.md"], more: false },
      { scope: "global", name: "style", description: "How to write", folder: "C:\\u\\.claude\\skills\\style", files: ["SKILL.md", "references/a.md", "run.sh"], more: false },
      { scope: "plugin", name: "kit:tool", description: null, folder: "C:\\u\\.claude\\plugins\\kit\\skills\\tool", files: ["SKILL.md"], more: false },
    ],
    agents: [
      { scope: "global", name: "reviewer", description: "Reviews a diff", path: "C:\\u\\.claude\\agents\\reviewer.md" },
      { scope: "plugin", name: "kit:helper", description: "A plugin's helper", path: "C:\\kit\\agents\\helper.md" },
    ],
    agentFiles: {
      "global/reviewer": { text: "---\nname: reviewer\ndescription: Reviews a diff\n---\n\nReview the diff closely.\n", path: "C:\\u\\.claude\\agents\\reviewer.md", version: "1" },
      "plugin/kit:helper": { text: "Help.\n", path: "C:\\kit\\agents\\helper.md", version: "1" },
    },
    skillFiles: {
      "project/local/SKILL.md": { text: "# Local", path: "E:\\p\\.claude\\skills\\local\\SKILL.md", version: "1" },
      "global/style/SKILL.md": { text: "# Style", path: "C:\\u\\.claude\\skills\\style\\SKILL.md", version: "1" },
      "global/style/references/a.md": { text: "a reference", path: "C:\\u\\.claude\\skills\\style\\references\\a.md", version: "1" },
      "global/style/run.sh": { text: "echo hi", path: "C:\\u\\.claude\\skills\\style\\run.sh", version: "1" },
      "plugin/kit:tool/SKILL.md": { text: "# Tool", path: "C:\\u\\.claude\\plugins\\kit\\skills\\tool\\SKILL.md", version: "1" },
    },
    claudeMd: {
      project: { text: "# The project\n", path: "E:\\p\\CLAUDE.md", version: "1" },
      global: { text: "", path: "C:\\home\\CLAUDE.md", version: null },
    },
    projectFiles: {},
    calls,
    elicitReplies: [],
    live,
    state: sampleOverview(now, options.projects ?? 20),
    settingsState: {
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
      usageGoal: null,
      usageLimits: NO_LIMITS,
      optimizePrompt: null,
      defaultModel: null,
      defaultEffort: null,
      subTabs: [],
      chatWidth: null,
      compactAt: null,
      agentsRecent: null,
      defaultShell: null,
      hiveLinks: false,
      defaultMode: null,
      spendLimits: { day: null, week: null, month: null },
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
      taskLists: false,
      hiddenSubprojects: [],
      tasksFinishedShown: false,
      chatFolder: null,
      chatFoldersBefore: [],
    },
    fonts: ["Arial", "Cascadia Code", "Segoe UI"],
    preview: { shown: false, project: null, url: null, at: null },
    pages: {},
    tabsState: {},
    tabsUnsaved: null,
    shownPage(project) {
      const tab = fake.tabsState[project]?.shown;
      return tab == null ? undefined : fake.pages[pageOf(project, tab)];
    },
    keptUrl(project) {
      const held = fake.tabsState[project];
      return held?.tabs.find((t) => t.id === held.shown)?.url;
    },
    redirects: {},
    notesState: {},
    tasksState: fakeTasks(),
    inboxState: [],
    timePlace: null,
    leaveMessage(message) {
      fake.inboxState = [...fake.inboxState.filter((m) => m.id !== message.id), message];
      inboxHandlers.forEach((h) => h(openInbox()));
    },
    emitTasks(project, list) {
      tasksHandlers.forEach((h) => h({ project, list: structuredClone(list) }));
    },
    origins: {},
    pageMarkdown: null,
    liveStates: live.liveStates,
    warm: live.warm,
    codex: SAMPLE_CODEX,
    claudeCatalog: { failed: "Claude Code has not written its model catalog on this machine yet." },
    codexOnMachine: true,
    async codexInstalled() {
      fake.calls.push("codexInstalled");
      return fake.codexOnMachine;
    },
    agyOnMachine: true,
    agyLists: { models: [], thought: [], modes: [] },
    async agyInstalled() {
      fake.calls.push("agyInstalled");
      return fake.agyOnMachine;
    },
    async agyChoices() {
      fake.calls.push("agyChoices");
      return structuredClone(fake.agyLists);
    },
    agyImages: {},
    sent: {},
    agyKeptUsage: null,
    async agyUsage() {
      fake.calls.push("agyUsage");
      return structuredClone(fake.agyKeptUsage);
    },
    async agyLoadAgain(session) {
      fake.calls.push(`agyLoadAgain ${session}`);
    },
    async agyRemove(session) {
      fake.calls.push(`agyRemove ${session}`);
      const now = await fake.overview();
      return { overview: { ...now, tiles: now.tiles.map((t) => ({ ...t, sessions: t.sessions.filter((s) => s.id !== session) })) }, problem: null };
    },
    async agyImage(session, name) {
      fake.calls.push(`agyImage ${session} ${name}`);
      const image = fake.agyImages[`${session}/${name}`];
      if (image === undefined) throw `${name} is not an image Antigravity made for this session`;
      return image;
    },
    async claudeModels() {
      fake.calls.push("claudeModels");
      const answer = fake.claudeCatalog;
      if ("failed" in answer) throw answer.failed;
      return structuredClone(answer);
    },
    async codexModels() {
      fake.calls.push("codexModels");
      const answer = fake.codex;
      if ("failed" in answer) throw answer.failed;
      return structuredClone(answer);
    },
    send: live.send,
    pastLimit: live.pastLimit,
    answer: live.answer,
    interrupt: live.interrupt,
    cancelQueued: live.cancelQueued,
    async windowsBuild() {
      return 26200;
    },
    sendNow: live.sendNow,
    setModel: live.setModel,
    setEffort: live.setEffort,
    setMode: live.setMode,
    stopSession: live.stopSession,
    restartSession: live.restartSession,
    whereabouts: live.whereabouts,
    followSession: live.followSession,
    pickFolder: live.pickFolder,
    closeShown: live.closeShown,
    quit: live.quit,
    home: { kind: "appData", data: "C:/Users/you/AppData/Roaming/Hive", portable: "D:/Tools/Hive/HiveData" },
    portableRefused: null,
    async homeInfo() {
      fake.calls.push("homeInfo");
      return fake.home;
    },
    async makePortable() {
      fake.calls.push("makePortable");
      if (fake.portableRefused !== null) throw fake.portableRefused;
    },
    onLive: live.onLive,
    onRenamed: live.onRenamed,
    onText: live.onText,
    onGrew: live.onGrew,
    onCloseAsked: live.onCloseAsked,
    onPlanUsage: live.onPlanUsage,
    onCodexUsage: live.onCodexUsage,
    onCodexModels: live.onCodexModels,
    onAgyChoices: live.onAgyChoices,
    onAgyUsage: live.onAgyUsage,
    onContext: live.onContext,
    readContext: live.readContext,
    setRemoteControl: live.setRemoteControl,
    terminal,
    terminalStart: terminal.terminalStart,
    terminalAttach: terminal.terminalAttach,
    terminalWrite: terminal.terminalWrite,
    terminalRun: terminal.terminalRun,
    terminalResize: terminal.terminalResize,
    terminalEnd: terminal.terminalEnd,
    terminalClose: terminal.terminalClose,
    terminalBusy: terminal.terminalBusy,
    terminals: terminal.terminals,
    onTerminalState: terminal.onTerminalState,
    terminalShells: terminal.terminalShells,

    async overview() {
      fake.calls.push("overview");
      return served();
    },
    async cliStatus() {
      fake.calls.push("cliStatus");
      return cli;
    },
    async counters() {
      fake.calls.push("counters");
      return { opened: open.size, started: 0 };
    },
    async place(key, cell) {
      fake.calls.push(`place ${key} ${cell.q},${cell.r}`);
      const tile = fake.state.tiles.find((t) => t.key === key);
      if (tile) {
        const other = fake.state.tiles.find((t) => t.key !== key && t.cell.q === cell.q && t.cell.r === cell.r);
        if (other) other.cell = tile.cell;
        tile.cell = cell;
      }
      return served();
    },
    async setAlias(key, alias) {
      fake.calls.push(`setAlias ${key} ${alias}`);
      const tile = fake.state.tiles.find((t) => t.key === key);
      if (!tile) throw `there is no project ${key}`;
      const name = alias?.trim() || null;
      tile.alias = name;
      tile.name = name ?? key.split("\\").pop()!;
      return served();
    },
    async setParent(key, parent) {
      fake.calls.push(`setParent ${key} ${parent}`);
      const tile = fake.state.tiles.find((t) => t.key === key);
      if (!tile) throw `there is no project ${key}`;
      if (parent !== null && fake.state.tiles.some((t) => t.parent === key)) throw "this project has sub-projects, so it cannot go inside another";
      tile.parent = parent;
      if (parent !== null) tile.cell = fake.state.tiles.find((t) => t.key === parent)!.cell;
      return served();
    },
    async setPinned(key, pinned) {
      fake.calls.push(`setPinned ${key} ${pinned}`);
      const at = pins.indexOf(key);
      const group = fake.state.groups.some((g) => g.id === key) || fake.state.regions.some((r) => r.id === key);
      if (pinned && at < 0 && (fake.state.tiles.some((t) => t.key === key) || hiddenTiles.has(key) || group)) pins.push(key);
      if (!pinned && at >= 0) pins.splice(at, 1);
      return served();
    },
    async createGroup(name) {
      fake.calls.push(`createGroup ${JSON.stringify(name)}`);
      const trimmed = name.trim();
      if (trimmed === "") throw "a group needs a name";
      if (trimmed.length > 40) throw "a group's name is at most 40 characters";
      const n = Math.max(0, ...fake.state.groups.map((g) => Number(g.id.slice(1)) || 0)) + 1;
      fake.state.groups = [...fake.state.groups, { id: `g${n}`, name: trimmed, members: [] }];
      return served();
    },
    async renameGroup(id, name) {
      fake.calls.push(`renameGroup ${id} ${JSON.stringify(name)}`);
      if (name.trim() === "") throw "a group needs a name";
      fake.state.groups = fake.state.groups.map((g) => (g.id === id ? { ...g, name: name.trim() } : g));
      return served();
    },
    async deleteGroup(id) {
      fake.calls.push(`deleteGroup ${id}`);
      fake.state.groups = fake.state.groups.filter((g) => g.id !== id);
      fake.state.folded = fake.state.folded.filter((f) => f !== id);
      const at = pins.indexOf(id);
      if (at >= 0) pins.splice(at, 1);
      return served();
    },
    async setGroup(key, group) {
      fake.calls.push(`setGroup ${key} ${group}`);
      const tile = fake.state.tiles.find((t) => t.key === key);
      if (!tile) throw `there is no project ${key}`;
      const region = fake.state.regions.find((r) => r.id === group);
      if (group !== null && !region && !fake.state.groups.some((g) => g.id === group)) throw `there is no group ${group}`;
      fake.state.groups = fake.state.groups.map((g) => ({ ...g, members: g.members.filter((m) => m !== key) }));
      if (region) {
        // As core: onto a free cell of the region, none of the other tiles' cells.
        const taken = new Set(fake.state.tiles.filter((t) => t.key !== key && !t.parent).map((t) => `${t.cell.q},${t.cell.r}`));
        const inside = region.cells.some((c) => c.q === tile.cell.q && c.r === tile.cell.r);
        const free = region.cells.find((c) => !taken.has(`${c.q},${c.r}`));
        if (!inside && !free) throw `the region ${region.name} has no free cell`;
        if (!inside && free) tile.cell = { ...free };
      } else if (group !== null) {
        fake.state.groups = fake.state.groups.map((g) => (g.id === group ? { ...g, members: [...g.members, key] } : g));
      }
      return served();
    },
    async foldGroup(id, folded) {
      fake.calls.push(`foldGroup ${id} ${folded}`);
      const others = fake.state.folded.filter((f) => f !== id);
      fake.state.folded = folded ? [...others, id] : others;
      return served();
    },
    async movePin(key, before) {
      fake.calls.push(`movePin ${key} ${before}`);
      // As core does: named by project, before another pin or to the end; anything else is no move.
      const from = pins.indexOf(key);
      if (from < 0 || before === key) return served();
      const next = pins.filter((p) => p !== key);
      const to = before === null ? next.length : next.indexOf(before);
      if (to < 0) return served();
      next.splice(to, 0, key);
      pins.splice(0, pins.length, ...next);
      return served();
    },
    async setHidden(key, hidden) {
      fake.calls.push(`setHidden ${key} ${hidden}`);
      if (hidden) {
        const at = fake.state.tiles.findIndex((t) => t.key === key);
        if (at >= 0) {
          const [tile] = fake.state.tiles.splice(at, 1);
          fake.state.hidden.push({ key: tile!.key, name: tile!.name, path: tile!.path });
          hiddenTiles.set(key, tile!);
        }
      } else {
        const tile = hiddenTiles.get(key);
        fake.state.hidden = fake.state.hidden.filter((h) => h.key !== key);
        if (tile) {
          hiddenTiles.delete(key);
          fake.state.tiles.push(tile);
          fake.state.tiles.sort((a, b) => b.lastActiveMs - a.lastActiveMs);
        }
      }
      return served();
    },
    async createRegion(name, cells) {
      fake.calls.push(`createRegion ${name}`);
      if (!name.trim()) throw "a region needs a name";
      if (cells.length === 0) throw "a region needs at least one cell";
      claim("", cells);
      const next = Math.max(0, ...fake.state.regions.map((r) => Number(r.id.slice(1)) || 0)) + 1;
      const tint = Math.max(-1, ...fake.state.regions.map((r) => r.tint)) + 1;
      fake.state.regions.push({ id: `r${next}`, name: name.trim(), tint, cells: sortCells(cells) });
      return served();
    },
    async updateRegion(id, name, cells) {
      fake.calls.push(`updateRegion ${id}`);
      const region = fake.state.regions.find((r) => r.id === id);
      if (!region) throw `there is no region ${id}`;
      if (name !== null) {
        if (!name.trim()) throw "a region needs a name";
        region.name = name.trim();
      }
      if (cells !== null) {
        if (cells.length === 0) throw "a region needs at least one cell";
        claim(id, cells);
        region.cells = sortCells(cells);
      }
      return served();
    },
    async moveRegion(id, offset) {
      fake.calls.push(`moveRegion ${id} ${offset.q},${offset.r}`);
      const region = fake.state.regions.find((r) => r.id === id);
      if (!region) throw `there is no region ${id}`;
      const key = (c: Cell) => `${c.q},${c.r}`;
      const own = new Set(region.cells.map(key));
      const by = (c: Cell) => ({ q: c.q + offset.q, r: c.r + offset.r });
      const landing = new Set(region.cells.map((c) => key(by(c))));
      const other = fake.state.regions.find((r) => r.id !== id && r.cells.some((c) => landing.has(key(c))));
      if (other) throw `the region would land on the region ${other.name}`;
      if (fake.state.tiles.some((t) => !own.has(key(t.cell)) && landing.has(key(t.cell)))) {
        throw "the region would land on a project outside it";
      }
      for (const tile of fake.state.tiles) if (own.has(key(tile.cell))) tile.cell = by(tile.cell);
      region.cells = sortCells(region.cells.map(by));
      return served();
    },
    async deleteRegion(id) {
      fake.calls.push(`deleteRegion ${id}`);
      if (!fake.state.regions.some((r) => r.id === id)) throw `there is no region ${id}`;
      fake.state.regions = fake.state.regions.filter((r) => r.id !== id);
      return served();
    },
    async tidy() {
      fake.calls.push("tidy");
      for (const region of fake.state.regions) {
        const inside = new Set(region.cells.map((c) => `${c.q},${c.r}`));
        const tiles = fake.state.tiles
          .filter((t) => inside.has(`${t.cell.q},${t.cell.r}`))
          .sort((a, b) => b.lastActiveMs - a.lastActiveMs);
        tiles.forEach((t, i) => {
          t.cell = region.cells[i]!;
        });
      }
      return served();
    },
    async openSession(session) {
      fake.calls.push(`openSession ${session}`);
      const listed = [...fake.state.tiles, ...fake.state.chat.folders].some((t) => t.sessions.some((s) => s.id === session));
      if (!listed) {
        throw `there is no session ${session}`;
      }
      const items = open.get(session) ?? sessionItems(session, itemCount, now);
      if (!open.has(session) && options.pendingHistory) pending.add(session);
      open.set(session, items);
      return page(session, items, items.length);
    },
    async earlier(session, before) {
      fake.calls.push(`earlier ${session} ${before}`);
      const items = open.get(session);
      if (!items) throw `session ${session} is not open`;
      if (pending.has(session)) return { session, items: [], more: true, complete: false };
      const end = items.findIndex((i) => i.pos >= before);
      return page(session, items, end < 0 ? items.length : end);
    },
    async payload(session, source): Promise<Payload> {
      fake.calls.push(`payload ${session} ${source.offset}`);
      // An image in a tool result: a pixel, so the preview's thumbnail decodes.
      if (source.part !== undefined) return { kind: "data", mediaType: "image/png", base64: PIXEL };
      return { kind: "text", text: `payload at ${source.offset}` };
    },
    async patch(session, source) {
      fake.calls.push(`patch ${session} ${source.offset}`);
      return PATCH;
    },
    async facts(session) {
      fake.calls.push(`facts ${session}`);
      const items = open.get(session);
      if (!items) throw `session ${session} is not open`;
      return factsOf(session, items);
    },
    async openAgent(session, job) {
      fake.calls.push(`openAgent ${session} ${job}`);
      if (!open.has(session)) throw `session ${session} is not open`;
      const id = `agent:${job}`;
      const at = new Date(now).toISOString();
      const items: Item[] = [
        { id: `${id}:p`, pos: 0, time: at, abandoned: false, body: { kind: "prompt", text: `The task given to ${job}`, attachments: [], queued: false, source: null } },
        { id: `${id}:r`, pos: 1000, time: at, abandoned: false, body: { kind: "reply", model: "claude-haiku-5-5", apiError: null, blocks: [{ kind: "text", text: "Working on it." }] } },
      ];
      open.set(id, items);
      return { session: id, items: structuredClone(items), more: false, complete: true };
    },
    async skillFindings(session, job) {
      fake.calls.push(`skillFindings ${session} ${job}`);
      return null;
    },
    async openSkill(session, job, from) {
      fake.calls.push(`openSkill ${session} ${job} ${from ?? "all"}`);
      const items = open.get(session);
      if (!items) throw `session ${session} is not open`;
      // As core reads it: from the reply that made the call to the next prompt typed or command.
      // A sample job not in the rows takes the session's last few rows as its turn.
      const made = items.findIndex((i) => i.body.kind === "reply" && i.body.blocks.some((b) => b.kind === "tool" && b.id === job && b.name === "Skill"));
      const start = made >= 0 ? made : Math.max(0, items.length - 3);
      const end = items.findIndex((i, n) => n > start && ((i.body.kind === "prompt" && !i.body.queued) || i.body.kind === "command"));
      const turn = items.slice(start, end >= 0 ? end : items.length).filter((i) => from === null || i.pos >= from);
      const text = "Base directory for this skill: /skills/sample\n\nFollow these steps.";
      return {
        kind: "turn",
        instructions: { text, fullLen: text.length, source: { offset: items[start]!.pos + 1, len: 64, block: 0 } },
        items: structuredClone(turn),
        ended: end >= 0,
      };
    },
    async gitStatus(root, worktree) {
      fake.calls.push(`gitStatus ${root}${inTree(worktree)}`);
      const status = treeOf(worktree).status;
      return status ? structuredClone(status) : null;
    },
    async gitDiff(_root, path, staged, untracked, oldPath, worktree) {
      fake.calls.push(`gitDiff ${path} ${staged} ${untracked}${oldPath ? ` from ${oldPath}` : ""}${inTree(worktree)}`);
      return {
        lines: [
          { kind: "hunk", old: null, new: null, text: "@@ -1,2 +1,3 @@" },
          { kind: "ctx", old: 1, new: 1, text: "keep" },
          { kind: "del", old: 2, new: null, text: `old ${path}` },
          { kind: "add", old: null, new: 2, text: `new ${path}` },
        ],
        binary: false,
        cut: false,
      };
    },
    async gitLog(root, worktree) {
      fake.calls.push(`gitLog ${root}${inTree(worktree)}`);
      return structuredClone(treeOf(worktree).log);
    },
    async gitCommitDetail(_root, sha, worktree) {
      fake.calls.push(`gitCommitDetail ${sha}${inTree(worktree)}`);
      const detail = fake.git.details[sha];
      if (!detail) throw `${sha} is not a commit id`;
      return structuredClone(detail);
    },
    async gitCommitDiff(_root, sha, path, worktree) {
      fake.calls.push(`gitCommitDiff ${sha} ${path}${inTree(worktree)}`);
      return { lines: [{ kind: "add", old: null, new: 1, text: `in ${sha}` }], binary: false, cut: false };
    },
    async gitTags() {
      fake.calls.push("gitTags");
      return structuredClone(fake.git.tags);
    },
    async gitBranches(root) {
      fake.calls.push(`gitBranches ${root}`);
      return fake.git.branches.map((name) => ({ name, worktree: fake.git.worktrees.find((t) => !t.here && t.branch === name)?.path ?? null }));
    },
    async gitWorktrees(root) {
      fake.calls.push(`gitWorktrees ${root}`);
      return structuredClone(fake.git.worktrees);
    },
    async gitRemoval(_root, path) {
      fake.calls.push(`gitRemoval ${path}`);
      const tree = fake.git.worktrees.find((t) => t.path === path);
      if (tree?.changes) throw `The worktree has ${tree.changes} uncommitted changes. Commit or discard first.`;
      return structuredClone(fake.git.removals[path] ?? { ignored: [], running: 0 });
    },
    async gitAct(_root, act, worktree) {
      fake.calls.push(`gitAct ${act.kind}${"paths" in act ? " " + act.paths.join(",") : ""}${"message" in act ? " " + act.message : ""}${"branch" in act ? " " + act.branch : ""}${"name" in act ? " " + act.name : ""}${"path" in act ? " " + act.path : ""}${"ignored" in act ? " " + act.ignored.join(",") : ""}${inTree(worktree)}`);
      if (fake.git.fail) throw fake.git.fail;
      const { status: st, log } = treeOf(worktree);
      if (!st) throw "The project's folder is not in a git repository.";
      const move = (from: GitFile[], to: GitFile[], paths: string[] | null) => {
        for (const f of from.filter((f) => paths === null || paths.includes(f.path))) {
          to.push({ ...f, kind: f.kind === "?" ? "A" : f.kind });
        }
        return from.filter((f) => paths !== null && !paths.includes(f.path));
      };
      switch (act.kind) {
        case "stage":
          st.changed = move(st.changed, st.staged, act.paths);
          return "";
        case "stageAll":
          st.changed = move(st.changed, st.staged, null);
          return "";
        case "unstage":
          st.staged = move(st.staged, st.changed, act.paths);
          return "";
        case "unstageAll":
          st.staged = move(st.staged, st.changed, null);
          return "";
        case "commit": {
          if (st.staged.length === 0) throw "nothing added to commit";
          const sha = `c${log.length.toString().padStart(6, "0")}`;
          const commit: GitCommit = { sha, short: sha.slice(0, 7), author: "Fake", timeMs: now, subject: act.message.split("\n")[0]!, refs: "" };
          log.unshift(commit);
          fake.git.details[sha] = { commit, message: act.message, files: st.staged };
          st.staged = [];
          st.ahead += 1;
          return `[${st.branch} ${sha}] ${commit.subject}`;
        }
        case "switch":
        case "createBranch": {
          const name = act.kind === "switch" ? act.branch : act.name;
          if (act.kind === "createBranch") fake.git.branches.push(name);
          st.branch = name;
          return `Switched to branch '${name}'`;
        }
        case "removeWorktree":
          fake.git.worktrees = fake.git.worktrees.filter((t) => t.path !== act.path);
          return `Removed the worktree at ${act.path}.`;
        case "pruneWorktrees":
          fake.git.worktrees = fake.git.worktrees.filter((t) => !t.missing);
          return "";
        case "fetch":
          st.fetchedMs = now;
          return "";
        case "pull":
          st.behind = 0;
          st.fetchedMs = now;
          return "Fast-forward";
        case "push":
          if (!st.upstream) st.upstream = `origin/${st.branch}`;
          st.ahead = 0;
          return "To origin";
        case "tag": {
          if (fake.git.tags.some((t) => t.name === act.name)) throw `fatal: tag '${act.name}' already exists`;
          const subject = act.message === null ? (fake.git.log[0]?.subject ?? "") : act.message.split("\n")[0]!;
          fake.git.tags.unshift({ name: act.name, commit: st.head ?? "", annotated: act.message !== null, subject, timeMs: now });
          return "";
        }
        case "pushTag":
          return ` * [new tag]         ${act.name} -> ${act.name}`;
      }
    },
    async pathPrograms(missed) {
      fake.calls.push(`pathPrograms ${missed}`);
      return [...fake.programs];
    },
    async taskOutput(session, task, from) {
      fake.calls.push(`taskOutput ${session} ${task} ${from ?? "end"}`);
      // The output grows a line each time it is read again.
      const text = from === null ? "build started\ncompiling\n" : `step ${from}\n`;
      const start = from ?? 0;
      return { text, from: start, to: start + text.length, cut: false };
    },
    async settings() {
      fake.calls.push("settings");
      return structuredClone(fake.settingsState);
    },
    async setTimelineZoom(px) {
      fake.calls.push(`setTimelineZoom ${px}`);
      fake.settingsState = { ...fake.settingsState, version: 2, timelineZoom: px };
      return structuredClone(fake.settingsState);
    },
    async notes() {
      fake.calls.push("notes");
      return structuredClone(fake.notesState);
    },
    async tasks(key) {
      fake.calls.push(`tasks ${key}`);
      return structuredClone(fake.tasksState.lists[key] ?? { phases: [], sessionsActivate: false });
    },
    async inbox() {
      return openInbox();
    },
    async readInbox() {
      fake.calls.push("readInbox");
      fake.inboxState = fake.inboxState.map((m) => ({ ...m, read: true }));
      return openInbox();
    },
    async closeInbox(id, answered) {
      fake.calls.push(`closeInbox ${id} ${answered}`);
      fake.inboxState = fake.inboxState.map((m) => (m.id === id ? { ...m, standing: answered ? ("answered" as const) : ("dismissed" as const) } : m));
      return openInbox();
    },
    async locateTime(session, atMs) {
      fake.calls.push(`locateTime ${session} ${atMs}`);
      return fake.timePlace;
    },
    async taskCounts() {
      fake.calls.push("taskCounts");
      const counts: Record<string, OpenCount> = {};
      for (const [key, list] of Object.entries(fake.tasksState.lists)) if (openCount(list).tasks > 0) counts[key] = openCount(list);
      return counts;
    },
    async changeTasks(key, change) {
      fake.calls.push(`changeTasks ${key} ${change.kind}`);
      if (!fake.state.tiles.some((t) => t.key === key) && !hiddenTiles.has(key)) throw `there is no project ${key}`;
      return applyChange(fake.tasksState, key, change, { kind: "user" }, Date.now());
    },
    async setNotes(key, text, link) {
      fake.calls.push(`setNotes ${key} ${JSON.stringify(text)} ${JSON.stringify(link)}`);
      // As core refuses them.
      if (!fake.state.tiles.some((t) => t.key === key) && !hiddenTiles.has(key)) throw `there is no project ${key}`;
      const trimmed = link.trim();
      if (trimmed && !/^https?:\/\/\S+$/i.test(trimmed)) throw `${trimmed} is not an http or https address`;
      return keepNotes(key, { ...(fake.notesState[key] ?? projectNotes("")), text, link: trimmed || null });
    },
    async setRepo(key, repo) {
      fake.calls.push(`setRepo ${key} ${JSON.stringify(repo)}`);
      if (!fake.state.tiles.some((t) => t.key === key) && !hiddenTiles.has(key)) throw `there is no project ${key}`;
      const trimmed = repo.trim();
      if (trimmed && !/^https?:\/\/\S+$/i.test(trimmed)) throw `${trimmed} is not an http or https address`;
      return keepNotes(key, { ...(fake.notesState[key] ?? projectNotes("")), repo: trimmed || null });
    },
    async setRepoGitlab(key, on) {
      fake.calls.push(`setRepoGitlab ${key} ${on}`);
      if (!fake.state.tiles.some((t) => t.key === key) && !hiddenTiles.has(key)) throw `there is no project ${key}`;
      // As core writes it: off is no field at all.
      const rest = { ...(fake.notesState[key] ?? projectNotes("")) };
      delete rest.repoGitlab;
      return keepNotes(key, on ? { ...rest, repoGitlab: true } : rest);
    },
    async repoSuggestion(key) {
      fake.calls.push(`repoSuggestion ${key}`);
      if (!fake.state.tiles.some((t) => t.key === key) && !hiddenTiles.has(key)) throw `there is no project ${key}`;
      return fake.origins[key] ?? null;
    },
    async setCommands(key, commands, pressEnter) {
      fake.calls.push(`setCommands ${key} ${JSON.stringify(commands)} ${pressEnter}`);
      if (!fake.state.tiles.some((t) => t.key === key) && !hiddenTiles.has(key)) throw `there is no project ${key}`;
      // As core checks them: a name and one command line each, each name once.
      const kept = commands.map((c) => ({
        name: c.name.trim(),
        command: c.command.trim(),
        description: c.description.trim(),
        ...(c.section?.trim() ? { section: c.section.trim() } : {}),
        ...(c.shell?.trim() ? { shell: c.shell.trim() } : {}),
      }));
      for (const c of kept) {
        if (!c.name) throw "a command needs a name";
        if (!c.command) throw `the command ${c.name} needs a command line`;
        if (/[\r\n]/.test(c.command)) throw `the command ${c.name} must be one line`;
      }
      const twice = kept.find((c, i) => kept.findIndex((o) => o.name === c.name) !== i);
      if (twice) throw `there are two commands named ${twice.name}`;
      return keepNotes(key, { ...(fake.notesState[key] ?? projectNotes("")), commands: kept, pressEnter });
    },
    async search(session, query) {
      fake.calls.push(`search ${session} ${query}`);
      const items = open.get(session);
      if (!items) throw `session ${session} is not open`;
      return searchItems(items, query, !pending.has(session));
    },
    async backTo(session, from, before) {
      fake.calls.push(`backTo ${session} ${from} ${before}`);
      const items = open.get(session);
      if (!items) throw `session ${session} is not open`;
      // As core: from the match up to the first shown, with five above.
      const start = items.findIndex((i) => i.pos >= from);
      const end = items.findIndex((i) => i.pos >= before);
      const top = Math.max(0, (start < 0 ? items.length : start) - 5);
      const complete = !pending.has(session);
      return { session, items: structuredClone(items.slice(top, end < 0 ? items.length : end)), more: top > 0 || !complete, complete, sentBefore: sentBefore(items, top) };
    },
    async setFeatures(features) {
      fake.calls.push(`setFeatures ${JSON.stringify(features)}`);
      fake.settingsState = { ...fake.settingsState, features };
      return structuredClone(fake.settingsState);
    },
    async setCompactBanner(on) {
      fake.calls.push(`setCompactBanner ${on}`);
      fake.settingsState = { ...fake.settingsState, compactBanner: on };
      return structuredClone(fake.settingsState);
    },
    async setPromptSuggestions(on) {
      fake.calls.push(`setPromptSuggestions ${on}`);
      fake.settingsState = { ...fake.settingsState, promptSuggestions: on };
      return structuredClone(fake.settingsState);
    },
    async setAutoCompact(auto) {
      fake.calls.push(`setAutoCompact ${JSON.stringify(auto)}`);
      fake.settingsState = { ...fake.settingsState, autoCompact: auto };
      return structuredClone(fake.settingsState);
    },
    async setToolFolds(project, session, fold) {
      fake.calls.push(`setToolFolds ${project} ${session} ${fold}`);
      const { projects, sessions } = fake.settingsState.toolFolds;
      fake.settingsState = { ...fake.settingsState, toolFolds: { projects: { ...projects, [project]: fold }, sessions: { ...sessions, [session]: fold } } };
      return structuredClone(fake.settingsState);
    },
    async setShowHiveMessages(show) {
      fake.calls.push(`setShowHiveMessages ${show}`);
      fake.settingsState = { ...fake.settingsState, showHiveMessages: show };
      return structuredClone(fake.settingsState);
    },
    async setShowThinking(show) {
      fake.calls.push(`setShowThinking ${show}`);
      fake.settingsState = { ...fake.settingsState, showThinking: show };
      return structuredClone(fake.settingsState);
    },
    async setSubprojectsHidden(key, hidden) {
      fake.calls.push(`setSubprojectsHidden ${key} ${hidden}`);
      const others = fake.settingsState.hiddenSubprojects.filter((k) => k !== key);
      fake.settingsState = { ...fake.settingsState, hiddenSubprojects: hidden ? [...others, key].sort() : others };
      return structuredClone(fake.settingsState);
    },
    async setTasksFinishedShown(shown) {
      fake.calls.push(`setTasksFinishedShown ${shown}`);
      fake.settingsState = { ...fake.settingsState, tasksFinishedShown: shown };
      return structuredClone(fake.settingsState);
    },
    async setRailRecent(recent) {
      fake.calls.push(`setRailRecent ${JSON.stringify(recent)}`);
      if (![1, 3, 7, 14, 30].includes(recent.days)) throw new Error("The rail shows projects active within [1, 3, 7, 14, 30] days.");
      fake.settingsState = { ...fake.settingsState, railRecent: recent };
      return structuredClone(fake.settingsState);
    },
    async setAgentsUnasked(project, unasked) {
      fake.calls.push(`setAgentsUnasked ${project} ${unasked}`);
      const projects = { ...fake.settingsState.agentsUnasked };
      if (unasked === null) delete projects[project];
      else projects[project] = unasked;
      fake.settingsState = { ...fake.settingsState, agentsUnasked: projects };
      return structuredClone(fake.settingsState);
    },
    async setRailOpen(open) {
      fake.calls.push(`setRailOpen ${open}`);
      fake.settingsState = { ...fake.settingsState, version: 2, railOpen: open };
      return structuredClone(fake.settingsState);
    },
    // The settings page (Phase 7b.5), refused as core refuses.
    async setChatFont(family, size) {
      fake.calls.push(`setChatFont ${family} ${size}`);
      if (family !== null && (family.trim() === "" || /["\\\p{Cc}]/u.test(family) || [...family].length > 200)) throw "a font name cannot be kept";
      if (size !== null && (size < 11 || size > 24)) throw `${size} pixels is not a size the conversation offers`;
      fake.settingsState = { ...fake.settingsState, version: 3, chatFont: family?.trim() ?? null, chatFontSize: size };
      return structuredClone(fake.settingsState);
    },
    async setChatGround(colour) {
      fake.calls.push(`setChatGround ${colour}`);
      if (colour !== null && !/^#[0-9a-f]{6}$/i.test(colour)) throw `${colour} is not a colour written as #rrggbb`;
      fake.settingsState = { ...fake.settingsState, version: 3, chatGround: colour?.toLowerCase() ?? null };
      return structuredClone(fake.settingsState);
    },
    async setProjectFolder(folder) {
      fake.calls.push(`setProjectFolder ${folder}`);
      if (folder !== null && folder.trim() === "") throw "a folder needs a path";
      fake.settingsState = { ...fake.settingsState, version: 3, projectFolder: folder?.trim() ?? null };
      return structuredClone(fake.settingsState);
    },
    // 7b.40: as core, the folder chats left joins the earlier ones; the fake cannot tell whether a
    // folder exists, so it refuses only a blank one and one a tile's project holds.
    async setChatFolder(folder) {
      fake.calls.push(`setChatFolder ${folder}`);
      if (folder !== null && folder.trim() === "") throw "a folder needs a path";
      if (folder !== null && fake.state.tiles.some((t) => t.path === folder)) throw `${folder} is a project's folder; chats need a folder of their own`;
      const old = fake.state.chat.folder;
      const next = folder?.trim() ?? CHAT_DEFAULT;
      const before = [old, ...fake.settingsState.chatFoldersBefore.filter((f) => f !== old)].filter((f) => f !== next);
      fake.state.chat = { ...fake.state.chat, folder: next };
      fake.settingsState = { ...fake.settingsState, chatFolder: folder?.trim() ?? null, chatFoldersBefore: before };
      return served();
    },
    // Phase 7b.6's settings. The terminal's key is refused for a few of core's reasons only
    // (`settings::key_problem` holds them all), with core's words.
    async setTerminalKey(combo) {
      fake.calls.push(`setTerminalKey ${combo}`);
      if (combo !== null && /^(Ctrl\+(Shift\+|Alt\+)?)KeyK$/.test(combo)) throw "Ctrl+K opens Hive's search";
      if (combo !== null && /^Ctrl\+Key[A-Z]$/.test(combo)) throw "Ctrl with a letter alone is a control character the terminal's shell reads";
      if (combo !== null && /^(Shift\+)?Key[A-Z]$/.test(combo)) throw "a key that types text needs Ctrl or Alt";
      fake.settingsState = { ...fake.settingsState, version: 4, terminalKey: combo === "Ctrl+Backquote" ? null : combo };
      return structuredClone(fake.settingsState);
    },
    async setComposerHeight(px) {
      fake.calls.push(`setComposerHeight ${px}`);
      if (px !== null && (px < 52 || px > 2000)) throw `${px} pixels is not a height the composer keeps (52 to 2000)`;
      fake.settingsState = { ...fake.settingsState, version: 4, composerHeight: px };
      return structuredClone(fake.settingsState);
    },
    async setRightPanelWidth(px) {
      fake.calls.push(`setRightPanelWidth ${px}`);
      if (px !== null && (px < RIGHT_PANEL_WIDTH_MIN || px > RIGHT_PANEL_WIDTH_MAX)) throw `${px} pixels is not a width the right panel keeps`;
      fake.settingsState = { ...fake.settingsState, rightPanelWidth: px };
      return structuredClone(fake.settingsState);
    },
    async setPreviewWidth(share) {
      fake.calls.push(`setPreviewWidth ${share}`);
      if (share !== null && (share < 100 || share > 900)) throw `${share} is not a width the preview pane keeps (100 to 900 thousandths)`;
      fake.settingsState = { ...fake.settingsState, version: 7, previewWidth: share };
      return structuredClone(fake.settingsState);
    },
    async setUsageLimits(limits) {
      fake.calls.push(`setUsageLimits ${JSON.stringify(limits)}`);
      fake.settingsState = { ...fake.settingsState, usageLimits: limits };
      return structuredClone(fake.settingsState);
    },
    async setUsageGoal(goal) {
      fake.calls.push(`setUsageGoal ${JSON.stringify(goal)}`);
      fake.settingsState = { ...fake.settingsState, version: 9, usageGoal: goal };
      return structuredClone(fake.settingsState);
    },
    async flashWindow() {
      fake.calls.push("flashWindow");
    },
    async setDefaultShell(shell) {
      fake.calls.push(`setDefaultShell ${shell}`);
      fake.settingsState = { ...fake.settingsState, version: 19, defaultShell: shell };
      return fake.settingsState;
    },
    async setAgentsRecent(minutes) {
      fake.calls.push(`setAgentsRecent ${minutes}`);
      fake.settingsState = { ...fake.settingsState, version: 18, agentsRecent: minutes };
      return fake.settingsState;
    },
    async setCompactAt(tokens) {
      fake.calls.push(`setCompactAt ${tokens}`);
      fake.settingsState = { ...fake.settingsState, version: 15, compactAt: tokens };
      return fake.settingsState;
    },
    async setChatWidth(share) {
      fake.calls.push(`setChatWidth ${share}`);
      fake.settingsState = { ...fake.settingsState, version: 14, chatWidth: share };
      return fake.settingsState;
    },
    async setFilePaneHeight(px) {
      fake.calls.push(`setFilePaneHeight ${px}`);
      fake.settingsState = { ...fake.settingsState, version: 9, filePaneHeight: px };
      return structuredClone(fake.settingsState);
    },
    async projectSpend(project) {
      fake.calls.push(`projectSpend ${project}`);
      return fake.spends[project] ?? { spend: { micros: 0, models: [], counted: 0, leftOut: 0 }, sessions: [] };
    },
    async claudeMdEditor(project, editor) {
      fake.calls.push(`claudeMdEditor ${project} ${JSON.stringify(editor)}`);
    },
    async skillsEditor(project, held) {
      fake.calls.push(`skillsEditor ${project} ${JSON.stringify(held)}`);
    },
    async agentsEditor(project, held) {
      fake.calls.push(`agentsEditor ${project} ${JSON.stringify(held)}`);
    },
    async agentsList(root) {
      fake.calls.push(`agentsList ${root}`);
      return fake.agents;
    },
    async agentRead(file, root) {
      fake.calls.push(`agentRead ${file.scope}/${file.name} ${root}`);
      const read = fake.agentFiles[`${file.scope}/${file.name}`];
      if (!read) throw `there is no agent ${file.name}`;
      return { ...read };
    },
    async agentSave(file, root, text, version) {
      fake.calls.push(`agentSave ${file.scope}/${file.name} ${root} ${JSON.stringify(text)} ${version}`);
      const key = `${file.scope}/${file.name}`;
      if (file.scope === "plugin") throw "a plugin's agent is read-only, since an update would overwrite it";
      const read = fake.agentFiles[key];
      if (version === null) {
        // As core: a new agent, a name of lowercase letters, digits and hyphens, not taken.
        if (!/^[a-z0-9][a-z0-9-]{0,63}$/.test(file.name)) throw `"${file.name}" cannot name a new agent`;
        if (read) throw `there is already an agent ${file.name}`;
        const made = { text, path: `E:\\p\\.claude\\agents\\${file.name}.md`, version: "1" };
        fake.agentFiles[key] = made;
        fake.agents = [...fake.agents, { scope: file.scope, name: file.name, description: null, path: made.path }];
        return { ...made };
      }
      if (!read || read.version !== version) throw "this file changed on disk since Hive read it, so nothing was saved";
      const next = { ...read, text, version: `${Number(version) + 1}` };
      fake.agentFiles[key] = next;
      return { ...next };
    },
    async skillsList(root) {
      fake.calls.push(`skillsList ${root}`);
      return fake.skills;
    },
    async skillRead(file, root) {
      fake.calls.push(`skillRead ${skillKey(file)} ${root}`);
      const read = fake.skillFiles[skillKey(file)];
      if (!read) throw "there is no such file";
      return { ...read };
    },
    async skillSave(file, root, text, version) {
      fake.calls.push(`skillSave ${skillKey(file)} ${root} ${JSON.stringify(text)} ${version}`);
      const read = fake.skillFiles[skillKey(file)];
      if (!read || read.version !== version) throw "this file changed on disk since Hive read it, so nothing was saved";
      const next = { ...read, text, version: `${Number(version) + 1}` };
      fake.skillFiles[skillKey(file)] = next;
      return { ...next };
    },
    async claudeMdRead(kind, root) {
      fake.calls.push(`claudeMdRead ${kind} ${root}`);
      return { ...fake.claudeMd[kind] };
    },
    async claudeMdSave(kind, root, text, version) {
      fake.calls.push(`claudeMdSave ${kind} ${root} ${JSON.stringify(text)} ${version}`);
      if (fake.claudeMd[kind].version !== version) throw "this file changed on disk since Hive read it, so nothing was saved";
      fake.claudeMd[kind] = { ...fake.claudeMd[kind], text, version: `${Number(version ?? 0) + 1}` };
      return { ...fake.claudeMd[kind] };
    },
    async listFolder(root, relative) {
      fake.calls.push(`listFolder ${root} ${relative}`);
      return { entries: fake.projectFiles[relative] ?? [], cut: false };
    },
    async makeFolder(root, parent, name) {
      fake.calls.push(`makeFolder ${root} ${parent} ${name}`);
      return parent ? `${parent}/${name}` : name;
    },
    async renameEntry(root, relative, name) {
      fake.calls.push(`renameEntry ${root} ${relative} ${name}`);
      const at = relative.lastIndexOf("/");
      return at < 0 ? name : `${relative.slice(0, at)}/${name}`;
    },
    async moveEntry(root, relative, into) {
      fake.calls.push(`moveEntry ${root} ${relative} ${into}`);
      const name = relative.slice(relative.lastIndexOf("/") + 1);
      return into ? `${into}/${name}` : name;
    },
    async deleteEntries(root, relatives) {
      fake.calls.push(`deleteEntries ${root} ${relatives.join(",")}`);
    },
    async saveFile(root, relative, text, version) {
      fake.calls.push(`saveFile ${root} ${relative} ${version}`);
      if (version !== `v-${relative}`) throw "this file changed on disk since Hive read it, so nothing was saved";
      return { text, fullLen: text.length, binary: false, version: `v2-${relative}` };
    },
    async spendSince(sinceMs) {
      fake.calls.push(`spendSince ${sinceMs}`);
      return structuredClone(fake.periodSpend);
    },
    async setSpendLimits(limits) {
      fake.calls.push(`setSpendLimits ${JSON.stringify(limits)}`);
      fake.settingsState = { ...fake.settingsState, spendLimits: limits };
      return structuredClone(fake.settingsState);
    },
    async readFile(root, relative) {
      fake.calls.push(`readFile ${root} ${relative}`);
      return { text: `the text of ${relative}`, fullLen: 12 + relative.length, binary: false, version: `v-${relative}` };
    },
    async thirdPartyNotices() {
      return "# Third-party notices\n\n- a 1.0.0 (MIT)\n";
    },
    async toolCatalog() {
      fake.calls.push("toolCatalog");
      const sessions: Holder[] = ["claude", "codex", "antigravity"];
      const all: Holder[] = [...sessions, "chat"];
      return [
        {
          name: "Preview pane",
          holders: all,
          switch: "preview",
          onlyWhile: null,
          note: null,
          tools: [
            { name: "navigate", plain: "Opens a web address in the preview pane.", model: "Open an http or https address in the preview page.", server: "hive-preview", holders: all, asks: "sometimes", asksWhen: "Only for a site off this machine, on a card." },
            { name: "click", plain: "Clicks something on the preview page.", model: "Click an element.", server: "hive-preview", holders: all, asks: "never", asksWhen: "Never, on a page the session may open." },
          ],
        },
        {
          name: "Notes and links",
          holders: sessions,
          switch: "notes",
          onlyWhile: null,
          note: null,
          tools: [
            { name: "read_notes", plain: "Reads the project's notes.", model: "The user's notes on this project.", server: "hive-project", holders: sessions, asks: "never", asksWhen: "Never." },
            { name: "propose_notes", plain: "Proposes new text for the project's notes.", model: "Propose the whole new text.", server: "hive-project", holders: sessions, asks: "always", asksWhen: "Always, on a card." },
          ],
        },
        {
          name: "CLAUDE.md, skills and agent files",
          holders: all,
          switch: null,
          onlyWhile: null,
          note: "A chat is served these on the global files only.",
          tools: [
            { name: "list_skills", plain: "Lists your skills.", model: "The user's skills.", server: "hive-project", holders: all, asks: "never", asksWhen: "Never." },
            { name: "read_highlighted", plain: "Reads the text you highlighted.", model: "The highlighted text.", server: "hive-project", holders: sessions, asks: "never", asksWhen: "Never." },
          ],
        },
        {
          name: "Agents on other models",
          holders: sessions,
          switch: null,
          onlyWhile: "a model server is set up",
          note: null,
          tools: [
            { name: "start_agent", plain: "Starts an agent on another model.", model: "Start an agent on one of list_agent_models' models.", server: "hive-project", holders: sessions, asks: "sometimes", asksWhen: "The first start in a session, on a card." },
          ],
        },
      ];
    },
    async setSubTabs(key, shown) {
      fake.calls.push(`setSubTabs ${key} ${shown}`);
      const others = fake.settingsState.subTabs.filter((k) => k !== key);
      fake.settingsState = { ...fake.settingsState, version: 13, subTabs: shown ? [...others, key].sort() : others };
      return fake.settingsState;
    },
    async setSessionDefaults(model, effort) {
      fake.calls.push(`setSessionDefaults ${model} ${effort}`);
      fake.settingsState = { ...fake.settingsState, version: 12, defaultModel: model, defaultEffort: effort };
      return fake.settingsState;
    },
    async setDefaultMode(mode) {
      fake.calls.push(`setDefaultMode ${mode}`);
      if (mode !== null && !MODES.some((m) => m.value === mode)) throw `"${mode}" is not a mode a new session may start in`;
      fake.settingsState = { ...fake.settingsState, version: 16, defaultMode: mode };
      return fake.settingsState;
    },
    async setOptimizePrompt(prompt) {
      fake.calls.push(`setOptimizePrompt ${JSON.stringify(prompt)}`);
      fake.settingsState = { ...fake.settingsState, version: 10, optimizePrompt: prompt };
      return fake.settingsState;
    },
    async setHandoffPrompt(prompt) {
      fake.calls.push(`setHandoffPrompt ${JSON.stringify(prompt)}`);
      fake.settingsState = { ...fake.settingsState, version: 22, handoffPrompt: prompt };
      return fake.settingsState;
    },
    async setTaskLists(on) {
      fake.calls.push(`setTaskLists ${on}`);
      fake.settingsState = { ...fake.settingsState, taskLists: on };
      return structuredClone(fake.settingsState);
    },
    async setArtifacts(on) {
      fake.calls.push(`setArtifacts ${on}`);
      fake.settingsState = { ...fake.settingsState, version: 8, artifacts: on };
      return structuredClone(fake.settingsState);
    },
    async dismissNotice(notice) {
      fake.calls.push(`dismissNotice ${notice}`);
      if (fake.state.layoutNotice === notice) fake.state = { ...fake.state, layoutNotice: null };
      return served();
    },
    async answerElicitation(session, requestId, reply) {
      fake.calls.push(`answerElicitation ${session} ${requestId} ${reply.kind}`);
      fake.elicitReplies.push(reply);
      // As core: a required field left empty is refused, and the card stays.
      if (reply.kind === "accept") {
        const card = fake.live.elicitation(session, requestId);
        const missing = card?.fields.find((f) => f.required && !reply.values.some((v) => v.name === f.name && !(v.value.kind === "text" && v.value.value.trim() === "")));
        if (missing) throw `${missing.title} must be filled in.`;
      }
      fake.live.takeElicitation(session, requestId);
    },
    async answerProposal(session, requestId, accept, save = false) {
      fake.calls.push(`answerProposal ${session} ${requestId} ${accept}${save ? " save" : ""}`);
      const card = fake.live.takeProposal(session, requestId);
      if (!accept) return;
      // As core: nothing is written when what the change replaces changed since.
      const now = fake.notesState[card.project] ?? projectNotes("");
      const change = card.change;
      if (change.kind === "phase") {
        // As core: the user's own act on the task list, and the list goes out (7b.35).
        const list = applyChange(fake.tasksState, card.project, { kind: "updatePhase", phase: change.phase, status: "active" }, { kind: "user" }, Date.now());
        fake.emitTasks(card.project, list);
        return;
      }
      // As core: Accept & Save writes the file; Accept puts the change in its editor (7b.36).
      if (change.kind === "skill" || change.kind === "claudeMd" || change.kind === "agent") {
        if (save) {
          const saved: SavedFile = change.kind === "claudeMd" ? { kind: "claudeMd", file: change.file } : change.kind === "skill" ? { kind: "skill", file: change.file } : { kind: "agent", file: change.file };
          fake.emitInstructionsSaved({ project: card.project, saved });
        } else if (change.kind === "skill") fake.emitSkillEdit({ project: card.project, file: change.file, text: change.after });
        else if (change.kind === "claudeMd") fake.emitClaudeMdEdit({ project: card.project, file: change.file, text: change.after });
        else fake.emitAgentEdit({ project: card.project, file: change.file, text: change.after });
        return;
      }
      let kept: ProjectNotes;
      if (change.kind === "command") {
        const at = now.commands.findIndex((c) => c.name === change.name);
        const was = at >= 0 ? now.commands[at] : null;
        if (JSON.stringify(was) !== JSON.stringify(change.before)) throw STALE;
        const commands = now.commands.filter((c) => c.name !== change.name);
        if (change.after) commands.splice(at >= 0 ? at : commands.length, 0, change.after);
        kept = { ...now, commands };
      } else if (change.kind === "notes") {
        if (now.text !== change.before) throw STALE;
        kept = { ...now, text: change.after };
      } else {
        if (now.link !== change.before) throw STALE;
        kept = { ...now, link: change.after };
      }
      notesHandlers.forEach((h) => h({ project: card.project, notes: keepNotes(card.project, kept) }));
    },
    onNotes: (handler) => listener(notesHandlers, handler),
    onTasks: (handler) => listener(tasksHandlers, handler),
    onInbox: (handler) => listener(inboxHandlers, handler),
    onLink: (handler) => listener(linkHandlers, () => handler()),
    links: [],
    follow(text) {
      fake.links.push(readLink(text));
      for (const h of linkHandlers) h(null);
    },
    async takeLinks() {
      fake.calls.push("takeLinks");
      return fake.links.splice(0);
    },
    async readLink(text) {
      fake.calls.push(`readLink ${text}`);
      return readLink(text);
    },
    linePlaces: {},
    async locateLine(session, uuid) {
      fake.calls.push(`locateLine ${session} ${uuid}`);
      return fake.linePlaces[`${session}/${uuid}`] ?? null;
    },
    schemeProgram: null,
    async setHiveLinks(on) {
      fake.calls.push(`setHiveLinks ${on}`);
      fake.schemeProgram = on ? "C:\\Hive\\hive-app.exe" : null;
      fake.settingsState = { ...fake.settingsState, version: 19, hiveLinks: on };
      return fake.settingsState;
    },
    localKeys: {},
    localTests: {},
    async saveLocalServer(server, key) {
      fake.calls.push(`saveLocalServer ${server.id} ${key.kind}`);
      const kept = { ...server, url: server.url.trim().replace(/\/+$/, "") };
      const servers = fake.settingsState.localServers.filter((s) => s.id !== server.id);
      fake.settingsState = { ...fake.settingsState, localServers: [...servers, kept] };
      if (key.kind === "set" && key.key.trim() !== "") fake.localKeys[server.id] = key.key.trim();
      if (key.kind === "remove" || (key.kind === "set" && key.key.trim() === "")) delete fake.localKeys[server.id];
      return fake.settingsState;
    },
    async removeLocalServer(id) {
      fake.calls.push(`removeLocalServer ${id}`);
      delete fake.localKeys[id];
      fake.settingsState = { ...fake.settingsState, localServers: fake.settingsState.localServers.filter((s) => s.id !== id), explainServer: fake.settingsState.explainServer === id ? null : fake.settingsState.explainServer };
      return fake.settingsState;
    },
    async localKeySaved(id) {
      return id in fake.localKeys;
    },
    async testLocalServer(id) {
      fake.calls.push(`testLocalServer ${id}`);
      const answer = fake.localTests[id] ?? "ok";
      if (answer instanceof Error) throw answer.message;
      return answer;
    },
    explanations: {},
    async setExplainServer(id) {
      fake.calls.push(`setExplainServer ${id}`);
      fake.settingsState = { ...fake.settingsState, explainServer: id };
      return fake.settingsState;
    },
    async explainCommand(ask, shell, command) {
      fake.calls.push(`explainCommand ${ask} ${shell} ${command}`);
      const answer = await (fake.explanations[command] ?? "Lists the files here.\n- Reads the folder.\nChanges: nothing, it only reads.");
      if (answer instanceof Error) throw answer.message;
      return answer;
    },
    async cancelExplain(ask) {
      fake.calls.push(`cancelExplain ${ask}`);
    },
    async hiveVersion() {
      return "0.9.0";
    },
    async hiveLinksProgram() {
      return fake.schemeProgram;
    },
    onClaudeMdEdit: (handler) => listener(claudeMdEditHandlers, handler),
    onSkillEdit: (handler) => listener(skillEditHandlers, handler),
    onAgentEdit: (handler) => listener(agentEditHandlers, handler),
    onInstructionsSaved: (handler) => listener(savedHandlers, handler),
    emitInstructionsSaved(saved) {
      savedHandlers.forEach((h) => h(saved));
    },
    emitAgentEdit(edit) {
      agentEditHandlers.forEach((h) => h(edit));
    },
    emitSkillEdit(edit) {
      skillEditHandlers.forEach((h) => h(edit));
    },
    emitClaudeMdEdit(edit) {
      claudeMdEditHandlers.forEach((h) => h(edit));
    },
    async answerSite(session, requestId, answer) {
      fake.calls.push(`answerSite ${session} ${requestId} ${answer}`);
      fake.live.answerSite(session, requestId, answer);
    },
    async answerAgent(session, requestId, answer) {
      fake.calls.push(`answerAgent ${session} ${requestId} ${answer}`);
      fake.live.answerAgent(session, requestId, answer);
    },
    async setAgentSession(session, on) {
      fake.calls.push(`setAgentSession ${session} ${on}`);
      const others = fake.settingsState.agentSessions.filter((s) => s !== session);
      fake.settingsState = { ...fake.settingsState, agentSessions: on ? [...others, session].sort() : others };
      return structuredClone(fake.settingsState);
    },
    async setOpenSite(session, open) {
      fake.calls.push(`setOpenSite ${session} ${open}`);
      const others = fake.settingsState.openSites.filter((s) => s !== session);
      fake.settingsState = { ...fake.settingsState, version: 4, openSites: open ? [...others, session].sort() : others };
      return structuredClone(fake.settingsState);
    },
    async setFolded(key, part, folded) {
      fake.calls.push(`setFolded ${key} ${part} ${folded}`);
      // As core refuses them.
      if (!fake.state.tiles.some((t) => t.key === key) && !hiddenTiles.has(key)) throw `there is no project ${key}`;
      const section = part.startsWith(COMMANDS_FOLD) ? part.slice(COMMANDS_FOLD.length) : null;
      const isSection = section !== null && section !== "" && section.length <= 500;
      if (!isSection && !(PANEL_PARTS as readonly string[]).includes(part)) throw `the right panel has no part ${part}`;
      const { [key]: was = [], ...others } = fake.settingsState.folded;
      const parts = was.filter((p) => p !== part);
      if (folded) parts.push(part);
      const kept = parts.length > 0 ? { ...others, [key]: parts.sort() } : others;
      fake.settingsState = { ...fake.settingsState, version: 5, folded: kept };
      return structuredClone(fake.settingsState);
    },
    async setSessionPins(key, sessions) {
      fake.calls.push(`setSessionPins ${key} ${sessions.join(",")}`);
      // As core refuses them, and as it shows a session pinned.
      if (!fake.state.tiles.some((t) => t.key === key) && !hiddenTiles.has(key)) throw `there is no project ${key}`;
      if (sessions.some((id) => id === "")) throw "a pinned session needs an id";
      if (new Set(sessions).size !== sessions.length) throw "a session is pinned twice";
      const pins = Object.fromEntries(Object.entries(fake.settingsState.pinnedSessions).filter(([k]) => k !== key));
      const { [key]: hid = [], ...hidden } = fake.settingsState.hiddenSessions;
      const still = hid.filter((id) => !sessions.includes(id));
      fake.settingsState = {
        ...fake.settingsState,
        version: 6,
        pinnedSessions: sessions.length > 0 ? { ...pins, [key]: [...sessions] } : pins,
        hiddenSessions: still.length > 0 ? { ...hidden, [key]: still } : hidden,
      };
      return structuredClone(fake.settingsState);
    },
    async sentFiles(paths) {
      fake.calls.push(`sentFiles ${paths.join(" ")}`);
      return paths.map((p) => fake.sent[p]?.now ?? { kind: "other", size: null, modified: null, problem: "This file is gone." });
    },
    async sentPicture(path) {
      fake.calls.push(`sentPicture ${path}`);
      const holds = fake.sent[path]?.holds;
      if (holds === undefined) throw "This file is gone.";
      return holds;
    },
    async sentText(path) {
      fake.calls.push(`sentText ${path}`);
      const text = fake.sent[path]?.holds;
      if (text === undefined) throw "This file is gone.";
      return { text, fullLen: new TextEncoder().encode(text).length, binary: false, version: null };
    },
    async revealSent(path) {
      fake.calls.push(`revealSent ${path}`);
    },
    async revealInExplorer(root, relative) {
      fake.calls.push(`revealInExplorer ${root} ${relative}`);
    },
    async deleteSessions(key, sessions) {
      fake.calls.push(`deleteSessions ${key} ${sessions.join(" ")}`);
      const now = await fake.overview();
      return { overview: { ...now, tiles: now.tiles.map((t) => (t.key === key ? { ...t, sessions: t.sessions.filter((s) => !sessions.includes(s.id)) } : t)) }, problem: null };
    },
    async setSessionHidden(key, session, hide) {
      fake.calls.push(`setSessionHidden ${key} ${session} ${hide}`);
      if (!fake.state.tiles.some((t) => t.key === key) && !hiddenTiles.has(key)) throw `there is no project ${key}`;
      if (session === "") throw "a hidden session needs an id";
      const { [key]: hid = [], ...hidden } = fake.settingsState.hiddenSessions;
      const ids = hid.filter((id) => id !== session);
      if (hide) ids.push(session);
      const { [key]: was = [], ...pins } = fake.settingsState.pinnedSessions;
      const left = hide ? was.filter((id) => id !== session) : was;
      fake.settingsState = {
        ...fake.settingsState,
        version: 6,
        hiddenSessions: ids.length > 0 ? { ...hidden, [key]: ids.sort() } : hidden,
        pinnedSessions: left.length > 0 ? { ...pins, [key]: left } : pins,
      };
      return structuredClone(fake.settingsState);
    },
    async setLinkClick(click) {
      fake.calls.push(`setLinkClick ${click}`);
      fake.settingsState = { ...fake.settingsState, version: 4, linkClick: click };
      return structuredClone(fake.settingsState);
    },
    async installedFonts() {
      fake.calls.push("installedFonts");
      return [...fake.fonts];
    },
    // The preview pane (Phase 7b.5), as the shell keeps it, with its tabs as core does (7b.8).
    async previewTabs(project) {
      fake.calls.push(`previewTabs ${project}`);
      return tabsView(project);
    },
    async previewOpenTab(project, url, show) {
      fake.calls.push(`previewOpenTab ${project} ${url} ${show}`);
      knownProject(project);
      const kept = checkedUrl(url);
      const held = tabsOf(project);
      if (held.tabs.length >= tabCap()) throw `this project's preview holds ${tabCap()} tabs, its most: close one first`;
      const tab = ++nextTab;
      const tabs = [...held.tabs, { id: tab, url: kept }];
      fake.tabsState = { ...fake.tabsState, [project]: { tabs, shown: show || held.shown === null ? tab : held.shown } };
      return { tab, tabs: changedView(project) };
    },
    async previewCloseTab(project, tab) {
      fake.calls.push(`previewCloseTab ${project} ${tab}`);
      knownProject(project);
      const held = tabsOf(project);
      const at = held.tabs.findIndex((t) => t.id === tab);
      if (at < 0) throw `this project's preview has no tab ${tab}`;
      const tabs = held.tabs.filter((t) => t.id !== tab);
      const shown = held.shown !== tab ? held.shown : (tabs[at] ?? tabs[at - 1])?.id ?? null;
      fake.tabsState = { ...fake.tabsState, [project]: { tabs, shown } };
      const pages = { ...fake.pages };
      delete pages[pageOf(project, tab)];
      fake.pages = pages;
      if (fake.preview.project === project && fake.preview.tab === tab) fake.preview = { shown: false, project: null, url: null, at: null };
      return changedView(project);
    },
    async previewSwitchTab(project, tab) {
      fake.calls.push(`previewSwitchTab ${project} ${tab}`);
      knownProject(project);
      const held = tabsOf(project);
      if (!held.tabs.some((t) => t.id === tab)) throw `this project's preview has no tab ${tab}`;
      fake.tabsState = { ...fake.tabsState, [project]: { ...held, shown: tab } };
      return changedView(project);
    },
    async previewTabUrl(project, tab, url) {
      fake.calls.push(`previewTabUrl ${project} ${tab} ${url}`);
      knownProject(project);
      const kept = checkedUrl(url);
      const held = tabsOf(project);
      if (!held.tabs.some((t) => t.id === tab)) throw `this project's preview has no tab ${tab}`;
      fake.tabsState = { ...fake.tabsState, [project]: { ...held, tabs: held.tabs.map((t) => (t.id === tab ? { ...t, url: kept } : t)) } };
      return changedView(project);
    },
    async setPreviewTabCap(cap) {
      fake.calls.push(`setPreviewTabCap ${cap}`);
      if (cap < 1 || cap > 20) throw "a project's preview holds 1 to 20 tabs";
      fake.settingsState = { ...fake.settingsState, version: 6, previewTabCap: cap };
      return structuredClone(fake.settingsState);
    },
    async previewShow(project, tab, url, at, go) {
      fake.calls.push(`previewShow ${url}`);
      if (!/^https?:\/\/\S+$/i.test(url.trim())) throw `${url} is not an http or https address`;
      const key = pageOf(project, tab);
      const before = fake.pages[key];
      // As the shell: a page is made at the address; one there goes to it only when asked to go.
      const navigated = before === undefined || (go !== false && before.url !== url);
      // As the shell: one page shows at a time.
      const pages: Fake["pages"] = {};
      for (const [p, page] of Object.entries(fake.pages)) pages[p] = { ...page, shown: false };
      // As WebView2: a redirect's start says only where the load went.
      const went = navigated ? (fake.redirects[url] ?? url) : (before?.url ?? url);
      pages[key] = { url: went, shown: true, asked: navigated ? url : (before?.asked ?? null) };
      fake.pages = pages;
      fake.preview = { shown: true, project, tab, url: went, at };
      // As the shell: a new address starts loading, and says so with the address asked.
      if (navigated) queueMicrotask(() => previewHandlers.forEach((h) => h({ project, tab, url: went, asked: url })));
      return navigated;
    },
    async previewPlace(project, tab, at) {
      fake.calls.push(`previewPlace ${at.x},${at.y},${at.width},${at.height}`);
      if (fake.pages[pageOf(project, tab)] && fake.preview.project === project && fake.preview.tab === tab) fake.preview = { ...fake.preview, at };
    },
    async previewHide(project) {
      fake.calls.push("previewHide");
      const pages = { ...fake.pages };
      for (const [key, page] of Object.entries(pages)) if (key.startsWith(`${project}#`)) pages[key] = { ...page, shown: false };
      fake.pages = pages;
      if (fake.preview.project === project) fake.preview = { ...fake.preview, shown: false };
    },
    async previewClose(project) {
      fake.calls.push(`previewClose ${project}`);
      const pages = { ...fake.pages };
      for (const key of Object.keys(pages)) if (key.startsWith(`${project}#`)) delete pages[key];
      fake.pages = pages;
      if (fake.preview.project === project) fake.preview = { shown: false, project: null, url: null, at: null };
    },
    async previewGo(_project, _tab, to) {
      fake.calls.push(`previewGo ${to}`);
    },
    async previewMarkdown(project, tab) {
      fake.calls.push(`previewMarkdown ${project} ${tab}`);
      if (fake.pageMarkdown === null) throw "This tab has no page yet.";
      return structuredClone(fake.pageMarkdown);
    },
    onPreviewUrl: (handler) => listener(previewHandlers, (e) => handler(e.project, e.tab, e.url, e.asked)),
    onPreviewDriven: (handler) => listener(drivenHandlers, (e) => handler(e.project, e.tab, e.url)),
    onPreviewTabs: (handler) => listener(tabsHandlers, (e) => handler(e.project, e.tabs, e.reveal ?? false)),
    onPreviewTitle: (handler) => listener(titleHandlers, (e) => handler(e.project, e.tab, e.title)),
    onPreviewViewport: (handler) => listener(viewportHandlers, (e) => handler(e.project, e.tab, e.size)),
    emitPreviewViewport(project, tab, size) {
      viewportHandlers.forEach((h) => h({ project, tab, size }));
    },
    async previewViewportReset(project, tab) {
      fake.calls.push(`previewViewportReset ${tab}`);
      viewportHandlers.forEach((h) => h({ project, tab, size: null }));
    },
    emitSwitchTab(project, tab) {
      fake.tabsState = { ...fake.tabsState, [project]: { ...tabsOf(project), shown: tab } };
      const view = changedView(project);
      tabsHandlers.forEach((h) => h({ project, tabs: view, reveal: true }));
    },
    emitCloseTab(project, tab) {
      const held = tabsOf(project);
      const at = held.tabs.findIndex((t) => t.id === tab);
      const tabs = held.tabs.filter((t) => t.id !== tab);
      const shown = held.shown !== tab ? held.shown : ((tabs[at] ?? tabs[at - 1])?.id ?? null);
      fake.tabsState = { ...fake.tabsState, [project]: { tabs, shown } };
      const view = changedView(project);
      tabsHandlers.forEach((h) => h({ project, tabs: view, reveal: false }));
    },
    emitPreviewTitle(project, tab, title) {
      titleHandlers.forEach((h) => h({ project, tab, title }));
    },
    emitNewWindow(project, from, url) {
      const held = tabsOf(project);
      if (held.tabs.length >= tabCap()) {
        // As the shell: at the cap the page it came from loads it.
        const key = pageOf(project, from);
        const page = fake.pages[key];
        fake.pages = { ...fake.pages, [key]: { url, shown: page?.shown ?? false, asked: page?.asked ?? null } };
        previewHandlers.forEach((h) => h({ project, tab: from, url, asked: null }));
        return;
      }
      const tab = ++nextTab;
      // As the shell: it shows only when the page that asked is the tab that shows.
      const shown = held.shown === from ? tab : (held.shown ?? tab);
      fake.tabsState = { ...fake.tabsState, [project]: { tabs: [...held.tabs, { id: tab, url }], shown } };
      const view = changedView(project);
      tabsHandlers.forEach((h) => h({ project, tabs: view }));
    },
    emitPreviewUrl(url, project, asked, named) {
      const owner = project ?? fake.preview.project ?? "";
      const tab = named ?? (owner === fake.preview.project && fake.preview.tab != null ? fake.preview.tab : (shownTabOf(owner) ?? 0));
      const key = pageOf(owner, tab);
      const page = fake.pages[key];
      const said = asked === undefined ? (page?.asked ?? null) : asked;
      fake.pages = { ...fake.pages, [key]: { url, shown: page?.shown ?? false, asked: page?.asked ?? null } };
      if (fake.preview.project === owner && fake.preview.tab === tab) fake.preview = { ...fake.preview, url };
      previewHandlers.forEach((h) => h({ project: owner, tab, url, asked: said }));
    },
    emitPreviewDriven(project, url) {
      // As the shell: a call in a project with no tabs opens one, showing, and says so.
      let tab = shownTabOf(project);
      if (tab === null) {
        tab = ++nextTab;
        fake.tabsState = { ...fake.tabsState, [project]: { tabs: [{ id: tab, url: "" }], shown: tab } };
        const view = changedView(project);
        tabsHandlers.forEach((h) => h({ project, tabs: view }));
      }
      const key = pageOf(project, tab);
      const page = fake.pages[key];
      fake.pages = { ...fake.pages, [key]: { url, shown: page?.shown ?? false, asked: url } };
      const driven = tab;
      drivenHandlers.forEach((h) => h({ project, tab: driven, url }));
    },
    async userMessages(session) {
      fake.calls.push(`userMessages ${session}`);
      const items = open.get(session);
      if (!items) throw `session ${session} is not open`;
      // As core lists them: the prompts on the active branch, by their first line with text.
      return items.flatMap((item) => {
        if (item.body.kind !== "prompt" || item.abandoned) return [];
        const first = item.body.text.split("\n").map((l) => l.trim()).find((l) => l !== "");
        const n = item.body.attachments.length;
        const line = first ?? (n === 1 ? "1 attachment" : `${n} attachments`);
        return [{ item: item.id, pos: item.pos, line, time: item.time, fromHive: item.body.text.startsWith("[From Hive, not the user") }];
      });
    },
    async userMessagesMatching(session, query) {
      fake.calls.push(`userMessagesMatching ${session} ${query}`);
      const listed = await fake.userMessages(session);
      fake.calls.pop();
      const items = open.get(session) ?? [];
      const needle = query.toLowerCase();
      // As core matches them: the whole text, or the row's words, without regard to case.
      return listed
        .filter((m) => {
          const item = items.find((i) => i.id === m.item);
          const text = item?.body.kind === "prompt" ? item.body.text : "";
          return text.toLowerCase().includes(needle) || m.line.toLowerCase().includes(needle);
        })
        .map((m) => m.item);
    },
    async toolCalls(session) {
      fake.calls.push(`toolCalls ${session}`);
      const items = open.get(session);
      if (!items) throw `session ${session} is not open`;
      return callRecords(items);
    },
    async toolCall(session, call) {
      fake.calls.push(`toolCall ${session} ${call}`);
      const items = open.get(session);
      if (!items) throw `session ${session} is not open`;
      for (const item of items) {
        if (item.body.kind !== "reply") continue;
        const found = item.body.blocks.find((b) => b.kind === "tool" && b.id === call);
        if (found?.kind === "tool") return structuredClone(found);
      }
      throw `session ${session} has no tool call ${call} read`;
    },
    async shellStreams(session, source) {
      fake.calls.push(`shellStreams ${session} ${source.offset}`);
      return { stdout: `stdout at ${source.offset}`, stderr: "warning: one", interrupted: false, exitNote: null };
    },
    async fileEdits(session, path) {
      fake.calls.push(`fileEdits ${session} ${path}`);
      const items = open.get(session);
      if (!items) throw `session ${session} is not open`;
      // As core reads them: the calls on this file whose result carries a patch, in order.
      return structuredClone(
        items.flatMap((item) =>
          item.body.kind === "reply"
            ? item.body.blocks.flatMap((b) => (b.kind === "tool" && b.subject != null && samePath(b.subject, path) && b.result?.detail?.kind === "patch" ? [b] : []))
            : [],
        ),
      );
    },
    async focus(project) {
      fake.calls.push(`focus ${project}`);
      const { tile, placement } = focusPlacement(project);
      const placed = new Set(placement.cells.map((c) => c.session));
      const sessions: FocusSession[] = tile.sessions
        .filter((s) => placed.has(s.id))
        .map((summary) => {
          const items = open.get(summary.id) ?? sessionItems(summary.id, itemCount, now);
          open.set(summary.id, items);
          const facts = factsOf(summary.id, items);
          return { project, summary, facts: { model: facts.model, context: facts.context, jobs: facts.jobs, lastReply: facts.lastReply }, problem: null };
        });
      const focus: Focus = { project, placement, sessions, older: tile.sessions.filter((s) => !placed.has(s.id)) };
      return structuredClone(focus);
    },
    async focusSet(projects, group) {
      fake.calls.push(`focusSet ${projects.join(",")} ${group}`);
      const key = setKey({ projects, group, name: "" });
      const { placement, sessions } = setPlacement(projects, key);
      return structuredClone({ project: key, placement, sessions, older: [] } satisfies Focus);
    },
    async placeSetSession(projects, group, session, cell) {
      fake.calls.push(`placeSetSession ${projects.join(",")} ${group} ${session} ${cell.q},${cell.r}`);
      const key = setKey({ projects, group, name: "" });
      const { placement } = setPlacement(projects, key);
      const next = moved(placement, session, cell);
      if (!next) throw `(${cell.q}, ${cell.r}) is not on the field`;
      focusCells.set(key, { ...focusCells.get(key), ...Object.fromEntries(next.cells.map((c) => [c.session, c.cell])) });
      return structuredClone(next);
    },
    async placeSession(project, session, cell) {
      fake.calls.push(`placeSession ${project} ${session} ${cell.q},${cell.r}`);
      const { placement } = focusPlacement(project);
      const next = moved(placement, session, cell);
      if (!next) throw `(${cell.q}, ${cell.r}) is not on the field`;
      focusCells.set(project, { ...focusCells.get(project), ...Object.fromEntries(next.cells.map((c) => [c.session, c.cell])) });
      return structuredClone(next);
    },
    async openLink(url) {
      fake.calls.push(`openLink ${url}`);
    },
    onOverview: (handler) => listener(overviewHandlers, handler),
    onCliStatus: (handler) => listener(cliHandlers, handler),
    onHistory: (handler) => listener(historyHandlers, handler),
    emitOverview(overview) {
      revision = Math.max(revision, overview.revision);
      fake.state = structuredClone(overview);
      overviewHandlers.forEach((h) => h(structuredClone(overview)));
    },
    emitCliStatus(status) {
      cli = status;
      cliHandlers.forEach((h) => h(status));
    },
    emitHistory(event) {
      historyHandlers.forEach((h) => h(event));
    },
    finishHistory(session, moveToStart) {
      pending.delete(session);
      const items = open.get(session);
      const at = items?.findIndex((i) => i.id === moveToStart) ?? -1;
      if (items && at >= 0) {
        const [moved] = items.splice(at, 1);
        items.unshift({ ...moved!, pos: items[0]!.pos - 1000 });
      }
      fake.emitHistory({ session, error: null });
    },
    async latest(session, count) {
      fake.calls.push(`latest ${session} ${count}`);
      const items = open.get(session);
      if (!items) throw `session ${session} is not open`;
      const start = Math.max(0, items.length - count);
      const complete = !pending.has(session);
      return { session, items: items.slice(start), more: start > 0 || !complete, complete, sentBefore: sentBefore(items, start) };
    },
  };
  const hiddenTiles = new Map<string, Tile>();

  function claim(id: string, cells: Cell[]) {
    const taken = new Set(cells.map((c) => `${c.q},${c.r}`));
    for (const region of fake.state.regions) {
      if (region.id !== id) region.cells = region.cells.filter((c) => !taken.has(`${c.q},${c.r}`));
    }
    fake.state.regions = fake.state.regions.filter((r) => r.id === id || r.cells.length > 0);
  }

  function page(session: string, items: Item[], end: number): SessionPage {
    const start = Math.max(0, end - pageSize);
    const complete = !pending.has(session);
    return { session, items: items.slice(start, end), more: start > 0 || !complete, complete, sentBefore: sentBefore(items, start) };
  }

  return fake;
}

/** The fake's repository (item 255): main, two ahead and one behind origin, a file staged and two not. */
function fakeGit(now: number): Fake["git"] {
  const file = (path: string, kind: string, added: number | null, removed: number | null): GitFile => ({ path, oldPath: null, kind, added, removed });
  const log: GitCommit[] = [
    { sha: "57942b5aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", short: "57942b5", author: "mtgeekman", timeMs: now - 3_600_000, subject: "fix: rustfmt the tested list", refs: "HEAD -> main" },
    { sha: "70ca688bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", short: "70ca688", author: "mtgeekman", timeMs: now - 7_200_000, subject: "release: version 0.10.2", refs: "tag: v0.10.2" },
  ];
  const details: Record<string, GitCommitDetail> = {};
  for (const commit of log) details[commit.sha] = { commit, message: `${commit.subject}\n\nThe body.`, files: [file("crates/hive-core/src/overview.rs", "M", 3, 1)] };
  return {
    status: {
      root: "E:/dev/cinder",
      branch: "main",
      head: "57942b5",
      upstream: "origin/main",
      ahead: 2,
      behind: 1,
      fetchedMs: now - 240_000,
      staged: [file("crates/hive-core/src/engine/owner.rs", "M", 42, 3)],
      changed: [file("ui/src/chat/LiveRows.tsx", "M", 31, 1), file("ui/src/phase7b25-queued.test.tsx", "?", null, null)],
      conflicted: [],
    },
    log,
    details,
    branches: ["feature/git-pane", "main", "side"],
    worktrees: [
      { path: "E:/dev/cinder", branch: "main", head: "57942b5", main: true, here: true, locked: false, missing: false, changes: 3 },
      { path: "E:/dev/cinder-side", branch: "side", head: "70ca688", main: false, here: false, locked: false, missing: false, changes: 1 },
      { path: "E:/dev/cinder/.trees/done", branch: null, head: "70ca688", main: false, here: false, locked: false, missing: false, changes: 0 },
      { path: "C:/tmp/gone", branch: "old", head: "70ca688", main: false, here: false, locked: false, missing: true, changes: null },
    ],
    trees: {
      "E:/dev/cinder-side": {
        status: { root: "E:/dev/cinder-side", branch: "side", head: "70ca688", upstream: null, ahead: 0, behind: 0, fetchedMs: null, staged: [], changed: [file("src/side.rs", "M", 2, 2)], conflicted: [] },
        log: [{ ...log[1]!, subject: "side work" }],
      },
      "E:/dev/cinder/.trees/done": {
        status: { root: "E:/dev/cinder/.trees/done", branch: null, head: "70ca688", upstream: null, ahead: 0, behind: 0, fetchedMs: null, staged: [], changed: [], conflicted: [] },
        log: [log[1]!],
      },
    },
    removals: { "E:/dev/cinder/.trees/done": { ignored: [".env", "target/"], running: 1 } },
    tags: [
      { name: "v0.10.2", commit: "57942b5", annotated: true, subject: "Hive 0.10.2 gives each project its own side pane", timeMs: now - 3_600_000 },
      { name: "v0.10.1", commit: "67e0469", annotated: true, subject: "Hive 0.10.1 fixes two things", timeMs: now - 86_400_000 },
    ],
    fail: null,
  };
}
