// The project rail's rules (Phase 7b.4): its sections (the pinned projects in the order pinned or moved,
// then the live ones, then the rest, each by activity), the places it keeps while the user points
// at it, and each project's code on the closed rail, unique among the projects shown.

import type { RailGroup, RailRecent, Region, Tile } from "../generated/core";
import { score } from "../palette/match";

/** The most letters a code on the closed rail has: what a rail hex holds. */
export const CODE_MAX = 4;

export type Sections = { pinned: Tile[]; live: Tile[]; rest: Tile[] };

/**
 * Splits the shown projects: pinned (in `pinned`'s order; a pin whose project is not shown is
 * skipped), live (a process runs one of its sessions, or one needs the user), the rest. A project
 * shows once, a pinned one in the pinned section whatever it is doing. The live and the rest are
 * each most recently active first.
 */
export function railSections(all: Tile[], pinned: string[], waiting: Set<string>): Sections {
  // A sub-project goes under its project, not in a section (item 178), and its life is its project's.
  const tiles = all.filter((t) => !t.parent);
  const subs = subProjects(all);
  const byKey = new Map(tiles.map((t) => [t.key, t]));
  const pins = new Set(pinned);
  const others = tiles.filter((t) => !pins.has(t.key)).sort((a, b) => b.lastActiveMs - a.lastActiveMs);
  const alive = (t: Tile) => t.live > 0 || waiting.has(t.key);
  const live = (t: Tile) => alive(t) || (subs.get(t.key) ?? []).some(alive);
  return {
    pinned: pinned.flatMap((key) => byKey.get(key) ?? []),
    live: others.filter(live),
    rest: others.filter((t) => !live(t)),
  };
}

/**
 * The sections with each project where `held` had it, so the rail does not move under the
 * pointer: a project that went live stays in its place (with its new marks); one that went away
 * goes; a new one joins the end of its own section. `null` holds nothing.
 */
export function keepPlaces(now: Sections, held: Sections | null): Sections {
  if (held === null) return now;
  const current = new Map([...now.pinned, ...now.live, ...now.rest].map((t) => [t.key, t]));
  const placed = new Set([...held.pinned, ...held.live, ...held.rest].map((t) => t.key));
  const keep = (was: Tile[], section: Tile[]) => [
    ...was.flatMap((t) => current.get(t.key) ?? []),
    ...section.filter((t) => !placed.has(t.key)),
  ];
  return { pinned: keep(held.pinned, now.pinned), live: keep(held.live, now.live), rest: keep(held.rest, now.rest) };
}

/** Each project's sub-projects (item 178), most recently active first. */
export function subProjects(tiles: Tile[]): Map<string, Tile[]> {
  const subs = new Map<string, Tile[]>();
  for (const t of tiles) if (t.parent) subs.set(t.parent, [...(subs.get(t.parent) ?? []), t]);
  for (const list of subs.values()) list.sort((a, b) => b.lastActiveMs - a.lastActiveMs);
  return subs;
}

/**
 * The sections with only the projects whose names match `query` as Ctrl K matches them (its
 * letters in order), each section keeping its order (Phase 7b.5). A blank query keeps them all.
 */
export function filterSections(sections: Sections, query: string, subs: Map<string, Tile[]> = new Map()): Sections {
  if (query.trim() === "") return sections;
  // A project stays when it, or one of its sub-projects, matches.
  const matches = (t: Tile) => score(query, t.name) !== null || (subs.get(t.key) ?? []).some((s) => score(query, s.name) !== null);
  const keep = (list: Tile[]) => list.filter(matches);
  return { pinned: keep(sections.pinned), live: keep(sections.live), rest: keep(sections.rest) };
}

/**
 * Where a pin dragged to `y` would go (Phase 7b.5): before the first pinned hex whose middle is
 * below `y`, or at the end (`null`). `items` are the Pinned section's hexes, top to bottom.
 */
export function pinDrop(items: { key: string; mid: number }[], y: number): string | null {
  return items.find((i) => i.mid > y)?.key ?? null;
}

/** `order` with `key` moved just before `before`, or to the end; core's `move_pin`, for the rail. */
export function movedPins(order: string[], key: string, before: string | null): string[] {
  if (!order.includes(key)) return order;
  const next = order.filter((k) => k !== key);
  const to = before === null ? next.length : next.indexOf(before);
  if (to < 0) return order;
  next.splice(to, 0, key);
  return next;
}

/** A name's words: camelCase, spaces, `-`, `_` and `.` split them. */
function words(name: string): string[] {
  return name
    .replace(/([a-z])([A-Z])/g, "$1 $2")
    .split(/[\s\-_.]+/)
    .filter((w) => w.length > 0);
}

/**
 * The letters a name's code is cut from, in capitals, and how many the code starts with: every
 * word's initial, then the rest of its last word; a one-word name's first two letters, then the
 * rest of it.
 */
function letters(name: string): { all: string; start: number } {
  const w = words(name);
  if (w.length >= 2) {
    const initials = w.map((x) => x[0]!).join("");
    return { all: (initials + w[w.length - 1]!.slice(1)).toUpperCase(), start: Math.min(CODE_MAX, initials.length) };
  }
  const all = (w[0] ?? name).toUpperCase();
  return { all, start: Math.min(2, all.length) };
}

