import { describe, expect, test } from "vitest";
import { spiral } from "../fake";
import { bounds, cellKey, cellsIn, center, FLOOR_W, nearestInDirection, PITCH_X, step, toCell } from "./geometry";

describe("geometry", () => {
  test("every cell's centre maps back to the cell, and points near it too", () => {
    for (const cell of spiral(61)) {
      const c = center(cell);
      expect(toCell(c.x, c.y)).toEqual(cell);
      expect(toCell(c.x + 50, c.y - 40)).toEqual(cell);
    }
  });

  test("a point past half a pitch belongs to the next cell", () => {
    expect(toCell(PITCH_X / 2 + 1, 0)).toEqual({ q: 1, r: 0 });
    expect(toCell(PITCH_X / 2 - 1, 0)).toEqual({ q: 0, r: 0 });
    expect(Object.is(toCell(-1, -1).q, -0)).toBe(false);
  });

  test("Shift + arrows step along the row and by r", () => {
    const c = { q: 2, r: -1 };
    expect(step(c, "left")).toEqual({ q: 1, r: -1 });
    expect(step(c, "right")).toEqual({ q: 3, r: -1 });
    expect(step(c, "up")).toEqual({ q: 2, r: -2 });
    expect(step(c, "down")).toEqual({ q: 2, r: 0 });
  });

  test("arrow focus goes to the nearest tile in that direction, or nowhere", () => {
    const cells = spiral(7);
    const origin = { q: 0, r: 0 };
    expect(nearestInDirection(origin, cells, "right")).toEqual({ q: 1, r: 0 });
    expect(nearestInDirection(origin, cells, "left")).toEqual({ q: -1, r: 0 });
    const up = nearestInDirection(origin, cells, "up")!;
    expect(center(up).y).toBeLessThan(0);
    expect(nearestInDirection({ q: 1, r: 0 }, cells, "right")).toBeNull();
  });

  test("bounds cover every floor hex and the visible cells cover a rectangle", () => {
    expect(bounds([])).toBeNull();
    const rect = bounds([{ q: 0, r: 0 }, { q: 2, r: 0 }])!;
    expect(rect.minX).toBe(-FLOOR_W / 2);
    expect(rect.maxX).toBe(2 * PITCH_X + FLOOR_W / 2);
    const keys = new Set(cellsIn({ minX: 0, minY: 0, maxX: 400, maxY: 300 }).map(cellKey));
    for (const cell of [{ q: 0, r: 0 }, { q: 2, r: 0 }, { q: 1, r: 2 }]) expect(keys.has(cellKey(cell))).toBe(true);
  });
});
