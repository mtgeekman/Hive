// Regression tests for the Phase 4 code review (the UI); each names the finding it pins.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake, type FakeOptions } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { loaded } from "./test-items";

const initial = useHive.getState();
const realResizeObserver = globalThis.ResizeObserver;
let fake: Fake;

function start(options: FakeOptions = {}) {
  fake = createFake({ now: Date.now(), ...options });
  setIpc(fake);
  render(<App />);
}

/** jsdom measures nothing; this reports a 1000 x 600 field, so the view fits real bounds. */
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
});

afterEach(() => {
  cleanup();
  globalThis.ResizeObserver = realResizeObserver;
});

const tile = (name: string) => screen.findByRole("button", { name: new RegExp(`^${name},`) });
const calls = (prefix: string) => fake.calls.filter((c) => c.startsWith(prefix));

async function pageToStart() {
  for (let i = 0; i < 10; i++) {
    const button = screen.queryByRole("button", { name: "Show earlier messages" });
    if (!button) return;
    const before = loaded("atlas-s0").length;
    fireEvent.click(button);
    await waitFor(() => expect(loaded("atlas-s0").length).toBeGreaterThan(before));
    await waitFor(() => expect(useHive.getState().sessions["atlas-s0"]?.loading).toBe(false));
  }
}

