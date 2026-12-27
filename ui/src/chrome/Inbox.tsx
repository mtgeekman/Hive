// The messages sessions left the user (7b.52, the user's request of 2026-12-26), over every
// project: a decision or a surprise an hour into a long run, which would scroll away in the chat.
// Each stays until the user replies or dismisses it. A reply goes to the session that left it as
// a message of the user's, quoting it. In a session the pane takes the right panel's place and width
// (the user's choice of 2026-12-27), so no page of the preview, a native surface, lies over it; in
// the Hive view and Focus, which have no such panel, it is a column of its own, at the same width.

import { type KeyboardEvent, useEffect, useState } from "react";
import { holders } from "../chats";
import { sessionName } from "../chat/Tabs";
import { PanelGrip, usePanelWidth } from "../chat/PanelGrip";
import { RowTime } from "../chat/RowTime";
import type { InboxMessage } from "../generated/core";
import { featureOn, projectName, useHive } from "../store";
import { messagesText } from "./inboxCounts";
import { Tip } from "./Tip";
import "./inbox.css";

/** The header's button: how many messages wait, marked while some are unread. */
export function InboxButton() {
  const shown = useHive((s) => featureOn(s, "inbox"));
  const open = useHive((s) => s.inboxOpen);
  const count = useHive((s) => s.inbox.length);
  const unread = useHive((s) => s.inbox.filter((m) => !m.read).length);
  const setInboxOpen = useHive((s) => s.setInboxOpen);
  if (!shown) return null;
  return (
    <Tip text={count === 0 ? "Messages your sessions leave you" : unread > 0 ? `${messagesText(unread)} you have not read` : `${messagesText(count)} still here`}>
      <button
        type="button"
        className={`chip inbox-trigger${unread > 0 ? " unread" : ""}`}
        aria-pressed={open}
        aria-label={`Messages from sessions: ${count}, ${unread} unread`}
        onClick={() => setInboxOpen(!open)}
      >
        {unread > 0 && <span className="dot" />}
        Messages
        {count > 0 && <span className="count-badge">{count}</span>}
      </button>
    </Tip>
  );
}

export function InboxPane() {
  const shown = useHive((s) => s.inboxOpen && featureOn(s, "inbox"));
  return shown ? <Pane /> : null;
}

function Pane() {
  const { style, grip } = usePanelWidth();
  const inbox = useHive((s) => s.inbox);
  const failed = useHive((s) => s.inboxFailed);
  const readInbox = useHive((s) => s.readInbox);
  const setInboxOpen = useHive((s) => s.setInboxOpen);
  const unread = inbox.some((m) => !m.read);
  // Read once they are in front of the user: a pane left open behind other work reads nothing.
  useEffect(() => {
    if (!unread) return;
    if (document.hasFocus()) {
      readInbox();
      return;
    }
    window.addEventListener("focus", readInbox, { once: true });
    return () => window.removeEventListener("focus", readInbox);
  }, [unread, inbox, readInbox]);
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || e.defaultPrevented) return;
    // Its own Esc closes it, and stops no turn.
    e.preventDefault();
    setInboxOpen(false);
  };
  return (
    <section className="right-panel inbox-pane" aria-label="Messages from sessions" style={style} onKeyDown={onKeyDown}>
      <PanelGrip {...grip} />
      <div className="inbox-head">
        <h2>Messages</h2>
        <button type="button" className="button bare" onClick={() => setInboxOpen(false)}>
          Close
        </button>
      </div>
      {failed !== null && <p className="notes-problem">{`Hive could not read the messages: ${failed}`}</p>}
      {inbox.length === 0 && failed === null && (
        <p className="inbox-empty">Nothing waits on you. A session can leave a message here when something needs your eye while it works on.</p>
      )}
      <ul className="inbox-list">
        {inbox.map((m) => (
          <Message key={m.id} message={m} />
        ))}
      </ul>
    </section>
  );
}

function Message({ message: m }: { message: InboxMessage }) {
  const project = useHive((s) => projectName(s, m.project));
  const name = useHive((s) => {
    const session = holders(s.overview).flatMap((h) => h.sessions).find((x) => x.id === m.session);
    return session ? sessionName(session) : s.drafts[m.session] ? "New session" : null;
  });
  const draft = useHive((s) => s.inboxDrafts[m.id] ?? "");
  const setDraft = useHive((s) => s.setInboxDraft);
  const reply = useHive((s) => s.replyInbox);
  const close = useHive((s) => s.closeInbox);
  const show = useHive((s) => s.showInbox);
  const [sending, setSending] = useState(false);
  /** Why the session is held at a usage limit: the user may send past it, as the composer asks. */
  const [limit, setLimit] = useState<string | null>(null);
  const send = async (past = false) => {
    if (draft.trim() === "" || sending) return;
    setSending(true);
    setLimit(null);
    const held = await reply(m, draft, past);
    setSending(false);
    setLimit(held);
  };
  return (
    <li className={`inbox-message${m.read ? "" : " unread"}`} aria-label={m.title}>
      <div className="inbox-from">
        <span className="inbox-project">{project}</span>
        <span className="inbox-session" title={name ?? undefined}>
          {name ?? "a session no longer here"}
        </span>
        <RowTime time={new Date(m.atMs).toISOString()} />
      </div>
      <h3>{m.title}</h3>
      <p className="inbox-text">{m.text}</p>
      {m.wantsAnswer && <p className="inbox-wants">It would like an answer; it did not stop for one.</p>}
      {name !== null && (
        <textarea
          rows={2}
          aria-label={`Reply to ${m.title}`}
          placeholder="Reply to the session"
          value={draft}
          disabled={sending}
          onChange={(e) => setDraft(m.id, e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Enter" || e.shiftKey || e.nativeEvent.isComposing) return;
            e.preventDefault();
            void send();
          }}
        />
      )}
      {limit !== null && (
        <p className="notes-problem" role="alert">
          {`${limit} Send anyway?`}{" "}
          <button type="button" className="button accent" onClick={() => void send(true)}>
            Send anyway
          </button>
        </p>
      )}
      <div className="inbox-actions">
        {name !== null && (
          <>
            <button type="button" className="button accent" disabled={draft.trim() === "" || sending} onClick={() => void send()}>
              {sending ? "Sending…" : "Reply"}
            </button>
            <button type="button" className="button" onClick={() => void show(m)}>
              Show in chat
            </button>
          </>
        )}
        <button type="button" className="button bare" disabled={sending} onClick={() => void close(m.id, false)}>
          Dismiss
        </button>
      </div>
    </li>
  );
}
