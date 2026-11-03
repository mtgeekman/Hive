// Phase 7b.3, the context broken down (enhancement context-breakdown, decided 2026-10-24): the
// right panel's Context row opens into what fills the context, as the session's process says
// (`get_context_usage`), asked when it opens and again as each turn ends while it is open. A
// session with no process running shows the transcript's total only: opening the row never
// starts a process (pillar 2).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { ContextBreakdown } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

const part = (name: string, tokens: number, kind = "used") => ({ name, tokens, kind, group: null, path: null });

function breakdown(messages: number): ContextBreakdown {
  return {
    session: "atlas-s0",
    total: 20_422 + messages,
    max: 1_000_000,
    autoCompactAt: 967_000,
    parts: [
      part("System prompt", 3276),
      part("System tools", 14907),
      part("System tools (deferred)", 15502, "deferred"),
      part("Skills", 2239),
      part("Messages", messages),
      part("Autocompact buffer", 33000, "buffer"),
      part("Free space", 946_568, "free"),
    ],
    messages: messages > 10 ? [part("Attachments", 3000), part("Your messages", 6)] : [],
    skills: [part("dataviz", 482), part("loop", 115)],
    memoryFiles: [],
    mcpTools: [],
    agents: [],
    readMs: Date.now(),
  };
}

/** Opens atlas's newest session; `live` starts its process first. */
async function open(live: boolean) {
  fake = createFake({ now: Date.now() });
  let reads = 0;
  fake.readContext = async (session) => {
    fake.calls.push(`readContext ${session}`);
    if (useHive.getState().live[session]?.process.kind !== "live") throw "The session has no process running.";
    reads += 1;
    fake.live.emitContext(breakdown(reads === 1 ? 10 : 3949));
  };
  setIpc(fake);
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await screen.findByRole("region", { name: "Conversation" });
  if (live) {
    act(() => void fake.live.warm({ session: "atlas-s0", cwd: "E:\\dev\\atlas", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
    await waitFor(() => expect(useHive.getState().live["atlas-s0"]?.process.kind).toBe("live"));
  }
  return screen.getByRole("complementary", { name: "This session" });
}

const reads = () => fake.calls.filter((c) => c.startsWith("readContext"));

function turnEnds() {
  const state = useHive.getState().live["atlas-s0"]!;
  act(() => fake.live.emitState({ ...state, turns: state.turns + 1, revision: state.revision + 1 }));
}

describe("the Context row", () => {
  test("opens into what fills the context, as the running process says", async () => {
    const panel = await open(true);
    const row = within(panel).getByRole("button", { name: /^Context/ });
    expect(row.getAttribute("aria-expanded")).toBe("false");
    expect(reads()).toEqual([]);
    fireEvent.click(row);
    const shown = await within(panel).findByRole("list", { name: "What fills the context" });
    expect(reads()).toEqual(["readContext atlas-s0"]);
    expect(within(shown).getByText("System prompt")).toBeDefined();
    expect(within(shown).getByText("System tools (deferred)")).toBeDefined();
    expect(within(panel).getByText(/^20k tokens of 1M/)).toBeDefined();
    // The skills listed, behind their own toggle.
    fireEvent.click(within(panel).getByRole("button", { name: /^Skills listed/ }));
    expect(within(panel).getByText("dataviz")).toBeDefined();
  });

  test("is asked again as each turn ends while it is open, and not once it is closed", async () => {
    const panel = await open(true);
    fireEvent.click(within(panel).getByRole("button", { name: /^Context/ }));
    await within(panel).findByRole("list", { name: "What fills the context" });
    turnEnds();
    await waitFor(() => expect(reads()).toHaveLength(2));
    // The messages, by kind.
    expect(await within(panel).findByText("Attachments")).toBeDefined();
    fireEvent.click(within(panel).getByRole("button", { name: /^Context/ }));
    turnEnds();
    await new Promise((r) => setTimeout(r, 50));
    expect(reads()).toHaveLength(2);
  });

  test("with no process running, shows the transcript's total and starts none", async () => {
    const panel = await open(false);
    fireEvent.click(within(panel).getByRole("button", { name: /^Context/ }));
    expect(await within(panel).findByText(/none is running/)).toBeDefined();
    expect(reads()).toEqual([]);
    expect(fake.calls.some((c) => c.startsWith("warm"))).toBe(false);
  });

  test("waits for a starting process to answer initialize, as p34 asked it", async () => {
    const panel = await open(true);
    const state = useHive.getState().live["atlas-s0"]!;
    act(() => fake.live.emitState({ ...state, info: null, revision: state.revision + 1 }));
    fireEvent.click(within(panel).getByRole("button", { name: /^Context/ }));
    await new Promise((r) => setTimeout(r, 50));
    expect(reads()).toEqual([]);
    act(() => fake.live.emitState({ ...state, revision: state.revision + 2 }));
    await waitFor(() => expect(reads()).toEqual(["readContext atlas-s0"]));
  });

  test("a read that fails says why", async () => {
    const panel = await open(true);
    fake.readContext = async () => {
      throw "the CLI did not answer";
    };
    fireEvent.click(within(panel).getByRole("button", { name: /^Context/ }));
    expect(await within(panel).findByText(/the CLI did not answer/)).toBeDefined();
  });
});
