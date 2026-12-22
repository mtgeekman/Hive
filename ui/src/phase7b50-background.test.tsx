// Phase 7b.50: since 2.1.353 the CLI copies the parent session's messages into a subagent's
// transcript as background. A run of them is one closed row, never bubbles as if the user had sent
// each while the subagent worked.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { rows } from "./chat/rows";
import { createFake, type Fake, searchItems } from "./fake";
import type { Item, SessionPage } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

const background = (id: string, pos: number, text: string, abandoned = false): Item => ({
  id,
  pos,
  time: "2026-12-21T10:00:00.000Z",
  abandoned,
  body: { kind: "background", text },
});

const prompt = (id: string, pos: number, text: string): Item => ({
  id,
  pos,
  time: null,
  abandoned: false,
  body: { kind: "prompt", text, attachments: [], queued: false, source: null },
});

async function openWith(items: Item[]) {
  const page: SessionPage = { session: "atlas-s0", items, more: false, complete: true };
  const open = fake.openSession.bind(fake);
  fake.openSession = async (s) => {
    await open(s);
    return page;
  };
  fake.search = async (_, query) => searchItems(items, query, true);
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  return screen.findByRole("region", { name: "Conversation" });
}

describe("messages copied from the parent session", () => {
  test("a run of them is one row, and a later run another", () => {
    const shown = rows([
      background("b1", 0, "one"),
      background("b2", 1, "two"),
      prompt("p1", 2, "the task"),
      background("b3", 3, "three"),
      background("b4", 4, "four", true),
    ]);
    expect(shown.map((r) => ("items" in r ? [r.kind, ...r.items.map((i) => i.id)] : [r.kind]))).toEqual([
      ["background", "b1", "b2"],
      ["item"],
      ["background", "b3"],
      ["abandoned", "b4"],
    ]);
  });

  test("the row is closed, and opens to each message", async () => {
    const conversation = await openWith([background("b1", 0, "yes please."), background("b2", 1, "go ahead"), prompt("p1", 2, "the task")]);
    const head = await within(conversation).findByRole("button", { name: "Background from the parent session (2 messages)" });
    expect(head.getAttribute("aria-expanded")).toBe("false");
    expect(within(conversation).queryByText("yes please.")).toBeNull();
    expect(conversation.querySelectorAll(".prompt-bubble")).toHaveLength(1);
    fireEvent.click(head);
    expect(within(conversation).getByText("yes please.")).toBeDefined();
    expect(within(conversation).getByText("go ahead")).toBeDefined();
    fireEvent.click(head);
    expect(within(conversation).queryByText("go ahead")).toBeNull();
  });

  test("a search that finds one opens the row", async () => {
    const conversation = await openWith([background("b1", 0, "yes please."), background("b2", 1, "zebra crossing"), prompt("p1", 2, "the task")]);
    fireEvent.keyDown(window, { key: "f", ctrlKey: true });
    fireEvent.change(await screen.findByRole("searchbox", { name: "Search this session" }), { target: { value: "zebra" } });
    await waitFor(() => expect(within(conversation).getByText("zebra crossing")).toBeDefined());
  });
});
