// Phase 7b.6's smaller fixes (decided 2026-10-28): each describe names its item.

import { cleanup, render, screen } from "@testing-library/react";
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
const HOUR = 3_600_000;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: NOW });
  setIpc(fake);
});

afterEach(() => cleanup());

describe("item 37: each usage bar shows its percentage used", () => {
  function usage(five: number, fiveResets: number): PlanUsage {
    return {
      fiveHour: { used: five, resetsAt: Math.round(fiveResets / 1000) },
      sevenDay: { used: 0.524, resetsAt: Math.round((NOW + 76 * HOUR) / 1000) },
      seenMs: NOW - HOUR,
    };
  }
  const shown = (name: string) => screen.getByRole("meter", { name }).nextElementSibling?.textContent;

  test("beside each bar, rounded as the meter rounds it", async () => {
    fake.settingsState = { ...fake.settingsState, planUsage: usage(0.18, NOW + 2 * HOUR) };
    render(<App />);
    await findTile("cinder");
    await screen.findByRole("meter", { name: "5-hour limit" });
    expect(shown("5-hour limit")).toBe("18%");
    expect(shown("7-day limit")).toBe("52%");
  });

  test("a window that has started again shows 0%, as its bar is drawn empty", async () => {
    fake.settingsState = { ...fake.settingsState, planUsage: usage(0.9, NOW - HOUR) };
    render(<App />);
    await findTile("cinder");
    await screen.findByRole("meter", { name: "5-hour limit" });
    expect(shown("5-hour limit")).toBe("0%");
  });
});
