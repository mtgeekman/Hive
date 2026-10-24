// Regression tests for the Phase 5a code review (the UI); each names the finding it pins.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import hljs from "highlight.js/lib/core";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { highlight } from "./chat/code";
import { createFake, type Fake } from "./fake";
import type { Item, ReplyBlock, SessionPage, ToolCall } from "./generated/core";
import { freshness, tint } from "./hive/fade";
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

const preview = (text: string, offset: number, fullLen: number) => ({ text, fullLen, source: { offset, len: 10, block: 0 } });

function tool(id: string, name: string, extra: Partial<ToolCall>): ReplyBlock {
  return {
    kind: "tool",
    id,
    name,
    subject: null,
    agent: null,
    background: false,
    job: null,
    jobState: null,
    time: "2026-10-19T10:00:00.000Z",
    input: preview("{}", 1, 2),
    result: null,
    reports: [],
    ...extra,
  };
}

const result = (text: string, fullLen: number): NonNullable<ToolCall["result"]> => ({
  text: preview(text, 500, fullLen),
  isError: false,
  images: [],
  time: "2026-10-19T10:00:00.200Z",
  detail: null,
  launched: false,
  task: null,
});

async function openWith(blocks: ReplyBlock[]) {
  const items: Item[] = [{ id: "reply:x", pos: 0, time: null, abandoned: false, body: { kind: "reply", model: null, apiError: null, blocks } }];
  const page: SessionPage = { session: "atlas-s0", items, more: false, complete: true };
  const open = fake.openSession.bind(fake);
  fake.openSession = async (s) => {
    await open(s);
    return page;
  };
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /^atlas,/ }));
  return screen.findByRole("region", { name: "Conversation" });
}

/** UTF-8 bytes, as core counts `fullLen`. */
const bytes = (text: string) => new TextEncoder().encode(text).length;

describe("Phase 5a review", () => {
  test("R1: a side job launched in the background is started, not done, when its launch is acknowledged", async () => {
    const conversation = await openWith([
      tool("t1", "Bash", { subject: "cargo test --watch", background: true, job: "shell", jobState: "started", result: result("Command running in background", 29) }),
    ]);
    const row = within(conversation).getByText("a background shell").closest(".job-row") as HTMLElement;
    expect(row.textContent).toContain("started");
    expect(row.textContent).not.toContain("done");
  });

  test("R2: a subagent's row opens onto its result (behind Expand since 7b.2; the row's click opens its transcript)", async () => {
    const report = "Found 23 callers of layout_lanes.";
    const conversation = await openWith([
      tool("t1", "Agent", { subject: "map callers", agent: "Explore", job: "agent", jobState: "done", result: result(report, report.length) }),
    ]);
    expect(within(conversation).queryByText(report)).toBeNull();
    fireEvent.click(within(conversation).getByRole("button", { name: "Expand" }));
    expect(within(conversation).getByText(report)).toBeDefined();
  });

  test("R5: output that is not cut offers no Show all, however many bytes its characters take", async () => {
    const text = "café ✓ done\nsecond line";
    await openWith([tool("t1", "Bash", { subject: "echo", result: result(text, bytes(text)) })]);
    fireEvent.click(await screen.findByRole("button", { name: /^Bash echo/ }));
    expect(screen.getByText(/café/)).toBeDefined();
    expect(screen.queryByRole("button", { name: "Show all output" })).toBeNull();
  });

  test("R10: where the reader was in each session lives in the store, so a fresh store forgets it", async () => {
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: /^atlas,/ }));
    await screen.findByText("Reply 119");
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(useHive.getState().places["atlas-s0"]).toBeDefined());
    useHive.setState(initial, true);
    expect(useHive.getState().places["atlas-s0"]).toBeUndefined();
  });

  test("R11: Escape closes the older-sessions menu and keeps the chat; so does a click elsewhere", async () => {
    const tile = fake.state.tiles[0]!;
    tile.sessions = Array.from({ length: 8 }, (_, s) => ({
      id: `atlas-s${s}`,
      title: `atlas session ${s + 1}`,
      lastPrompt: null,
      modifiedMs: Date.now() - s * 60_000,
      live: "notLive" as const,
    }));
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: /^atlas,/ }));
    const older = await screen.findByRole("button", { name: "+2 older" });
    fireEvent.click(older);
    expect(screen.getByRole("menu", { name: "Older sessions" })).toBeDefined();
    fireEvent.keyDown(older, { key: "Escape" });
    expect(screen.queryByRole("menu", { name: "Older sessions" })).toBeNull();
    expect(useHive.getState().view.kind).toBe("session");
    fireEvent.click(older);
    fireEvent.mouseDown(screen.getByRole("region", { name: "Conversation" }));
    expect(screen.queryByRole("menu", { name: "Older sessions" })).toBeNull();
  });

  test("R13: the project header's hex fades with the project's activity, as its tile and rail hex do", async () => {
    const tile = fake.state.tiles[5]!;
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(`^${tile.name},`) }));
    const hex = (await screen.findByRole("heading", { name: tile.name })).closest(".project-head")!.querySelector<HTMLElement>(".project-hex")!;
    const expected = tint(tile.hue, freshness(tile.lastActiveMs, Date.now())).rim;
    const probe = document.createElement("span");
    probe.style.background = expected;
    expect(hex.style.background).toBe(probe.style.background);
  });

  test("R14: a code block is highlighted once, not again each time its session is shown", () => {
    const spy = vi.spyOn(hljs, "highlight");
    const code = `fn main() { println!("${Math.random()}"); }`;
    const first = highlight(code, "rust");
    const again = highlight(code, "rust");
    expect(again).toBe(first);
    expect(spy).toHaveBeenCalledTimes(1);
  });
});
