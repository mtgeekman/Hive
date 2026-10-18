import { describe, expect, test } from "vitest";
import { editPaint, newPaint, stroke } from "./paint";

describe("painting a region", () => {
  test("a stroke adds a cell, erasing removes it, and a no-op returns the same paint", () => {
    const start = newPaint();
    const one = stroke(start, { q: 1, r: 2 }, false);
    expect([...one.cells.values()]).toEqual([{ q: 1, r: 2 }]);
    expect(stroke(one, { q: 1, r: 2 }, false)).toBe(one);
    expect(stroke(one, { q: 9, r: 9 }, true)).toBe(one);
    expect(stroke(one, { q: 1, r: 2 }, true).cells.size).toBe(0);
    expect(start.cells.size).toBe(0);
  });

  test("editing starts from the region's name and cells", () => {
    const paint = editPaint({ id: "r2", name: "Archive", tint: 1, cells: [{ q: 0, r: 0 }, { q: 1, r: 0 }] });
    expect(paint.id).toBe("r2");
    expect(paint.name).toBe("Archive");
    expect(paint.cells.size).toBe(2);
  });
});
