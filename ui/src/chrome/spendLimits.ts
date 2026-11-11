// Spend limits for a login with no plan bars (item 211, decided 2026-11-05): a day, a week and a
// month, each optional, over all spend on the machine. Core gives each process's spend with when it
// ended, from the transcripts' cost lines; a session Hive runs adds what it has reported since its
// last cost line. Days start at local midnight, weeks on Monday, months on the 1st.

import type { LiveState, PeriodSpend, SpendLimits } from "../generated/core";

export type Period = "day" | "week" | "month";
export const PERIODS: Period[] = ["day", "week", "month"];

/**
 * What the spend bars count (item 252, decided with the user 2026-11-10): the spend the CLI wrote in
 * this machine's sessions, which a process writes as it exits, so a session still running elsewhere
 * counts once its process ends, and an account's other use (claude.ai, Claude desktop's chat,
 * another machine) never shows. An enterprise account's own figure (/cost) can be higher.
 */
export const SPEND_COUNTS =
  "The spend bars count what the CLI recorded in this machine's Claude Code sessions, which a session writes as its process ends; one still running outside Hive counts once it ends. Use elsewhere on the account (claude.ai, Claude desktop's chat, another machine) is not counted, so the account's own figure (/cost) can be higher.";
export type Periods = Record<Period, number>;

/** When the day, the week and the month that hold `now` began, local time, and the earliest of them. */
export function periodStarts(now: number): Periods & { since: number } {
  const day = new Date(now);
  day.setHours(0, 0, 0, 0);
  const week = new Date(day);
  week.setDate(day.getDate() - ((day.getDay() + 6) % 7));
  const month = new Date(day.getFullYear(), day.getMonth(), 1);
  return { day: day.getTime(), week: week.getTime(), month: month.getTime(), since: Math.min(week.getTime(), month.getTime()) };
}

/**
 * What was spent in each period, in millionths of a dollar: core's points in it, and what each
 * session Hive runs has reported past its last cost line, counted now.
 */
export function spent(period: PeriodSpend | null, live: Record<string, LiveState>, now: number): Periods {
  const starts = periodStarts(now);
  const out: Periods = { day: 0, week: 0, month: 0 };
  for (const point of period?.points ?? []) {
    for (const p of PERIODS) if (point.atMs >= starts[p]) out[p] += point.micros;
  }
  for (const state of Object.values(live)) {
    // A session on a local server is not counted (item 261): what its CLI reports is no bill.
    if (state.local != null) continue;
    const reported = Math.round(state.spendUsd * 1e6);
    const since = Math.max(0, reported - (period?.lastTotals[state.session] ?? 0));
    for (const p of PERIODS) out[p] += since;
  }
  return out;
}

/** The periods whose limit is reached or passed. */
export function overLimits(now: Periods, limits: SpendLimits | null | undefined): Period[] {
  if (!limits) return [];
  return PERIODS.filter((p) => {
    const limit = limits[p];
    return limit !== null && limit !== undefined && now[p] >= limit;
  });
}

/** Whether any limit is set. */
export function anyLimit(limits: SpendLimits | null | undefined): boolean {
  return !!limits && PERIODS.some((p) => limits[p] !== null && limits[p] !== undefined);
}

export function dollars(micros: number): string {
  return `$${(micros / 1e6).toFixed(2)}`;
}
