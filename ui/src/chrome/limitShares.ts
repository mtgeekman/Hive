// The user's usage limits (7b.51) as the page sets them; core holds the sessions to them.

import type { EngineLimit, UsageLimits } from "../generated/core";

const NONE: EngineLimit = { fiveHour: { windDown: null }, week: { windDown: null } };
export const NO_LIMITS: UsageLimits = { claude: NONE, codex: NONE, antigravity: NONE };

/** A share as typed: `null` for an empty box (off), `undefined` for one that is no share. */
export function shareTyped(typed: string): number | null | undefined {
  if (typed.trim() === "") return null;
  const value = Number(typed);
  return Number.isInteger(value) && value >= 1 && value <= 100 ? value : undefined;
}
