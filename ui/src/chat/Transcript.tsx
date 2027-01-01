// The conversation, virtualized (P2: TanStack Virtual, ratified at the Phase 5 open): only the
// rows near the viewport are in the DOM, each measured as it renders. It opens at the newest row
// and stays there while the reader is at the bottom; when earlier rows are added above, the row
// the reader was looking at stays where it was. Each session's place is kept while another tab
// shows. A live session's rows follow the transcript's: a message on its way, the reply being
// written, a permission card (Phase 5b). A search's current match is scrolled to, loading what
// lies between when it is far above; the rows with matches are marked, and the words found in the
// rows drawn are highlighted (Phase 7b.4).

import { type Rect, useVirtualizer, type VirtualItem } from "@tanstack/react-virtual";
import { memo, useEffect, useLayoutEffect, useMemo, useRef } from "react";
import { type Place, rowKey, sourceKey, useHive } from "../store";
import { BackgroundRow, hiveKey, ItemRow } from "./ItemRow";
import { foldRows, rowHolding, rowOfMatch } from "./folds";
import { chatLook } from "./look";
import { CardRow, ElicitationRow, ProposalRow, SentRow, SiteRow, AgentCardRow, StreamingRow } from "./LiveRows";
import { liveRows, type Row, rows } from "./rows";
import { FoldRow } from "./ToolFold";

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

/**
 * Each session's rows as last measured, and the list's size, kept while another view shows: a
 * transcript opened again lays its rows out at their sizes from its first render, so measuring
 * them finds nothing changed and draws nothing again. Without them a switch into a session drew
 * its rows twice, the second time synchronously in the commit (7b.40, the switch's budget).
 */
const measured = new Map<string, { items: VirtualItem[]; rect: Rect | null }>();
/** How many sessions' measures are kept, the oldest let go first. */
export const MEASURED_KEPT = 64;
/** Keeps a session's measures, newest last; past [MEASURED_KEPT] the oldest goes. Its sessions, oldest first. */
export function keep(session: string, items: VirtualItem[], rect: Rect | null = null): string[] {
  measured.delete(session);
  measured.set(session, { items, rect });
  if (measured.size > MEASURED_KEPT) measured.delete(measured.keys().next().value!);
  return [...measured.keys()];
}

function keyOf(line: Row): string {
  if (line.kind !== "item") return line.id;
  // A later piece of a reply folding split has a key of its own (7b.51).
  return line.part && line.part.from > 0 ? `${line.item.id}#${line.part.from}` : line.item.id;
}

/** The row keyed `key`, or the one now holding what it showed. */
function rowAt(lines: Row[], key: string): number {
  const at = lines.findIndex((line) => keyOf(line) === key);
  return at >= 0 ? at : rowHolding(lines, key);
}

/** Where a row is in the file: its item's offset, a folded run's first; a live row is last. */
function posOf(line: Row): number {
  if (line.kind === "item") return line.item.pos;
  if ("items" in line) return line.items[0]?.pos ?? Number.MAX_SAFE_INTEGER;
  return Number.MAX_SAFE_INTEGER;
}

/** The items a row shows: its own, or a folded run's; an open group's have rows of their own. */
function itemsOf(line: Row): string[] {
  if (line.kind === "fold" && line.open) return [];
  return line.kind === "item" ? [line.item.id] : "items" in line ? line.items.map((i) => i.id) : [];
}

/** The highlights of a search's words in the rows drawn (the CSS Custom Highlight API). */
const FOUND = "hive-search";
const FOUND_HERE = "hive-search-current";

/**
 * Where `words` are in the text under `el` without regard to case, as ranges. Found in the text
 * as it is (a case-blind pattern), never in a lowercased copy, whose offsets differ where a
 * character's lowercase is longer (review RV1).
 */
