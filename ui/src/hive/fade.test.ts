import { describe, expect, test } from "vitest";
import { ago, freshness, LEGEND, tint } from "./fade";

const DAY = 86_400_000;

describe("activity fade", () => {
  test("freshness halves every ten days", () => {
    const now = 1_000 * DAY;
    expect(freshness(now, now)).toBe(1);
    expect(freshness(now - 10 * DAY, now)).toBeCloseTo(0.5);
    expect(freshness(now - 20 * DAY, now)).toBeCloseTo(0.25);
    expect(freshness(now + DAY, now)).toBe(1);
  });

  test("the rim follows the spec's formula and lifts on hover", () => {
    expect(tint(200, 1)).toEqual({ rim: "hsl(200 78% 56%)", fill: "hsl(200 43% 18%)" });
    expect(tint(200, 0)).toEqual({ rim: "hsl(200 6% 34%)", fill: "hsl(200 3% 12%)" });
    expect(tint(200, 0, true).rim).toBe("hsl(200 6% 70%)");
  });

  test("ages read in minutes, hours and days", () => {
    const now = 100 * DAY;
    expect(ago(now, now)).toBe("now");
    expect(ago(now - 5 * 60_000, now)).toBe("5m ago");
    expect(ago(now - 3 * 3_600_000, now)).toBe("3h ago");
    expect(ago(now - 12 * DAY, now)).toBe("12d ago");
  });

  test("the legend runs from today to two months", () => {
    expect(LEGEND.map((l) => l.label)).toEqual(["today", "3d", "1w", "2w", "1mo", "2mo+"]);
    expect(LEGEND[0]!.color).toBe("hsl(38 78% 56%)");
  });
});
