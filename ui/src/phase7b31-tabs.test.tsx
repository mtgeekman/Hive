// Phase 7b.31: the active agents pane's tabs run newest first, left to right (the user's request,
// 2026-11-12), and an agent started through Hive's agent tools is titled by its model and start
// time, its task in the tooltip, so tasks that begin alike give tabs that read apart (the user's
// request, 2026-11-13). Subagents keep the title their task's description gives (the user's
// choice, 2026-11-13).

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { newestFirst, runAsJob, tabTitle } from "./chat/ActiveAgents";
import { clockTime } from "./chat/format";
import { createFake, type Fake } from "./fake";
import type { AgentRun, SideJob } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const SESSION = "cinder-s0";
const TASK = "You are continuing work on the flight sim.";

const job = (id: string, started: string | null, kind = "agent"): SideJob => ({
  id,
  kind,
  name: id,
  detail: `${id} task`,
  state: "started",
  started,
  ended: null,
  task: null,
});

const run = (session: string, startedMs: number, model = "qwen"): AgentRun => ({
  session,
  model,
  mode: "readOnly",
  task: TASK,
  startedMs,
  state: "running", endedMs: null
});

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

describe("the tabs' order", () => {
  test("newest first; a start not known, or not read, goes last; a tie keeps its order", () => {
    const jobs = [
      job("old", "2026-11-13T10:00:00.000Z"),
      job("unknown", null),
      job("new", "2026-11-13T12:00:00.000Z"),
      job("garbled", "not a time"),
      job("tie-a", "2026-11-13T11:00:00.000Z"),
      job("tie-b", "2026-11-13T11:00:00.000Z"),
    ];
    expect(newestFirst(jobs).map((j) => j.id)).toEqual(["new", "tie-a", "tie-b", "old", "unknown", "garbled"]);
  });

  test("leaves the list it is given as it was", () => {
    const jobs = [job("old", "2026-11-13T10:00:00.000Z"), job("new", "2026-11-13T12:00:00.000Z")];
    newestFirst(jobs);
    expect(jobs.map((j) => j.id)).toEqual(["old", "new"]);
  });
});

describe("a tab's title", () => {
  test("an agent of Hive's tools reads its model and start time; a subagent its description", () => {
    const at = Date.parse("2026-11-13T15:42:00.000Z");
    const agent = runAsJob(run("a", at), "Qwen on llama");
    expect(tabTitle(agent)).toBe(`Qwen on llama · ${clockTime(new Date(at).toISOString())}`);
    expect(tabTitle(job("sub", "2026-11-13T10:00:00.000Z"))).toBe("sub task");
    expect(tabTitle({ ...job("sub", null), detail: null })).toBe("sub");
  });

  test("a Codex agent reads its model without the prefix; no start known reads the name alone", () => {
    const codex = runAsJob(run("c", Date.now(), "codex:gpt-5.1-codex"), null);
    expect(codex.name).toBe("gpt-5.1-codex");
    expect(tabTitle({ ...codex, started: null })).toBe("gpt-5.1-codex");
    // A server no longer in Settings: its id, as before.
    expect(runAsJob(run("q", Date.now(), "qwen"), null).name).toBe("qwen");
  });
});

describe("the pane (the user's reports, 2026-11-12 and 13)", () => {
  async function pane() {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    await act(() => fake.live.warm({ session: SESSION, cwd: "E:/dev/cinder", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
    fireEvent.click(screen.getByRole("button", { name: /^Active agents/ }));
    return screen.findByRole("region", { name: /^Active agents/ });
  }

  test("two agents whose tasks begin alike have tabs that read apart, the task in each tooltip", async () => {
    const region = await pane();
    const first = run("cinder-s1", Date.now() - 3 * 3_600_000);
    const second = run("cinder-s2", Date.now() - 60_000);
    act(() => fake.live.emitState({ ...fake.live.liveState(SESSION)!, agents: [first, second], revision: 5000 }));
    const titles = within(region)
      .getAllByRole("tab")
      .filter((t) => t.getAttribute("title")?.includes(TASK))
      .map((t) => t.textContent);
    expect(titles).toHaveLength(2);
    expect(new Set(titles).size).toBe(2);
    for (const title of titles) expect(title).not.toContain("continuing");
  });

  test("a new agent takes the leftmost tab, the others moving right", async () => {
    const region = await pane();
    const before = within(region).getAllByRole("tab").map((t) => t.textContent);
    expect(before.length).toBeGreaterThan(0);
    act(() => fake.live.emitState({ ...fake.live.liveState(SESSION)!, agents: [run("cinder-s1", Date.now())], revision: 5000 }));
    const after = within(region).getAllByRole("tab").map((t) => t.textContent);
    expect(after[0]).toMatch(/qwen/i);
    expect(after.slice(1)).toEqual(before);
  });
});