function rangesIn(el: Element, words: string): Range[] {
  const pattern = new RegExp(words.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "giu");
  const ranges: Range[] = [];
  const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    for (const found of (node.nodeValue ?? "").matchAll(pattern)) {
      const range = document.createRange();
      range.setStart(node, found.index);
      range.setEnd(node, found.index + found[0].length);
      ranges.push(range);
    }
  }
  return ranges;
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
      return <ItemRow session={session} item={line.item} root={root} {...line.part} />;
    case "fold":
      return <FoldRow session={session} line={line} />;
    case "abandoned":
      return <Abandoned session={session} line={line} root={root} />;
    case "background":
      return <BackgroundRow session={session} id={line.id} items={line.items} />;
    case "sent":
      return <SentRow session={session} prompt={line.prompt} />;
    case "streaming":
      return <StreamingRow session={session} blocks={line.blocks} />;
    case "card":
      return <CardRow session={session} card={line.card} />;
    case "site":
      return <SiteRow session={session} card={line.card} />;
    case "proposal":
      return <ProposalRow session={session} card={line.card} />;
    case "elicitation":
      return <ElicitationRow session={session} card={line.card} />;
    case "agent":
      return <AgentCardRow session={session} card={line.card} />;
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
        <span className="chat-start" title={start}>
          {start}
        </span>
      ) : null}
    </div>
  );
}

/**
 * `session` is whose rows the store keeps; `rowsOf`, when they are another session's rows kept
 * under a view's own id (a skill's turn, Phase 7b.3), is the session they act on: their payloads,
 * their expanded state and the sheets they open. `start` heads the first row. `folds`: a run of
 * tool calls folds to one line (7b.51), as the switch by the message box says.
 */
