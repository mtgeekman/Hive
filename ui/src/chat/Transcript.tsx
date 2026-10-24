// The conversation, virtualized (P2: TanStack Virtual, ratified at the Phase 5 open): only the
// rows near the viewport are in the DOM, each measured as it renders. It opens at the newest row
// and stays there while the reader is at the bottom; when earlier rows are added above, the row
// the reader was looking at stays where it was. Each session's place is kept while another tab
// shows. A live session's rows follow the transcript's: a message on its way, the reply being
// written, a permission card (Phase 5b).

import { useVirtualizer } from "@tanstack/react-virtual";
import { memo, useEffect, useLayoutEffect, useMemo, useRef } from "react";
import { type Place, rowKey, useHive } from "../store";
import { ItemRow } from "./ItemRow";
import { CardRow, SentRow, StreamingRow } from "./LiveRows";
import { liveRows, type Row, rows } from "./rows";

/** Pixels from the top at which scrolling up asks for the earlier page. */
const EARLIER_AT = 400;
/** Pixels from the bottom that still count as "at the bottom". */
const PINNED_WITHIN = 8;
/**
 * The height of the head above the rows (the "Show earlier messages" button, or the start of
 * the session). It sits outside the virtual list, so the row the reader is looking at, never
 * the button, is what stays in place when earlier rows are added; it keeps its height whatever
 * it shows, so nothing below it moves when it changes.
 */
const HEAD = 56;

function keyOf(line: Row): string {
  return line.kind === "item" ? line.item.id : line.id;
}

function Abandoned({ session, line, root }: { session: string; line: Extract<Row, { kind: "abandoned" }>; root: string | null }) {
  const key = rowKey(session, line.id);
  const open = useHive((s) => s.expanded[key] ?? false);
  const setExpanded = useHive((s) => s.setExpanded);
  return (
    <div className="abandoned">
      <button type="button" className="abandoned-head" aria-expanded={open} onClick={() => setExpanded(key, !open)}>
        Earlier attempt ({line.items.length} {line.items.length === 1 ? "item" : "items"})
      </button>
      {open && (
        <div className="abandoned-items">
          {line.items.map((item) => (
            <ItemRow key={item.id} session={session} item={item} root={root} />
          ))}
        </div>
      )}
    </div>
  );
}

const LineView = memo(function LineView({ session, line, root }: { session: string; line: Row; root: string | null }) {
  switch (line.kind) {
    case "item":
      return <ItemRow session={session} item={line.item} root={root} />;
    case "abandoned":
      return <Abandoned session={session} line={line} root={root} />;
    case "sent":
      return <SentRow prompt={line.prompt} />;
    case "streaming":
      return <StreamingRow blocks={line.blocks} />;
    case "card":
      return <CardRow session={session} card={line.card} />;
  }
});

function Head({ session, start }: { session: string; start: string }) {
  const state = useHive((s) => s.sessions[session]);
  const earlier = useHive((s) => s.earlier);
  return (
    <div className="chat-head" style={{ height: HEAD }}>
      {state?.more ? (
        <button type="button" className="button" disabled={state.loading} onClick={() => void earlier(session)}>
          {state.waiting ? "Reading earlier messages…" : "Show earlier messages"}
        </button>
      ) : state && state.items.length > 0 ? (
        <span className="chat-start">{start}</span>
      ) : null}
    </div>
  );
}

/**
 * `session` is whose rows the store keeps; `rowsOf`, when they are another session's rows kept
 * under a view's own id (a skill's turn, Phase 7b.3), is the session they act on: their payloads,
 * their expanded state and the sheets they open. `start` heads the first row.
 */
