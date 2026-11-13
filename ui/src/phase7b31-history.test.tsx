// Phase 7b.31: a search box on the list of the user's messages (the user's request, 2026-11-12).
// Typing leaves only the messages whose whole text holds what is typed, matched in core; clearing
// it shows them all again.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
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

async function openList() {
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await waitFor(() => expect(useHive.getState().messages["atlas-s0"]?.length ?? 0).toBeGreaterThan(2));
  const group = screen.getByRole("group", { name: "Your messages" });
  fireEvent.click(within(group).getByRole("button", { name: "List your messages" }));
  const list = screen.getByRole("dialog", { name: "Your messages in this session" });
  return { list, messages: useHive.getState().messages["atlas-s0"]! };
}

const rows = (list: HTMLElement) => within(list).getAllByRole("button").map((b) => b.textContent ?? "");

describe("the message list's search box", () => {
  test("opens focused; typing leaves the matching messages, and clearing it shows them all", async () => {
    const { list, messages } = await openList();
    const box = within(list).getByRole("searchbox", { name: "Search your messages" });
    expect(document.activeElement).toBe(box);
    const target = messages.at(-1)!;
    // The newest message's line, typed in another case.
    const word = target.line.toUpperCase();
    const expected = await fake.userMessagesMatching("atlas-s0", word);
    expect(expected).toContain(target.item);
    expect(expected.length).toBeLessThan(messages.length);
    fireEvent.change(box, { target: { value: word } });
    await waitFor(() => expect(rows(list)).toHaveLength(expected.length));
    expect(rows(list).at(-1)).toContain(target.line);
    expect(fake.calls).toContain(`userMessagesMatching atlas-s0 ${word}`);
    fireEvent.change(box, { target: { value: "" } });
    expect(rows(list)).toHaveLength(messages.length);
  });

  test("a search no message holds says so", async () => {
    const { list } = await openList();
    fireEvent.change(within(list).getByRole("searchbox", { name: "Search your messages" }), { target: { value: "zzz no such words" } });
    expect(await within(list).findByText("No message of yours holds that.")).toBeTruthy();
    expect(within(list).queryAllByRole("button")).toHaveLength(0);
  });

  test("an answer for an earlier keystroke that comes last is dropped", async () => {
    const { list, messages } = await openList();
    const answers = new Map<string, (ids: string[]) => void>();
    fake.userMessagesMatching = (_session, query) => new Promise((resolve) => answers.set(query, resolve));
    const box = within(list).getByRole("searchbox", { name: "Search your messages" });
    // Typing pauses between the two, so each is asked (since review finding 9, core is asked once
    // typing pauses).
    fireEvent.change(box, { target: { value: "a" } });
    await waitFor(() => expect(answers.has("a")).toBe(true));
    fireEvent.change(box, { target: { value: "ab" } });
    await waitFor(() => expect(answers.has("ab")).toBe(true));
    await act(async () => answers.get("ab")!([messages[0]!.item]));
    expect(rows(list)).toHaveLength(1);
    await act(async () => answers.get("a")!(messages.map((m) => m.item)));
    expect(rows(list)).toHaveLength(1);
  });

  test("a search that fails says why", async () => {
    const { list } = await openList();
    fake.userMessagesMatching = () => Promise.reject("session atlas-s0 is not open");
    fireEvent.change(within(list).getByRole("searchbox", { name: "Search your messages" }), { target: { value: "x" } });
    expect(await within(list).findByText(/could not run: session atlas-s0 is not open/)).toBeTruthy();
  });
});
