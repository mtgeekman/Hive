// A session's tool calls (Phase 7b.2), in the sheet over the conversation: a table, each tool's
// totals over the calls, and a timeline, where calls made together sit in lanes one above
// another. Core lists the calls slim, as far as the session has been read; a call opens in the
// inspector, whose Back returns here.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useNow } from "../clock";
import type { CallRecord } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { type CallsView, useHive } from "../store";
import { axis, drawnNear, lanes, layoutOf, type Placed, type Stretch, stillRunning, took, totals } from "./calls";
import { duration, span } from "./format";
import { callName } from "./Inspector";

/** Calls the table lists at first, newest first, and each "Show more" adds. */
export const CALLS_SHOWN = 200;
/** The timeline's pixels a second, from zoomed out to zoomed in. */
const ZOOMS = [2, 10, 50] as const;
/** The widest a pause with no call running is drawn, in pixels. */
const GAP_PX = 40;
const LANE_PX = 24;
/** How often an expanded subagent still running is read again, in milliseconds (7b.45 re-review). */
const SUB_REREAD_MS = 2000;

/** The width of an Agent bar's expand button, drawn just before the bar (7b.45). */
const EXPAND_PX = 14;

/** Pixels from the timeline's end that still count as "at the end". */
const AT_END_WITHIN = 8;
/** The narrowest a bar is drawn, in pixels. */
const BAR_MIN = 3;

function outcome(call: CallRecord): string {
  if (call.failed) return "failed";
  return call.ended === null ? "no result" : "done";
}

/** Whether a call is one the table's filter bar lets through (Phase 7b.3). */
export function passes(call: CallRecord, tool: string | null, failedOnly: boolean, query: string): boolean {
  if (tool !== null && call.name !== tool) return false;
  if (failedOnly && !call.failed) return false;
  const words = query.trim().toLowerCase();
  if (words === "") return true;
  return [call.subject, call.error, call.name].some((text) => text?.toLowerCase().includes(words));
}

