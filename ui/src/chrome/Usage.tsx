// The plan's usage limits, beside the plan in the top bar (Phase 7b.3, decided 2026-10-24): the
// 5-hour and the 7-day windows as small bars; each one's numbers, and when it starts again, on
// hover. They come from the CLI's rate limit line, which a process Hive runs writes about once, after
// a reply has streamed, not at every turn; the last one is kept across restarts and says when it
// was seen until a process reports again.

import type { UsageWindow } from "../generated/core";
import { useNow } from "../clock";
import { ago } from "../hive/fade";
import { useHive } from "../store";
import { type GoalNow, goalNow, goalParts, goalText } from "./usageGoal";

/** A share at or over this shows the bar in honey, and at or over FULL in coral. */
export const HIGH = 0.8;
export const FULL = 0.95;

/** How long until `ms` from now: 45m, 2h 5m, 3d 4h. */
export function until(ms: number): string {
  const minutes = Math.max(1, Math.floor(ms / 60_000));
  if (minutes < 60) return `${minutes}m`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h ${minutes % 60}m`;
  return `${Math.floor(hours / 24)}d ${hours % 24}h`;
}

/** A report older than this says when it was seen, though this run read it (review RV2). */
export const STALE_MS = 10 * 60_000;

/** Whether a window has started again since it was seen: what it held then is gone. */
function restarted(window: UsageWindow, now: number): boolean {
  return window.resetsAt !== null && window.resetsAt * 1000 <= now;
}

/**
 * A window's words: how much is used and when it starts again, or, once it has, what it held
 * before; and since when, for a report from before this run or older than [`STALE_MS`].
 */
export function windowText(long: string, window: UsageWindow, seenMs: number, current: boolean, now: number): string {
  const used = Math.round(window.used * 100);
  const parts: string[] = [];
  if (restarted(window, now)) {
    parts.push(`${long} limit: has started again since (${used}% used before)`);
  } else {
    parts.push(`${long} limit: ${used}% used`);
    if (window.resetsAt !== null) {
      const at = window.resetsAt * 1000;
      const day = at - now >= 86_400_000;
      const clock = new Date(at).toLocaleString([], day ? { weekday: "short", hour: "2-digit", minute: "2-digit" } : { hour: "2-digit", minute: "2-digit" });
      parts.push(`resets ${clock} (in ${until(at - now)})`);
    }
  }
  if (!current) parts.push(`as of ${ago(seenMs, now)}`);
  return parts.join(" · ");
}

function Window({ name, long, window, seenMs, current, now, goal }: { name: string; long: string; window: UsageWindow; seenMs: number; current: boolean; now: number; goal: GoalNow | null }) {
  // A window that has started again is drawn empty: what it held is gone.
  const shown = restarted(window, now) ? 0 : window.used;
  const percent = Math.round(shown * 100);
  const said = windowText(long, window, seenMs, current, now);
  const text = goal ? `${said} · ${goalText(shown, goal)}` : said;
  // With a goal, the bar's colours are the goal's: green is room today, red is over it.
  const level = goal ? " has-goal" : shown >= FULL ? " full" : shown >= HIGH ? " high" : "";
  const parts = goal ? goalParts(shown, goal) : null;
  return (
    <span className="usage-window" title={text}>
      <span className="usage-name">{name}</span>
      <span
        className={`usage-bar${level}`}
        role="meter"
        aria-label={`${long} limit`}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent}
        aria-valuetext={text}
      >
        <span style={{ width: `${parts ? parts.filled : percent}%` }} />
        {parts && parts.room > 0 && <span className="usage-room" style={{ left: `${parts.filled}%`, width: `${parts.room}%` }} />}
        {parts && parts.over > 0 && <span className="usage-over" style={{ left: `${parts.filled}%`, width: `${parts.over}%` }} />}
      </span>
      {/* The share used beside the bar (Phase 7b.6, item 37); the meter already says it aloud. */}
      <span className="usage-percent" aria-hidden="true">{`${percent}%`}</span>
    </span>
  );
}

export function Usage() {
  const usage = useHive((s) => s.settings?.planUsage ?? null);
  const fresh = useHive((s) => s.usageFresh);
  const goal = useHive((s) => s.settings?.usageGoal ?? null);
  const now = useNow();
  if (!usage || (!usage.fiveHour && !usage.sevenDay)) return null;
  // Read this run is not enough: an idle afternoon makes a morning's report old (review RV2).
  const current = fresh && now - usage.seenMs < STALE_MS;
  return (
    <span className={`chip usage${current ? "" : " stale"}`}>
      {usage.fiveHour && <Window name="5h" long="5-hour" window={usage.fiveHour} seenMs={usage.seenMs} current={current} now={now} goal={null} />}
      {usage.sevenDay && <Window name="7d" long="7-day" window={usage.sevenDay} seenMs={usage.seenMs} current={current} now={now} goal={goalNow(usage.sevenDay, goal, now)} />}
    </span>
  );
}
