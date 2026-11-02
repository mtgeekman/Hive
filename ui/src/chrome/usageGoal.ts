// A daily goal on the 7-day limit (item 159): a share a day, so the goal today is that share times
// the day of the window. A day counts from the window's own start, its reset less seven days, not
// from midnight. Nothing is stopped by it: the bar shows it, and a notice warns if asked for.

import type { UsageGoal, UsageWindow } from "../generated/core";

const DAY_MS = 86_400_000;
const WEEK_MS = 7 * DAY_MS;

export type GoalNow = {
  /** The day of the window, 1 to 7. */
  day: number;
  /** The share the goal allows by the end of today, 0 to 1. */
  share: number;
};

/** Today's goal; none with no goal set, no reset known, or a window that has started again. */
export function goalNow(window: UsageWindow | null | undefined, goal: UsageGoal | null | undefined, now: number): GoalNow | null {
  if (!window || !goal || window.resetsAt === null) return null;
  const left = window.resetsAt * 1000 - now;
  if (left <= 0) return null;
  const day = Math.min(7, Math.max(1, Math.floor((WEEK_MS - left) / DAY_MS) + 1));
  return { day, share: Math.min(1, (goal.perDay * day) / 100) };
}

/** Where the bar's parts run, in percent: the used part, then the green room or the red excess. */
export function goalParts(used: number, goal: GoalNow): { filled: number; room: number; over: number } {
  const usedPercent = Math.min(100, used * 100);
  const goalPercent = goal.share * 100;
  return {
    filled: Math.min(usedPercent, goalPercent),
    room: Math.max(0, goalPercent - usedPercent),
    over: Math.max(0, usedPercent - goalPercent),
  };
}

const percent = (share: number) => `${Math.round(share * 100)}%`;

/** The bar's words for the goal. */
export function goalText(used: number, goal: GoalNow): string {
  const left = goal.share - used;
  const said = left >= 0 ? `${percent(left)} left today` : `${percent(-left)} over`;
  return `day ${goal.day}, goal ${percent(goal.share)}, ${said}`;
}

/**
 * What to tell the user of a usage report, if anything: when it comes within the goal's points of
 * today's goal, and again when it goes over. Each once a day of the window; `told` holds what has
 * been said, this run, and takes a new entry when something is due.
 */
export function goalNotice(window: UsageWindow | null | undefined, goal: UsageGoal | null | undefined, now: number, told: Set<string>): string | null {
  const today = goalNow(window, goal, now);
  if (!today || !window || !goal?.notify) return null;
  const over = window.used > today.share;
  if (!over && window.used < today.share - goal.within / 100) return null;
  const key = `${window.resetsAt}:${today.day}:${over ? "over" : "near"}`;
  if (told.has(key)) return null;
  told.add(key);
  const at = `The 7-day limit is at ${percent(window.used)}`;
  return over
    ? `${at}, over today's goal of ${percent(today.share)} (day ${today.day}).`
    : `${at}, close to today's goal of ${percent(today.share)} (day ${today.day}).`;
}
