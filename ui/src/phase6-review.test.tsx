// Phase 6 code review: the Focus view's findings and the Monitor row's, each named by its id.

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { stateLabel } from "./chat/ToolRow";
import { createFake, type Fake } from "./fake";
import type { ToolCall } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const tile = (name: string) => screen.findByRole("button", { name: new RegExp(`^${name},`) });

const core = (name: string) => screen.findByRole("button", { name: new RegExp(`^${name},`) });

const calls = (prefix: string) => fake.calls.filter((c) => c.startsWith(prefix));

const pause = (ms: number) => act(() => new Promise((r) => setTimeout(r, ms)));

async function focus(project: string) {
  render(<App />);
  fireEvent.keyDown(await tile(project), { key: "f" });
  await core(`${project} session 1`);
}

describe("phase 6 review", () => {
  test("RV1: a Focus view that differs from the overview is read again once, not in a loop", async () => {
    const real = fake.focus.bind(fake);
    // Core already lists a session the overview the UI holds does not (its event is late).
    fake.focus = async (project) => {
      const read = await real(project);
      read.sessions.push({ ...read.sessions[0]!, summary: { ...read.sessions[0]!.summary, id: "core-only" } });
      return read;
    };
    await focus("cinder");
    await pause(300);
    expect(calls("focus ").length).toBeLessThanOrEqual(2);
  });

  test("RV3: a Monitor's row does not show the time its call took to start it", () => {
    const at = (s: number) => new Date(Date.UTC(2026, 9, 21, 10, 0, s)).toISOString();
    const call = (name: string, job: string): ToolCall => ({
      id: "t1",
      name,
      subject: "watch",
      agent: null,
      background: false,
      job,
      jobState: "done",
      time: at(0),
      input: { text: "{}", fullLen: 2, source: { offset: 0, len: 0, block: 0 } },
      result: {
        text: { text: "", fullLen: 0, source: { offset: 0, len: 0, block: 0 } },
        isError: false,
        images: 0,
        time: at(1),
        detail: null,
        launched: false,
      },
    });
    expect(stateLabel(call("Monitor", "shell"), "done")).toBe("done");
    // A subagent run in place still shows how long it ran.
    expect(stateLabel(call("Agent", "agent"), "done")).toBe("done · 1.0s");
  });

});
