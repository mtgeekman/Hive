// Phase 7b.12, from the deferred pages: a list's following numbers (item 86), the publish card's
// description (item 87), "+" in the preview's queue (item 89), a stuck call to the pane (item 94),
// the timeline's windowing (item 98) and the two dividers' drag (item 100).

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { artifactCard } from "./chat/live";
import { listEdit } from "./chat/lists";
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

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const message = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;

/** Opens cinder's newest session and focuses the composer, which starts its process. */
async function ready() {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
  fireEvent.focus(message());
  await waitFor(() => expect(useHive.getState().live["cinder-s0"]?.info?.commands).toHaveLength(4));
}

describe("item 86: a new item moves on the numbers it would repeat", () => {
  /** The box's text after a new line at `at`, and the cursor. */
  const after = (text: string, at: number) => {
    const edit = listEdit(text, at)!;
    return { text: text.slice(0, edit.from) + edit.words + text.slice(edit.to), cursor: edit.cursor };
  };

  test("the items below a new one count on from it", () => {
    expect(after("1. a\n2. b\n3. c", 4)).toEqual({ text: "1. a\n2. \n3. b\n4. c", cursor: 8 });
    expect(after("a. x\nb. y\nc. z", 4)).toEqual({ text: "a. x\nb. \nc. y\nd. z", cursor: 8 });
    expect(after("1) a\n2) b", 4)).toEqual({ text: "1) a\n2) \n3) b", cursor: 8 });
    expect(after("9. a\n10. b", 4)).toEqual({ text: "9. a\n10. \n11. b", cursor: 9 });
  });

  test("what follows the cursor goes with the new item, the cursor before it", () => {
    expect(after("1. one two\n2. b", 6)).toEqual({ text: "1. one\n2.  two\n3. b", cursor: 10 });
  });

  test("a list further in moves only itself", () => {
    expect(after("1. a\n  1. x\n  2. y\n2. b", 11)).toEqual({ text: "1. a\n  1. x\n  2. \n  3. y\n2. b", cursor: 17 });
  });

  test("a line further in stays with its item, and the list goes on past it", () => {
    expect(after("1. a\n   more\n  1. x\n2. b", 4)).toEqual({ text: "1. a\n2. \n   more\n  1. x\n3. b", cursor: 8 });
  });

  test.each([
    ["a list that skips a number", "1. a\n5. b"],
    ["a list that skips a number and comes back to it", "1. a\n5. b\n2. c"],
    ["a list numbering every item the same", "1. a\n1. b\n1. c"],
    ["another kind of list", "1. a\n2) b"],
    ["a list with another indent", "  1. a\n2. b"],
    ["a blank line", "1. a\n\n2. b"],
    ["a line of spaces", "1. a\n   \n2. b"],
    ["other text", "1. a\nnote\n2. b"],
  ])("%s is left as it is", (_, text) => {
    const line = text.indexOf("\n");
    const edit = listEdit(text, line)!;
    expect(edit.from).toBe(line);
    expect(edit.to).toBe(line);
  });

  test("the last letter is not passed", () => {
    const edit = listEdit("y. a\nz. b", 4)!;
    expect(edit).toEqual({ from: 4, to: 4, words: "\nz. ", cursor: 8 });
  });

  test("numbers move on only as far as they repeat", () => {
    expect(after("1. a\n2. b\n3. c\n7. d", 4).text).toBe("1. a\n2. \n3. b\n4. c\n7. d");
  });

  test("an item with no text ends the list and moves nothing", () => {
    expect(listEdit("1. a\n2. \n3. c", 8)).toEqual({ from: 5, to: 8, words: "", cursor: 5 });
  });

  test("in the box, with the cursor on the new item", async () => {
    await ready();
    fireEvent.change(message(), { target: { value: "1. a\n2. b" } });
    message().setSelectionRange(4, 4);
    fireEvent.keyDown(message(), { key: "Enter", shiftKey: true });
    expect(message().value).toBe("1. a\n2. \n3. b");
    await waitFor(() => expect(message().selectionStart).toBe(8));
  });

  test("the webview's own command makes it one edit, and the cursor still lands on the new item", async () => {
    await ready();
    fireEvent.change(message(), { target: { value: "1. a\n2. b" } });
    message().setSelectionRange(4, 4);
    const made: [string, string | undefined, number, number][] = [];
    document.execCommand = ((command: string, _ui?: boolean, words?: string) => {
      const box = message();
      made.push([command, words, box.selectionStart, box.selectionEnd]);
      box.setRangeText(words ?? "", box.selectionStart, box.selectionEnd, "end");
      return true;
    }) as typeof document.execCommand;
    try {
      fireEvent.keyDown(message(), { key: "Enter", shiftKey: true });
      expect(made).toEqual([["insertText", "\n2. \n3", 4, 6]]);
      expect(message().value).toBe("1. a\n2. \n3. b");
      expect(message().selectionStart).toBe(8);
    } finally {
      delete (document as { execCommand?: unknown }).execCommand;
    }
  });
});

describe("item 87: the publish card says the description", () => {
  const card = (fields: Record<string, unknown>) => artifactCard("Artifact", JSON.stringify(fields))!.subject;

  test("it goes to the account, so it shows on a line of its own", () => {
    expect(card({ title: "Notes", file_path: "page.html", description: "A short summary." })).toBe("Notes\npage.html\ndescription: A short summary.");
  });

  test("a line break in it passes for no line of the card's", () => {
    expect(card({ title: "Notes", description: "One\nUpdates elsewhere" })).toBe("Notes\ndescription: One Updates elsewhere");
  });

  test("an update's and a delete's too", () => {
    expect(card({ action: "delete", url: "https://claude.ai/artifact/x", description: "gone" })).toBe("https://claude.ai/artifact/x\ndescription: gone");
  });
});
