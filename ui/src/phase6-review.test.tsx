// Phase 6 code review: the Focus view's findings and the Monitor row's, each named by its id.

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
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

});
