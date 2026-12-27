// Phase 7b.3, the plan's usage limits in the top bar (enhancement plan-usage-limits, decided
// 2026-10-24): beside the plan, the 5-hour and the 7-day windows as small bars, their numbers
// and when each starts again on hover. The last report is kept across restarts and says when it
// was seen until a process Hive runs reports again.

import { NO_LIMITS } from "./chrome/limitShares";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { PlanUsage, Settings } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
// The bar reads the real clock.
const NOW = Date.now();
const HOUR = 3_600_000;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

function usage(five: number, seven: number, seenMs: number, fiveResets = NOW + 2 * HOUR): PlanUsage {
  return {
    fiveHour: { used: five, resetsAt: Math.round(fiveResets / 1000) },
    sevenDay: { used: seven, resetsAt: Math.round((NOW + 76 * HOUR) / 1000) },
    seenMs,
  };
}

async function start(settings: Pick<Settings, "version" | "timelineZoom" | "planUsage">, read?: Promise<void>) {
  fake = createFake({ now: NOW });
  // The fields added since 7b.3 (the rail, the settings page, 7b.6's, 7b.7's and 7b.8's) at their defaults.
  fake.settingsState = {
    ...settings,
    railOpen: false,
    railRecent: { on: false, days: 7 },
    agentsUnasked: {},
    compactBanner: false,
    promptSuggestions: false,
    autoCompact: { on: false, idleMinutes: 10, claudeAt: 200000, codexAt: 180000 },
    autoCompactions: {},
    features: { notes: true, commands: true, git: true, preview: true, inbox: true },
    showThinking: false,
    toolFolds: { projects: {}, sessions: {} },
    showHiveMessages: false,
    chatFont: null,
    chatFontSize: null,
    chatGround: null,
    projectFolder: null,
    previews: {},
    terminalKey: null,
    composerHeight: null,
    previewWidth: null,
    rightPanelWidth: null,
    filePaneHeight: null,
    usageGoal: null, usageLimits: NO_LIMITS, optimizePrompt: null, defaultModel: null, defaultEffort: null, subTabs: [], chatWidth: null, compactAt: null, defaultMode: null, spendLimits: { day: null, week: null, month: null }, agentsRecent: null, defaultShell: null, hiveLinks: false,
    artifacts: false,
    linkClick: "browser",
    openSites: [],
    folded: {},
    pinnedSessions: {},
    hiddenSessions: {},
    previewTabs: {},
    previewTabCap: null,
    localServers: [],
    explainServer: null,
    localSessions: {},
    agentSessions: [],
    agentParents: {},
    taskLists: false,
    hiddenSubprojects: [],
    tasksFinishedShown: false,
    chatFolder: null,
    chatFoldersBefore: [],
  };
  if (read) {
    const settle = fake.settings.bind(fake);
    fake.settings = async () => {
      await read;
      return settle();
    };
  }
  setIpc(fake);
  render(<App />);
  await findTile("cinder");
}

const meter = (name: string) => screen.getByRole("meter", { name });

describe("a change accepted to a CLAUDE.md, as the shell says so (item 161)", () => {
  test("opens the project's editor and hands it the text, unsaved", async () => {
    await start({ version: 1, timelineZoom: null, planUsage: null });
    act(() => useHive.setState({ view: { kind: "session", project: "E:\\\\p", session: "s" } }));
    act(() => fake.emitClaudeMdEdit({ project: "E:\\\\p", file: "global", text: "# New" }));
    const state = useHive.getState();
    expect(state.claudeMdOpen).toBe("E:\\\\p");
    expect(state.claudeMdEdits[0]).toMatchObject({ project: "E:\\\\p", file: "global", text: "# New" });
    expect(fake.calls.filter((c) => c.startsWith("claudeMdSave"))).toEqual([]);
    act(() => useHive.setState({ claudeMdOpen: null, claudeMdEdits: [], view: { kind: "hive" } }));
  });
});

