// Small text rules the chat's rows and panels share. Pure, so each is tested on its own.

import type { ToolCall } from "../generated/core";

// Made once: `toLocaleTimeString` and its kin make a formatter at each call, about 48 us against 2,
// and every row of the conversation says its time as a view draws (the 7b.18 close's switch bench).
const TIME = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });
const DAY = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric" });
const DAY_AND_YEAR = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric", year: "numeric" });
const WHOLE = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "medium" });

/**
 * A row's time in the user's own clock: the time alone today, the date as well on another day, and
 * the year as well in another year. `null` when there is none or it does not read.
 */
export function clockTime(iso: string | null, now = new Date()): string | null {
  if (iso === null) return null;
  const at = new Date(iso);
  if (Number.isNaN(at.getTime())) return null;
  const time = TIME.format(at);
  if (at.toDateString() === now.toDateString()) return time;
  return `${(at.getFullYear() === now.getFullYear() ? DAY : DAY_AND_YEAR).format(at)} ${time}`;
}

/** A row's whole date and time, for its hover. */
export function wholeTime(iso: string): string {
  return WHOLE.format(new Date(iso));
}

/** How long a tool ran, from its call's and its result's timestamps; null when either is unknown. */
export function duration(from: string | null, to: string | null): string | null {
  if (from === null || to === null) return null;
  const ms = Date.parse(to) - Date.parse(from);
  if (!Number.isFinite(ms) || ms < 0) return null;
  return span(ms / 1000);
}

/**
 * A length of time as the rows and the calls' totals show it: 4.2s, 41s, 3m 12s, 2h 5m. It is
 * rounded first, so 59.6s reads 1m 0s, not 60s (re-review RR6).
 */
export function span(seconds: number): string {
  if (Math.round(seconds * 10) < 100) return `${seconds.toFixed(1)}s`;
  const whole = Math.round(seconds);
  if (whole < 60) return `${whole}s`;
  const minutes = Math.floor(whole / 60);
  if (minutes < 60) return `${minutes}m ${whole - minutes * 60}s`;
  return `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
}

/** A token count as the composer and the right panel show it: `41k tokens`. */
export function tokens(count: number): string {
  if (count < 1000) return `${count} tokens`;
  if (count < 1_000_000) {
    const k = count / 1000;
    return `${k < 10 ? k.toFixed(1).replace(/\.0$/, "") : Math.round(k)}k tokens`;
  }
  return `${(count / 1_000_000).toFixed(1).replace(/\.0$/, "")}M tokens`;
}

/** Where a session's published artifacts live (Phase 7b.10, item 62, decided 2026-10-30). */
export const CANVAS_HOST = "claude.ai";
const CANVAS_PATHS = ["/artifact/", "/code/artifact/"];

/**
 * The published artifact a link names, in whichever form it takes, or `null` when it names none. A
 * tab holds where its page ended up, which a redirect may have changed (7b.13, item 110).
 */
export function canvasId(url: string): string | null {
  try {
    const { protocol, hostname, pathname } = new URL(url);
    if (protocol !== "https:" || hostname !== CANVAS_HOST) return null;
    const path = CANVAS_PATHS.find((p) => pathname.startsWith(p));
    return path === undefined ? null : pathname.slice(path.length).split("/")[0] || null;
  } catch {
    return null;
  }
}

/** Whether a link is to a published artifact, which opens beside the session. */
export function isCanvas(url: string): boolean {
  return canvasId(url) !== null;
}

/** Whether two paths name one file as Windows compares them: core's `same_path`. */
export function samePath(a: string, b: string): boolean {
  const fold = (path: string) => path.replaceAll("/", "\\").toLowerCase().replace(/\\+$/, "");
  return fold(a) === fold(b);
}

/** `path` relative to the project's folder when it is inside it, with either slash. */
export function relativePath(path: string, root: string | null): string {
  if (!root) return path;
  const norm = (p: string) => p.replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();
  const base = norm(root);
  const full = path.replace(/\\/g, "/");
  if (full.toLowerCase().startsWith(`${base}/`)) return full.slice(base.length + 1);
  return path;
}

/** What a tool row says after its subject, from the result's detail. */
export function toolMeta(call: ToolCall): string | null {
  const result = call.result;
  if (result === null) return null;
  const detail = result.detail;
  switch (detail?.kind) {
    case "lines":
      return detail.total !== null && detail.total > detail.lines
        ? `${detail.lines} of ${detail.total} lines`
        : `${detail.lines} ${detail.lines === 1 ? "line" : "lines"}`;
    case "matches": {
      const files = `${detail.files} ${detail.files === 1 ? "file" : "files"}`;
      return detail.lines === null ? files : `${detail.lines} ${detail.lines === 1 ? "match" : "matches"} · ${files}`;
    }
    default:
      return null;
  }
}

/** A tool's output cut to its first `max` lines, and how many lines were left out. */
export function headLines(text: string, max: number): { lines: string[]; more: number } {
  const lines = text.replace(/\n$/, "").split("\n");
  return { lines: lines.slice(0, max), more: Math.max(0, lines.length - max) };
}
