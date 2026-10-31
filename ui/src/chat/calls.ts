// Tool call tracking (Phase 7b.2): the rules the inspector, the session's table of calls and its
// timeline share. Core lists a session's calls slim (`CallRecord`); these read them.

import type { CallRecord } from "../generated/core";

/** An MCP tool's server and tool, from its name (`mcp__server__tool`); `null` for another tool. */
export function mcpName(name: string): { server: string; tool: string } | null {
  const parts = /^mcp__(.+?)__(.+)$/.exec(name);
  return parts ? { server: parts[1]!, tool: parts[2]! } : null;
}

/**
 * How the inspector lays a call out (decided 2026-10-23): a shell, a file tool, a search or a
 * fetch, a subagent, rustwiki's own, any other MCP tool, or indented JSON for the rest.
 */
export type Layout = "shell" | "file" | "search" | "agent" | "rustwiki" | "mcp" | "other";

const LAYOUTS: Record<string, Layout> = {
  Bash: "shell",
  PowerShell: "shell",
  Monitor: "shell",
  Edit: "file",
  MultiEdit: "file",
  Write: "file",
  Read: "file",
  NotebookEdit: "file",
  Grep: "search",
  Glob: "search",
  WebFetch: "search",
  WebSearch: "search",
  Agent: "agent",
  Task: "agent",
};

export function layoutOf(name: string): Layout {
  const mcp = mcpName(name);
  if (mcp) return mcp.server === "rustwiki" ? "rustwiki" : "mcp";
  return LAYOUTS[name] ?? "other";
}

/** What a response holds, for the inspector to show it as such. */
export function shapeOf(text: string): "json" | "markdown" | "text" {
  const trimmed = text.trim();
  if (trimmed.startsWith("{") || trimmed.startsWith("[")) {
    try {
      JSON.parse(trimmed);
      return "json";
    } catch {
      // Not JSON after all: read on as text.
    }
  }
  const markdown = /^#{1,6}\s/m.test(text) || /^```/m.test(text) || /\*\*[^*\n]+\*\*/.test(text) || /^\s*[-*]\s\S/m.test(text);
  return markdown ? "markdown" : "text";
}

/** A page's YAML front matter as key and value lines, and the page after it. */
export function frontMatter(text: string): { fields: [string, string][]; body: string } {
  if (!text.startsWith("---\n")) return { fields: [], body: text };
  const end = text.indexOf("\n---\n", 3);
  if (end < 0) return { fields: [], body: text };
  const fields: [string, string][] = [];
  for (const line of text.slice(4, end).split("\n")) {
    const at = line.indexOf(": ");
    if (at > 0) fields.push([line.slice(0, at), line.slice(at + 2)]);
  }
  return { fields, body: text.slice(end + 5).replace(/^\n+/, "") };
}

/** Milliseconds from `started` to `ended`, or `null` without both. */
export function took(started: string | null, ended: string | null): number | null {
  if (!started || !ended) return null;
  const ms = Date.parse(ended) - Date.parse(started);
  return Number.isFinite(ms) ? Math.max(0, ms) : null;
}

export type Total = { name: string; calls: number; failed: number; seconds: number };

/** Each tool's calls, failures and seconds, the most called first. */
export function totals(calls: CallRecord[]): Total[] {
  const by = new Map<string, Total>();
  for (const call of calls) {
    const total = by.get(call.name) ?? { name: call.name, calls: 0, failed: 0, seconds: 0 };
    total.calls += 1;
    if (call.failed) total.failed += 1;
    total.seconds += (took(call.started, call.ended) ?? 0) / 1000;
    by.set(call.name, total);
  }
  return [...by.values()].sort((a, b) => b.calls - a.calls || a.name.localeCompare(b.name));
}

/** A call on the timeline: its lane, and when it began and ended in milliseconds. */
export type Placed = { call: CallRecord; lane: number; start: number; end: number };

/**
 * Whether a call with no result is still running: only when the session's turn now working began
 * before the call (`since`, its start in milliseconds; `null` while no turn works). A call from
 * before that turn never had its result written: its process ended mid-call (a Stop writes an
 * interrupted result, p24; a process killed writes none). One in a session live in another
 * window is not known to run, as its row says (review RV1, re-review RR1 and RR2).
 */
