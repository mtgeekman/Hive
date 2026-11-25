// Phase 7b.36: the header's Active agents button carries how many of the session's agents run now
// (the user's request of 2026-11-24, counting the session in view, running or waiting on the user:
// the user's choice of 2026-11-25), and shows no number when none does.

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { runningAgents } from "./chat/ActiveAgents";
import { createFake, type Fake } from "./fake";
import type { AgentRun, SideJob } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const SESSION = "cinder-s0";

const job = (id: string, kind: string, state: string, forked?: boolean): SideJob =>
  ({ id, kind, name: id, detail: null, state, started: "2026-11-25T10:00:00.000Z", ended: state === "started" ? null : "2026-11-25T10:05:00.000Z", task: null, forked }) as SideJob;

const run = (session: string, state: AgentRun["state"]): AgentRun => ({ session, model: "qwen", mode: "readOnly", task: "t", startedMs: Date.now(), state });

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

describe("runningAgents", () => {
  const jobs = [
    job("sub-running", "agent", "started"),
    job("sub-done", "agent", "done"),
    job("shell", "shell", "started"),
    job("skill-inline", "skill", "started", false),
    job("skill-maybe-forked", "skill", "started"),
  ];
  const runs = [run("r1", "running"), run("r2", "waiting"), run("r3", "done"), run("r4", "failed")];
  const state = (process: string) =>
    ({
      facts: { [SESSION]: { jobs } },
      live: { [SESSION]: { jobs: [], agents: runs, process: { kind: process } } },
      overview: null,
    }) as never;

  test("counts running subagents, forked skills and the agents of Hive's tools running or waiting", () => {
    // sub-running, skill-maybe-forked, r1, r2; not the ended ones, the shell or the inline skill.
    expect(runningAgents(state("live"), SESSION)).toBe(4);
  });

  test("a subagent whose process is gone is stopped, not running", () => {
    // A skill has no end of its own (`sideJobs`), so the pane's tab and the count keep it.
    expect(runningAgents(state("exited"), SESSION)).toBe(3);
  });

  test("a session with nothing read counts none", () => {
    expect(runningAgents({ facts: {}, live: {}, overview: null } as never, SESSION)).toBe(0);
  });
});

describe("the header's button", () => {
  async function chat() {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    await act(() => fake.live.warm({ session: SESSION, cwd: "E:/dev/cinder", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
  }
  const button = () => screen.getByRole("button", { name: /^Active agents/ });

  test("shows how many run, and no number once they end", async () => {
    await chat();
    // The demo session's history holds a subagent that runs still.
    const base = runningAgents(useHive.getState(), SESSION);
    expect(within(button()).getByLabelText(`${base} running`)).toBeTruthy();
    act(() => fake.live.emitState({ ...fake.live.liveState(SESSION)!, agents: [run("cinder-s1", "running"), run("cinder-s2", "waiting")], revision: 5000 }));
    expect(within(button()).getByLabelText(`${base + 2} running`).textContent?.trim()).toBe(String(base + 2));
    act(() => fake.live.emitState({ ...fake.live.liveState(SESSION)!, agents: [run("cinder-s1", "done"), run("cinder-s2", "stopped")], revision: 5001 }));
    expect(within(button()).getByLabelText(`${base} running`)).toBeTruthy();
  });

  test("no number when none runs", async () => {
    await chat();
    // The history's running subagent taken away, and no agent of Hive's tools.
    act(() => useHive.setState((s) => ({ facts: { ...s.facts, [SESSION]: { ...s.facts[SESSION]!, jobs: [] } } })));
    act(() => fake.live.emitState({ ...fake.live.liveState(SESSION)!, jobs: [], agents: [], revision: 5000 }));
    expect(runningAgents(useHive.getState(), SESSION)).toBe(0);
    expect(within(button()).queryByLabelText(/running$/)).toBeNull();
    expect(button().textContent).toBe("Active agents");
  });
});
