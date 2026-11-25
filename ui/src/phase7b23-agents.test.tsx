// Phase 7b.23, item 238: the active agents pane beside the chat, a tab for each subagent running
// or ended within the minutes the settings page sets, in the preview's place.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { recentAgents } from "./chat/ActiveAgents";
import { createFake, type Fake } from "./fake";
import type { SideJob } from "./generated/core";
import { setIpc } from "./ipc";
import { previewIsOpen, useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const NOW = Date.parse("2026-11-06T12:00:00.000Z");
const ago = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString();
const job = (id: string, kind: string, state: string, ended: number | null, forked?: boolean): SideJob => ({
  id,
  kind,
  name: id,
  detail: null,
  state,
  started: ago(60),
  ended: ended === null ? null : ago(ended),
  task: null,
  ...(forked === undefined ? {} : { forked }),
});

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

describe("which subagents get a tab", () => {
  test("running ones, and ended ones within the minutes; forks, not skills run in the session; no shells", () => {
    const jobs = [
      job("running", "agent", "started", null),
      job("ended-10", "agent", "done", 10),
      job("ended-20", "agent", "failed", 20),
      job("stopped", "agent", "stopped", null),
      job("fork", "skill", "done", 3, true),
      job("inline", "skill", "done", 3, false),
      job("unknown", "skill", "started", null),
      job("shell", "shell", "started", null),
    ];
    expect(recentAgents(jobs, NOW, 15).map((j) => j.id)).toEqual(["running", "ended-10", "fork", "unknown"]);
    expect(recentAgents(jobs, NOW, 25).map((j) => j.id)).toContain("ended-20");
  });
});

describe("the active agents pane (item 238)", () => {
  async function chat() {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
  }

  test("opens from its button with a tab per subagent, and the first one's transcript", async () => {
    await chat();
    fireEvent.click(screen.getByRole("button", { name: /^Active agents/ }));
    const pane = await screen.findByRole("region", { name: /^Active agents/ });
    const tabs = within(pane).getAllByRole("tab").map((t) => t.textContent);
    // cinder-s0's skill (running, not known to be inline) and its Explore, ended 5 minutes ago;
    // not its shell. The ended one's tab starts with its mark (7b.36).
    expect(tabs).toEqual(["doc-reconcile", "✓Found 23 #[pyfunction] exports in 6 files"]);
    fireEvent.click(within(pane).getByRole("tab", { name: /Found 23/ }));
    await waitFor(() => expect(fake.calls).toContain("openAgent cinder-s0 cinder-s0-j2"));
    expect(await within(pane).findByText("The task given to cinder-s0-j2")).toBeTruthy();
  });

  test("a tab closes, and the pane and the preview take turns in one place", async () => {
    await chat();
    fireEvent.click(screen.getByRole("button", { name: /^Active agents/ }));
    const pane = await screen.findByRole("region", { name: /^Active agents/ });
    fireEvent.click(within(pane).getByRole("button", { name: "Close doc-reconcile" }));
    expect(within(pane).getAllByRole("tab")).toHaveLength(1);
    fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    expect(screen.queryByRole("region", { name: /^Active agents/ })).toBeNull();
    expect(screen.getByRole("region", { name: "Preview" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /^Active agents/ }));
    expect(screen.queryByRole("region", { name: "Preview" })).toBeNull();
    expect(previewIsOpen(useHive.getState())).toBe(false);
  });

  test("an ended agent past the settings' minutes has no tab", async () => {
    // The fake's history as of six minutes ago: its Explore ended eleven minutes before now.
    fake = createFake({ now: Date.now() - 6 * 60_000 });
    setIpc(fake);
    await chat();
    fireEvent.click(screen.getByRole("button", { name: /^Active agents/ }));
    const pane = await screen.findByRole("region", { name: /^Active agents/ });
    // Within the default 15 minutes.
    expect(within(pane).getAllByRole("tab")).toHaveLength(2);
    act(() => useHive.setState({ settings: { ...useHive.getState().settings!, agentsRecent: 10 } }));
    expect(within(pane).getAllByRole("tab").map((t) => t.textContent)).toEqual(["doc-reconcile"]);
  });
});
