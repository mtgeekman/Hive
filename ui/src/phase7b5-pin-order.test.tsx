// Phase 7b.5, item 30 (enhancement rail-reorder-pins): a pinned hex dragged within the Pinned
// section moves there, kept across restarts by core's move_pin; a drag only reorders (decision
// D4); a press that does not move is still a click; the menu moves a pin up or down.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { movedPins, pinDrop } from "./chat/railRules";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const ROW = 40;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  // The rail's sections without groups: the demo's region would show as one (7b.21 item 197,
  // tested in phase7b21-rail-groups).
  fake.state.regions = [];
  setIpc(fake);
  // jsdom lays nothing out: each rail hex is a 40 px row, in its order in the rail. The Chat entry
  // above the projects (7b.40) is left out: pins move among the projects' rows only.
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    const items = projectRows();
    const at = items.indexOf(this);
    const top = at < 0 ? 0 : at * ROW;
    return { top, bottom: top + ROW, height: ROW, left: 0, right: 76, width: 76, x: 0, y: top, toJSON: () => ({}) } as DOMRect;
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

/** The rail's project rows, top to bottom: every hex but the Chat entry's (7b.40). */
function projectRows(): Element[] {
  return [...document.querySelectorAll(".rail-item")].filter((el) => !el.closest(".rail-chat"));
}

