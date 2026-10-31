// Phase 7b.11, the message box: a command found by its alias (item 63) and automatic lists (item 65).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { listEdit } from "./chat/lists";
import { createFake, type Fake } from "./fake";
import type { CommandChoice } from "./generated/core";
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

afterEach(cleanup);

const message = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;
const type = (text: string) => fireEvent.change(message(), { target: { value: text } });

/** Opens cinder's newest session and focuses the composer, which starts its process. */
async function ready() {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
  fireEvent.focus(message());
  await waitFor(() => expect(useHive.getState().live["cinder-s0"]?.info?.commands).toHaveLength(4));
}

describe("item 63: a command's alias", () => {
  const commands: CommandChoice[] = [
    { name: "usage", description: "Show the usage", hint: null, aliases: ["cost", "stats"] },
    { name: "compact", description: null, hint: null, aliases: [] },
  ];

  async function withAliases() {
    await ready();
    const now = useHive.getState().live["cinder-s0"]!;
    act(() => fake.live.emitState({ ...now, revision: now.revision + 1, info: { ...now.info!, commands } }));
    await waitFor(() => expect(useHive.getState().live["cinder-s0"]?.info?.commands).toHaveLength(2));
  }

  test("typing an alias lists its command, which says its other names", async () => {
    await withAliases();
    type("/cos");
    const list = within(screen.getByRole("listbox", { name: "Slash commands" }));
    const row = list.getByRole("option");
    expect(row.textContent).toContain("/usage");
    expect(row.textContent).toContain("also /cost, /stats");
  });

  test("Enter on part of an alias completes the command", async () => {
    await withAliases();
    type("/cos");
    fireEvent.keyDown(message(), { key: "Enter" });
    expect(message().value).toBe("/usage ");
  });

  test("Enter on a whole alias sends it as typed", async () => {
    await withAliases();
    type("/cost");
    fireEvent.keyDown(message(), { key: "Enter" });
    await waitFor(() => expect(fake.calls.filter((c) => c.startsWith("send"))).toEqual(["send cinder-s0 resume /cost"]));
  });
});

describe("item 65: automatic lists", () => {
  test.each([
    ["1. one", "\n2. "],
    ["9. nine", "\n10. "],
    ["a. one", "\nb. "],
    ["C. one", "\nD. "],
    ["1) one", "\n2) "],
    ["b) one", "\nc) "],
    ["  1. one", "\n  2. "],
  ])("a new line after %j starts the next item", (line, words) => {
    expect(listEdit(line, line.length)).toEqual({ from: line.length, to: line.length, words, cursor: line.length + words.length });
  });

  test("the item is the cursor's line, not the box's first or last", () => {
    const text = "intro\n1. one\nafter";
    expect(listEdit(text, "intro\n1. one".length)).toEqual({ from: 12, to: 12, words: "\n2. ", cursor: 16 });
    expect(listEdit(text, 5)).toBeNull();
    expect(listEdit(text, text.length)).toBeNull();
  });

  test("what follows the cursor goes to the new item", () => {
    expect(listEdit("1. one two", "1. one".length)).toEqual({ from: 6, to: 6, words: "\n2. ", cursor: 10 });
  });

  test("a new line after an item with no text ends the list", () => {
    expect(listEdit("1. one\n2. ", 10)).toEqual({ from: 7, to: 10, words: "", cursor: 7 });
  });

  test.each(["hello", "1.", "1.5 percent", "e.g. this", "1000. years", "ab. x", "z. last", "Z. last", "- dash", ""])(
    "a new line after %j is only a new line",
    (line) => {
      expect(listEdit(line, line.length)).toBeNull();
    },
  );

  test("a new line with the cursor before the item's text is only a new line", () => {
    expect(listEdit("1. one", 1)).toBeNull();
  });

  test("Shift+Enter in the box starts the next item, with the cursor after it", async () => {
    await ready();
    type("1. one");
    message().setSelectionRange(6, 6);
    fireEvent.keyDown(message(), { key: "Enter", shiftKey: true });
    expect(message().value).toBe("1. one\n2. ");
    await waitFor(() => expect(message().selectionStart).toBe(10));
  });

  test("Shift+Enter over a selection is left to the box", async () => {
    await ready();
    type("1. one");
    message().setSelectionRange(3, 6);
    fireEvent.keyDown(message(), { key: "Enter", shiftKey: true });
    expect(message().value).toBe("1. one");
  });

  test("Enter still sends a list", async () => {
    await ready();
    type("1. one");
    message().setSelectionRange(6, 6);
    fireEvent.keyDown(message(), { key: "Enter" });
    await waitFor(() => expect(fake.calls.filter((c) => c.startsWith("send"))).toEqual(["send cinder-s0 resume 1. one"]));
  });
});
