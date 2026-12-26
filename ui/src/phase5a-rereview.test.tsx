// Regression tests for the Phase 5a re-review (the UI); each names the finding it pins.

import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import hljs from "highlight.js/lib/core";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { chooseLargest } from "./bench";
import { HIGHLIGHT_KEPT_CHARS, highlight } from "./chat/code";
import { createFake, type Fake } from "./fake";
import type { Item, ReplyBlock, SessionPage, Tile, ToolCall } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile, showEveryCall } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  showEveryCall(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const preview = (text: string) => ({ text, fullLen: text.length, source: { offset: 500, len: 10, block: 0 } });

function job(id: string, extra: Partial<ToolCall>): ReplyBlock {
  return {
    kind: "tool",
    id,
    name: "Agent",
    subject: `job ${id}`,
    agent: "Explore",
    background: false,
    job: "agent",
    jobState: "started",
    time: "2026-10-19T10:00:00.000Z",
    input: preview("{}"),
    result: null,
    reports: [],
    ...extra,
  };
}

async function openWith(blocks: ReplyBlock[]) {
  const items: Item[] = [{ id: "reply:x", pos: 0, time: null, abandoned: false, body: { kind: "reply", model: null, apiError: null, blocks } }];
  const page: SessionPage = { session: "atlas-s0", items, more: false, complete: true };
  const open = fake.openSession.bind(fake);
  fake.openSession = async (s) => {
    await open(s);
    return page;
  };
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  return screen.findByRole("region", { name: "Conversation" });
}

const rowOf = (conversation: HTMLElement, subject: string) =>
  within(conversation).getByText(subject).closest(".job-row") as HTMLElement;

describe("Phase 5a re-review", () => {
  test("RR3: a side job's row says what core says of it, with or without a result", async () => {
    const launched = { text: preview("Async agent launched"), isError: false, images: [], time: null, detail: null, launched: true, task: null };
    const conversation = await openWith([
      job("t1", {}),
      job("t2", { jobState: "stopped", result: launched }),
      job("t3", { jobState: "started", result: launched }),
    ]);
    expect(rowOf(conversation, "job t1").textContent).toContain("started");
    expect(rowOf(conversation, "job t1").textContent).not.toContain("no result");
    expect(rowOf(conversation, "job t2").textContent).toContain("stopped");
    expect(rowOf(conversation, "job t3").textContent).toContain("started");
    expect(rowOf(conversation, "job t3").textContent).not.toContain("done");
  });

  test("RR8: the older-sessions menu closes when focus leaves it", async () => {
    const tile = fake.state.tiles[0]!;
    tile.sessions = Array.from({ length: 8 }, (_, s) => ({
      id: `atlas-s${s}`,
      title: `atlas session ${s + 1}`,
      lastPrompt: null,
      modifiedMs: Date.now() - s * 60_000,
      live: "notLive" as const,
    }));
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    fireEvent.click(await screen.findByRole("button", { name: "+2 older" }));
    const menu = screen.getByRole("menu", { name: "Older sessions" });
    const last = within(menu).getAllByRole("menuitem").at(-1)!;
    fireEvent.blur(last, { relatedTarget: screen.getByRole("region", { name: "Conversation" }) });
    expect(screen.queryByRole("menu", { name: "Older sessions" })).toBeNull();
  });

  test("RR6: kept highlights are bounded by size, the least recently shown dropped first", () => {
    const spy = vi.spyOn(hljs, "highlight");
    const tag = Math.random().toString(36).slice(2, 10);
    // Equal-sized blocks of ordinary code; each kept entry is its key (language, NUL, code) and
    // its HTML.
    const line = 'let out = repo.inner.lock().stash_list(i, "msg")?; // note\n';
    const block = (n: number) => `// ${tag} ${String(n).padStart(4, "0")}\n${line.repeat(150)}`;
    const size = "rust".length + 1 + block(0).length + highlight(block(0), "rust")!.length;
    const fits = Math.floor(HIGHLIGHT_KEPT_CHARS / size);
    highlight(block(1), "rust");
    highlight(block(0), "rust"); // shown again: now the most recent
    // Enough more to go one past the budget: one entry is dropped, the least recently shown.
    for (let n = 2; n <= fits; n++) highlight(block(n), "rust");
    const before = spy.mock.calls.length;
    highlight(block(0), "rust");
    expect(spy.mock.calls.length).toBe(before);
    highlight(block(1), "rust");
    expect(spy.mock.calls.length).toBe(before + 1);
  });

  test("RR5: the worst-case open takes the largest session shown, past one in a hidden project", () => {
    const tile = (key: string, ids: string[]): Tile => ({
      key,
      name: key,
      alias: null,
      parent: null,
      path: key,
      cell: { q: 0, r: 0 },
      hue: 0,
      lastActiveMs: 0,
      sessions: ids.map((id) => ({ id, title: null, lastPrompt: null, modifiedMs: 0, live: "notLive" })),
      live: 0,
      busy: 0,
      unsaved: 0,
    });
    // "huge" sits in a hidden project: no tile holds it.
    const tiles = [tile("a", ["a1", "second"]), tile("b", ["b1"])];
    expect(chooseLargest(tiles, ["huge", "second", "b1"])).toEqual({ project: "a", session: "second" });
    expect(chooseLargest(tiles, ["huge"])).toBeNull();
    expect(chooseLargest(tiles, [])).toBeNull();
  });

  test("T3: a side job that a notification says failed is drawn failed, as in the right panel", async () => {
    const launched = { text: preview("Async agent launched"), isError: false, images: [], time: null, detail: null, launched: true, task: null };
    const conversation = await openWith([job("t1", { jobState: "failed", result: launched })]);
    expect(rowOf(conversation, "job t1").classList.contains("failed")).toBe(true);
  });

  test("RR8 (gap): focus moving between the menu's items keeps it open", async () => {
    const tile = fake.state.tiles[0]!;
    tile.sessions = Array.from({ length: 8 }, (_, s) => ({
      id: `atlas-s${s}`,
      title: `atlas session ${s + 1}`,
      lastPrompt: null,
      modifiedMs: Date.now() - s * 60_000,
      live: "notLive" as const,
    }));
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    fireEvent.click(await screen.findByRole("button", { name: "+2 older" }));
    const items = within(screen.getByRole("menu", { name: "Older sessions" })).getAllByRole("menuitem");
    fireEvent.blur(items[0]!, { relatedTarget: items[1]! });
    expect(screen.getByRole("menu", { name: "Older sessions" })).toBeDefined();
  });
});
