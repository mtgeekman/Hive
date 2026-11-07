// Phase 7b.23, item 234: a group's icon is a hive frame of comb, its top bar's lugs past its sides.

import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, test } from "vitest";
import { FrameIcon } from "./chat/Rail";

afterEach(() => cleanup());

/** The numbers of a path's `d`, as x, y pairs. */
function points(d: string): [number, number][] {
  const n = (d.match(/-?\d+(\.\d+)?/g) ?? []).map(Number);
  return n.flatMap((_, i) => (i % 2 === 0 ? [[n[i]!, n[i + 1]!] as [number, number]] : []));
}

describe("a group's icon (item 234)", () => {
  test("is a frame whose top bar runs past its sides, holding two rows of four hexes", () => {
    const { container } = render(<FrameIcon />);
    const [bar, frame, comb] = [...container.querySelectorAll("path")].map((p) => p.getAttribute("d")!);
    const barXs = points(bar!).map(([x]) => x);
    // The frame's path is a side, the bottom and the other side: "M3 3V19.5H25V3".
    const [left, right] = [3, 25];
    expect(frame).toBe("M3 3V19.5H25V3");
    expect(Math.min(...barXs)).toBeLessThan(left);
    expect(Math.max(...barXs)).toBeGreaterThan(right);
    expect(comb!.match(/Z/g)).toHaveLength(8);
    // Clear of the frame's strokes (1.3 wide), top bar and bottom.
    for (const [x, y] of points(comb!)) {
      expect(x).toBeGreaterThan(left + 0.65);
      expect(x).toBeLessThan(right - 0.65);
      expect(y).toBeGreaterThan(3.9);
      expect(y).toBeLessThan(19.5 - 0.65);
    }
  });
});
