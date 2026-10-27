// Phase 7b.5, item 28 (enhancement hive-field-menu): a right click on the Hive view's empty space
// opens a menu of the view's own actions, Fit, Add project, New region and Tidy by activity, which
// do what the footer's buttons do. A tile keeps its own menu, a region's tag and the paint bar open
// none, painting opens none, and the ContextMenu key opens it when no tile has the focus.

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
const realObserver = globalThis.ResizeObserver;
let fake: Fake;

/** A field of 1000 x 600, so the view is fitted and Fit has something to put back. */
class FixedSize {
  constructor(private readonly callback: ResizeObserverCallback) {}
  observe() {
    const entry = { contentRect: { width: 1000, height: 600 } } as ResizeObserverEntry;
    this.callback([entry], this as unknown as ResizeObserver);
  }
  unobserve() {}
  disconnect() {}
}

beforeEach(() => {
  useHive.setState(initial, true);
  globalThis.ResizeObserver = FixedSize as unknown as typeof ResizeObserver;
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  globalThis.ResizeObserver = realObserver;
});

const tile = (name: string) => screen.findByRole("button", { name: new RegExp(`^${name},`) });
const field = () => screen.getByLabelText("Projects", { selector: ".field" });
const fieldMenu = () => screen.queryByRole("menu", { name: "Projects view" });

async function start() {
  render(<App />);
  await tile("atlas");
}

/** Right-clicks the field's empty space at (x, y). */
function rightClick(x = 300, y = 200) {
  fireEvent.pointerDown(field(), { button: 2, pointerId: 1, clientX: x, clientY: y });
  fireEvent.pointerUp(field(), { button: 2, pointerId: 1, clientX: x, clientY: y });
  return fireEvent.contextMenu(field(), { clientX: x, clientY: y });
}

describe("the field's menu", () => {
  test("opens at the pointer on empty space with the view's four actions", async () => {
    await start();
    const shown = rightClick(320, 210);
    expect(shown).toBe(false); // WebView2's own menu is kept away
    const menu = fieldMenu()!;
    expect(menu).not.toBeNull();
    expect(menu.style.left).toBe("320px");
    expect(menu.style.top).toBe("210px");
    expect([...menu.querySelectorAll('[role="menuitem"]')].map((b) => b.textContent)).toEqual([
      "Fit Ctrl 0",
      "Add project",
      "New region",
      "Tidy by activity",
    ]);
  });

  // A rule pin: a right press never panned; it guards the menu's press against starting one.
  test("a right press does not pan the view", async () => {
    await start();
    const world = document.querySelector<HTMLElement>(".world")!;
    const before = world.style.transform;
    fireEvent.pointerDown(field(), { button: 2, pointerId: 1, clientX: 300, clientY: 200 });
    fireEvent.pointerMove(field(), { pointerId: 1, clientX: 380, clientY: 260 });
    fireEvent.pointerUp(field(), { button: 2, pointerId: 1, clientX: 380, clientY: 260 });
    expect(world.style.transform).toBe(before);
    expect(field().classList.contains("panning")).toBe(false);
  });

  test("Fit puts the fitted view back", async () => {
    await start();
    const world = document.querySelector<HTMLElement>(".world")!;
    const fitted = world.style.transform;
    // Pan away with the left button, then Fit from the menu.
    fireEvent.pointerDown(field(), { button: 0, pointerId: 1, clientX: 300, clientY: 200 });
    fireEvent.pointerMove(field(), { pointerId: 1, clientX: 420, clientY: 260 });
    fireEvent.pointerUp(field(), { button: 0, pointerId: 1, clientX: 420, clientY: 260 });
    expect(world.style.transform).not.toBe(fitted);
    rightClick();
    fireEvent.click(screen.getByRole("menuitem", { name: /^Fit/ }));
    expect(world.style.transform).toBe(fitted);
    expect(fieldMenu()).toBeNull();
  });

  test("Add project opens the folder picker", async () => {
    await start();
    rightClick();
    fireEvent.click(screen.getByRole("menuitem", { name: "Add project" }));
    await waitFor(() => expect(fake.calls).toContain("pickFolder"));
    expect(fieldMenu()).toBeNull();
  });

  test("New region starts painting, and no menu opens while painting", async () => {
    await start();
    rightClick();
    fireEvent.click(screen.getByRole("menuitem", { name: "New region" }));
    expect(screen.getByRole("toolbar", { name: "New region" })).not.toBeNull();
    expect(rightClick()).toBe(false);
    expect(fieldMenu()).toBeNull();
    fireEvent.keyDown(document.body, { key: "ContextMenu" });
    expect(fieldMenu()).toBeNull();
  });

  test("Tidy by activity tidies", async () => {
    await start();
    rightClick();
    fireEvent.click(screen.getByRole("menuitem", { name: "Tidy by activity" }));
    await waitFor(() => expect(fake.calls).toContain("tidy"));
  });

  // A rule pin for the tile's menu and the tag (both held before 7b.5); the field's menu must not
  // take either over.
  test("a tile keeps its own menu, and a region's tag opens none", async () => {
    await start();
    fireEvent.contextMenu(await tile("atlas"));
    expect(screen.getByRole("menuitem", { name: "Open latest session" })).not.toBeNull();
    expect(fieldMenu()).toBeNull();
    fireEvent.keyDown(window, { key: "Escape" });
    const tag = document.querySelector<HTMLElement>(".region-tag");
    expect(tag).not.toBeNull();
    fireEvent.contextMenu(tag!);
    expect(screen.queryByRole("menu")).toBeNull();
  });

  test("Esc and a press elsewhere close it", async () => {
    await start();
    rightClick();
    expect(fieldMenu()).not.toBeNull();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(fieldMenu()).toBeNull();
    rightClick();
    expect(fieldMenu()).not.toBeNull();
    fireEvent.pointerDown(field(), { button: 0, pointerId: 2, clientX: 600, clientY: 400 });
    expect(fieldMenu()).toBeNull();
  });

  test("the ContextMenu key opens it in the middle when no tile has the focus, and a tile's menu when one has", async () => {
    await start();
    fireEvent.keyDown(document.body, { key: "ContextMenu" });
    const menu = fieldMenu()!;
    expect(menu).not.toBeNull();
    expect(menu.style.left).toBe("500px");
    expect(menu.style.top).toBe("300px");
    fireEvent.keyDown(window, { key: "Escape" });
    const atlas = await tile("atlas");
    atlas.focus();
    fireEvent.keyDown(atlas, { key: "ContextMenu" });
    expect(fieldMenu()).toBeNull();
    expect(screen.getByRole("menuitem", { name: "Open latest session" })).not.toBeNull();
  });
});
