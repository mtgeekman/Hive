// Phase 7b.34: the user's items of 2026-11-17 to 2026-11-19.

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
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

async function openChat() {
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await screen.findByRole("region", { name: "Conversation" });
}

describe("a side pane's divider and the header's menus", () => {
  test("the bug: the Commands menu draws over a side pane's divider, its highlight included", async () => {
    await openChat();
    fireEvent.click(screen.getByRole("button", { name: "Active agents" }));
    const grip = await screen.findByRole("separator", { name: "Active agents width" });
    fireEvent.click(screen.getByRole("button", { name: "Run a command" }));
    const menu = await screen.findByRole("menu", { name: "Run a command" });
    const z = (el: Element) => Number(getComputedStyle(el).zIndex);
    expect(z(menu)).toBeGreaterThan(z(grip));
  });
});