describe("Phase 4 review", () => {
  test("F1: an item the history read moved is shown once", async () => {
    start({ pendingHistory: true });
    fireEvent.click(await tile("atlas"));
    await screen.findByText("Reply 119");
    act(() => fake.finishHistory("atlas-s0", "reply:atlas-s0-r119"));
    await waitFor(() => expect(useHive.getState().sessions["atlas-s0"]?.complete).toBe(true));
    await pageToStart();
    expect(loaded("atlas-s0").filter((line) => line === "Reply 119")).toHaveLength(1);
    expect(loaded("atlas-s0")).toContain("Prompt 0 in atlas-s0");
    // Where the finished history put it: first, not where the first page showed it.
    expect(useHive.getState().sessions["atlas-s0"]!.items[0]!.id).toBe("reply:atlas-s0-r119");
  });

  // Added with the fix (defence in depth behind the refetch): written after the red run, its
  // own red run is the mutation that removes the guard.
  test("F1 (guard): an earlier page that repeats a shown item adds it once", async () => {
    start();
    fireEvent.click(await tile("atlas"));
    await screen.findByText("Reply 119");
    const shown = useHive.getState().sessions["atlas-s0"]!.items;
    const repeat = shown[shown.length - 1]!;
    fake.earlier = async (session) => ({
      session,
      items: [{ ...repeat, pos: shown[0]!.pos - 1000 }],
      more: false,
      complete: true,
    });
    fireEvent.click(screen.getByRole("button", { name: "Show earlier messages" }));
    await waitFor(() => expect(useHive.getState().sessions["atlas-s0"]!.loading).toBe(false));
    const ids = useHive.getState().sessions["atlas-s0"]!.items.map((i) => i.id);
    expect(ids.filter((id) => id === repeat.id)).toHaveLength(1);
  });

  test("F2: an overview older than the one shown is ignored", async () => {
    start();
    await tile("atlas");
    const newer = structuredClone(fake.state);
    newer.revision += 10;
    newer.tiles = newer.tiles.filter((t) => t.name !== "atlas");
    const older = structuredClone(fake.state);
    older.revision += 5;
    act(() => fake.emitOverview(newer));
    act(() => fake.emitOverview(older));
    expect(screen.queryByRole("button", { name: /^atlas,/ })).toBeNull();
    expect(screen.getByRole("button", { name: /^beacon,/ })).toBeDefined();
  });

  test("F3: an overview sent while the listener is still registering is not lost", async () => {
    let openGate!: () => void;
    const listenGate = new Promise<void>((resolve) => (openGate = resolve));
    start({ listenGate });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    const next = structuredClone(fake.state);
    next.revision += 10;
    next.tiles = next.tiles.filter((t) => t.name !== "atlas");
    act(() => fake.emitOverview(next));
    await act(async () => {
      openGate();
      await listenGate;
    });
    expect(await tile("beacon")).toBeDefined();
    expect(screen.queryByRole("button", { name: /^atlas,/ })).toBeNull();
  });

  // Found by the real-app bench after the F3 fix: Tauri refused `listen` (no capability), the
  // subscriptions were rejected, and the store, waiting on all of them, never took its first
  // snapshot.
  test("F3: a listener that cannot register still lets the hive load, and says so", async () => {
    start();
    fake.onOverview = () => Promise.reject(new Error("event.listen not allowed"));
    cleanup();
    useHive.setState(initial, true);
    render(<App />);
    expect(await tile("atlas")).toBeDefined();
    expect(await screen.findByText(/Live updates are off: event.listen not allowed/)).toBeDefined();
  });

  // The review named a hover change as the trigger; React writes className only when the prop
  // changes, so the trigger is a tile's class prop changing mid-drag: its Ctrl K flash ending.
  test("F4: a dragged tile keeps its dragging class when its flash ends mid-drag", async () => {
    start();
    await tile("atlas");
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    const input = screen.getByLabelText("Search projects and sessions");
    fireEvent.change(input, { target: { value: "kestrel" } });
    fireEvent.keyDown(input, { key: "Enter" });
    const kestrel = await tile("kestrel");
    await waitFor(() => expect(kestrel.classList.contains("flash")).toBe(true));
    // Ctrl K centred the tile: its centre is at the field's origin.
    fireEvent.pointerDown(kestrel, { button: 0, pointerId: 1, clientX: 0, clientY: 0 });
    fireEvent.pointerMove(kestrel, { pointerId: 1, clientX: 60, clientY: 0 });
    await waitFor(() => expect(kestrel.classList.contains("flash")).toBe(false), { timeout: 3000 });
    expect(kestrel.classList.contains("dragging")).toBe(true);
    fireEvent.pointerUp(kestrel, { pointerId: 1, clientX: 0, clientY: 0 });
  });

  /** The view's transform once the hive is fitted to a 1000 x 600 field. */
  async function fittedView() {
    globalThis.ResizeObserver = FixedSize as unknown as typeof ResizeObserver;
    start();
    await tile("atlas");
    const world = document.querySelector<HTMLElement>(".world")!;
    expect(world.style.transform).toContain("scale(");
    return world;
  }

  test("F7: moving a tile from the keyboard keeps the view where it is", async () => {
    const world = await fittedView();
    const before = world.style.transform;
    const lumen = await tile("lumen");
    lumen.focus();
    fireEvent.keyDown(lumen, { key: "ArrowRight", shiftKey: true });
    await waitFor(() => expect(calls("place")).toHaveLength(1));
    expect(world.style.transform).toBe(before);
  });

  test("F7: hiding a tile from its menu keeps the view where it is", async () => {
    const world = await fittedView();
    const before = world.style.transform;
    fireEvent.contextMenu(await tile("tundra"));
    fireEvent.click(screen.getByRole("menuitem", { name: "Hide project" }));
    await waitFor(() => expect(calls("setHidden")).toHaveLength(1));
    expect(world.style.transform).toBe(before);
  });

  test("F8: a cancelled drag places nothing", async () => {
    start();
    const atlas = await tile("atlas");
    fireEvent.pointerDown(atlas, { button: 0, pointerId: 1, clientX: 0, clientY: 0 });
    fireEvent.pointerMove(atlas, { pointerId: 1, clientX: 165, clientY: 4 });
    fireEvent.pointerCancel(atlas, { pointerId: 1 });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(calls("place")).toEqual([]);
    expect(document.querySelector(".ghost")).toBeNull();
    expect(atlas.style.transform).toBe("");
  });

  test("F12: Ctrl K's options have ids the active descendant can name", async () => {
    start();
    await tile("atlas");
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    const input = screen.getByLabelText("Search projects and sessions");
    const active = input.getAttribute("aria-activedescendant")!;
    expect(active).not.toMatch(/\s/);
    expect(document.getElementById(active)?.getAttribute("role")).toBe("option");
    for (const option of screen.getAllByRole("option")) expect(option.id).not.toMatch(/\s/);
  });
});
