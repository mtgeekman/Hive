// The IPC surface between the UI and Hive's shell: one typed function per command and one
// subscription per event, over core's generated types. Tests and the browser preview swap in a
// fake with `setIpc`.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  Cell,
  CliStatus,
  Counters,
  Overview,
  Payload,
  PayloadRef,
  SessionPage,
} from "./generated/core";

/** The `session-history` event: a session's whole file has been read, or reading it failed. */
export type HistoryEvent = { session: string; error: string | null };

export type Unsubscribe = () => void;

export interface Ipc {
  overview(): Promise<Overview>;
  cliStatus(): Promise<CliStatus>;
  counters(): Promise<Counters>;
  place(key: string, cell: Cell): Promise<Overview>;
  setHidden(key: string, hidden: boolean): Promise<Overview>;
  createRegion(name: string, cells: Cell[]): Promise<Overview>;
  updateRegion(id: string, name: string | null, cells: Cell[] | null): Promise<Overview>;
  deleteRegion(id: string): Promise<Overview>;
  tidy(): Promise<Overview>;
  openSession(session: string): Promise<SessionPage>;
  earlier(session: string, before: number): Promise<SessionPage>;
  payload(session: string, source: PayloadRef): Promise<Payload>;
  onOverview(handler: (overview: Overview) => void): Unsubscribe;
  onCliStatus(handler: (status: CliStatus) => void): Unsubscribe;
  onHistory(handler: (event: HistoryEvent) => void): Unsubscribe;
}

/** A subscription that can be dropped before Tauri has finished registering it. */
function subscribe<T>(event: string, handler: (payload: T) => void): Unsubscribe {
  const registered = listen<T>(event, (e) => handler(e.payload));
  return () => {
    void registered.then((unlisten) => unlisten());
  };
}

export const tauriIpc: Ipc = {
  overview: () => invoke("overview"),
  cliStatus: () => invoke("cli_status"),
  counters: () => invoke("counters"),
  place: (key, cell) => invoke("place", { key, cell }),
  setHidden: (key, hidden) => invoke("set_hidden", { key, hidden }),
  createRegion: (name, cells) => invoke("create_region", { name, cells }),
  updateRegion: (id, name, cells) => invoke("update_region", { id, name, cells }),
  deleteRegion: (id) => invoke("delete_region", { id }),
  tidy: () => invoke("tidy"),
  openSession: (session) => invoke("open_session", { session }),
  earlier: (session, before) => invoke("earlier", { session, before }),
  payload: (session, source) => invoke("payload", { session, source }),
  onOverview: (handler) => subscribe("overview", handler),
  onCliStatus: (handler) => subscribe("cli-status", handler),
  onHistory: (handler) => subscribe("session-history", handler),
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
