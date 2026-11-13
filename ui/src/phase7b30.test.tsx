// Phase 7b.30: Codex's limits on the ChatGPT plan in the top bar, beside Claude's, only while
// Codex is on this machine (the user's choice, 2026-11-12). A Codex process reports them after
// each turn; the last report is kept across restarts and says when it was seen until one comes.

import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { codexWindowName } from "./chrome/Usage";
import { createFake, type Fake } from "./fake";
import type { CodexUsage } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const NOW = Date.now();
const DAY = 86_400_000;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

/** As c13 recorded it on the user's free plan: one 30-day window. */
function report(used: number, seenMs: number): CodexUsage {
  return {
    primary: { used, minutes: 43_200, resetsAt: Math.round((NOW + 20 * DAY) / 1000) },
    secondary: null,
    plan: "free",
    seenMs,
  };
}

async function start(kept: CodexUsage | null, onMachine: boolean) {
  fake = createFake({ now: NOW });
  fake.settingsState = { ...fake.settingsState, codexUsage: kept };
  fake.codexOnMachine = onMachine;
  setIpc(fake);
  render(<App />);
  await findTile("cinder");
  await waitFor(() => expect(useHive.getState().codexInstalled).toBe(onMachine));
}

const codexMeter = () => screen.queryByRole("meter", { name: "Codex 30-day limit" });

describe("Codex's limits in the top bar", () => {
  test("the last run's report shows, as of its time, while Codex is on this machine", async () => {
    await start(report(0.02, NOW - 2 * 3_600_000), true);
    const meter = await waitFor(() => {
      const found = codexMeter();
      expect(found).not.toBeNull();
      return found!;
    });
    expect(meter.getAttribute("aria-valuenow")).toBe("2");
    expect(meter.getAttribute("aria-valuetext")).toContain("as of");
    expect(meter.closest(".chip")?.classList.contains("stale")).toBe(true);
  });

  test("a report this run replaces it and is current", async () => {
    await start(report(0.02, NOW - 2 * 3_600_000), true);
    act(() => fake.live.emitCodexUsage(report(0.4, Date.now())));
    await waitFor(() => expect(codexMeter()?.getAttribute("aria-valuenow")).toBe("40"));
    const meter = codexMeter()!;
    expect(meter.getAttribute("aria-valuetext")).not.toContain("as of");
    expect(meter.closest(".chip")?.classList.contains("stale")).toBe(false);
  });

  test("without Codex on this machine nothing of it shows, a kept report included", async () => {
    await start(report(0.02, NOW), false);
    expect(codexMeter()).toBeNull();
    expect(screen.queryByLabelText(/Codex's limits/)).toBeNull();
  });

  test("with Codex on this machine and no report yet, nothing shows", async () => {
    await start(null, true);
    expect(screen.queryByLabelText(/Codex's limits/)).toBeNull();
  });

  // 7b.30 review finding 10: a report from a Codex process proves Codex is here, though the
  // check at start did not find it (installed since, or found another way).
  test("a report this run shows the bar though Codex was not found at start", async () => {
    await start(null, false);
    act(() => fake.live.emitCodexUsage(report(0.3, Date.now())));
    await waitFor(() => expect(codexMeter()?.getAttribute("aria-valuenow")).toBe("30"));
  });

  // 7b.30 re-review RR2: the start's check, answered after a report came, does not take back
  // what the report proved.
  test("a check that answers after a report does not hide the bar again", async () => {
    let answer: (found: boolean) => void = () => undefined;
    fake = createFake({ now: NOW });
    fake.settingsState = { ...fake.settingsState, codexUsage: null };
    fake.codexInstalled = () => new Promise<boolean>((resolve) => (answer = resolve));
    setIpc(fake);
    render(<App />);
    await findTile("cinder");
    act(() => fake.live.emitCodexUsage(report(0.3, Date.now())));
    await waitFor(() => expect(codexMeter()).not.toBeNull());
    await act(async () => answer(false));
    expect(useHive.getState().codexInstalled).toBe(true);
    expect(codexMeter()).not.toBeNull();
  });

  test("a window is named by its length", () => {
    expect(codexWindowName(300)).toEqual(["5h", "5-hour"]);
    expect(codexWindowName(10_080)).toEqual(["7d", "7-day"]);
    expect(codexWindowName(43_200)).toEqual(["30d", "30-day"]);
    expect(codexWindowName(45)).toEqual(["45m", "45-minute"]);
    expect(codexWindowName(null)).toEqual(["", ""]);
  });
});
