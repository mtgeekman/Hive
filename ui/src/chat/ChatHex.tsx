// The chats' mark (7b.40): a honey hex holding a speech bubble, in the rail and the chat's header,
// so Chat never reads as a project's tile. The rail's Chat entry is here too.

import { useMemo } from "react";
import { CHAT_NAME, chatSessions, isChat } from "../chats";
import { Tip } from "../chrome/Tip";
import { useHive } from "../store";

/** The key a new chat's shortcut takes: Ctrl+Shift+N (decided 2026-11-27). */
export function isNewChatKey(e: Pick<KeyboardEvent, "key" | "ctrlKey" | "shiftKey" | "altKey" | "metaKey">): boolean {
  return e.ctrlKey && e.shiftKey && !e.altKey && !e.metaKey && e.key.toLowerCase() === "n";
}

/**
 * The rail's Chat entry, above the projects in a group of its own (the pinned group's drags never
 * see it): a click opens the newest chat, or a new one when there is none; New chat starts one.
 */
export function RailChat({ current, open }: { current: string | null; open: boolean }) {
  const overview = useHive((s) => s.overview);
  const waitingList = useHive((s) => s.waiting);
  const openSession = useHive((s) => s.openSession);
  const newChat = useHive((s) => s.newChat);
  const latest = useMemo(() => chatSessions(overview)[0] ?? null, [overview]);
  const folders = overview?.chat.folders ?? [];
  const keyOf = (session: string) => folders.find((f) => f.sessions.some((s) => s.id === session))?.key ?? null;
  const here = current !== null && isChat(overview, current);
  const needs = waitingList.some((w) => isChat(overview, w.project));
  const live = folders.reduce((n, f) => n + f.live, 0);
  const busy = folders.reduce((n, f) => n + f.busy, 0);
  const state = needs ? "needs you" : live > 0 ? `${live} live` : null;
  if (!overview) return null;
  return (
    <div className="rail-group rail-chat" role="group" aria-label={CHAT_NAME}>
      <Tip text={open ? "" : `${CHAT_NAME}: questions and plans that belong to no project`}>
        <button
          type="button"
          className={`rail-item${here ? " current" : ""}`}
          aria-label={`${CHAT_NAME}${here ? " (current)" : ""}${state ? `, ${state}` : ""}`}
          aria-current={here ? "true" : undefined}
          onClick={() => {
            const key = latest ? keyOf(latest.id) : null;
            if (latest && key) openSession(key, latest.id);
            else newChat();
          }}
        >
          <ChatHex className="rail-hex" />
          {(needs || live > 0) && <span className={`rail-mark${needs ? " waiting" : ""}${busy > 0 && !needs ? " pulse" : ""}`} aria-hidden="true" />}
          {open && (
            <span className="rail-text" aria-hidden="true">
              <span className="rail-name">{CHAT_NAME}</span>
              <span className="rail-meta">{state ?? "no project"}</span>
            </span>
          )}
        </button>
      </Tip>
      <Tip text="A new chat (Ctrl+Shift+N)">
        <button type="button" className="button rail-new-chat" aria-label="New chat" onClick={() => newChat()}>
          {open ? "New chat" : "+"}
        </button>
      </Tip>
    </div>
  );
}

export function ChatHex({ className = "" }: { className?: string }) {
  return (
    <span className={`chat-hex hex ${className}`} aria-hidden="true">
      <span className="hex">
        <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round">
          <path d="M21 12a8 8 0 0 1-11.6 7.1L4 20l1-4.6A8 8 0 1 1 21 12z" />
        </svg>
      </span>
    </span>
  );
}
