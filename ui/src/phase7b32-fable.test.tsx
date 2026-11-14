// Phase 7b.32: the week's Fable limit as a third bar beside Claude's 5-hour and 7-day (the user's
// request, 2026-11-13). Only a session on Fable reports it, so a report from another keeps the
// last Fable bar until that week starts again.

import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { PlanUsage } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const NOW = Date.now();
const WEEK_ON = Math.round(NOW / 1000) + 5 * 86_400;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: NOW });
  setIpc(fake);
});

afterEach(() => cleanup());

function report(fable: number | null, seenMs = Date.now(), resetsAt = WEEK_ON): PlanUsage {
  return {
    fiveHour: { used: 0.62, resetsAt: WEEK_ON },
    sevenDay: { used: 0.42, resetsAt: WEEK_ON },
    fable: fable === null ? null : { used: fable, resetsAt },
    seenMs,
  };
}

const fableMeter = () => screen.queryByRole("meter", { name: "Fable weekly limit" });

describe("the Fable bar", () => {
  test("shows once a Fable session reports it, and stays through a report without it", async () => {
    render(<App />);
    await findTile("cinder");
    act(() => fake.live.emitUsage(report(null)));
    expect(fableMeter()).toBeNull();
    act(() => fake.live.emitUsage(report(0.59)));
    expect(fableMeter()?.getAttribute("aria-valuenow")).toBe("59");
    // A Haiku session's report: the Fable week stays as it was.
    act(() => fake.live.emitUsage(report(null)));
    expect(fableMeter()?.getAttribute("aria-valuenow")).toBe("59");
    expect(screen.getByRole("meter", { name: "7-day limit" }).getAttribute("aria-valuenow")).toBe("42");
  });

  test("a report after the Fable week started again does not keep it", async () => {
    render(<App />);
    await findTile("cinder");
    const ended = Math.round(NOW / 1000) - 60;
    act(() => fake.live.emitUsage(report(0.59, NOW - 3_600_000, ended)));
    act(() => fake.live.emitUsage(report(null, NOW)));
    expect(fableMeter()).toBeNull();
  });
});