/**
 * Each project's code on the closed rail, in `projects`' order: its name's start, lengthened a
 * letter at a time while it is the same as another's, up to `CODE_MAX` letters. Two still the same
 * at the most letters end in the first letter where their names differ; the same name twice is
 * numbered in the order of the projects' keys, so a code stays with its project whichever is
 * more recent (review RV10).
 */
export function railCodes(projects: { key: string; name: string }[]): string[] {
  const cut = projects.map((p) => letters(p.name));
  const length = cut.map((c) => c.start);
  const codes = () => cut.map((c, i) => c.all.slice(0, length[i]));
  const groups = (list: string[]) => {
    const by = new Map<string, number[]>();
    list.forEach((code, i) => by.set(code, [...(by.get(code) ?? []), i]));
    return [...by.values()].filter((g) => g.length > 1);
  };
  for (let grew = true; grew; ) {
    grew = false;
    for (const group of groups(codes())) {
      for (const i of group) {
        if (length[i]! < Math.min(CODE_MAX, cut[i]!.all.length)) {
          length[i]!++;
          grew = true;
        }
      }
    }
  }
  const result = codes();
  for (const group of groups(result)) {
    for (const i of group) {
      const own = cut[i]!.all;
      const others = group.filter((j) => j !== i).map((j) => cut[j]!.all);
      let differs = -1;
      for (let at = CODE_MAX - 1; at < own.length && differs < 0; at++) if (others.every((o) => o[at] !== own[at])) differs = at;
      if (differs >= 0) result[i] = own.slice(0, CODE_MAX - 1) + own[differs];
    }
  }
  for (const group of groups(result)) {
    const byKey = [...group].sort((a, b) => (projects[a]!.key < projects[b]!.key ? -1 : projects[a]!.key > projects[b]!.key ? 1 : 0));
    byKey.forEach((i, n) => {
      const number = String(n + 1);
      result[i] = result[i]!.slice(0, CODE_MAX - number.length) + number;
    });
  }
  return result;
}

/** A group in the rail (item 197): one the user made, or a region of the Hive view. */
export type RailBlock = { id: string; name: string; region: boolean; folded: boolean; tiles: Tile[] };

/**
 * The rail's groups (item 197): each group the user made, with the projects put in it, then each
 * region with the projects whose tile sits on it and are in no group of the user's. A project
 * shows in one group at most, and a pinned one in Pinned alone; a sub-project follows its project.
 * A group the user made shows when empty, to take a project; a region with nothing to show does
 * not. `grouped` names the projects the groups show, which the other sections leave out.
 */
export function railGroups(
  all: Tile[],
  groups: RailGroup[],
  regions: Region[],
  pinned: string[],
  folded: string[],
): { blocks: RailBlock[]; grouped: Set<string> } {
  const pins = new Set(pinned);
  const folds = new Set(folded);
  const free = all.filter((t) => !t.parent && !pins.has(t.key));
  const byKey = new Map(free.map((t) => [t.key, t]));
  const grouped = new Set<string>();
  const recent = (list: Tile[]) => [...list].sort((a, b) => b.lastActiveMs - a.lastActiveMs);
  const blocks: RailBlock[] = [];
  for (const g of groups) {
    const tiles = g.members.flatMap((key) => (grouped.has(key) ? [] : (byKey.get(key) ?? [])));
    tiles.forEach((t) => grouped.add(t.key));
    blocks.push({ id: g.id, name: g.name, region: false, folded: folds.has(g.id), tiles: recent(tiles) });
  }
  for (const r of regions) {
    const on = new Set(r.cells.map((c) => `${c.q},${c.r}`));
    const tiles = free.filter((t) => !grouped.has(t.key) && on.has(`${t.cell.q},${t.cell.r}`));
    tiles.forEach((t) => grouped.add(t.key));
    if (tiles.length > 0 || pins.has(r.id)) blocks.push({ id: r.id, name: r.name, region: true, folded: folds.has(r.id), tiles: recent(tiles) });
  }
  return { blocks, grouped };
}

const DAY_MS = 86_400_000;

/**
 * The rail's recent filter (7b.47, the user's request of 2026-12-13): with it on, whether a project
 * shows. It shows when it, or one of its sub-projects, was active within the days set, runs a
 * session, or is in `always` (the pinned, the waiting and the current project, the user's choice);
 * off, every project shows.
 */
export function recentKeeper(recent: RailRecent | null | undefined, now: number, always: Set<string>, subs: Map<string, Tile[]> = new Map()): (t: Tile) => boolean {
  if (!recent?.on) return () => true;
  const since = now - recent.days * DAY_MS;
  const own = (t: Tile) => always.has(t.key) || t.live > 0 || t.lastActiveMs >= since;
  return (t) => own(t) || (subs.get(t.key) ?? []).some(own);
}

/** `sections` with only the projects `keeps` takes. */
export function keepSections(sections: Sections, keeps: (t: Tile) => boolean): Sections {
  return { pinned: sections.pinned.filter(keeps), live: sections.live.filter(keeps), rest: sections.rest.filter(keeps) };
}

/** A day count in words: "1 day", "7 days". */
export function daysWords(days: number): string {
  return `${days} day${days === 1 ? "" : "s"}`;
}
