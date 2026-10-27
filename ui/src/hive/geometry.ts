// The honeycomb's geometry, as the design canvas draws it: pointy-top hexes in axial cells,
// 148 x 171 px tiles at a pitch of 160 px across and 138.564 px down. World coordinates have
// cell (0, 0) at the origin; the view's pan and zoom map them to the screen.

import type { Cell } from "../generated/core";

/**
 * Pixels a press moves before it is a drag, not a click: a tile, a region's tag, a Focus view
 * session and a pinned rail hex all use it (review RV10: one value, not copies that could drift).
 */
export const DRAG_THRESHOLD = 5;

export const TILE_W = 148;
export const TILE_H = 171;
export const PITCH_X = 160;
export const PITCH_Y = 138.564;
/** Region floor hexes, one pitch wide so neighbouring floors meet. */
export const FLOOR_W = 160;
export const FLOOR_H = 185;

export type Point = { x: number; y: number };

export function center(cell: Cell): Point {
  return { x: PITCH_X * (cell.q + cell.r / 2), y: PITCH_Y * cell.r };
}

/** The cell under a world point (cube rounding). */
export function toCell(x: number, y: number): Cell {
  const r = y / PITCH_Y;
  const q = x / PITCH_X - r / 2;
  const s = -q - r;
  let rq = Math.round(q);
  let rr = Math.round(r);
  const rs = Math.round(s);
  const dq = Math.abs(rq - q);
  const dr = Math.abs(rr - r);
  const ds = Math.abs(rs - s);
  if (dq > dr && dq > ds) rq = -rr - rs;
  else if (dr > ds) rr = -rq - rs;
  // Avoid -0 so cells compare and print cleanly.
  return { q: rq + 0, r: rr + 0 };
}

export function cellKey(cell: Cell): string {
  return `${cell.q},${cell.r}`;
}

export function sameCell(a: Cell, b: Cell): boolean {
  return a.q === b.q && a.r === b.r;
}

export type Rect = { minX: number; minY: number; maxX: number; maxY: number };

/** The world rectangle covering every floor hex of `cells`; `null` when there are none. */
export function bounds(cells: Cell[]): Rect | null {
  if (cells.length === 0) return null;
  const rect = { minX: Infinity, minY: Infinity, maxX: -Infinity, maxY: -Infinity };
  for (const cell of cells) {
    const c = center(cell);
    rect.minX = Math.min(rect.minX, c.x - FLOOR_W / 2);
    rect.maxX = Math.max(rect.maxX, c.x + FLOOR_W / 2);
    rect.minY = Math.min(rect.minY, c.y - FLOOR_H / 2);
    rect.maxY = Math.max(rect.maxY, c.y + FLOOR_H / 2);
  }
  return rect;
}

/** Every cell whose centre lies inside `rect`, grown by one cell on each side. */
export function cellsIn(rect: Rect): Cell[] {
  const out: Cell[] = [];
  const rMin = Math.floor(rect.minY / PITCH_Y) - 1;
  const rMax = Math.ceil(rect.maxY / PITCH_Y) + 1;
  for (let r = rMin; r <= rMax; r++) {
    const qMin = Math.floor(rect.minX / PITCH_X - r / 2) - 1;
    const qMax = Math.ceil(rect.maxX / PITCH_X - r / 2) + 1;
    for (let q = qMin; q <= qMax; q++) out.push({ q, r });
  }
  return out;
}

export type Direction = "left" | "right" | "up" | "down";

/** Shift + arrows move a tile one cell: left and right along the row, up and down by `r`. */
export function step(cell: Cell, direction: Direction): Cell {
  switch (direction) {
    case "left":
      return { q: cell.q - 1, r: cell.r };
    case "right":
      return { q: cell.q + 1, r: cell.r };
    case "up":
      return { q: cell.q, r: cell.r - 1 };
    case "down":
      return { q: cell.q, r: cell.r + 1 };
  }
}

const UNIT: Record<Direction, Point> = {
  left: { x: -1, y: 0 },
  right: { x: 1, y: 0 },
  up: { x: 0, y: -1 },
  down: { x: 0, y: 1 },
};

/**
 * The cell, among `cells`, that the arrow key `direction` moves focus to from `from`: the nearest
 * one within 60 degrees of that direction, nearer the straight line winning ties.
 */
export function nearestInDirection(from: Cell, cells: Cell[], direction: Direction): Cell | null {
  const origin = center(from);
  const unit = UNIT[direction];
  let best: Cell | null = null;
  let bestScore = Infinity;
  for (const cell of cells) {
    if (sameCell(cell, from)) continue;
    const c = center(cell);
    const dx = c.x - origin.x;
    const dy = c.y - origin.y;
    const distance = Math.hypot(dx, dy);
    const along = dx * unit.x + dy * unit.y;
    if (along <= 0 || along < distance * Math.cos(Math.PI / 3)) continue;
    const across = Math.abs(dx * unit.y - dy * unit.x);
    const score = distance + across;
    if (score < bestScore) {
      bestScore = score;
      best = cell;
    }
  }
  return best;
}
