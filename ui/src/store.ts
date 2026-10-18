// The UI's state (Zustand, ratified for P2 at the Phase 4 open): core's overview and CLI status
// as the shell last sent them, which view is showing, and the pages of each session opened this
// run. Opened sessions stay in memory, so switching back to one sends no command (pillar 2).

import { create } from "zustand";
import type { Cell, CliStatus, Item, Overview } from "./generated/core";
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
   * sessions before Phase 5, which feeds both (decided at the Phase 4 open); until then they
   * stay empty and their chips stay hidden.
   */
  sideJobs: number;
  waiting: Waiting[];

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
};

const CHECKING: CliStatus = { version: { kind: "checking" }, login: { kind: "checking" } };

export const useHive = create<HiveStore>()((set, get) => {
  /** Runs a command that answers with the overview; a failure is shown, never thrown. */
  async function overviewCommand(command: () => Promise<Overview>): Promise<boolean> {
    try {
      set({ overview: await command() });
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

    start() {
      const offOverview = ipc().onOverview((overview) => set({ overview }));
      const offCli = ipc().onCliStatus((cli) => set({ cli }));
      const offHistory = ipc().onHistory(({ session, error }) => {
        const state = get().sessions[session];
        if (!state) return;
        patchSession(session, { complete: error === null ? true : state.complete, error });
        if (error === null && state.waiting) void get().earlier(session);
      });
      ipc()
        .overview()
        .then((overview) => set({ overview, loadError: null }))
        .catch((e) => set({ loadError: errorText(e) }));
      ipc()
        .cliStatus()
        .then((cli) => set({ cli }))
        .catch((e) => set({ error: errorText(e) }));
      return () => {
        offOverview();
        offCli();
        offHistory();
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
      ipc()
        .openSession(session)
        .then((page) =>
          patchSession(session, {
            items: page.items,
            more: page.more,
            complete: page.complete,
            loading: false,
          }),
        )
        .catch((e) => patchSession(session, { loading: false, error: errorText(e) }));
    },

    async earlier(session) {
      const state = get().sessions[session];
      const first = state?.items[0];
      if (!state || !first || state.loading) return;
      patchSession(session, { loading: true, waiting: false });
      try {
        const page = await ipc().earlier(session, first.pos);
        const now = get().sessions[session]!;
        patchSession(session, {
          items: [...page.items, ...now.items],
          more: page.more,
          complete: page.complete || now.complete,
          loading: false,
          waiting: page.items.length === 0 && !page.complete,
        });
      } catch (e) {
        patchSession(session, { loading: false, error: errorText(e) });
      }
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
  };
});
