// Phase 7b.47 (the user's request of 2026-12-13): the rail can show only the projects active within
// 1, 3, 7, 14 or 30 days, 7 by default. A clock button switches between all and recent (all to
// start, remembered); right-clicking it, or Settings' Projects section, picks the days. Pinned,
// running or waiting projects and the one showing always stay; a project stays for a recent
// sub-project.

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { Rail } from "./chat/Rail";
import { keepSections, recentKeeper } from "./chat/railRules";
import { SettingsPage } from "./chrome/Settings";
import { createFake, type Fake } from "./fake";
import type { Tile } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const DAY = 86_400_000;
const NOW = Date.UTC(2026, 11, 13, 12);

function tile(name: string, daysAgo: number, extra: Partial<Tile> = {}): Tile {
  return { key: `E:\\${name}`, name, alias: null, parent: null, path: null, cell: { q: 0, r: 0 }, hue: 0, lastActiveMs: NOW - daysAgo * DAY, sessions: [], live: 0, busy: 0, unsaved: 0, ...extra };
}

describe("the recent filter's rule", () => {
  const recent = { on: true, days: 7 };
  const none = new Set<string>();

  test("keeps what was active within the days, to the edge, and everything when off", () => {
    const keeps = recentKeeper(recent, NOW, none);
    expect(keeps(tile("edge", 7))).toBe(true);
    expect(keeps({ ...tile("past", 7), lastActiveMs: NOW - 7 * DAY - 1 })).toBe(false);
    expect(recentKeeper({ on: false, days: 7 }, NOW, none)(tile("old", 400))).toBe(true);
    expect(recentKeeper(null, NOW, none)(tile("old", 400))).toBe(true);
  });

  test("keeps an old project that runs, is in `always`, or has a recent, running or kept sub-project", () => {
    const old = tile("old", 40);
    expect(recentKeeper(recent, NOW, none)({ ...old, live: 1 })).toBe(true);
    expect(recentKeeper(recent, NOW, new Set([old.key]))(old)).toBe(true);
    const sub = (s: Tile) => new Map([[old.key, [s]]]);
    expect(recentKeeper(recent, NOW, none, sub(tile("new-sub", 1)))(old)).toBe(true);
    expect(recentKeeper(recent, NOW, none, sub(tile("live-sub", 40, { live: 1 })))(old)).toBe(true);
    const kept = tile("kept-sub", 40);
    expect(recentKeeper(recent, NOW, new Set([kept.key]), sub(kept))(old)).toBe(true);
    expect(recentKeeper(recent, NOW, none, sub(tile("old-sub", 40)))(old)).toBe(false);
  });

  test("narrows each section", () => {
    const keeps = recentKeeper(recent, NOW, none);
    const shown = keepSections({ pinned: [tile("p-new", 1), tile("p-old", 40)], live: [tile("l", 40, { live: 1 }), tile("l-old", 40)], rest: [tile("r-new", 2), tile("r-old", 9)] }, keeps);
    expect([shown.pinned, shown.live, shown.rest].map((l) => l.map((t) => t.name))).toEqual([["p-new"], ["l"], ["r-new"]]);
  });
});

const initial = useHive.getState();
let fake: Fake;

beforeEach(async () => {
  // The rail reads the clock: held at the tiles' NOW, or a tile a day old ages past the days by
  // the calendar (it did on 2026-12-19, six days after the test was written).
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(NOW);
  useHive.setState(initial, true);
  fake = createFake({ now: NOW });
  setIpc(fake);
  const overview = await fake.overview();
  const tiles = [tile("fresh", 1), tile("stale", 20), tile("pinned-old", 50), tile("waits-old", 50), tile("runs-old", 50, { live: 1 }), tile("shown-old", 50)];
  act(() =>
    useHive.setState({
      overview: { ...overview, tiles, pinned: ["E:\\pinned-old"], groups: [], regions: [], folded: [] },
      waiting: [{ project: "E:\\waits-old", session: "s-waits" }],
      settings: { ...fake.settingsState, railOpen: true },
    }),
  );
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const names = () => screen.queryAllByRole("button").map((b) => b.getAttribute("data-key")).filter((k): k is string => k !== null && k.startsWith("E:\\")).map((k) => k.slice(3));
const clock = () => screen.getByRole("button", { name: /Only projects active in the last/ });

describe("the rail's clock button", () => {
  test("starts at all projects, then shows the recent ones with the pinned, waiting, running and showing", () => {
    render(<Rail current="E:\shown-old" />);
    expect(clock().getAttribute("aria-pressed")).toBe("false");
    expect(names().sort()).toEqual(["fresh", "pinned-old", "runs-old", "shown-old", "stale", "waits-old"]);
    fireEvent.click(clock());
    expect(fake.calls).toContain(`setRailRecent ${JSON.stringify({ on: true, days: 7 })}`);
    expect(clock().getAttribute("aria-pressed")).toBe("true");
    expect(names().sort()).toEqual(["fresh", "pinned-old", "runs-old", "shown-old", "waits-old"]);
    fireEvent.click(clock());
    expect(names()).toContain("stale");
  });

  test("right-click picks the days and switches to them; All projects switches back", () => {
    render(<Rail current={null} />);
    fireEvent.contextMenu(clock());
    const menu = screen.getByRole("menu", { name: "Show projects active in" });
    const items = within(menu).getAllByRole("menuitemradio");
    expect(items.map((i) => i.textContent)).toEqual(["All projects", "Active in the last 1 day", "Active in the last 3 days", "Active in the last 7 days", "Active in the last 14 days", "Active in the last 30 days"]);
    expect(items[0]!.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(within(menu).getByRole("menuitemradio", { name: "Active in the last 30 days" }));
    expect(fake.calls).toContain(`setRailRecent ${JSON.stringify({ on: true, days: 30 })}`);
    expect(screen.queryByRole("menu")).toBeNull();
    expect(names()).toContain("stale");
    expect(names()).not.toContain("shown-old");
    fireEvent.contextMenu(clock());
    expect(screen.getByRole("menuitemradio", { name: "Active in the last 30 days" }).getAttribute("aria-checked")).toBe("true");
    fireEvent.click(screen.getByRole("menuitemradio", { name: "All projects" }));
    expect(fake.calls).toContain(`setRailRecent ${JSON.stringify({ on: false, days: 30 })}`);
    expect(names()).toContain("shown-old");
  });

  test("says so when no project is recent", () => {
    act(() => useHive.setState({ overview: { ...useHive.getState().overview!, tiles: [tile("stale", 20)], pinned: [] }, waiting: [] }));
    render(<Rail current={null} />);
    fireEvent.click(clock());
    expect(screen.getByText("No project active in the last 7 days")).toBeTruthy();
  });
});

describe("Settings' Projects section", () => {
  test("sets the same filter", () => {
    act(() => useHive.setState({ settingsSection: "projects" }));
    render(<SettingsPage />);
    const select = screen.getByLabelText<HTMLSelectElement>("The rail shows");
    expect(select.value).toBe("all");
    fireEvent.change(select, { target: { value: "3" } });
    expect(fake.calls).toContain(`setRailRecent ${JSON.stringify({ on: true, days: 3 })}`);
    expect(select.value).toBe("3");
    fireEvent.change(select, { target: { value: "all" } });
    expect(fake.calls).toContain(`setRailRecent ${JSON.stringify({ on: false, days: 3 })}`);
  });
});
