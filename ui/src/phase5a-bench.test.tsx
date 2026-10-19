// Regression tests for what the Phase 5a launch-bench run found (2026-10-19); each names the
// finding it pins.

import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { SessionFacts } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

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
      files: Array.from({ length: 40 }, (_, i) => ({ path: `E:\\dev\\atlas\\f${i}.rs`, added: 1, removed: 0, created: false })),
      jobs: Array.from({ length: 30 }, (_, i) => ({ id: `j${i}`, kind: "agent", name: `agent ${i}`, detail: null, state: "done" })),
    };
    fake.facts = async () => facts;
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: /^atlas,/ }));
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
});
