// Phase 7b.37: the user's bug reports of 2026-11-26.

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { AgentRun } from "./generated/core";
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

// An agent Hive's tools started (a qwen agent) kept its tab in Active agents for ever once it
// ended: "Agents stay" timed only subagents, and the run kept no end to time from.
describe("Active agents and Agents stay", () => {
  test("an agent of Hive's tools leaves its tab once it ended longer ago than Agents stay", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    const session = "cinder-s0";
    await act(() => fake.live.warm({ session, cwd: "E:/dev/cinder", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
    fireEvent.click(screen.getByRole("button", { name: /^Active agents/ }));
    const region = await screen.findByRole("region", { name: "Active agents" });
    const minutes = useHive.getState().settings?.agentsRecent ?? 15;
    const at = Date.now();
    const run = (id: string, state: AgentRun["state"], endedMs: number | null, model: string) => ({ session: id, model, mode: "edits" as const, task: "t", startedMs: at - 3_600_000, state, endedMs });
    act(() =>
      fake.live.emitState({
        ...fake.live.liveState(session)!,
        agents: [run("r-old", "done", at - (minutes + 1) * 60_000, "old-model"), run("r-new", "done", at - 60_000, "new-model"), run("r-going", "running", null, "going-model")],
        revision: 5000,
      }),
    );
    const titles = () => within(region).getAllByRole("tab").map((t) => t.textContent ?? "");
    expect(titles().some((t) => t.includes("old-model"))).toBe(false);
    expect(titles().some((t) => t.includes("new-model"))).toBe(true);
    expect(titles().some((t) => t.includes("going-model"))).toBe(true);
  });
});

// A session lays a tab's page out at a size (viewport, the user's request of 2026-11-26): the bar
// says the size, and the user can reset it.
describe("the preview's page size", () => {
  test("shows the size a session asked for, and resets it", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    const project = (useHive.getState().view as { project: string }).project;
    await act(() => useHive.getState().openPreviewTab(project, "http://localhost:5173/", true));
    act(() => useHive.getState().setPreviewOpen(true));
    const pane = await screen.findByRole("region", { name: "Preview" });
    const tab = useHive.getState().previewTabs[project]!.shown!;
    expect(within(pane).queryByLabelText("Page size")).toBeNull();
    act(() => fake.emitPreviewViewport(project, tab, { width: 1440, height: 900 }));
    expect(within(pane).getByLabelText("Page size").textContent).toBe("1440 x 900");
    fireEvent.click(within(pane).getByRole("button", { name: "Reset the page size" }));
    expect(fake.calls).toContain(`previewViewportReset ${tab}`);
    expect(within(pane).queryByLabelText("Page size")).toBeNull();
  });

  // Re-review RR1: a reset that failed is said, and the bar keeps the size the page still has.
  test("a reset that failed says so and keeps the size", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    const project = (useHive.getState().view as { project: string }).project;
    await act(() => useHive.getState().openPreviewTab(project, "http://localhost:5173/", true));
    act(() => useHive.getState().setPreviewOpen(true));
    const pane = await screen.findByRole("region", { name: "Preview" });
    const tab = useHive.getState().previewTabs[project]!.shown!;
    act(() => fake.emitPreviewViewport(project, tab, { width: 1440, height: 900 }));
    fake.previewViewportReset = async () => {
      throw "The page size was not reset, and the page keeps it: WebView2 did not answer in 10 s";
    };
    fireEvent.click(within(pane).getByRole("button", { name: "Reset the page size" }));
    expect((await within(pane).findByRole("alert")).textContent).toContain("was not reset");
    expect(within(pane).getByLabelText("Page size").textContent).toBe("1440 x 900");
    // Third round T2: a reset that works after it takes the failure's word away.
    fake.previewViewportReset = async (p, t) => fake.emitPreviewViewport(p, t, null);
    fireEvent.click(within(pane).getByRole("button", { name: "Reset the page size" }));
    await act(async () => {});
    expect(within(pane).queryByText(/was not reset/)).toBeNull();
    expect(within(pane).queryByLabelText("Page size")).toBeNull();
  });
});

// The git pane's refresh left the Tags tab's list as it was: a tag made outside Hive (a terminal,
// a fetch) showed only once the tab was opened again.
describe("the git pane's Tags tab", () => {
  test("reads its list again on the pane's refresh", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    act(() => useHive.getState().setGitOpen(true));
    const pane = await screen.findByRole("region", { name: "Git pane" });
    fireEvent.click(within(pane).getByRole("tab", { name: /^Tags/ }));
    const list = await within(pane).findByRole("list", { name: "Tags" });
    expect(within(list).queryByText("v9.9.9")).toBeNull();
    fake.git.tags.unshift({ name: "v9.9.9", commit: "57942b5", annotated: false, subject: "made in a terminal", timeMs: Date.now() });
    fireEvent.click(within(pane).getByRole("button", { name: "Read the repository again" }));
    expect(await within(pane).findByText("v9.9.9")).toBeTruthy();
  });

  // Review finding 7: one failed read hid the list for good, since a read that worked never
  // cleared the problem it left.
  test("a read that works after one that failed shows the list again", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    act(() => useHive.getState().setGitOpen(true));
    const pane = await screen.findByRole("region", { name: "Git pane" });
    const real = fake.gitTags.bind(fake);
    fake.gitTags = async () => {
      fake.gitTags = real;
      throw "fatal: Unable to read the tags: the repository is locked";
    };
    fireEvent.click(within(pane).getByRole("tab", { name: /^Tags/ }));
    expect(await within(pane).findByText(/the repository is locked/)).toBeTruthy();
    fireEvent.click(within(pane).getByRole("button", { name: "Read the repository again" }));
    expect(await within(pane).findByRole("list", { name: "Tags" })).toBeTruthy();
    expect(within(pane).queryByText(/the repository is locked/)).toBeNull();
  });
});
