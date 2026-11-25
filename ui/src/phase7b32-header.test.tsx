// Phase 7b.32: the project's header runs across the chat and the pane beside it (the user's
// request, 2026-11-14), so a pane opened beside the chat does not narrow it, and its buttons fold
// into More only when the window itself is narrow (the user's choice).

import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();

beforeEach(() => {
  useHive.setState(initial, true);
  setIpc(createFake({ now: Date.now() }));
});

afterEach(() => cleanup());

describe("the project's header", () => {
  test("is over the chat and the pane beside it, not in the chat", async () => {
    const { container } = render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    fireEvent.click(screen.getByRole("button", { name: /^Active agents/ }));
    const pane = await screen.findByRole("region", { name: /^Active agents/ });
    const chat = screen.getByRole("region", { name: "Chat" });
    const head = container.querySelector(".chat-center > .project-head")!;
    expect(head).not.toBeNull();
    expect(chat.contains(head)).toBe(false);
    // The chat and the pane share the row under it.
    const row = container.querySelector(".chat-center > .chat-row")!;
    expect(row.contains(chat) && row.contains(pane)).toBe(true);
    expect(head.compareDocumentPosition(row) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // Every pane's button is in it, beside the project's name.
    for (const name of [/^Active agents/, "Git", "Preview", "Back to the hive Esc"]) {
      expect(within(head as HTMLElement).getByRole("button", { name })).toBeTruthy();
    }
  });
});
