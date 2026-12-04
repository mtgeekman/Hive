// Chat sessions (7b.40): sessions that belong to no project, run in the chat folders. Core lists
// them apart from the tiles (`Overview.chat`), so no tile, region or Focus set shows them; the
// lookups that find a session's project, folder or name take them from here as well.

import type { Overview, SessionSummary } from "./generated/core";

/** What the chat view and the rail call the chats. */
export const CHAT_NAME = "Chat";

/** Whatever lists sessions: a tile, or a chat folder. */
export type Holder = {
  key: string;
  name: string;
  path: string | null;
  lastActiveMs: number;
  sessions: SessionSummary[];
  chat: boolean;
};

const NONE: Holder[] = [];

/** The tiles, then the chat folders, for finding a session's project, folder or name. */
export function holders(overview: Overview | null | undefined): Holder[] {
  if (!overview) return NONE;
  return [
    ...overview.tiles.map((t) => ({ key: t.key, name: t.name, path: t.path, lastActiveMs: t.lastActiveMs, sessions: t.sessions, chat: false })),
    ...overview.chat.folders.map((f) => ({ key: f.key, name: CHAT_NAME, path: f.path, lastActiveMs: f.lastActiveMs, sessions: f.sessions, chat: true })),
  ];
}

/** The same path, as Windows compares it. */
export function samePath(a: string, b: string): boolean {
  const norm = (p: string) => p.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
  return norm(a) === norm(b);
}

/**
 * Whether `key` is a chat folder's: one core lists under Chat, or the folder new chats start in
 * (a new chat's key until its transcript is read).
 */
export function isChat(overview: Overview | null | undefined, key: string): boolean {
  if (!overview) return false;
  return samePath(key, overview.chat.folder) || overview.chat.folders.some((f) => f.key === key || (f.path !== null && samePath(f.path, key)));
}

/** Whether `session` is a chat's: listed under a chat folder, or a new one started in one. */
export function isChatSession(overview: Overview | null | undefined, drafts: Record<string, { project: string }>, session: string): boolean {
  const draft = drafts[session];
  if (draft) return isChat(overview, draft.project);
  // Only the chat folders are searched, not every tile: each reply row asks this on every store
  // change, and a project's session switch was over its budget with the tiles in the search.
  return overview?.chat.folders.some((f) => f.sessions.some((one) => one.id === session)) ?? false;
}

/** Every chat folder's sessions, newest first. */
export function chatSessions(overview: Overview | null | undefined): SessionSummary[] {
  if (!overview) return [];
  return overview.chat.folders.flatMap((f) => f.sessions).sort((a, b) => b.modifiedMs - a.modifiedMs || a.id.localeCompare(b.id));
}
