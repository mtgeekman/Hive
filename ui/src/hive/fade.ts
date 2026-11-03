// Activity fade (spec Defaults, Visual system): each project has a hue, and its saturation and
// rim lightness fall with the time since it was last active, halving every half-life.

export const PROJECT_HALF_LIFE_DAYS = 10;
const DAY_MS = 86_400_000;

/** 1 when active now, 0.5 one half-life ago, towards 0 after. */
export function freshness(lastActiveMs: number, nowMs: number, halfLifeDays = PROJECT_HALF_LIFE_DAYS): number {
  const days = Math.max(0, nowMs - lastActiveMs) / DAY_MS;
  return Math.pow(0.5, days / halfLifeDays);
}

/** Saturation 6 + 72f; rim lightness 34 + 22f (70% while hovered); fill darker and greyer. */
export function tint(hue: number, f: number, lifted = false): { rim: string; fill: string } {
  const s = Math.round(6 + 72 * f);
  const rimLight = lifted ? 70 : Math.round(34 + 22 * f);
  return {
    rim: `hsl(${hue} ${s}% ${rimLight}%)`,
    fill: `hsl(${hue} ${Math.round(s * 0.55)}% ${Math.round(12 + 6 * f)}%)`,
  };
}

/** "now", "5m ago", "3h ago", "12d ago". */
export function ago(thenMs: number, nowMs: number): string {
  const minutes = Math.max(0, Math.floor((nowMs - thenMs) / 60_000));
  if (minutes < 1) return "now";
  if (minutes < 60) return `${minutes}m ago`;
  if (minutes < 1440) return `${Math.round(minutes / 60)}h ago`;
  return `${Math.round(minutes / 1440)}d ago`;
}

/** The footer's fade scale, in honey. */
export const LEGEND: { label: string; color: string }[] = (
  [
    [0, "today"],
    [3, "3d"],
    [7, "1w"],
    [14, "2w"],
    [30, "1mo"],
    [60, "2mo+"],
  ] as const
).map(([days, label]) => {
  const f = Math.pow(0.5, days / PROJECT_HALF_LIFE_DAYS);
  return { label, color: `hsl(38 ${Math.round(6 + 72 * f)}% ${Math.round(34 + 22 * f)}%)` };
});

/** A project's live processes that have no transcript to open (item 168). */
export function unsavedWords(count: number): string {
  return `${count} live with no saved session`;
}