export function stillRunning(started: string | null, since: number | null): boolean {
  if (since === null || started === null) return false;
  const at = Date.parse(started);
  return Number.isFinite(at) && at >= since;
}

/**
 * The timeline's lanes: calls made together sit one above another, and each call takes the first
 * lane free at its start. A call with no result that is still running (`stillRunning`) runs to
 * `now`; any other is drawn where it began. One with no start is left out.
 */
export function lanes(calls: CallRecord[], now: number, since: number | null): Placed[] {
  const timed = calls
    .map((call) => {
      const start = call.started ? Date.parse(call.started) : NaN;
      const end = call.ended ? Date.parse(call.ended) : stillRunning(call.started, since) ? now : start;
      return { call, lane: 0, start, end: Math.max(start, end) };
    })
    .filter((p) => Number.isFinite(p.start) && Number.isFinite(p.end))
    .sort((a, b) => a.start - b.start);
  const ends: number[] = [];
  for (const placed of timed) {
    const free = ends.findIndex((end) => end <= placed.start);
    placed.lane = free < 0 ? ends.length : free;
    ends[placed.lane] = placed.end;
  }
  return timed;
}

/** A stretch with no call running, drawn shorter than its length. */
export type Gap = { x: number; seconds: number };

/**
 * Where a time sits on the timeline: `scale` pixels a second while any call runs and through a
 * short pause, and a pause longer than `gap` pixels' worth drawn `gap` wide, so a session's
 * hours of waiting do not push its calls apart.
 */
export function axis(
  placed: Placed[],
  scale: number,
  gap: number,
): { x: (ms: number) => number; timeAt: (px: number) => number; width: number; gaps: Gap[] } {
  // The busy stretches, merged, in order.
  const busy: [number, number][] = [];
  for (const p of [...placed].sort((a, b) => a.start - b.start)) {
    const last = busy[busy.length - 1];
    if (last && p.start <= last[1]) last[1] = Math.max(last[1], p.end);
    else busy.push([p.start, p.end]);
  }
  // Each stretch of time, idle or busy, with where it starts and how wide a second of it is.
  const segments: { t: number; x: number; rate: number }[] = [];
  const gaps: Gap[] = [];
  let x = 0;
  let t = busy[0]?.[0] ?? 0;
  for (const [start, end] of busy) {
    const idle = (start - t) / 1000;
    if (idle > 0) {
      const drawn = Math.min(idle * scale, gap);
      if (idle * scale > gap) gaps.push({ x, seconds: Math.round(idle) });
      segments.push({ t, x, rate: drawn / idle });
      x += drawn;
    }
    segments.push({ t: start, x, rate: scale });
    x += ((end - start) / 1000) * scale;
    t = end;
  }
  // The last stretch that begins at or before a place, else the first: both `t` and `x` only grow.
  const stretchAt = (begun: (s: (typeof segments)[number]) => boolean) => {
    let low = 0;
    let high = segments.length;
    while (low < high) {
      const middle = (low + high) >>> 1;
      if (begun(segments[middle]!)) low = middle + 1;
      else high = middle;
    }
    return segments[Math.max(low - 1, 0)];
  };
  const at = (ms: number) => {
    const segment = stretchAt((s) => s.t <= ms);
    return segment ? segment.x + ((ms - segment.t) / 1000) * segment.rate : 0;
  };
  const timeAt = (px: number) => {
    const segment = stretchAt((s) => s.x <= px);
    return segment ? segment.t + ((px - segment.x) / segment.rate) * 1000 : 0;
  };
  return { x: at, timeAt, width: x, gaps };
}

/** A stretch of the timeline, in pixels from its start. */
export type Stretch = { from: number; to: number };

/** All of the timeline, drawn when the view has no width: it is not laid out, so nothing is known of it. */
export const WHOLE: Stretch = { from: -Infinity, to: Infinity };

/**
 * What to draw around a view `width` wide at `left` (item 98): `drawn` while the view is still half
 * a view inside it, else a view past the view each way. So a scroll finds its bars there, and draws
 * anew only every half a view or so.
 */
export function drawnNear(drawn: Stretch | null, left: number, width: number): Stretch {
  if (width === 0) return WHOLE;
  if (drawn !== null && drawn !== WHOLE && left - width / 2 >= drawn.from && left + (width * 3) / 2 <= drawn.to) return drawn;
  return { from: left - width, to: left + width * 2 };
}
