// Painting a region (decided at the Phase 4 open): a stroke adds every cell it passes over, or
// removes them with Shift held.

import type { Cell, Region } from "../generated/core";
import { cellKey } from "./geometry";

/** Core's limit (`hive_core::layout::REGION_NAME_MAX`); the tag is one line on the floor. */
export const REGION_NAME_MAX = 40;

export type Paint = {
  /** The region being repainted; `null` for a new one. */
  id: string | null;
  name: string;
  cells: Map<string, Cell>;
};

export function newPaint(): Paint {
  return { id: null, name: "", cells: new Map() };
}

export function editPaint(region: Region): Paint {
  return { id: region.id, name: region.name, cells: new Map(region.cells.map((c) => [cellKey(c), c])) };
}

/** `paint` with `cell` added, or removed when `erase`; the same object when nothing changes. */
export function stroke(paint: Paint, cell: Cell, erase: boolean): Paint {
  const key = cellKey(cell);
  if (erase === !paint.cells.has(key)) return paint;
  const cells = new Map(paint.cells);
  if (erase) cells.delete(key);
  else cells.set(key, cell);
  return { ...paint, cells };
}
