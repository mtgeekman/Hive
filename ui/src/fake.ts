// An in-memory stand-in for Hive's shell, for the UI tests and for previewing the UI in a plain
// browser (`npm run dev`, outside Tauri). It follows core's rules only as far as the UI needs:
// placing on a tile swaps, painting a region takes its cells from others, tidy orders regions by
// activity. It records every call, so tests can check which commands a view sent.

import type {
  Cell,
  CliStatus,
  Item,
  Overview,
  Payload,
  Region,
  SessionPage,
  Tile,
} from "./generated/core";
import type { HistoryEvent, Ipc } from "./ipc";

const DIRECTIONS: Cell[] = [
  { q: 1, r: 0 },
  { q: 0, r: 1 },
  { q: -1, r: 1 },
  { q: -1, r: 0 },
  { q: 0, r: -1 },
  { q: 1, r: -1 },
];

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
};

export type Fake = Ipc & {
  calls: string[];
  state: Overview;
  emitOverview(overview: Overview): void;
  emitCliStatus(status: CliStatus): void;
  emitHistory(event: HistoryEvent): void;
  /**
   * Ends a pending history read, as the shell's `session-history` event does. `moveToStart`
   * names an item the read moved to the start of the session, as core's first-copy rule does to
   * a late copy of an early line.
   */
  finishHistory(session: string, moveToStart?: string): void;
};

function hue(name: string): number {
  let hash = 0x811c9dc5;
  for (let i = 0; i < name.length; i++) {
    hash ^= name.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return hash % 360;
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
      path: `E:\\dev\\${name}`,
      cell: cells[i]!,
      hue: hue(name),
      lastActiveMs,
      sessions,
      live: i < 2 ? 1 : 0,
      busy: i === 0 ? 1 : 0,
    });
  }
  const regions: Region[] =
    count >= 7 ? [{ id: "r1", name: "Active dev", tint: 0, cells: sortCells(cells.slice(0, 7)) }] : [];
  return {
    revision: 1,
    tiles,
    regions,
    hidden: [],
    live: { sessions: count >= 2 ? 2 : 0, busy: count >= 1 ? 1 : 0, unavailable: null },
    layoutNotice: null,
  };
}

function sortCells(cells: Cell[]): Cell[] {
  const unique = new Map(cells.map((c) => [`${c.q},${c.r}`, c]));
  return [...unique.values()].sort((a, b) => a.r - b.r || a.q - b.q);
}

function sessionItems(session: string, count: number): Item[] {
  const items: Item[] = [];
  for (let i = 0; i < count; i++) {
    const pos = i * 1000;
    if (i % 2 === 0) {
      items.push({
        id: `line:${session}-p${i}`,
        pos,
        time: null,
        abandoned: false,
        body: { kind: "prompt", text: `Prompt ${i} in ${session}`, attachments: [], queued: false },
      });
    } else {
      items.push({
        id: `reply:${session}-r${i}`,
        pos,
        time: null,
        abandoned: false,
        body: {
          kind: "reply",
          model: "claude-test",
          apiError: null,
          blocks: [
            { kind: "text", text: `Reply ${i}` },
            {
              kind: "tool",
              id: `t${i}`,
              name: "Bash",
              subject: "ls",
              agent: null,
              background: false,
              time: null,
              input: { text: '{"command":"ls"}', fullLen: 16, source: { offset: pos, len: 10, block: 1 } },
              result: {
                text: { text: "file.txt", fullLen: 8, source: { offset: pos + 500, len: 10, block: 0 } },
                isError: false,
                images: 0,
                time: null,
                detail: null,
              },
            },
          ],
        },
      });
    }
  }
  return items;
}

export function createFake(options: FakeOptions = {}): Fake {
  const now = options.now ?? Date.now();
  const itemCount = options.items ?? 120;
  const pageSize = 50;
  let cli: CliStatus = options.cli ?? {
    version: { kind: "tested", version: "2.1.296" },
    login: { kind: "loggedIn" },
  };
  const overviewHandlers = new Set<(o: Overview) => void>();
  const cliHandlers = new Set<(s: CliStatus) => void>();
  const historyHandlers = new Set<(e: HistoryEvent) => void>();
  const open = new Map<string, Item[]>();
  const pending = new Set<string>();
  let revision = 1;

  /** The overview as the shell would answer: stamped with the next revision. */
  function served(): Overview {
    fake.state.revision = ++revision;
    return structuredClone(fake.state);
  }

  /** Registers a listener once the gate (if any) opens, as Tauri's take a round trip. */
  async function listener<T>(handlers: Set<(value: T) => void>, handler: (value: T) => void) {
    await options.listenGate;
    handlers.add(handler);
    return () => {
      handlers.delete(handler);
    };
  }

  const fake: Fake = {
    calls: [],
    state: sampleOverview(now, options.projects ?? 20),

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
      if (!fake.state.tiles.some((t) => t.sessions.some((s) => s.id === session))) {
        throw `there is no session ${session}`;
      }
      const items = open.get(session) ?? sessionItems(session, itemCount);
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
      return { kind: "text", text: `payload at ${source.offset}` };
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
      return { session, items: items.slice(start), more: start > 0 || !complete, complete };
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
    return { session, items: items.slice(start, end), more: start > 0 || !complete, complete };
  }

  return fake;
}
