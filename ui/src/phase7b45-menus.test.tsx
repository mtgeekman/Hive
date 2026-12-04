// Phase 7b.45, t550 (the user's choices of 2026-12-04): Hive's own right-click menus on a message
// (Copy; a reply also Copy as Markdown), a tool row (Open, Copy input) and a git file (Stage or
// Unstage, Show diff). Text selected keeps the browser's own menu, whose Copy takes it.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { ItemRow } from "./chat/ItemRow";
import { RowMenu } from "./chat/RowMenu";
import { createFake, type Fake } from "./fake";
import type { Item } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let copied: string[];
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  copied = [];
  Object.defineProperty(navigator, "clipboard", {
    value: { writeText: async (text: string) => void copied.push(text) },
    configurable: true,
  });
});

afterEach(() => {
  cleanup();
  window.getSelection()?.removeAllRanges();
  vi.restoreAllMocks();
});

const at = { offset: 0, len: 0, block: 0 };
const prompt: Item = { id: "p", pos: 0, time: null, abandoned: false, body: { kind: "prompt", text: "Run the **tests**", attachments: [], queued: false, source: null } } as unknown as Item;
const reply: Item = {
  id: "r",
  pos: 1,
  time: null,
  abandoned: false,
  body: {
    kind: "reply",
    model: null,
    apiError: null,
    context: null,
    blocks: [
      { kind: "text", text: "All **40** pass." },
      {
        kind: "tool",
        id: "t1",
        name: "Bash",
        subject: "cargo test",
        agent: null,
        background: false,
        job: null,
        jobState: null,
        time: null,
        input: { text: '{"command":"cargo test"}', fullLen: 24, source: at },
        result: null,
        reports: [],
        resumedCall: null,
        script: null,
      },
    ],
  },
} as unknown as Item;

function rightClick(el: Element): boolean {
  const e = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2, clientX: 10, clientY: 10 });
  act(() => {
    el.dispatchEvent(e);
  });
  return e.defaultPrevented;
}

const pick = (name: string) => fireEvent.click(screen.getByRole("menuitem", { name }));

describe("a message's menu", () => {
  test("a prompt copies its text", async () => {
    const { container } = render(
      <>
        <ItemRow session="s" root={null} item={prompt} />
        <RowMenu />
      </>,
    );
    expect(rightClick(container.querySelector(".prompt-bubble")!)).toBe(true);
    expect(screen.queryByRole("menuitem", { name: "Copy as Markdown" })).toBeNull();
    pick("Copy");
    await waitFor(() => expect(copied).toEqual(["Run the **tests**"]));
    expect(screen.queryByRole("menu")).toBeNull();
  });

  test("a reply copies its text, or its Markdown", async () => {
    const { container } = render(
      <>
        <ItemRow session="s" root={null} item={reply} />
        <RowMenu />
      </>,
    );
    rightClick(container.querySelector(".markdown")!);
    pick("Copy as Markdown");
    rightClick(container.querySelector(".markdown")!);
    pick("Copy");
    await waitFor(() => expect(copied).toEqual(["All **40** pass.", "All 40 pass."]));
  });

  test("text selected keeps the browser's menu", () => {
    const { container } = render(
      <>
        <ItemRow session="s" root={null} item={reply} />
        <RowMenu />
      </>,
    );
    const text = container.querySelector(".markdown")!;
    const range = document.createRange();
    range.selectNodeContents(text);
    window.getSelection()!.addRange(range);
    expect(rightClick(text)).toBe(false);
    expect(screen.queryByRole("menu")).toBeNull();
  });
});

describe("a tool row's menu", () => {
  test("Open opens the call as the row's Open does; Copy input copies its input", async () => {
    const { container } = render(
      <>
        <ItemRow session="s" root={null} item={reply} />
        <RowMenu />
      </>,
    );
    const row = container.querySelector(".tool-line")!;
    rightClick(row);
    expect(screen.queryByRole("menuitem", { name: "Copy as Markdown" })).toBeNull();
    pick("Copy input");
    await waitFor(() => expect(copied).toEqual(['{"command":"cargo test"}']));
    rightClick(row);
    pick("Open");
    expect(useHive.getState().sheet).toMatchObject({ kind: "call", call: "t1" });
  });
});

describe("a git file's menu", () => {
  test("stages a changed file, and shows its diff", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    fireEvent.click(screen.getByRole("button", { name: "Git" }));
    const pane = screen.getByRole("complementary", { name: "Git" });
    await within(pane).findByRole("button", { name: "main" });
    const row = () => within(pane).getByRole("button", { name: "ui/src/chat/LiveRows.tsx: see its diff" }).closest(".git-file")!;
    rightClick(row());
    pick("Show diff");
    await waitFor(() => expect(fake.calls).toContain("gitDiff ui/src/chat/LiveRows.tsx false false"));
    fireEvent.click(within(pane).getByRole("button", { name: /Back|Close diff/ }));
    rightClick(row());
    pick("Stage");
    await waitFor(() => expect(fake.calls.filter((c) => c.startsWith("gitAct"))).toEqual(["gitAct stage ui/src/chat/LiveRows.tsx"]));
  });
});
