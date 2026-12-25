// The user's usage limits (7b.51) as the page sets them; core holds the sessions to them.

import type { EngineLimit, UsageLimits, WindowLimit } from "../generated/core";

const NONE: EngineLimit = { fiveHour: { windDown: null, hardStop: null }, week: { windDown: null, hardStop: null } };
export const NO_LIMITS: UsageLimits = { claude: NONE, codex: NONE, antigravity: NONE };

/** Whether a hard stop is set on any engine: only then may a send have to ask first. */
export function anyHardStop(limits: UsageLimits | null | undefined): boolean {
  return !!limits && Object.values(limits).some((e: EngineLimit) => e.fiveHour.hardStop !== null || e.week.hardStop !== null);
}

/**
 * A window's limit with one of its shares as the user left it, or why it cannot be: the hard stop
 * is above the wind-down. Turning the wind-down off turns its hard stop off too.
 */
export function withShare(limit: WindowLimit, part: keyof WindowLimit, share: number | null): WindowLimit | string {
  const next = { ...limit, [part]: share };
  if (next.windDown === null) return part === "windDown" ? { windDown: null, hardStop: null } : "Set the wind-down first.";
  if (next.hardStop !== null && next.hardStop <= next.windDown) return `The stop (${next.hardStop}%) must be above the wind-down (${next.windDown}%).`;
  return next;
}

/** A share as typed: `null` for an empty box (off), `undefined` for one that is no share. */
export function shareTyped(typed: string): number | null | undefined {
  if (typed.trim() === "") return null;
  const value = Number(typed);
  return Number.isInteger(value) && value >= 1 && value <= 100 ? value : undefined;
}