const key = (name: string) => `E:\\dev\\${name}`;
const rail = () => screen.getByRole("navigation", { name: "Projects" });
const item = (name: string) => within(rail()).getByRole("button", { name: new RegExp(`^${name}\\b`) });
const pinnedNames = () =>
  [...within(rail()).getByRole("group", { name: "Pinned" }).querySelectorAll<HTMLElement>(".rail-item")].map((b) => b.getAttribute("aria-label")!.split(/[,(]/)[0]!.trim());
/** The middle of the n-th hex in the rail, top to bottom. */
const middle = (name: string) => projectRows().indexOf(item(name)) * ROW + ROW / 2;

/** The home screen with cinder, delta-api and atlas pinned, in that order. */
async function pinned() {
  render(<App />);
  await findTile("atlas");
  for (const name of ["cinder", "delta-api", "atlas"]) await act(() => useHive.getState().setPinned(key(name), true));
  expect(pinnedNames()).toEqual(["cinder", "delta-api", "atlas"]);
}

/** Presses `name`, moves to `y` in steps, and lets go (or cancels). */
function dragTo(name: string, y: number, end: "up" | "cancel" = "up") {
  const el = item(name);
  const from = middle(name);
  fireEvent.pointerDown(el, { button: 0, pointerId: 1, clientX: 30, clientY: from });
  for (const step of [from + (y - from) / 2, y]) fireEvent.pointerMove(el, { pointerId: 1, clientX: 30, clientY: step });
  if (end === "up") fireEvent.pointerUp(el, { pointerId: 1, clientX: 30, clientY: y });
  else fireEvent.pointerCancel(el, { pointerId: 1 });
  fireEvent.click(el);
}

const moves = () => fake.calls.filter((c) => c.startsWith("movePin"));

describe("dragging a pin", () => {
  test("to the top moves it before the first", async () => {
    await pinned();
    dragTo("atlas", 2);
    await waitFor(() => expect(pinnedNames()).toEqual(["atlas", "cinder", "delta-api"]));
    expect(moves()).toEqual([`movePin ${key("atlas")} ${key("cinder")}`]);
    expect(useHive.getState().view.kind).toBe("hive"); // its click opened nothing
  });

  test("past the last moves it to the end", async () => {
    await pinned();
    dragTo("cinder", 3 * ROW + 5);
    await waitFor(() => expect(pinnedNames()).toEqual(["delta-api", "atlas", "cinder"]));
    expect(moves()).toEqual([`movePin ${key("cinder")} null`]);
  });

  test("marks where it would land while it moves", async () => {
    await pinned();
    const el = item("atlas");
    fireEvent.pointerDown(el, { button: 0, pointerId: 1, clientX: 30, clientY: middle("atlas") });
    fireEvent.pointerMove(el, { pointerId: 1, clientX: 30, clientY: 2 });
    expect(el.classList.contains("dragging")).toBe(true);
    expect(item("cinder").classList.contains("drop-before")).toBe(true);
    fireEvent.pointerMove(el, { pointerId: 1, clientX: 30, clientY: 3 * ROW + 5 });
    expect(item("cinder").classList.contains("drop-before")).toBe(false);
    expect(rail().querySelector(".rail-drop-end")).not.toBeNull();
    fireEvent.pointerCancel(el, { pointerId: 1 });
    expect(el.classList.contains("dragging")).toBe(false);
    expect(rail().querySelector(".rail-drop-end")).toBeNull();
  });

  test("dropped where it was, or cancelled, it moves nothing", async () => {
    await pinned();
    dragTo("delta-api", middle("delta-api") + 12);
    dragTo("atlas", 2, "cancel");
    await act(async () => {});
    expect(moves()).toEqual([]);
    expect(pinnedNames()).toEqual(["cinder", "delta-api", "atlas"]);
  });

  test("a press that does not move past the threshold is a click, which opens the project", async () => {
    await pinned();
    const el = item("delta-api");
    const y = middle("delta-api");
    fireEvent.pointerDown(el, { button: 0, pointerId: 1, clientX: 30, clientY: y });
    fireEvent.pointerMove(el, { pointerId: 1, clientX: 30, clientY: y + 3 });
    fireEvent.pointerUp(el, { pointerId: 1, clientX: 30, clientY: y + 3 });
    fireEvent.click(el);
    expect(moves()).toEqual([]);
    expect(useHive.getState().view).toMatchObject({ kind: "session", project: key("delta-api") });
  });

  // Since 7b.21 item 197 a hex that is not pinned drags too, into a group by its heading; dropped
  // anywhere else, among the pins included, it moves nothing and pins nothing.
  test("a hex that is not pinned, dropped on no group's heading, moves nothing", async () => {
    await pinned();
    const el = item("beacon");
    const y = middle("beacon");
    fireEvent.pointerDown(el, { button: 0, pointerId: 1, clientX: 30, clientY: y });
    fireEvent.pointerMove(el, { pointerId: 1, clientX: 30, clientY: 2 });
    fireEvent.pointerUp(el, { pointerId: 1, clientX: 30, clientY: 2 });
    await act(async () => {});
    expect(moves()).toEqual([]);
    expect(fake.calls.filter((c) => c.startsWith("setPinned beacon") || c.includes(`setPinned ${key("beacon")}`))).toEqual([]);
    expect(fake.calls.filter((c) => c.startsWith("setGroup"))).toEqual([]);
  });
});

describe("the menu's moves", () => {
  const menuFor = (name: string) => {
    fireEvent.contextMenu(item(name), { clientX: 10, clientY: 10 });
    return screen.getByRole("menu");
  };
  // The pin and the moves; Rename and Place follow them since 7b.19.
  const options = (menu: HTMLElement) =>
    within(menu)
      .getAllByRole("menuitem")
      .map((b) => b.textContent)
      .filter((t) => /^(Pin|Unpin|Move up|Move down)/.test(t ?? ""));

  test("the first moves down only, the last up only, one between both ways, and an unpinned one neither", async () => {
    await pinned();
    expect(options(menuFor("cinder"))).toEqual(["Unpin from the rail", "Move down"]);
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    expect(options(menuFor("delta-api"))).toEqual(["Unpin from the rail", "Move up", "Move down"]);
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    expect(options(menuFor("atlas"))).toEqual(["Unpin from the rail", "Move up"]);
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    expect(options(menuFor("beacon"))).toEqual(["Pin to the top of the rail"]);
  });

  test("Move up and Move down swap a pin with its neighbour", async () => {
    await pinned();
    fireEvent.click(within(menuFor("delta-api")).getByRole("menuitem", { name: "Move up" }));
    await waitFor(() => expect(pinnedNames()).toEqual(["delta-api", "cinder", "atlas"]));
    fireEvent.click(within(menuFor("cinder")).getByRole("menuitem", { name: "Move down" }));
    await waitFor(() => expect(pinnedNames()).toEqual(["delta-api", "atlas", "cinder"]));
    fireEvent.click(within(menuFor("delta-api")).getByRole("menuitem", { name: "Move down" }));
    await waitFor(() => expect(pinnedNames()).toEqual(["atlas", "delta-api", "cinder"]));
    expect(moves()).toEqual([
      `movePin ${key("delta-api")} ${key("cinder")}`,
      `movePin ${key("cinder")} null`,
      `movePin ${key("delta-api")} ${key("cinder")}`,
    ]);
  });
});

describe("the rules", () => {
  const items = [
    { key: "a", mid: 20 },
    { key: "b", mid: 60 },
    { key: "c", mid: 100 },
  ];

  test("pinDrop lands before the first hex whose middle is below the pointer, else at the end", () => {
    expect(pinDrop(items, 0)).toBe("a");
    expect(pinDrop(items, 20)).toBe("b");
    expect(pinDrop(items, 59)).toBe("b");
    expect(pinDrop(items, 100)).toBeNull();
    expect(pinDrop([], 10)).toBeNull();
  });

  test("movedPins moves as core's move_pin does", () => {
    expect(movedPins(["a", "b", "c"], "c", "a")).toEqual(["c", "a", "b"]);
    expect(movedPins(["a", "b", "c"], "a", null)).toEqual(["b", "c", "a"]);
    expect(movedPins(["a", "b", "c"], "a", "c")).toEqual(["b", "a", "c"]);
    const order = ["a", "b"];
    expect(movedPins(order, "z", null)).toBe(order);
    expect(movedPins(order, "a", "a")).toBe(order);
    expect(movedPins(order, "a", "z")).toBe(order);
  });
});
