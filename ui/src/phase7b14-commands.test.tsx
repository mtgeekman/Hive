// Phase 7b.14, item 122: a handle on each row of the Commands dialog drags the row to a new place,
// beside the menu's Move up and Move down. jsdom lays nothing out, so each row is a 40 px band.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { edgeStep } from "./chrome/Commands";
import { createFake, projectNotes, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
const ROW = 40;
const PROJECT = "E:\\dev\\atlas";
let fake: Fake;

const three = [
  { name: "test", command: "cargo test", description: "All but the UI." },
  { name: "lint", command: "npm run lint", description: "" },
  { name: "dev", command: "npm run dev", description: "" },
];

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    const at = [...document.querySelectorAll(".command-row")].indexOf(this);
    const top = at < 0 ? 0 : at * ROW;
    const height = at < 0 ? 1000 : ROW;
    return { top, bottom: top + height, height, left: 0, right: 700, width: 700, x: 0, y: top, toJSON: () => ({}) } as DOMRect;
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const names = () => fake.notesState[PROJECT]?.commands.map((c) => c.name);
const saves = () => fake.calls.filter((c) => c.startsWith("setCommands"));

async function dialog(commands = three) {
  fake.notesState[PROJECT] = projectNotes("# Atlas", null, { commands });
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
  fireEvent.click(screen.getByRole("button", { name: "Commands" }));
  return screen.findByRole("dialog", { name: "Commands for atlas" });
}

const handle = (box: HTMLElement, name: string) => within(box).getByRole("button", { name: `Drag ${name} to reorder` });
const row = (box: HTMLElement, name: string) => within(box).getByRole("group", { name: `Command ${name}` });
const middle = (at: number) => at * ROW + ROW / 2;

function dragTo(el: HTMLElement, from: number, y: number, end: "up" | "cancel" = "up") {
  fireEvent.pointerDown(el, { button: 0, pointerId: 1, clientX: 5, clientY: from });
  fireEvent.pointerMove(el, { pointerId: 1, clientX: 5, clientY: (from + y) / 2 });
  fireEvent.pointerMove(el, { pointerId: 1, clientX: 5, clientY: y });
  if (end === "up") fireEvent.pointerUp(el, { pointerId: 1, clientX: 5, clientY: y });
  else fireEvent.pointerCancel(el, { pointerId: 1 });
}

describe("a command row's handle", () => {
  test("is the first thing on every row", async () => {
    const box = await dialog();
    for (const c of three) {
      const main = row(box, c.name).querySelector(".command-main")!;
      expect(main.firstElementChild).toBe(handle(box, c.name));
    }
  });

  test("dragged to the top moves the row before the first", async () => {
    const box = await dialog();
    dragTo(handle(box, "dev"), middle(2), 2);
    await waitFor(() => expect(names()).toEqual(["dev", "test", "lint"]));
  });

  test("dragged past the last moves the row to the end", async () => {
    const box = await dialog();
    dragTo(handle(box, "test"), middle(0), 3 * ROW + 5);
    await waitFor(() => expect(names()).toEqual(["lint", "dev", "test"]));
  });

  test("keeps every field of the command it moves", async () => {
    const box = await dialog();
    dragTo(handle(box, "test"), middle(0), middle(2) - 1);
    await waitFor(() => expect(names()).toEqual(["lint", "test", "dev"]));
    expect(fake.notesState[PROJECT]?.commands[1]).toEqual(three[0]);
  });

  test("marks where the row would land while it moves", async () => {
    const box = await dialog();
    const el = handle(box, "dev");
    fireEvent.pointerDown(el, { button: 0, pointerId: 1, clientX: 5, clientY: middle(2) });
    fireEvent.pointerMove(el, { pointerId: 1, clientX: 5, clientY: 2 });
    expect(row(box, "dev").classList.contains("dragging")).toBe(true);
    expect(row(box, "test").classList.contains("drop-before")).toBe(true);
    fireEvent.pointerMove(el, { pointerId: 1, clientX: 5, clientY: 3 * ROW + 5 });
    expect(row(box, "test").classList.contains("drop-before")).toBe(false);
    expect(box.querySelector(".commands-rows.drop-end")).not.toBeNull();
    fireEvent.pointerCancel(el, { pointerId: 1 });
    expect(row(box, "dev").classList.contains("dragging")).toBe(false);
    expect(box.querySelector(".commands-rows.drop-end")).toBeNull();
  });

  test("dropped where it was, cancelled, or barely moved, it saves nothing", async () => {
    const box = await dialog();
    const before = saves().length;
    dragTo(handle(box, "lint"), middle(1), middle(1) + 12);
    dragTo(handle(box, "dev"), middle(2), 2, "cancel");
    dragTo(handle(box, "dev"), middle(2), middle(2) + 2);
    await act(async () => {});
    expect(saves().length).toBe(before);
    expect(names()).toEqual(["test", "lint", "dev"]);
  });

  test("a move inside the threshold marks nothing", async () => {
    const box = await dialog();
    const el = handle(box, "dev");
    fireEvent.pointerDown(el, { button: 0, pointerId: 1, clientX: 5, clientY: middle(2) });
    fireEvent.pointerMove(el, { pointerId: 1, clientX: 5, clientY: middle(2) + 2 });
    expect(row(box, "dev").classList.contains("dragging")).toBe(false);
    fireEvent.pointerCancel(el, { pointerId: 1 });
  });

  test("only the left button starts a drag", async () => {
    const box = await dialog();
    const el = handle(box, "dev");
    fireEvent.pointerDown(el, { button: 2, pointerId: 1, clientX: 5, clientY: middle(2) });
    fireEvent.pointerMove(el, { pointerId: 1, clientX: 5, clientY: 2 });
    expect(row(box, "dev").classList.contains("dragging")).toBe(false);
  });

  test("a press closes the row's menu", async () => {
    const box = await dialog();
    fireEvent.click(within(box).getByRole("button", { name: "More for lint" }));
    expect(within(box).queryByRole("menu")).not.toBeNull();
    fireEvent.pointerDown(handle(box, "dev"), { button: 0, pointerId: 1, clientX: 5, clientY: middle(2) });
    expect(within(box).queryByRole("menu")).toBeNull();
    fireEvent.pointerCancel(handle(box, "dev"), { pointerId: 1 });
  });

  test("Move up and Move down stay in the menu", async () => {
    const box = await dialog();
    fireEvent.click(within(box).getByRole("button", { name: "More for lint" }));
    fireEvent.click(within(box).getByRole("menuitem", { name: "Move up" }));
    await waitFor(() => expect(names()).toEqual(["lint", "test", "dev"]));
  });

  test("a row being edited has no handle and the others still drag past it", async () => {
    const box = await dialog();
    fireEvent.click(within(box).getByRole("button", { name: "More for lint" }));
    fireEvent.click(within(box).getByRole("menuitem", { name: "Edit" }));
    expect(within(box).queryByRole("button", { name: "Drag lint to reorder" })).toBeNull();
    // The rows laid out are test and dev: dev dropped above test's middle goes first.
    dragTo(handle(box, "dev"), middle(1), 2);
    await waitFor(() => expect(names()).toEqual(["dev", "test", "lint"]));
  });
});

describe("edgeStep, the scroll at the dialog's edge", () => {
  test("scrolls up near the top, down near the bottom, and not between", () => {
    expect(edgeStep(105, 100, 500)).toBeLessThan(0);
    expect(edgeStep(495, 100, 500)).toBeGreaterThan(0);
    expect(edgeStep(300, 100, 500)).toBe(0);
  });
});
