// The plan's usage limits, beside the plan in the top bar (Phase 7b.3, decided 2026-10-24): the
// 5-hour and the 7-day windows as small bars; each one's numbers, and when it starts again, on
// hover. They come from the CLI's rate limit line, which a process Hive runs writes about once, after
// a reply has streamed, not at every turn; the last one is kept across restarts and says when it
// was seen until a process reports again.

import { useEffect } from "react";
import type { UsageWindow } from "../generated/core";
import { useNow } from "../clock";
import { ago } from "../hive/fade";
import { useHive } from "../store";
import { type GoalNow, goalNow, goalParts, goalText } from "./usageGoal";
import { anyLimit, dollars, PERIODS, type Period, SPEND_COUNTS, spent } from "./spendLimits";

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

/** How often the spend this month and week is read again while the bars show, as a fallback. */
const SPEND_READ_MS = 60_000;

/**
 * The spend limits' bars (item 211), for a login with no plan bars: one per limit set, each its
 * period's spend against the limit, red at or past it. Read when they show, again each minute and
 * as a turn ends; a session Hive runs adds what it reported since its last cost line at once.
 */
function SpendBars() {
  const limits = useHive((s) => s.settings?.spendLimits ?? null);
  const period = useHive((s) => s.periodSpend);
  const live = useHive((s) => s.live);
  const load = useHive((s) => s.loadPeriodSpend);
  const turns = useHive((s) => Object.values(s.live).reduce((all, l) => all + l.turns, 0));
  const now = useNow();
  useEffect(() => {
    void load();
    const timer = setInterval(() => void load(), SPEND_READ_MS);
    return () => clearInterval(timer);
  }, [load, turns]);
  if (!limits) return null;
  const used = spent(period, live, now);
  const names: Record<Period, [string, string]> = { day: ["Today", "today's"], week: ["Week", "this week's"], month: ["Month", "this month's"] };
  return (
    <span className="chip usage" onClick={openUsage}>
      {PERIODS.filter((p) => limits[p] !== null).map((p) => {
        const limit = limits[p]!;
        const share = used[p] / limit;
        const percent = Math.round(share * 100);
        const text = `${dollars(used[p])} of ${names[p][1]} ${dollars(limit)} spend limit${share >= 1 ? ": past it, so each new turn asks first" : ""}`;
        return (
          <span key={p} className="usage-window" title={`${text}. ${SPEND_COUNTS}`}>
            <span className="usage-name">{names[p][0]}</span>
            <span
              className={`usage-bar${share >= FULL ? " full" : share >= HIGH ? " high" : ""}`}
              role="meter"
              aria-label={`${names[p][0]} spend limit`}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.min(percent, 100)}
              aria-valuetext={text}
            >
              <span style={{ width: `${Math.min(percent, 100)}%` }} />
            </span>
            <span className="usage-percent" aria-hidden="true">{`${percent}%`}</span>
          </span>
        );
      })}
    </span>
  );
}

/**
 * A click on the bars opens the Settings page at Usage, where the goal and the limits are set
 * (item 250). The bars stay meters to a reader; the page's own list reaches Usage by the keyboard.
 */
function openUsage() {
  useHive.getState().openSettingsAt("usage");
}

/** A Codex window's length as its bar names it: 5h, 7d, 30d; the long form says 5-hour. */
export function codexWindowName(minutes: number | null): [string, string] {
  if (minutes === null || minutes <= 0) return ["", ""];
  if (minutes % 1440 === 0) return [`${minutes / 1440}d`, `${minutes / 1440}-day`];
  if (minutes % 60 === 0) return [`${minutes / 60}h`, `${minutes / 60}-hour`];
  return [`${minutes}m`, `${minutes}-minute`];
}

/**
 * Codex's limits on the ChatGPT plan (7b.30, the user's choice of 2026-11-12): beside Claude's
 * bars, only while Codex is on this machine. A Codex process reports them after each turn, and
 * the last report is kept across restarts, "as of" its time until one comes this run.
 */