describe("the daily goal's notice as a report arrives (item 159)", () => {
  /**
   * A report with the 7-day window in its fourth day. The window's end is fixed, as a real
   * window's is: read from the clock per report, two reports a second apart had different ends,
   * so a notice already told was told again (the goal's key holds the end).
   */
  const resetsAt = Math.round((NOW + 3.5 * 86_400_000) / 1000);
  const dayFour = (seven: number): PlanUsage => ({
    fiveHour: null,
    sevenDay: { used: seven, resetsAt },
    seenMs: Date.now(),
  });

  test("a report near the goal raises the banner and the flash, once, and Dismiss ends it", async () => {
    await start({ version: 1, timelineZoom: null, planUsage: null });
    act(() => useHive.setState({ settings: { ...useHive.getState().settings!, usageGoal: { perDay: 14, notify: true, within: 5 } }, goalNotice: null }));
    const flashes = () => fake.calls.filter((c) => c === "flashWindow").length;
    act(() => fake.live.emitUsage(dayFour(0.3)));
    expect(useHive.getState().goalNotice).toBeNull();
    expect(flashes()).toBe(0);
    act(() => fake.live.emitUsage(dayFour(0.53)));
    expect(useHive.getState().goalNotice).toContain("close to today's goal of 56%");
    expect(flashes()).toBe(1);
    act(() => useHive.getState().dismissGoalNotice());
    act(() => fake.live.emitUsage(dayFour(0.54)));
    expect(useHive.getState().goalNotice).toBeNull();
    expect(flashes()).toBe(1);
  });

  test("with the notice off a report over the goal says nothing", async () => {
    await start({ version: 1, timelineZoom: null, planUsage: null });
    act(() => useHive.setState({ settings: { ...useHive.getState().settings!, usageGoal: { perDay: 14, notify: false, within: 5 } }, goalNotice: null }));
    act(() => fake.live.emitUsage(dayFour(0.9)));
    expect(useHive.getState().goalNotice).toBeNull();
    expect(fake.calls).not.toContain("flashWindow");
  });
});

describe("the plan's usage", () => {
  test("kept from the last run shows beside the plan, saying when it was seen", async () => {
    await start({ version: 1, timelineZoom: null, planUsage: usage(0.18, 0.52, NOW - 3 * HOUR) });
    const five = await screen.findByRole("meter", { name: "5-hour limit" });
    expect(five.getAttribute("aria-valuenow")).toBe("18");
    expect(meter("7-day limit").getAttribute("aria-valuenow")).toBe("52");
    expect(five.getAttribute("aria-valuetext")).toMatch(/^5-hour limit: 18% used · resets .+ \(in \d+h \d+m\) · as of \dh ago$/);
    expect(meter("7-day limit").getAttribute("aria-valuetext")).toMatch(/\(in 3d \d+h\)/);
    expect(five.closest(".chip")!.className).toContain("stale");
  });

  test("a process's report replaces it, and says nothing of when", async () => {
    await start({ version: 1, timelineZoom: null, planUsage: usage(0.18, 0.52, NOW - 3 * HOUR) });
    await screen.findByRole("meter", { name: "5-hour limit" });
    act(() => fake.live.emitUsage(usage(0.25, 0.53, Date.now())));
    await waitFor(() => expect(meter("5-hour limit").getAttribute("aria-valuenow")).toBe("25"));
    expect(meter("5-hour limit").getAttribute("aria-valuetext")).not.toContain("as of");
    expect(meter("5-hour limit").closest(".chip")!.className).not.toContain("stale");
  });

  test("a report that comes before the settings are read is not undone by them", async () => {
    let release = () => {};
    const read = new Promise<void>((resolve) => (release = resolve));
    await start({ version: 1, timelineZoom: 50, planUsage: usage(0.18, 0.52, NOW - 3 * HOUR) }, read);
    act(() => fake.live.emitUsage(usage(0.4, 0.6, Date.now())));
    await act(async () => release());
    await waitFor(() => expect(useHive.getState().settings?.timelineZoom).toBe(50));
    expect(meter("5-hour limit").getAttribute("aria-valuenow")).toBe("40");
  });

  test("a window that has started again since it was seen says so", async () => {
    await start({ version: 1, timelineZoom: null, planUsage: usage(0.9, 0.5, NOW - 8 * HOUR, NOW - HOUR) });
    const five = await screen.findByRole("meter", { name: "5-hour limit" });
    expect(five.getAttribute("aria-valuetext")).toMatch(/has started again since/);
    // Drawn empty since review RV2: what it held before it started again is gone.
    expect(five.className).not.toContain("high");
  });

  test("none known shows no bars", async () => {
    await start({ version: 0, timelineZoom: null, planUsage: null });
    expect(screen.queryByRole("meter")).toBeNull();
  });
});
