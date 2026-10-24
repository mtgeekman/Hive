// The plan's usage limits, beside the plan in the top bar (Phase 7b.3, decided 2026-10-24): the
// 5-hour and the 7-day windows as small bars; each one's numbers, and when it starts again, on
// hover. They come from the CLI's rate limit line, which a process Hive runs writes as each turn
// starts; the last one is kept across restarts and says when it was seen until a process reports
// again.

import type { UsageWindow } from "../generated/core";
import { useNow } from "../clock";
import { ago } from "../hive/fade";
import { useHive } from "../store";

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

/** A window's words: how much is used, when it starts again, and, kept from before, since when. */
export function windowText(long: string, window: UsageWindow, seenMs: number, fresh: boolean, now: number): string {
  const parts = [`${long} limit: ${Math.round(window.used * 100)}% used`];
  if (window.resetsAt !== null) {
    const at = window.resetsAt * 1000;
    if (at <= now) {
      parts.push(fresh ? "starting again now" : "has started again since");
    } else {
      const day = at - now >= 86_400_000;
      const clock = new Date(at).toLocaleString([], day ? { weekday: "short", hour: "2-digit", minute: "2-digit" } : { hour: "2-digit", minute: "2-digit" });
      parts.push(`resets ${clock} (in ${until(at - now)})`);
    }
  }
  if (!fresh) parts.push(`as of ${ago(seenMs, now)}`);
  return parts.join(" · ");
}

function Window({ name, long, window, seenMs, fresh, now }: { name: string; long: string; window: UsageWindow; seenMs: number; fresh: boolean; now: number }) {
  const percent = Math.round(window.used * 100);
  const text = windowText(long, window, seenMs, fresh, now);
  const level = window.used >= FULL ? " full" : window.used >= HIGH ? " high" : "";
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
        <span style={{ width: `${percent}%` }} />
      </span>
    </span>
  );
}

export function Usage() {
  const usage = useHive((s) => s.settings?.planUsage ?? null);
  const fresh = useHive((s) => s.usageFresh);
  const now = useNow();
  if (!usage || (!usage.fiveHour && !usage.sevenDay)) return null;
  return (
    <span className={`chip usage${fresh ? "" : " stale"}`}>
      {usage.fiveHour && <Window name="5h" long="5-hour" window={usage.fiveHour} seenMs={usage.seenMs} fresh={fresh} now={now} />}
      {usage.sevenDay && <Window name="7d" long="7-day" window={usage.sevenDay} seenMs={usage.seenMs} fresh={fresh} now={now} />}
    </span>
  );
}
