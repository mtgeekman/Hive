// Regression tests for what the Phase 5a launch-bench run found (2026-10-19); each names the
// finding it pins.

import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { chooseSessions } from "./bench";
import { createFake, type Fake } from "./fake";
import type { SessionFacts, Tile } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

describe("Phase 5a bench", () => {
  // The largest real session has 952 changed files and about 300 side jobs; drawing every one
  // made each switch into it take about 150 ms against a 50 ms budget.
  test("B1: the right panel draws the newest side jobs and files, and the rest on request", async () => {
    const facts: SessionFacts = {
      model: "claude-opus-5-5",
      context: 1000,
      branch: "main",
      mode: null,
      files: Array.from({ length: 40 }, (_, i) => ({ path: `E:\\dev\\atlas\\f${i}.rs`, added: 1, removed: 0, created: false })),
      jobs: Array.from({ length: 30 }, (_, i) => ({ id: `j${i}`, kind: "agent", name: `agent ${i}`, detail: null, state: "done", started: null, ended: null, task: null })),
      lastReply: null,
      calls: [],
      codeMode: false,
    };
    fake.facts = async () => facts;
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    const panel = await screen.findByRole("complementary", { name: "This session" });
    await within(panel).findByText("f0.rs");
    expect(within(panel).getAllByRole("listitem")).toHaveLength(10 + 15);
    expect(within(panel).getByText("f14.rs")).toBeDefined();
    expect(within(panel).queryByText("f15.rs")).toBeNull();
    fireEvent.click(within(panel).getByRole("button", { name: "Show all 40 files" }));
    expect(within(panel).getByText("f39.rs")).toBeDefined();
    fireEvent.click(within(panel).getByRole("button", { name: "Show all 30 side jobs" }));
    expect(within(panel).getByText("agent 29")).toBeDefined();
  });

  // The largest session was also the second project's latest, so it was open before the bench
  // timed its "cold" open, which then measured a switch.
  test("B2: the sessions the bench opens cold leave out the largest, which it opens on its own", () => {
    const tile = (key: string, ids: string[]): Tile => ({
      key,
      name: key,
      alias: null,
      parent: null,
      path: key,
      cell: { q: 0, r: 0 },
      hue: 0,
      lastActiveMs: 0,
      sessions: ids.map((id) => ({ id, title: null, lastPrompt: null, modifiedMs: 0, live: "notLive" })),
      live: 0,
      busy: 0,
      unsaved: 0,
    });
    const tiles = [tile("a", ["a1"]), tile("big", ["huge", "b2"]), tile("c", ["c1"]), tile("empty", []), tile("d", ["d1"])];
    expect(chooseSessions(tiles, "huge", 3)).toEqual([
      { project: "a", session: "a1" },
      { project: "c", session: "c1" },
      { project: "d", session: "d1" },
    ]);
    expect(chooseSessions(tiles, null, 2)).toEqual([
      { project: "a", session: "a1" },
      { project: "big", session: "huge" },
    ]);
  });
});
