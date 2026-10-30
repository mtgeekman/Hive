// Your messages (Phase 7b.7, item 45, decided 2026-10-29): three buttons stacked beside the
// composer's box. Up goes to the message of yours above the row at the top of the view, Down to the
// one below it, and List opens every message you sent in the session, the newest at the bottom, to
// pick one. Each counts what you typed and sent, slash commands left out; the list comes from core
// over the whole session, and a jump to a message above the rows loaded loads them first, as a
// search's match does. Esc closes the list before the notes, the search bar and the sheet. Not
// 7b.2's Up in the composer, which recalls an earlier message's text to send again.

import { useEffect, useLayoutEffect, useRef } from "react";
import { Tip } from "../chrome/Tip";
import { useNow } from "../clock";
import type { UserMessage } from "../generated/core";
import { ago } from "../hive/fade";
import { useHive } from "../store";

const NO_MESSAGES: UserMessage[] = [];

/** Where the view's top row is when none is known yet: below every message. */
export const BELOW_ALL = Number.MAX_SAFE_INTEGER;

export function MessageJumps({ session }: { session: string }) {
  const messages = useHive((s) => s.messages[session]) ?? NO_MESSAGES;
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
          disabled={messages.length === 0}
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
      {open && <MessageList messages={messages} onPick={(m) => void jumpTo(session, m)} />}
    </div>
  );
}

/** Every message you sent, the newest at the bottom, opening scrolled to it. */
function MessageList({ messages, onPick }: { messages: UserMessage[]; onPick: (m: UserMessage) => void }) {
  const now = useNow();
  const list = useRef<HTMLOListElement>(null);
  useLayoutEffect(() => {
    const el = list.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, []);
  return (
    <div className="jump-list-panel" role="dialog" aria-label="Your messages in this session">
      <ol ref={list} className="jump-messages">
        {messages.map((m) => (
          <li key={m.item}>
            <button type="button" className="jump-message" onClick={() => onPick(m)}>
              <span className="jump-message-line">{m.line}</span>
              {m.time && <span className="jump-message-time">{ago(Date.parse(m.time), now)}</span>}
            </button>
          </li>
        ))}
      </ol>
    </div>
  );
}
