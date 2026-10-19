// The UI's state (Zustand, ratified for P2 at the Phase 4 open): core's overview and CLI status
// as the shell last sent them, which view is showing, and the pages of each session opened this
// run. Opened sessions stay in memory, so switching back to one sends no command (pillar 2).

import { create } from "zustand";
import {
  type Cell,
  type CliStatus,
  type Item,
  type Overview,
  PAGE_ITEMS,
  type Payload,
  type PayloadRef,
  type SessionFacts,
} from "./generated/core";
import { errorText, ipc, type Unsubscribe } from "./ipc";

export type View = { kind: "hive" } | { kind: "session"; project: string; session: string };

export type SessionState = {
  items: Item[];
  /** Items exist before the first one shown, or may once the history is read. */
  more: boolean;
  /** The whole file has been read. */
  complete: boolean;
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

/** The key a payload or patch is kept under: its session and where it is on disk. */
export function sourceKey(session: string, source: PayloadRef): string {
  return `${session}|${source.offset}|${source.block}`;
}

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
  versionDismissed: boolean;
  /** The last command that failed, until dismissed. */
  error: string | null;
  view: View;
  sessions: Record<string, SessionState>;
  paletteOpen: boolean;
  reveal: Reveal | null;
  /**
   * Side jobs running in Hive's sessions, and sessions waiting on the user. Hive runs no
   * sessions before Phase 5b, which feeds both (decided at the Phase 4 open); until then they
   * stay empty and their chips stay hidden.
   */
  sideJobs: number;
  waiting: Waiting[];
  /** Each open session's facts (model, context, branch, changed files, side jobs). */
  facts: Record<string, SessionFacts>;
  /** Whole payloads and patches fetched for rows, by `sourceKey`. */
  payloads: Record<string, Fetched<Payload>>;
  patches: Record<string, Fetched<string[]>>;
  /** Rows the user opened or closed, by `rowKey`; a row not listed shows its default. */
  expanded: Record<string, boolean>;
  /** Where the reader left each session's conversation, kept while another shows. */
  places: Record<string, Place>;

  start(): Unsubscribe;
  place(key: string, cell: Cell): Promise<void>;
  setHidden(key: string, hidden: boolean): Promise<void>;
  createRegion(name: string, cells: Cell[]): Promise<boolean>;
  updateRegion(id: string, name: string | null, cells: Cell[] | null): Promise<boolean>;
  deleteRegion(id: string): Promise<void>;
  tidy(): Promise<void>;
  openProject(key: string): void;
  openSession(project: string, session: string): void;
  earlier(session: string): Promise<void>;
  back(): void;
  revealProject(key: string): void;
  setPaletteOpen(open: boolean): void;
  dismissVersion(): void;
  dismissError(): void;
  loadPayload(session: string, source: PayloadRef): void;
  loadPatch(session: string, source: PayloadRef): void;
  setExpanded(key: string, open: boolean): void;
  setPlace(session: string, place: Place): void;
  openLink(url: string): void;
};

const CHECKING: CliStatus = { version: { kind: "checking" }, login: { kind: "checking" } };

export const useHive = create<HiveStore>()((set, get) => {
  /**
   * Takes an overview unless a newer one is already shown: command answers and the shell's
   * events travel separately and can arrive out of order.
   */
  function takeOverview(overview: Overview) {
    const shown = get().overview;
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
    const run = (queues.get(session) ?? Promise.resolve()).then(task);
    queues.set(session, run);
    return run;
  }

  /** An open session's facts, fetched again whenever its items are. */
  async function fetchFacts(session: string) {
    try {
      const facts = await ipc().facts(session);
      set({ facts: { ...get().facts, [session]: facts } });
    } catch (e) {
      patchSession(session, { error: errorText(e) });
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
  async function fetchEarlier(session: string) {
    const first = get().sessions[session]?.items[0];
    if (!first) {
      patchSession(session, { loading: false });
      return;
    }
    patchSession(session, { loading: true, waiting: false });
    try {
      const page = await ipc().earlier(session, first.pos);
      const now = get().sessions[session]!;
      // An item read while the history was still coming in can turn up again; show it once.
      const shown = new Set(now.items.map((item) => item.id));
      const fresh = page.items.filter((item) => !shown.has(item.id));
      patchSession(session, {
        items: [...fresh, ...now.items],
        more: page.more,
        complete: page.complete || now.complete,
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
          error: null,
        });
      } catch (e) {
        patchSession(session, { error: errorText(e) });
        return;
      }
      await fetchFacts(session);
      if (get().sessions[session]?.waiting) await fetchEarlier(session);
    });
  }

  return {
    overview: null,
    loadError: null,
    cli: CHECKING,
    versionDismissed: false,
    error: null,
    view: { kind: "hive" },
    sessions: {},
    paletteOpen: false,
    reveal: null,
    sideJobs: 0,
    waiting: [],
    facts: {},
    payloads: {},
    patches: {},
    expanded: {},
    places: {},

    start() {
      let stopped = false;
      const offs: Unsubscribe[] = [];
      // Listen first, then take the snapshots: an event sent before a listener is registered is
      // lost, and the shell sends each change once.
      void Promise.allSettled([
        ipc().onOverview(takeOverview),
        ipc().onCliStatus((cli) => set({ cli })),
        ipc().onHistory(({ session, error }) => void historyRead(session, error)),
      ]).then((settled) => {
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
    createRegion: (name, cells) => overviewCommand(() => ipc().createRegion(name, cells)),
    updateRegion: (id, name, cells) => overviewCommand(() => ipc().updateRegion(id, name, cells)),
    deleteRegion: async (id) => {
      await overviewCommand(() => ipc().deleteRegion(id));
    },
    tidy: async () => {
      await overviewCommand(() => ipc().tidy());
    },

    openProject(key) {
      const tile = get().overview?.tiles.find((t) => t.key === key);
      const latest = tile?.sessions[0];
      if (tile && latest) get().openSession(tile.key, latest.id);
    },

    openSession(project, session) {
      set({ view: { kind: "session", project, session } });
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
      set({ view: { kind: "hive" } });
    },

    revealProject(key) {
      set({ view: { kind: "hive" }, reveal: { key, serial: (get().reveal?.serial ?? 0) + 1 } });
    },

    setPaletteOpen: (paletteOpen) => set({ paletteOpen }),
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
  };
});
