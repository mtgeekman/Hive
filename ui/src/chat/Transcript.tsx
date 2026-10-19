// The conversation, virtualized (P2: TanStack Virtual, ratified at the Phase 5 open): only the
// rows near the viewport are in the DOM, each measured as it renders. It opens at the newest row
// and stays there while the reader is at the bottom; when earlier rows are added above, the row
// the reader was looking at stays where it was. Each session's place is kept while another tab
// shows.

import { useVirtualizer } from "@tanstack/react-virtual";
import { memo, useEffect, useLayoutEffect, useMemo, useRef } from "react";
import { rowKey, useHive } from "../store";
import { ItemRow } from "./ItemRow";
import { type Row, rows } from "./rows";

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

/** Where the reader was in each session: at the bottom, or the row at the top of the view. */
type Place = { pinned: boolean; anchor: string | null };
const places = new Map<string, Place>();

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
  }
});

function Head({ session }: { session: string }) {
  const state = useHive((s) => s.sessions[session]);
  const earlier = useHive((s) => s.earlier);
  return (
    <div className="chat-head" style={{ height: HEAD }}>
      {state?.more ? (
        <button type="button" className="button" disabled={state.loading} onClick={() => void earlier(session)}>
          {state.waiting ? "Reading earlier messages…" : "Show earlier messages"}
        </button>
      ) : state && state.items.length > 0 ? (
        <span className="chat-start">The start of this session</span>
      ) : null}
    </div>
  );
}

export function Transcript({ session, root }: { session: string; root: string | null }) {
  const state = useHive((s) => s.sessions[session]);
  const earlier = useHive((s) => s.earlier);
  const scroller = useRef<HTMLDivElement>(null);
  const items = state?.items;
  const lines = useMemo(() => rows(items ?? []), [items]);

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
    const saved = places.get(session);
    const index = saved?.anchor ? lines.findIndex((line) => keyOf(line) === saved.anchor) : -1;
    if (saved && !saved.pinned && index >= 0) virtualizer.scrollToIndex(index, { align: "start" });
    else virtualizer.scrollToEnd();
  }, [lines, session, virtualizer]);

  // The place is noted as the reader scrolls and kept when another tab shows.
  const place = useRef<Place>({ pinned: true, anchor: null });
  useEffect(() => () => void places.set(session, place.current), [session]);

  const onScroll = () => {
    const el = scroller.current;
    if (!el) return;
    const top = virtualizer.getVirtualItems().find((v) => v.end > el.scrollTop);
    place.current = { pinned: virtualizer.isAtEnd(PINNED_WITHIN), anchor: top ? String(top.key) : null };
    if (el.scrollTop < EARLIER_AT && state?.more && !state.loading && state.items.length > 0) {
      void earlier(session);
    }
  };

  return (
    <div ref={scroller} className="chat-scroll" onScroll={onScroll} aria-label="Conversation" role="region">
      <Head session={session} />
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
            <LineView session={session} line={lines[v.index]!} root={root} />
          </div>
        ))}
      </div>
    </div>
  );
}
