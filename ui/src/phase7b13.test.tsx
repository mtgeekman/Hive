// Phase 7b.13, from the deferred pages: dropped text as an edit (item 105).

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { forgetComposers } from "./chat/Composer";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  forgetComposers();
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

describe("item 105: dropped text is an edit like any other", () => {
  const words = (said: string) => ({
    dataTransfer: { files: [], types: ["text/plain"], getData: (type: string) => (type === "text/plain" ? said : ""), dropEffect: "copy" },
  });

  /** The webview's command as it behaves: on the focused box's selection, saying `input` after. */
  function command() {
    const made: { command: string; words?: string; from: number; to: number; focused: boolean }[] = [];
    document.execCommand = ((name: string, _ui?: boolean, said?: string) => {
      const box = message();
      made.push({ command: name, words: said, from: box.selectionStart, to: box.selectionEnd, focused: document.activeElement === box });
      box.setRangeText(said ?? "", box.selectionStart, box.selectionEnd, "end");
      box.dispatchEvent(new Event("input", { bubbles: true }));
      return true;
    }) as typeof document.execCommand;
    return made;
  }
  const done = () => delete (document as { execCommand?: unknown }).execCommand;

  test("it goes in through the box's own command, over what is selected, so Ctrl+Z takes it back", async () => {
    await ready();
    fireEvent.change(message(), { target: { value: "see old here" } });
    message().setSelectionRange(4, 7);
    const made = command();
    try {
      fireEvent.drop(message(), words("a\r\nb"));
      expect(made).toEqual([{ command: "insertText", words: "a\nb", from: 4, to: 7, focused: true }]);
      expect(message().value).toBe("see a\nb here");
    } finally {
      done();
    }
  });

  test("the cursor stays where the command left it, which is what shows it", async () => {
    await ready();
    fireEvent.change(message(), { target: { value: "see  here" } });
    message().setSelectionRange(4, 4);
    const made = command();
    try {
      const blur = vi.spyOn(message(), "blur");
      fireEvent.drop(message(), words("words"));
      expect(made).toHaveLength(1);
      expect(message().selectionStart).toBe(9);
      expect(message().selectionEnd).toBe(9);
      expect(blur).not.toHaveBeenCalled();
    } finally {
      done();
    }
  });

  test("what went in is what the box holds for a send", async () => {
    await ready();
    fireEvent.change(message(), { target: { value: "see " } });
    message().setSelectionRange(4, 4);
    command();
    try {
      fireEvent.drop(message(), words("this"));
      await waitFor(() => expect((screen.getByRole("button", { name: "Send" }) as HTMLButtonElement).disabled).toBe(false));
      const sent = vi.spyOn(fake, "send");
      fireEvent.click(screen.getByRole("button", { name: "Send" }));
      await waitFor(() => expect(sent).toHaveBeenCalled());
      expect(sent.mock.calls[0]![1].text).toBe("see this");
    } finally {
      done();
    }
  });
});