export function Transcript({
  session,
  root,
  rowsOf,
  start = "The start of this session",
  folds = false,
}: {
  session: string;
  root: string | null;
  rowsOf?: string;
  start?: string;
  folds?: boolean;
}) {
  const rowSession = rowsOf ?? session;
  const state = useHive((s) => s.sessions[session]);
  // A search is of the session's own conversation, never of rows another view keeps.
  const search = useHive((s) => (rowsOf === undefined && s.search?.session === session ? s.search : null));
  const reach = useHive((s) => s.reach);
  const setTop = useHive((s) => s.setTop);
  // A jump to a message of the user's (Phase 7b.7, item 45): the session's own view only.
  const jump = useHive((s) => (rowsOf === undefined && s.jump?.session === session ? s.jump : null));
  const jumpDone = useHive((s) => s.jumpDone);
  const setExpanded = useHive((s) => s.setExpanded);
  // A row opened or closed shows more text or less: the highlights are drawn again (re-review RR2).
  const expanded = useHive((s) => s.expanded);
  const live = useHive((s) => s.live[session]);
  // The settings page's font, size and background (Phase 7b.5), for this conversation alone.
  const settings = useHive((s) => s.settings);
  const look = useMemo(() => chatLook(settings), [settings]);
  const overlay = useHive((s) => s.overlays[session]);
  const earlier = useHive((s) => s.earlier);
  const scroller = useRef<HTMLDivElement>(null);
  const items = state?.items;
  const working = folds && live?.turn.kind === "working";
  const plain = useMemo(() => rows(items ?? []), [items]);
  const shown = useMemo(
    () => (folds ? foldRows(plain, (id) => expanded[rowKey(rowSession, id)], working) : plain),
    [plain, folds, expanded, working, rowSession],
  );
  const before = state?.sentBefore;
  const extra = useMemo(() => liveRows(live, overlay, items ?? [], before), [live, overlay, items, before]);
  const lines = useMemo(() => (extra.length > 0 ? [...shown, ...extra] : shown), [shown, extra]);

  // Its functions are not safe to memoize, and React Compiler is not used here, so nothing does.
  // eslint-disable-next-line react-hooks/incompatible-library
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
    initialMeasurementsCache: measured.get(session)?.items ?? [],
    // The session's own: another transcript (a sheet's, a side pane's) has another size (review).
    initialRect: measured.get(session)?.rect ?? undefined,
  });
  // The measures and the size, kept as the transcript goes (see `measured`).
  useEffect(
    () => () => {
      keep(session, virtualizer.takeSnapshot(), virtualizer.scrollRect);
    },
    [session, virtualizer],
  );

  // Where to start once there are rows: where the reader left this session, else the bottom.
  const placed = useRef(false);
  useLayoutEffect(() => {
    if (placed.current || lines.length === 0) return;
    placed.current = true;
    const saved = useHive.getState().places[session];
    const index = saved?.anchor ? rowAt(lines, saved.anchor) : -1;
    if (saved && !saved.pinned && index >= 0) virtualizer.scrollToIndex(index, { align: "start" });
    else virtualizer.scrollToEnd();
  }, [lines, session, virtualizer]);

  // The place is noted as the reader scrolls and kept when another tab shows.
  const place = useRef<Place>({ pinned: true, anchor: null });
  useEffect(() => () => useHive.getState().setPlace(session, place.current), [session]);

  // A reader at the bottom stays there as the rows at the end change: following on append
  // misses a row on its way replaced by the one read from the transcript, and a reply growing
  // as it streams. Earlier rows added above are left to the anchoring.
  // By the first item, not its row: a call that makes the first rows a group adds nothing above.
  const first = items?.[0]?.id ?? (lines.length > 0 ? keyOf(lines[0]!) : null);
  const firstSeen = useRef<string | null>(null);
  useLayoutEffect(() => {
    const prepended = firstSeen.current !== null && first !== firstSeen.current;
    firstSeen.current = first;
    if (placed.current && !prepended && place.current.pinned) virtualizer.scrollToEnd();
  }, [lines, first, virtualizer]);

  // Folded or shown again by the switch, the row the reader was at stays at the top.
  const foldsWere = useRef(folds);
  useLayoutEffect(() => {
    if (foldsWere.current === folds) return;
    foldsWere.current = folds;
    const { pinned, anchor } = place.current;
    const index = pinned || anchor === null ? -1 : rowAt(lines, anchor);
    if (index >= 0) virtualizer.scrollToIndex(index, { align: "start" });
  }, [folds, lines, virtualizer]);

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

  // A search's current match: its page loaded if it is above the items shown, then its row
  // scrolled to the middle once it is there (a folded run holding it opened), once each.
  const hits = search?.hits;
  const hit = search && search.current >= 0 ? search.hits[search.current] : undefined;
  const hitKey = hit && search ? `${search.query}|${search.current}|${hit.item}` : null;
  const hitPos = hit?.pos;
  useEffect(() => {
    if (hitPos !== undefined) void reach(session, hitPos);
  }, [hitKey, hitPos, reach, session]);
  // A match past a command output's cut: that output opened whole, as its Show all does (item 214).
  const loadPayload = useHive((s) => s.loadPayload);
  const hitWhole = hit?.whole ?? null;
  const wholeState = useHive((s) => (hitWhole ? s.payloads[sourceKey(session, hitWhole)]?.state : undefined));
  useEffect(() => {
    if (hitWhole) loadPayload(session, hitWhole);
  }, [hitKey, hitWhole, loadPayload, session]);
  const jumped = useRef<string | null>(null);
  const hitItem = hit?.item;
  const words = search?.query ?? "";
  useLayoutEffect(() => {
    // Closed, the next search goes to its match even with the same words (review RV5).
    if (hitKey === null) jumped.current = null;
    if (hitKey === null || hitItem === undefined || jumped.current === hitKey) return;
    const index = rowOfMatch(lines, hitItem, words);
    if (index < 0) return;
    const line = lines[index]!;
    // A match in a folded group opens it; its own row is there on the next pass.
    if (line.kind === "fold") return setExpanded(rowKey(rowSession, line.id), true);
    jumped.current = hitKey;
    if ("items" in line) setExpanded(rowKey(rowSession, line.id), true);
    // And so is a message of Hive's, which shows one line until then.
    if (line.kind === "item" && line.item.body.kind === "prompt" && line.item.body.told)
      setExpanded(hiveKey(rowSession, line.item.body.source ?? line.item.id), true);
    virtualizer.scrollToIndex(index, { align: "center" });
  }, [hitKey, hitItem, words, lines, virtualizer, setExpanded, rowSession]);
  const found = useMemo(() => new Set((hits ?? []).map((h) => h.item)), [hits]);

  // A jump to a message of the user's: its row put at the top once it is there, then the jump is
  // taken, so a transcript shown again later does not go there again (review F1). Its page was
  // loaded before the jump was asked.
  useLayoutEffect(() => {
    if (!jump) return;
    const index = lines.findIndex((line) => itemsOf(line).includes(jump.item));
    if (index < 0) return;
    virtualizer.scrollToIndex(index, { align: "start" });
    jumpDone(jump.serial);
  }, [jump, lines, virtualizer, jumpDone]);

  // The words found, highlighted in the rows drawn, the current match's row apart; drawn again
  // when the words, the match, the rows drawn, their items or what they show open change (review
  // RV12). The
  // highlights are the window's: only the transcript that drew them takes them away, so another
  // one (the sheet's) leaves them be (review RV4).
  const query = search?.query ?? "";
  const drawnRows = virtualizer
    .getVirtualItems()
    .map((v) => v.key)
    .join("|");
  const drew = useRef(false);
  const wholeScrolled = useRef<string | null>(null);
  useEffect(() => {
    const registry = typeof CSS !== "undefined" ? CSS.highlights : undefined;
    const el = scroller.current;
    if (!registry || typeof Highlight === "undefined" || !el) return;
    if (!query) {
      if (drew.current) {
        registry.delete(FOUND);
        registry.delete(FOUND_HERE);
        drew.current = false;
      }
      return;
    }
    const all: Range[] = [];
    const here: Range[] = [];
    for (const row of el.querySelectorAll(".chat-line")) (row.classList.contains("search-current") ? here : all).push(...rangesIn(row, query));
    registry.set(FOUND, new Highlight(...all));
    registry.set(FOUND_HERE, new Highlight(...here));
    drew.current = true;
    // Opened whole for a match past its cut, the output may run far below its row's middle: the
    // match itself is brought there, once (item 214).
    if (wholeState === "done" && hitKey !== null && wholeScrolled.current !== hitKey && here.length > 0) {
      wholeScrolled.current = hitKey;
      const match = here.find((range) => range.toString().length > 0) ?? here[0]!;
      const at = match.getBoundingClientRect?.();
      const box = el.getBoundingClientRect();
      if (at) el.scrollTop += at.top - box.top - box.height / 2;
    }
  }, [query, hitItem, drawnRows, lines, expanded, wholeState, hitKey]);
  useEffect(
    () => () => {
      if (!drew.current || typeof CSS === "undefined" || !CSS.highlights) return;
      CSS.highlights.delete(FOUND);
      CSS.highlights.delete(FOUND_HERE);
    },
    [],
  );

  const onScroll = () => {
    const el = scroller.current;
    if (!el) return;
    // Read from the element: this handler runs before the virtualizer's own, whose offset and
    // rows drawn are still the ones from the scroll event before; the row at the offset is found
    // from the rows' measures, so a jump's row is the top at once (Phase 7b.7).
    const top = virtualizer.getVirtualItemForOffset(el.scrollTop);
    const pinned = el.scrollHeight - el.clientHeight - el.scrollTop <= PINNED_WITHIN;
    place.current = { pinned, anchor: top ? String(top.key) : null };
    // The row at the top, for the composer's Up and Down (Phase 7b.7): the session's own view.
    const topLine = top ? lines[top.index] : undefined;
    if (rowsOf === undefined && topLine) setTop(session, posOf(topLine));
    if (el.scrollTop < EARLIER_AT && state?.more && !state.loading && state.items.length > 0) {
      void earlier(session);
    }
  };

  return (
    <div ref={scroller} className="chat-scroll" style={look} onScroll={onScroll} aria-label="Conversation" role="region">
      <Head session={session} start={start} />
      <div className="chat-list" data-count={lines.length} style={{ height: virtualizer.getTotalSize() }}>
        {virtualizer.getVirtualItems().map((v) => {
          const line = lines[v.index]!;
          const ids = found.size > 0 ? itemsOf(line) : [];
          const mark = hitItem !== undefined && ids.includes(hitItem) ? " search-current" : ids.some((id) => found.has(id)) ? " search-found" : "";
          return (
            <div
              key={v.key}
              data-index={v.index}
              data-key={v.key}
              ref={virtualizer.measureElement}
              className={`chat-line${mark}`}
              style={{ transform: `translateY(${v.start - HEAD}px)` }}
            >
              <LineView session={rowSession} line={line} root={root} />
            </div>
          );
        })}
      </div>
    </div>
  );
}
