// Phase 7b.32: the Active agents bar shows an agent's context in use, live as each reply lands
// (the user's choice, 2026-11-14), against the server's window for an agent of Hive's tools on one.

import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { AgentStatus } from "./chat/ActiveAgents";
import { contextOf } from "./chat/Sheet";
import type { Item, SideJob } from "./generated/core";
import { useHive } from "./store";

const initial = useHive.getState();

beforeEach(() => useHive.setState(initial, true));
afterEach(() => cleanup());

const reply = (id: string, context: number | null, apiError: string | null = null) =>
  ({ id, pos: 0, time: null, abandoned: false, body: { kind: "reply", model: "claude-sonnet-5-5", apiError, blocks: [], context } }) as unknown as Item;
const prompt = (id: string) => ({ id, pos: 0, time: null, abandoned: false, body: { kind: "prompt", text: "hi", attachments: [], queued: false } }) as unknown as Item;

const job: SideJob = { id: "a1", kind: "agent", name: "Explore", detail: null, state: "started", started: new Date().toISOString(), ended: null, task: null };

function rows(items: Item[]) {
  act(() => useHive.setState({ sessions: { rows: { items, more: false, complete: true, loading: false, waiting: false, error: null } } as never }));
}

const bar = () => screen.getByRole("status", { name: "Agent status" }).textContent ?? "";

describe("an agent's context in the Active agents bar", () => {
  test("the newest reply's, skipping one with none or an API error", () => {
    expect(contextOf([reply("r1", 1000), prompt("p"), reply("r2", 24_100)])).toBe(24_100);
    expect(contextOf([reply("r1", 1000), reply("r2", null)])).toBe(1000);
    expect(contextOf([reply("r1", 1000), reply("r2", 99_000, "overloaded")])).toBe(1000);
    expect(contextOf([prompt("p")])).toBeNull();
    expect(contextOf(undefined)).toBeNull();
  });

  test("shows as the replies land, and none before the first", () => {
    rows([prompt("p")]);
    render(<AgentStatus job={job} rows="rows" />);
    expect(bar()).not.toContain("tokens");
    rows([prompt("p"), reply("r1", 16_558)]);
    expect(bar()).toContain("17k tokens");
    rows([prompt("p"), reply("r1", 16_558), reply("r2", 24_100)]);
    expect(bar()).toContain("24k tokens");
  });

  test("against the server's window for an agent on one", () => {
    rows([prompt("p"), reply("r1", 12_300)]);
    render(<AgentStatus job={{ ...job, kind: "run" }} rows="rows" window={65_536} />);
    expect(bar()).toContain("12k of 66k tokens");
  });
});
