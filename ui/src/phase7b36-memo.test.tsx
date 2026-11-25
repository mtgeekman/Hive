// Phase 7b.36's review finding 9: the header's running-agents count merged the session's side jobs
// inside a store selector, so every store update (each streamed change included) ran the merge
// again. It is worked out only when what it reads changed.

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const calls = vi.hoisted(() => ({ sideJobs: 0 }));
vi.mock("./chat/RightPanel", async (load) => {
  const real = await load<typeof import("./chat/RightPanel")>();
  return {
    ...real,
    sideJobs: (...args: Parameters<typeof real.sideJobs>) => {
      calls.sideJobs += 1;
      return real.sideJobs(...args);
    },
  };
});

import { App } from "./App";
import { createFake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();

beforeEach(() => {
  useHive.setState(initial, true);
  setIpc(createFake({ now: Date.now() }));
});

afterEach(() => cleanup());

test("store updates that change nothing the count reads merge no side jobs", async () => {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
  const before = calls.sideJobs;
  for (let i = 0; i < 5; i += 1) act(() => useHive.setState({ error: null }));
  expect(calls.sideJobs - before).toBe(0);
  expect(screen.getByRole("button", { name: /^Active agents/ })).toBeTruthy();
});