export function Transcript({
  session,
  root,
  rowsOf,
  start = "The start of this session",
}: {
  session: string;
  root: string | null;
  rowsOf?: string;
  start?: string;
}) {
  const rowSession = rowsOf ?? session;
  const state = useHive((s) => s.sessions[session]);
  const live = useHive((s) => s.live[session]);
  const overlay = useHive((s) => s.overlays[session]);
  const earlier = useHive((s) => s.earlier);
  const scroller = useRef<HTMLDivElement>(null);
  const items = state?.items;
  const shown = useMemo(() => rows(items ?? []), [items]);
  const extra = useMemo(() => liveRows(live, overlay, items ?? []), [live, overlay, items]);
  const lines = useMemo(() => (extra.length > 0 ? [...shown, ...extra] : shown), [shown, extra]);

  const virtualizer = useVirtualizer({
    count: lines.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => 96,
    overscan: 8,
    getItemKey: (i) => keyOf(lines[i]!),
    scrollMargin: HEAD,
    // A chat: rows added above keep the row in view where it was, and a reader at the bottom
    // stays there as rows are added or grow.
    anchorTo: "end",
    followOnAppend: true,
    scrollEndThreshold: PINNED_WITHIN,
  });

  // Where to start once there are rows: where the reader left this session, else the bottom.
  const placed = useRef(false);
  useLayoutEffect(() => {
    if (placed.current || lines.length === 0) return;
    placed.current = true;
    const saved = useHive.getState().places[session];
    const index = saved?.anchor ? lines.findIndex((line) => keyOf(line) === saved.anchor) : -1;
    if (saved && !saved.pinned && index >= 0) virtualizer.scrollToIndex(index, { align: "start" });
    else virtualizer.scrollToEnd();
  }, [lines, session, virtualizer]);

  // The place is noted as the reader scrolls and kept when another tab shows.
  const place = useRef<Place>({ pinned: true, anchor: null });
  useEffect(() => () => useHive.getState().setPlace(session, place.current), [session]);

  // A reader at the bottom stays there as the rows at the end change: following on append
  // misses a row on its way replaced by the one read from the transcript, and a reply growing
  // as it streams. Earlier rows added above are left to the anchoring.
  const first = lines.length > 0 ? keyOf(lines[0]!) : null;
  const firstSeen = useRef<string | null>(null);
  useLayoutEffect(() => {
    const prepended = firstSeen.current !== null && first !== firstSeen.current;
    firstSeen.current = first;
    if (placed.current && !prepended && place.current.pinned) virtualizer.scrollToEnd();
  }, [lines, first, virtualizer]);

  // And when the view itself changes size with no row changed: the terminal dock opening, the
  // working line or a notice above the composer, the composer or the window resized. No scroll
  // event fires, so nothing above sees it.
  useEffect(() => {
    const el = scroller.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (place.current.pinned) virtualizer.scrollToEnd();
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [virtualizer]);

  const onScroll = () => {
    const el = scroller.current;
    if (!el) return;
    const top = virtualizer.getVirtualItems().find((v) => v.end > el.scrollTop);
    // Read from the element: this handler runs before the virtualizer's own, whose offset is
    // still the one from the scroll event before.
    const pinned = el.scrollHeight - el.clientHeight - el.scrollTop <= PINNED_WITHIN;
    place.current = { pinned, anchor: top ? String(top.key) : null };
    if (el.scrollTop < EARLIER_AT && state?.more && !state.loading && state.items.length > 0) {
      void earlier(session);
    }
  };

  return (
    <div ref={scroller} className="chat-scroll" onScroll={onScroll} aria-label="Conversation" role="region">
      <Head session={session} start={start} />
      <div className="chat-list" data-count={lines.length} style={{ height: virtualizer.getTotalSize() }}>
        {virtualizer.getVirtualItems().map((v) => (
          <div
            key={v.key}
            data-index={v.index}
            data-key={v.key}
            ref={virtualizer.measureElement}
            className="chat-line"
            style={{ transform: `translateY(${v.start - HEAD}px)` }}
          >
            <LineView session={rowSession} line={lines[v.index]!} root={root} />
          </div>
        ))}
      </div>
    </div>
  );
}
