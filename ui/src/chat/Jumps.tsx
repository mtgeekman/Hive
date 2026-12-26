// Your messages (Phase 7b.7, item 45, decided 2026-10-29): three buttons stacked beside the
// composer's box. Up goes to the message of yours above the row at the top of the view, Down to the
// one below it, and List opens every message you sent in the session, the newest at the bottom, to
// pick one. Each counts what you typed and sent, slash commands left out; the list comes from core
// over the whole session, and a jump to a message above the rows loaded loads them first, as a
// search's match does. Esc closes the list before the notes, the search bar and the sheet. Not
// 7b.2's Up in the composer, which recalls an earlier message's text to send again. Since 7b.31
// (the user's request, 2026-11-12) the list has a search box: typing leaves only the messages whose
// whole text holds what is typed, matched in core without regard to case. Since 7b.51 (the user's
// request, 2026-12-26) the messages Hive itself sends a session (an agent's news or request, a usage
// limit) are left out, of the buttons too, until the list's checkbox shows them.

import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Tip } from "../chrome/Tip";
import { useNow } from "../clock";
import type { UserMessage } from "../generated/core";
import { ago } from "../hive/fade";
import { ipc } from "../ipc";
import { useHive } from "../store";

const NO_MESSAGES: UserMessage[] = [];

/** How long typing pauses before the message list asks core, so a word typed is one search. */
export const SEARCH_PAUSE_MS = 150;

/** Where the view's top row is when none is known yet: below every message. */
export const BELOW_ALL = Number.MAX_SAFE_INTEGER;

export function MessageJumps({ session }: { session: string }) {
  const all = useHive((s) => s.messages[session]) ?? NO_MESSAGES;
  const showHives = useHive((s) => s.settings?.showHiveMessages ?? false);
  const messages = useMemo(() => (showHives ? all : all.filter((m) => !m.fromHive)), [all, showHives]);
  const top = useHive((s) => s.tops[session]) ?? BELOW_ALL;
  const open = useHive((s) => s.messagesOpen === session);
  const jumpTo = useHive((s) => s.jumpTo);
  const openMessages = useHive((s) => s.openMessages);
  const closeMessages = useHive((s) => s.closeMessages);
  const group = useRef<HTMLDivElement>(null);
  const above = [...messages].reverse().find((m) => m.pos < top);
  const below = messages.find((m) => m.pos > top);

  // A press anywhere else closes the list.
  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => {
      if (!group.current?.contains(e.target as Node)) closeMessages();
    };
    document.addEventListener("pointerdown", away);
    return () => document.removeEventListener("pointerdown", away);
  }, [open, closeMessages]);

  return (
    <div ref={group} className="jumps" role="group" aria-label="Your messages">
      <Tip text={above ? above.line : "No message of yours above"}>
        <button
          type="button"
          className="jump jump-up"
          aria-label="Your previous message"
          disabled={!above}
          onClick={() => above && void jumpTo(session, above)}
        />
      </Tip>
      <Tip text="List your messages">
        <button
          type="button"
          className="jump jump-list"
          aria-label="List your messages"
          aria-expanded={open}
          disabled={all.length === 0}
          onClick={() => (open ? closeMessages() : openMessages(session))}
        />
      </Tip>
      <Tip text={below ? below.line : "No message of yours below"}>
        <button
          type="button"
          className="jump jump-down"
          aria-label="Your next message"
          disabled={!below}
          onClick={() => below && void jumpTo(session, below)}
        />
      </Tip>
      {open && <MessageList session={session} messages={messages} hives={all.some((m) => m.fromHive)} onPick={(m) => void jumpTo(session, m)} />}
    </div>
  );
}

/**
 * Every message you sent, the newest at the bottom, opening scrolled to it, with a search box over
 * them (7b.31). An empty box shows them all. Core is asked once typing pauses
 * ([`SEARCH_PAUSE_MS`], review finding 9: each search walks the session's prompts under its lock),
 * and an answer for an earlier query than the last is dropped.
 */
function MessageList({ session, messages, hives, onPick }: { session: string; messages: UserMessage[]; hives: boolean; onPick: (m: UserMessage) => void }) {
  const now = useNow();
  const showHives = useHive((s) => s.settings?.showHiveMessages ?? false);
  const setShowHives = useHive((s) => s.setShowHiveMessages);
  const list = useRef<HTMLOListElement>(null);
  const [query, setQuery] = useState("");
  // The ids matching `query`, as core answered for it; null while no answer for it has come.
  const [found, setFound] = useState<{ query: string; ids: ReadonlySet<string> } | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  useEffect(() => {
    if (query === "") return;
    let current = true;
    const asking = setTimeout(() => {
      ipc()
        .userMessagesMatching(session, query)
        .then((ids) => {
          if (!current) return;
          setFound({ query, ids: new Set(ids) });
          setFailed(null);
        })
        .catch((e: unknown) => current && setFailed(String(e)));
    }, SEARCH_PAUSE_MS);
    return () => {
      current = false;
      clearTimeout(asking);
    };
  }, [session, query, messages]);
  const searching = query !== "";
  // Until the answer for what is typed comes, the last answer's messages stay, so the list does not
  // blink at each key.
  // Made again only when they change, so a re-render does not scroll the list back to its end
  // (7b.31 review finding 5).
  const shown = useMemo(() => (searching && found ? messages.filter((m) => found.ids.has(m.item)) : messages), [searching, found, messages]);
  const none = searching && found?.query === query && shown.length === 0;
  useLayoutEffect(() => {
    const el = list.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [shown]);
  return (
    <div className="jump-list-panel" role="dialog" aria-label="Your messages in this session">
      <input
        type="search"
        className="search-input jump-search"
        aria-label="Search your messages"
        placeholder="Search your messages"
        autoFocus
        spellCheck={false}
        value={query}
        onChange={(e) => {
          setQuery(e.target.value);
          // Cleared, the box starts afresh: an earlier search's error and matches do not show
          // under the next one's typing (re-review RR-B).
          if (e.target.value === "") {
            setFailed(null);
            setFound(null);
          }
        }}
      />
      {/* Only while something is typed: a cleared box shows every message (review finding 6). */}
      {searching && failed !== null ? (
        <p className="jump-none" role="status">The search could not run: {failed}</p>
      ) : none ? (
        <p className="jump-none" role="status">No message of yours holds that.</p>
      ) : messages.length === 0 ? (
        <p className="jump-none" role="status">Only Hive has sent messages here.</p>
      ) : null}
      <ol ref={list} className="jump-messages">
        {shown.map((m) => (
          <li key={m.item}>
            <button type="button" className="jump-message" onClick={() => onPick(m)}>
              {m.fromHive && <span className="jump-message-hive">Hive</span>}
              <span className="jump-message-line">{m.line}</span>
              {m.time && <span className="jump-message-time">{ago(Date.parse(m.time), now)}</span>}
            </button>
          </li>
        ))}
      </ol>
      {/* Only in a session Hive has sent something to. */}
      {hives && (
        <label className="jump-hives">
          <input type="checkbox" checked={showHives} onChange={(e) => setShowHives(e.target.checked)} />
          Show Hive&apos;s messages
        </label>
      )}
    </div>
  );
}
