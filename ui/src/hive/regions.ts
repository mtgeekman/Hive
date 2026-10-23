// Region floors and tags. A region's `tint` picks one of these, wrapping; the first three are the
// canvas's (Active dev, Mods & games, Archive).

import type { Cell, Region, Tile } from "../generated/core";
import { cellKey, center, FLOOR_H, type Point, toCell } from "./geometry";

export type RegionTint = { floor: string; hot: string; labelBg: string; labelFg: string; labelEdge: string };

export const REGION_TINTS: RegionTint[] = [
  { floor: "hsl(38 22% 11%)", hot: "hsl(38 30% 16%)", labelBg: "#231e14", labelFg: "#e2cf9f", labelEdge: "#3a3222" },
  { floor: "hsl(285 16% 12%)", hot: "hsl(285 24% 17%)", labelBg: "#221a2a", labelFg: "#d5bee6", labelEdge: "#3a2d47" },
  { floor: "hsl(215 12% 11%)", hot: "hsl(215 16% 16%)", labelBg: "#1a2029", labelFg: "#b9c3d0", labelEdge: "#2a323d" },
  { floor: "hsl(150 14% 11%)", hot: "hsl(150 20% 16%)", labelBg: "#16211b", labelFg: "#b5d6c2", labelEdge: "#283a30" },
  { floor: "hsl(12 18% 11%)", hot: "hsl(12 26% 16%)", labelBg: "#251915", labelFg: "#e6bfb2", labelEdge: "#3e2a23" },
  { floor: "hsl(190 16% 11%)", hot: "hsl(190 22% 16%)", labelBg: "#152226", labelFg: "#b2d5de", labelEdge: "#25393f" },
];

export function regionTint(region: Region): RegionTint {
  return REGION_TINTS[region.tint % REGION_TINTS.length]!;
}

/** Each painted cell's region. */
export function regionByCell(regions: Region[]): Map<string, Region> {
  const map = new Map<string, Region>();
  for (const region of regions) {
    for (const cell of region.cells) map.set(cellKey(cell), region);
  }
  return map;
}

/** Where a region's tag sits: centred over its top row, just above the floor. */
export function tagPosition(cells: Cell[]): { x: number; y: number } {
  const top = Math.min(...cells.map((c) => c.r));
  const row = cells.filter((c) => c.r === top).map(center);
  const x = row.reduce((sum, p) => sum + p.x, 0) / row.length;
  return { x, y: row[0]!.y - FLOOR_H / 2 - 34 };
}

/** The cells a region moves by when its tag is dragged `delta` world units: its first cell's. */
export function regionOffset(region: Region, delta: Point): Cell {
  const anchor = region.cells[0]!;
  const from = center(anchor);
  const to = toCell(from.x + delta.x, from.y + delta.y);
  return { q: to.q - anchor.q, r: to.r - anchor.r };
}

/** A region's cells moved by `offset`. */
export function movedCells(region: Region, offset: Cell): Cell[] {
  return region.cells.map((c) => ({ q: c.q + offset.q, r: c.r + offset.r }));
}

/**
 * Whether core would refuse a region moved by `offset`: a cell it lands on is another region's,
 * or holds a tile not on it (decided 2026-10-22). Shown while the region is dragged; core has
 * the final say.
 */
export function landsBlocked(region: Region, offset: Cell, regions: Region[], tiles: Tile[]): boolean {
  const landing = new Set(movedCells(region, offset).map(cellKey));
  const own = new Set(region.cells.map(cellKey));
  const onRegion = regions.some((r) => r.id !== region.id && r.cells.some((c) => landing.has(cellKey(c))));
  const onTile = tiles.some((t) => !own.has(cellKey(t.cell)) && landing.has(cellKey(t.cell)));
  return onRegion || onTile;
}

/** The tiles standing on a region's cells. */
export function tilesIn(region: Region, tiles: Tile[]): Tile[] {
  const cells = new Set(region.cells.map(cellKey));
  return tiles.filter((t) => cells.has(cellKey(t.cell)));
}
