// Phase 7b.2 review findings in the UI: a call with no result drawn running to now (RV1), a side
// job's row with no way to its call (RV6), and a shell's output read again from disk on every
// growth while the inspector shows it (RV7).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { axis, lanes } from "./chat/calls";
import { createFake, type Fake } from "./fake";
import type { CallRecord, Item, SessionPage, ToolCall } from "./generated/core";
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

const at = (s: number) => new Date(Date.UTC(2026, 9, 23, 10, 0, 0) + s * 1000).toISOString();

function record(id: string, item: string, start: number, end: number | null): CallRecord {
  return {
    id,
    name: "Bash",
    subject: null,
    item,
    started: at(start),
    ended: end === null ? null : at(end),
    failed: false,
    job: null,
    inputBytes: 10,
    outputBytes: end === null ? null : 20,
  };
}

describe("RV1: a call with no result", () => {
  const eightHours = Date.parse(at(8 * 3600));

  test("from a turn that is over is drawn where it began, not to now", () => {
    // Interrupted at 10:00 mid-call; the session went on with another call at 10:10.
    const placed = lanes([record("a", "reply:1", 0, null), record("b", "reply:2", 600, 601)], eightHours, false);
    expect(placed.map((p) => [p.call.id, p.lane, p.end - p.start])).toEqual([
      ["a", 0, 0],
      ["b", 0, 1000],
    ]);
    // So the pause between them is drawn short, and the timeline stays narrow.
    expect(axis(placed, 10, 40).width).toBe(50);
  });

  test("in the turn still working, the newest reply's runs to now; an older one's does not", () => {
    const placed = lanes([record("a", "reply:1", 0, null), record("b", "reply:2", 600, null), record("c", "reply:2", 601, 602)], Date.parse(at(700)), true);
    expect(placed.map((p) => [p.call.id, p.end - p.start])).toEqual([
      ["a", 0],
      ["b", 100_000],
      ["c", 1000],
    ]);
  });
});

const preview = (text: string, offset: number) => ({ text, fullLen: text.length, source: { offset, len: 10, block: 0 } });

function tool(id: string, name: string, extra: Partial<ToolCall>): ToolCall & { kind: "tool" } {
  return {
    kind: "tool",
    id,
    name,
    subject: null,
    agent: null,
    background: false,
    job: null,
    jobState: null,
    time: at(0),
    input: preview('{"command":"ls"}', 100),
    result: { text: preview("a.rs", 600), isError: false, images: 0, time: at(1), detail: null, launched: false, task: null },
    reports: [],
    ...extra,
  };
}

async function openWith(calls: (ToolCall & { kind: "tool" })[]) {
  const items: Item[] = [{ id: "reply:x", pos: 0, time: null, abandoned: false, body: { kind: "reply", model: null, apiError: null, blocks: calls } }];
  const page: SessionPage = { session: "atlas-s0", items, more: false, complete: true };
  const open = fake.openSession.bind(fake);
  fake.openSession = async (s) => {
    await open(s);
    return page;
  };
  // A fresh copy each read, as core sends.
  fake.toolCall = async (s, id) => {
    fake.calls.push(`toolCall ${s} ${id}`);
    return structuredClone(calls.find((c) => c.id === id)!);
  };
  fake.toolCalls = async () =>
    calls.map((c) => ({ ...record(c.id, "reply:x", 0, null), name: c.name, started: c.time, ended: c.result?.time ?? null }));
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /^atlas,/ }));
  return screen.findByRole("region", { name: "Conversation" });
}

describe("RV1: on the timeline", () => {
  test("a call with no result is a stub while the session idles, and runs on while its turn works", async () => {
    await openWith([tool("t1", "Bash", { subject: "sleep", result: null })]);
    fireEvent.click(screen.getByRole("button", { name: "Tool calls on a timeline" }));
    const bar = () => within(screen.getByRole("group", { name: "Timeline" })).getByRole("button");
    await screen.findByRole("group", { name: "Timeline" });
    expect(bar().style.width).toBe("3px");
    // The session's turn is working: the call is still running.
    act(() => void fake.live.warm({ session: "atlas-s0", cwd: "E:\\dev\\atlas", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
    act(() => fake.live.emitState({ ...fake.live.liveState("atlas-s0")!, turn: { kind: "working", sinceMs: Date.now() }, revision: 500 }));
    fireEvent.click(screen.getByRole("tab", { name: "Table" }));
    fireEvent.click(screen.getByRole("tab", { name: "Timeline" }));
    await waitFor(() => expect(parseFloat(bar().style.width)).toBeGreaterThan(3));
  });
});

describe("RV6: a side job's row reaches its call", () => {
  test("its Open shows the call in the inspector; the row's own click still opens the job", async () => {
    const conversation = await openWith([
      tool("t1", "Agent", { subject: "map callers", agent: "Explore", job: "agent", jobState: "done", input: preview('{"prompt":"Find them"}', 100) }),
    ]);
    const row = within(conversation).getByText("map callers").closest(".job-row") as HTMLElement;
    fireEvent.click(within(row).getByRole("button", { name: "Open Agent in the inspector" }));
    const inspector = await screen.findByRole("region", { name: "Tool call Agent" });
    expect(within(inspector).getByText("Find them")).toBeDefined();
  });
});

describe("RV7: a shell's output", () => {
  test("is read once while the inspector shows it, not again at each growth", async () => {
    const conversation = await openWith([tool("t1", "Bash", { subject: "ls" })]);
    fireEvent.click(within(conversation).getByRole("button", { name: "Open Bash in the inspector" }));
    const inspector = await screen.findByRole("region", { name: "Tool call Bash" });
    expect(await within(inspector).findByText("stdout at 600")).toBeDefined();
    const reads = () => fake.calls.filter((c) => c.startsWith("shellStreams")).length;
    const calls = () => fake.calls.filter((c) => c.startsWith("toolCall ")).length;
    const before = calls();
    // The session grows: the call is read again.
    act(() => {
      const state = useHive.getState().sessions["atlas-s0"]!;
      useHive.setState({ sessions: { ...useHive.getState().sessions, "atlas-s0": { ...state, items: [...state.items] } } });
    });
    await waitFor(() => expect(calls()).toBeGreaterThan(before));
    await new Promise((r) => setTimeout(r, 50));
    expect(reads()).toBe(1);
  });
});