function CallTable({ calls, open }: { calls: CallRecord[]; open: (call: CallRecord) => void }) {
  const [tool, setToolOnly] = useState<string | null>(null);
  const [failedOnly, setFailedOnly] = useState(false);
  const [query, setQuery] = useState("");
  const [shown, setShown] = useState(CALLS_SHOWN);
  const all = useMemo(() => totals(calls), [calls]);
  const listed = useMemo(
    () => calls.filter((c) => passes(c, tool, failedOnly, query)).reverse(),
    [calls, tool, failedOnly, query],
  );
  // Each change of the filter starts the list from its newest calls again.
  const setTool = (next: string | null) => {
    setToolOnly(next);
    setShown(CALLS_SHOWN);
  };
  return (
    <>
      <table className="calls-table" aria-label="Calls per tool">
        <thead>
          <tr>
            <th>Tool</th>
            <th>Calls</th>
            <th>Failed</th>
            <th>Time</th>
          </tr>
        </thead>
        <tbody>
          {all.map((t) => (
            <tr key={t.name} className={t.name === tool ? "chosen" : ""}>
              <td>
                <button
                  type="button"
                  className="calls-filter mono"
                  aria-pressed={t.name === tool}
                  onClick={() => setTool(t.name === tool ? null : t.name)}
                >
                  {callName(t.name)}
                </button>
              </td>
              <td className="mono">{t.calls}</td>
              <td className="mono">{t.failed || ""}</td>
              <td className="mono">{span(t.seconds)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <div className="calls-bar" role="group" aria-label="Filter the calls">
        <select aria-label="Tool" value={tool ?? ""} onChange={(e) => setTool(e.target.value === "" ? null : e.target.value)}>
          <option value="">Every tool</option>
          {all.map((t) => (
            <option key={t.name} value={t.name}>
              {callName(t.name)}
            </option>
          ))}
        </select>
        <label className="calls-failed">
          <input
            type="checkbox"
            checked={failedOnly}
            onChange={(e) => {
              setFailedOnly(e.target.checked);
              setShown(CALLS_SHOWN);
            }}
          />
          Failed only
        </label>
        <input
          type="search"
          className="calls-search"
          aria-label="Search the calls"
          placeholder="Search commands and errors"
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setShown(CALLS_SHOWN);
          }}
        />
      </div>
      <p className="sheet-note">
        {listed.length} {listed.length === 1 ? "call" : "calls"}
        {tool === null ? "" : ` to ${callName(tool)}`}
        {failedOnly ? " that failed" : ""}
        {query.trim() === "" ? "" : ` matching “${query.trim()}”`}, the newest first
      </p>
      <table className="calls-table calls-list" aria-label="Calls">
        <thead>
          <tr>
            <th>Started</th>
            <th>Tool</th>
            <th>Took</th>
            <th>Outcome</th>
          </tr>
        </thead>
        <tbody>
          {listed.slice(0, shown).map((call) => (
            <tr key={call.id} className={call.failed ? "failed" : ""}>
              <td className="mono">{call.started ? new Date(call.started).toLocaleTimeString() : ""}</td>
              <td>
                <button type="button" className="calls-open" onClick={() => open(call)}>
                  <span className="mono">{callName(call.name)}</span> <span className="calls-subject">{call.subject ?? ""}</span>
                </button>
                {call.error !== null && <div className="calls-error mono">{call.error}</div>}
              </td>
              <td className="mono">{duration(call.started, call.ended) ?? ""}</td>
              <td className="mono">{outcome(call)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {listed.length > shown && (
        <button type="button" className="tool-more" onClick={() => setShown(shown + CALLS_SHOWN)}>
          Show {Math.min(CALLS_SHOWN, listed.length - shown)} more
        </button>
      )}
    </>
  );
}

/**
 * A subagent's calls on the timeline (7b.45, t547, the user's choice A of 2026-12-04): read when
 * its Agent bar is expanded, from its own transcript (a Claude subagent's, a Codex child thread);
 * its id there, to open a call; or why it could not be read.
 */
type Expanded = { view: string; calls: CallRecord[] } | "reading" | { failed: string };

/** A bar's place: the session's own call, or a subagent's under the session's lanes. */
type Bar = { p: Placed; key: string; sub: boolean; view: string | null };

/** An Antigravity helper's call: agy reports it on the session's own stream, its id prefixed by the helper's (probe a15). */
function helperCall(call: CallRecord): boolean {
  return call.id.includes(":");
}

function Timeline({ session, calls, since, open }: { session: string; calls: CallRecord[]; since: number | null; open: (call: CallRecord) => void }) {
  const openSheet = useHive((s) => s.openSheet);
  const openAgent = useHive((s) => s.openAgent);
  const followSession = useHive((s) => s.followSession);
  const [expanded, setExpanded] = useState<Record<string, Expanded>>({});
  const expandedRef = useRef(expanded);
  expandedRef.current = expanded;
  // Each read of an agent's calls takes a ticket; a reply holding an older one than the newest
  // taken is stale.
  const asked = useRef(0);
  const newestTaken = useRef<Record<string, number>>({});
  const toggle = (agent: string) => {
    // A collapse outdates every read on its way.
    const ask = ++asked.current;
    newestTaken.current[agent] = ask;
    if (expanded[agent]) {
      const { [agent]: _gone, ...rest } = expanded;
      void _gone;
      setExpanded(rest);
      return;
    }
    setExpanded((was) => ({ ...was, [agent]: "reading" }));
    openAgent(session, agent)
      .then(async (view) => ({ view, calls: await ipc().toolCalls(view) }))
      .then(
        (read) => {
          if (ask < (newestTaken.current[agent] ?? 0)) return;
          setExpanded((was) => (was[agent] ? { ...was, [agent]: read } : was));
        },
        (e: unknown) => setExpanded((was) => (was[agent] ? { ...was, [agent]: { failed: errorText(e) } } : was)),
      );
  };
  // The zoom last picked, remembered across restarts (Phase 7b.3); one the timeline does not
  // offer is ignored.
  const saved = useHive((s) => s.settings?.timelineZoom ?? null);
  const setZoom = useHive((s) => s.setTimelineZoom);
  const zoom: number = ZOOMS.find((z) => z === saved) ?? ZOOMS[1];
  // An expanded subagent's calls are read again as the session's are (7b.45 review finding 5), and
  // every few seconds while its Agent call runs, since a foreground subagent's session writes
  // nothing while it works (re-review; third round B). Its transcript is followed first, which
  // reads what it wrote since: core's calls are as last read (third round A). A reply older than
  // the newest taken, or asked before a collapse, is dropped (third round C).
  const readAgain = useCallback(() => {
    for (const [agent, read] of Object.entries(expandedRef.current)) {
      if (typeof read !== "object" || "failed" in read) continue;
      const ask = ++asked.current;
      void followSession(read.view)
        .then(() => ipc().toolCalls(read.view))
        .then(
          (again) => {
            if (ask < (newestTaken.current[agent] ?? 0)) return;
            newestTaken.current[agent] = ask;
            setExpanded((was) => (was[agent] && typeof was[agent] === "object" && !("failed" in was[agent]) ? { ...was, [agent]: { view: read.view, calls: again } } : was));
          },
          () => undefined,
        );
    }
  }, [followSession]);
  useEffect(readAgain, [calls, readAgain]);
  const subRunning = calls.some((c) => c.ended === null && expanded[c.id] !== undefined && stillRunning(c.started, since));
  useEffect(() => {
    if (!subRunning) return;
    const timer = setInterval(readAgain, SUB_REREAD_MS);
    return () => clearInterval(timer);
  }, [subRunning, readAgain]);
  // Only a running call's bar runs to now, so only then is it all drawn anew each second (item 69);
  // an expanded subagent's calls count too.
  const subCalls = Object.values(expanded).flatMap((e) => (typeof e === "object" && !("failed" in e) ? e.calls : []));
  const running = [...calls, ...subCalls].some((call) => call.ended === null && stillRunning(call.started, since));
  const ticked = useNow(running ? 1000 : 60_000);
  const now = running ? ticked : 0;
  const own = useMemo(() => lanes(calls, now, since), [calls, now, since]);
  // The session's lanes, then each expanded subagent's under them, in the order the subagents began.
  const placedBars = useMemo(() => {
    const out: Bar[] = own.map((p) => ({ p, key: p.call.id, sub: helperCall(p.call), view: null }));
    let base = own.reduce((most, p) => Math.max(most, p.lane + 1), 0);
    for (const p of own) {
      const read = expanded[p.call.id];
      if (!read || read === "reading" || "failed" in read) continue;
      const mine = lanes(read.calls, now, since);
      for (const q of mine) out.push({ p: { ...q, lane: q.lane + base }, key: `${p.call.id}/${q.call.id}`, sub: true, view: read.view });
      base += mine.reduce((most, q) => Math.max(most, q.lane + 1), 0);
    }
    return out;
  }, [own, expanded, now, since]);
  const placed = useMemo(() => placedBars.map((b) => b.p), [placedBars]);
  const { x, timeAt, width, gaps } = useMemo(() => axis(placed, zoom, GAP_PX), [placed, zoom]);
  const rows = placed.reduce((most, p) => Math.max(most, p.lane + 1), 0);
  const bars = useMemo(
    () =>
      placedBars.map((b) => {
        const left = x(b.p.start);
        return { ...b, left, width: Math.max(x(b.p.end) - left, BAR_MIN) };
      }),
    [placedBars, x],
  );
  const problems = Object.values(expanded).filter((e): e is { failed: string } => typeof e === "object" && "failed" in e);
  // It opens at its newest end and stays there as it grows or the zoom changes, as the
  // conversation does, until the reader scrolls away. Then a place stays as the calls are read
  // again, and a change of zoom keeps the moment in the middle of the view there.
  const field = useRef<HTMLDivElement>(null);
  const atEnd = useRef(true);
  const middle = useRef<number | null>(null);
  // Only the bars near the view are drawn, so a session's thousands of calls cost what its view
  // holds (item 98). None until the view is measured: the field has its width without them.
  const [drawn, setDrawn] = useState<Stretch | null>(null);
  // The bar with focus stays drawn wherever the view goes, or the focus would leave with it (item 128).
  const [focused, setFocused] = useState<string | null>(null);
  const measure = (el: HTMLElement) => {
    const [left, view] = [el.scrollLeft, el.clientWidth];
    setDrawn((now) => drawnNear(now, left, view));
  };
  useLayoutEffect(() => {
    const el = field.current;
    if (!el) return;
    if (atEnd.current) el.scrollLeft = el.scrollWidth;
    else if (middle.current !== null) el.scrollLeft = x(middle.current) - el.clientWidth / 2;
    middle.current = null;
    measure(el);
  }, [x, width]);
  // A wider view (the window, the preview's divider) may show past what is drawn; scrolling says
  // nothing of it.
  const hasField = placed.length > 0;
  useEffect(() => {
    const el = field.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => measure(el));
    observer.observe(el);
    return () => observer.disconnect();
  }, [hasField]);
  const zoomTo = (z: number) => {
    const el = field.current;
    if (el && z !== zoom && !atEnd.current) middle.current = timeAt(el.scrollLeft + el.clientWidth / 2);
    setZoom(z);
  };
  if (placed.length === 0) return <p className="sheet-empty">No call has a time to draw.</p>;
  return (
    <>
      <div className="timeline-tools">
        <span className="sheet-note">
          {placed.length} calls in {rows} {rows === 1 ? "lane" : "lanes"}; a pause past {GAP_PX / zoom}s is drawn short
          {problems.map((p) => ` · A subagent's calls could not be read: ${p.failed}`).join("")}
        </span>
        {ZOOMS.map((z) => (
          <button key={z} type="button" className="button bare" aria-pressed={z === zoom} onClick={() => zoomTo(z)}>
            {z} px/s
          </button>
        ))}
      </div>
      <div
        ref={field}
        className="timeline"
        role="group"
        aria-label="Timeline"
        onScroll={(e) => {
          const el = e.currentTarget;
          atEnd.current = el.scrollWidth - el.clientWidth - el.scrollLeft <= AT_END_WITHIN;
          measure(el);
        }}
      >
        <div className="timeline-field" style={{ width: Math.max(width, 1) + 8, height: rows * LANE_PX }}>
          {gaps
            .filter((g) => drawn !== null && g.x + GAP_PX >= drawn.from && g.x <= drawn.to)
            .map((g) => (
              <span key={g.x} className="timeline-gap" style={{ left: g.x + GAP_PX / 2 }} title={`${span(g.seconds)} with no call running`} />
            ))}
          {bars.filter((b) => b.key === focused || (drawn !== null && b.left + b.width >= drawn.from && b.left <= drawn.to)).map(({ p, key, sub, view, left, width: wide }) => {
            const ms = took(p.call.started, p.call.ended);
            const outcome = ms !== null ? span(ms / 1000) : stillRunning(p.call.started, since) ? "running" : "no result";
            const label = `${sub ? "Subagent: " : ""}${callName(p.call.name)}${p.call.subject ? ` ${p.call.subject}` : ""}, ${outcome}`;
            const agent = !sub && p.call.job === "agent";
            const shown = agent ? expanded[p.call.id] : undefined;
            return (
              <span key={key}>
                <button
                  type="button"
                  className={`timeline-bar ${layoutOf(p.call.name)}${sub ? " sub" : ""}${p.call.failed ? " failed" : ""}${p.call.ended === null ? " open" : ""}`}
                  style={{ left, top: p.lane * LANE_PX, width: wide }}
                  title={label}
                  aria-label={label}
                  onClick={() => (view ? openSheet({ session: view, kind: "call", call: p.call.id, name: p.call.name, back: null }) : open(p.call))}
                  onFocus={() => setFocused(key)}
                  onBlur={() => setFocused((was) => (was === key ? null : was))}
                >
                  {callName(p.call.name)}
                </button>
                {agent && (
                  <button
                    type="button"
                    className="timeline-expand"
                    style={{ left: Math.max(0, left - EXPAND_PX), top: p.lane * LANE_PX }}
                    aria-label={shown ? "Hide the subagent's calls" : "Show the subagent's calls"}
                    aria-expanded={!!shown}
                    title={shown === "reading" ? "Reading the subagent's calls" : shown ? "Hide the subagent's calls" : "Show the subagent's calls"}
                    onClick={() => toggle(p.call.id)}
                  >
                    {shown ? "\u25BE" : "\u25B8"}
                  </button>
                )}
              </span>
            );
          })}
        </div>
      </div>
    </>
  );
}

/** The session's calls, read again as it grows. */
export function Calls({ session, view }: { session: string; view: CallsView }) {
  const items = useHive((s) => s.sessions[session]?.items);
  const openSheet = useHive((s) => s.openSheet);
  // When the turn now working began; `null` while none works.
  const since = useHive((s) => {
    const turn = s.live[session]?.turn;
    return turn?.kind === "working" ? turn.sinceMs : null;
  });
  const [calls, setCalls] = useState<CallRecord[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    ipc()
      .toolCalls(session)
      .then(
        (read) => {
          if (!current) return;
          setCalls(read);
          setProblem(null);
        },
        (e: unknown) => {
          if (current) setProblem(errorText(e));
        },
      );
    return () => {
      current = false;
    };
  }, [session, items]);
  const open = (call: CallRecord) => openSheet({ session, kind: "call", call: call.id, name: call.name, back: view });
  return (
    <div className="sheet-body calls">
      <div className="calls-views" role="tablist" aria-label="Show the calls as">
        {(["table", "timeline"] as const).map((v) => (
          <button key={v} type="button" role="tab" aria-selected={v === view} className="button bare" onClick={() => openSheet({ session, kind: "calls", view: v })}>
            {v === "table" ? "Table" : "Timeline"}
          </button>
        ))}
      </div>
      {problem && calls === null ? (
        <p className="sheet-empty">Hive could not read the calls: {problem}</p>
      ) : calls === null ? (
        <p className="sheet-empty">Reading the calls…</p>
      ) : calls.length === 0 ? (
        <p className="sheet-empty">No tool calls in what has been read of the session.</p>
      ) : view === "table" ? (
        <CallTable calls={calls} open={open} />
      ) : (
        <Timeline session={session} calls={calls} since={since} open={open} />
      )}
    </div>
  );
}
