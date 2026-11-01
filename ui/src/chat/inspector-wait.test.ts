// Phase 7b.14, item 124: a call's time, net of how long its card waited on the user.

import { describe, expect, test } from "vitest";
import { tookNetOf } from "./Inspector";

const at = (seconds: number) => new Date(Date.UTC(2026, 10, 1, 10, 0, seconds)).toISOString();

describe("tookNetOf", () => {
  test("takes the wait out of the time the lines were written", () => {
    expect(tookNetOf(at(0), at(12), 10_000)).toBe("2.0s");
  });

  test("with no wait known, it is the whole time", () => {
    expect(tookNetOf(at(0), at(12), 0)).toBe("12s");
  });

  test("a wait longer than the time, by the clocks' difference, is no time at all", () => {
    expect(tookNetOf(at(0), at(1), 5_000)).toBe("0.0s");
  });

  test("with no times, none", () => {
    expect(tookNetOf(null, at(1), 5_000)).toBeNull();
    expect(tookNetOf(at(1), null, 5_000)).toBeNull();
  });
});
