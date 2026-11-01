// Phase 7b.14, item 127: a click on the composer's grip that moves nothing gives the focus to what
// is under it: the grip above the message box, so Up and Down then move it, and the box where the
// grip's band overlaps the box's top, so a click there still types.

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { App } from "./App";
import { createFake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
const BOX_TOP = 500;

beforeEach(() => {
  useHive.setState(initial, true);
  setIpc(createFake({ now: Date.now() }));
  const real = HTMLElement.prototype.getBoundingClientRect;
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    if (this.tagName !== "TEXTAREA") return real.call(this);
    return { top: BOX_TOP, bottom: BOX_TOP + 100, height: 100, left: 0, right: 500, width: 500, x: 0, y: BOX_TOP, toJSON: () => ({}) } as DOMRect;
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

async function opened() {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
  const grip = await screen.findByRole("separator", { name: "Message box height" });
  const box = document.querySelector("textarea")!;
  return { grip, box };
}

function click(grip: HTMLElement, y: number) {
  fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientY: y });
  fireEvent.pointerUp(grip, { button: 0, pointerId: 1, clientY: y });
}

test("a click above the message box focuses the grip, whose keys then move it", async () => {
  const { grip } = await opened();
  click(grip, BOX_TOP - 2);
  expect(document.activeElement).toBe(grip);
  const before = useHive.getState().settings?.composerHeight ?? null;
  fireEvent.keyDown(grip, { key: "ArrowUp" });
  await waitFor(() => expect(useHive.getState().settings?.composerHeight).not.toBe(before));
});

test("a click where the grip overlaps the box focuses the box", async () => {
  const { grip, box } = await opened();
  click(grip, BOX_TOP + 2);
  expect(document.activeElement).toBe(box);
});

test("a drag takes no focus", async () => {
  const { grip, box } = await opened();
  box.blur();
  fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientY: BOX_TOP - 2 });
  fireEvent.pointerMove(grip, { buttons: 1, pointerId: 1, clientY: BOX_TOP - 60 });
  fireEvent.pointerUp(grip, { button: 0, pointerId: 1, clientY: BOX_TOP - 60 });
  expect(document.activeElement).not.toBe(grip);
});
