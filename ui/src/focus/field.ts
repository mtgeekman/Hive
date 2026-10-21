// The Focus view's field, as the design canvas draws it: session clusters on a coarse
// pointy-top honeycomb, rows of four and three cells, alternating. The rules for which cells the
// field has and where sessions sit are core's (`hive_core::focus`); the fake backend uses the
// copies here, and the view uses them to draw the field and hit-test a drag.

import { type Cell, FOCUS_NEWEST, type Placement, type SessionCell, type SessionSummary } from "../generated/core";

/** A cluster: a session's hex and the ring of side-job hexes around it. */
export const CLUSTER = 240;
export const CORE_W = 146;
export const CORE_H = 169;
/** The canvas's pitch: 252 px across, 218.238 down (252 times the square root of 3, halved). */
export const PITCH_X = 252;
export const PITCH_Y = 218.238;
/** Where cell (0, 0)'s centre sits in the field. */
export const ORIGIN_X = 130;
export const ORIGIN_Y = 128;
export const FIELD_W = 980;
/** Below the last row's centre: half a cluster and a margin. */
const FIELD_BOTTOM = 126;
/** The fewest rows, as core's `MIN_ROWS`. */
const MIN_ROWS = 3;
/** The deepest row a stored cell may name, as core's `MAX_ROWS`. */
const MAX_ROWS = 64;

export type Point = { x: number; y: number };

export function center(cell: Cell): Point {
  return { x: ORIGIN_X + PITCH_X * (cell.q + cell.r / 2), y: ORIGIN_Y + PITCH_Y * cell.r };
}

export function fieldHeight(rows: number): number {
  return ORIGIN_Y + PITCH_Y * (rows - 1) + FIELD_BOTTOM;
}

/** The cell under a field point (cube rounding). */
export function toCell(x: number, y: number): Cell {
  const r = (y - ORIGIN_Y) / PITCH_Y;
  const q = (x - ORIGIN_X) / PITCH_X - r / 2;
  const s = -q - r;
  let rq = Math.round(q);
  let rr = Math.round(r);
  const rs = Math.round(s);
  const dq = Math.abs(rq - q);
  const dr = Math.abs(rr - r);
  const ds = Math.abs(rs - s);
  if (dq > dr && dq > ds) rq = -rr - rs;
  else if (dr > ds) rr = -rq - rs;
  return { q: rq + 0, r: rr + 0 };
}

/** Cells across row `r`. */
export function width(r: number): number {
  return ((r % 2) + 2) % 2 === 0 ? 4 : 3;
}

/** Whether `cell` is on a field `rows` deep; row `r` starts at `q = -floor(r / 2)`. */
export function onField(cell: Cell, rows: number): boolean {
  const column = cell.q + Math.floor(cell.r / 2);
  return cell.r >= 0 && cell.r < rows && column >= 0 && column < width(cell.r);
}

/** The field's cells, in reading order. */
export function fieldCells(rows: number): Cell[] {
  const out: Cell[] = [];
  for (let r = 0; r < rows; r++) {
    for (let column = 0; column < width(r); column++) out.push({ q: column - Math.floor(r / 2), r });
  }
  return out;
}

/** How deep the field is: room for `count` sessions and a free cell, down to row `deepest`. */
export function fieldRows(count: number, deepest: number): number {
  let rows = Math.max(MIN_ROWS, deepest + 1);
  while (fieldCells(rows).length <= count) rows++;
  return rows;
}

const key = (c: Cell) => `${c.q},${c.r}`;

/** Core's rule for which sessions show (`hive_core::focus::shown`): the newest, and every live one. */
export function shownIds(sessions: SessionSummary[]): string[] {
  return sessions.filter((s, n) => n < FOCUS_NEWEST || s.live === "idle" || s.live === "busy").map((s) => s.id);
}

/** Core's placement rule: a stored cell on the field and free is kept, the rest fill in. */
export function place(shown: string[], stored: Record<string, Cell>): Placement {
  const deepest = Math.max(0, ...shown.flatMap((id) => (stored[id] && onField(stored[id], MAX_ROWS) ? [stored[id].r] : [])));
  const rows = fieldRows(shown.length, deepest);
  const taken = new Set<string>();
  const at: (Cell | null)[] = shown.map((id) => {
    const cell = stored[id];
    if (!cell || !onField(cell, rows) || taken.has(key(cell))) return null;
    taken.add(key(cell));
    return cell;
  });
  const free = fieldCells(rows).filter((c) => !taken.has(key(c)));
  const cells: SessionCell[] = shown.map((session, i) => ({ session, cell: at[i] ?? free.shift()! }));
  return { rows, cells };
}

/** Core's move: onto a session swaps the two; `null` when `to` is off the field. */
export function moved(placement: Placement, session: string, to: Cell): Placement | null {
  const from = placement.cells.find((c) => c.session === session)?.cell;
  if (!from || !onField(to, placement.rows)) return null;
  const cells = placement.cells.map((c) => {
    if (c.session === session) return { session, cell: to };
    if (key(c.cell) === key(to)) return { session: c.session, cell: from };
    return c;
  });
  return { rows: placement.rows, cells };
}