export function CodexUsageBars() {
  const usage = useHive((s) => s.settings?.codexUsage ?? null);
  const installed = useHive((s) => s.codexInstalled);
  const fresh = useHive((s) => s.codexUsageFresh);
  const now = useNow();
  if (installed !== true || !usage) return null;
  const windows = [usage.primary, usage.secondary].filter((w) => w !== null);
  if (windows.length === 0) return null;
  const current = fresh && now - usage.seenMs < STALE_MS;
  const plan = usage.plan ? ` (${usage.plan} plan)` : "";
  return (
    <span className={`chip usage codex-usage${current ? "" : " stale"}`} aria-label={`Codex's limits${plan}`}>
      <span className="usage-name">Codex</span>
      {windows.map((w, i) => {
        const [name, long] = codexWindowName(w.minutes);
        return <Window key={i} name={name} long={`Codex ${long || "usage"}`.trim()} window={w} seenMs={usage.seenMs} current={current} now={now} goal={null} />;
      })}
    </span>
  );
}

/**
 * Antigravity's limits on the user's Google AI plan (7b.39, the spec's amendment of 2026-12-03):
 * beside Codex's, only while agy is on this machine, each model group in use with its windows,
 * "as of" the last read until one comes this run.
 */
export function AgyUsageBars() {
  const usage = useHive((s) => s.agyUsage);
  const installed = useHive((s) => s.agyInstalled);
  const fresh = useHive((s) => s.agyUsageFresh);
  const now = useNow();
  if (installed !== true || !usage || usage.groups.length === 0) return null;
  const current = fresh && now - usage.seenMs < STALE_MS;
  return (
    <span className={`chip usage agy-usage${current ? "" : " stale"}`} aria-label="Antigravity's limits">
      <span className="usage-name">Antigravity</span>
      {usage.groups.flatMap((g) => {
        // "Gemini Models" reads Gemini, "Claude and GPT models" Claude and GPT.
        const group = g.name.replace(/ models$/i, "");
        return g.windows.map((w, i) => {
          const [name, long] = codexWindowName(w.minutes);
          return <Window key={`${g.name}${i}`} name={`${group.split(" ")[0]} ${name}`} long={`${group} ${long || "usage"}`.trim()} window={w} seenMs={usage.seenMs} current={current} now={now} goal={null} />;
        });
      })}
    </span>
  );
}

export function Usage() {
  const usage = useHive((s) => s.settings?.planUsage ?? null);
  const fresh = useHive((s) => s.usageFresh);
  const goal = useHive((s) => s.settings?.usageGoal ?? null);
  const limits = useHive((s) => s.settings?.spendLimits ?? null);
  const now = useNow();
  // A login with no plan bars (an API key, an enterprise account) has its spend limits' instead.
  if (!usage || (!usage.fiveHour && !usage.sevenDay)) return anyLimit(limits) ? <SpendBars /> : null;
  // Read this run is not enough: an idle afternoon makes a morning's report old (review RV2).
  const current = fresh && now - usage.seenMs < STALE_MS;
  return (
    <span className={`chip usage${current ? "" : " stale"}`} onClick={openUsage}>
      {usage.fiveHour && <Window name="5h" long="5-hour" window={usage.fiveHour} seenMs={usage.seenMs} current={current} now={now} goal={null} />}
      {usage.sevenDay && <Window name="7d" long="7-day" window={usage.sevenDay} seenMs={usage.seenMs} current={current} now={now} goal={goalNow(usage.sevenDay, goal, now)} />}
      {/* The week's Fable limit, once a session on Fable has reported it (7b.32). */}
      {usage.fable && (
        // As of its own reading, which a later report from another model keeps (review finding 1).
        <Window
          name="Fable"
          long="Fable weekly"
          window={usage.fable}
          seenMs={usage.fableSeenMs ?? usage.seenMs}
          current={fresh && now - (usage.fableSeenMs ?? usage.seenMs) < STALE_MS}
          now={now}
          goal={null}
        />
      )}
    </span>
  );
}
