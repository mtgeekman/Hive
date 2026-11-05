// Phase 7b.1 in the Hive view: a project with a live session pulses its rim (blue), and one with
// a session that needs the user pulses honey instead; a region dragged by its tag moves with its
// tiles, and goes back where it was when it would land on another region or a tile off it.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { Cell, Region } from "./generated/core";
import { center } from "./hive/geometry";
import { landsBlocked, regionOffset, tilesIn } from "./hive/regions";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

function start() {
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  render(<App />);
}

const tile = findTile;

describe("a live project's rim", () => {
  test("pulses for a live session, and only then", async () => {
    start();
    // The sample overview has atlas and beacon live.
    expect((await tile("atlas")).classList.contains("live")).toBe(true);
    expect((await tile("beacon")).classList.contains("live")).toBe(true);
    expect((await tile("cinder")).classList.contains("live")).toBe(false);
    expect((await tile("cinder")).classList.contains("waiting")).toBe(false);
  });

  test("is honey while a session there needs the user", async () => {
    start();
    expect((await tile("cinder")).classList.contains("waiting")).toBe(false);
    act(() => void fake.live.ask("cinder-s0", "git push"));
    await waitFor(async () => expect((await tile("cinder")).classList.contains("waiting")).toBe(true));
  });
});

const pair: Region = { id: "r1", name: "Pair", tint: 0, cells: [{ q: 0, r: 0 }, { q: 1, r: 0 }] };

describe("a dragged region's landing", () => {
  test("is its first cell's move, snapped to whole cells", () => {
    expect(regionOffset(pair, { x: 160, y: 0 })).toEqual({ q: 1, r: 0 });
    expect(regionOffset(pair, { x: 70, y: 0 })).toEqual({ q: 0, r: 0 });
    const down = center({ q: 0, r: 1 });
    expect(regionOffset(pair, { x: down.x - center({ q: 0, r: 0 }).x, y: down.y })).toEqual({ q: 0, r: 1 });
  });

  test("is refused on another region or a tile off it, not on its own", () => {
    const other: Region = { id: "r2", name: "Other", tint: 1, cells: [{ q: 3, r: 0 }] };
    const tile = (q: number, r: number) => ({ cell: { q, r } }) as Parameters<typeof landsBlocked>[3][number];
    expect(landsBlocked(pair, { q: 2, r: 0 }, [pair, other], [])).toBe(true);
    expect(landsBlocked(pair, { q: 0, r: 1 }, [pair, other], [tile(1, 1)])).toBe(true);
    // One step right: its own tile on (1,0) is under the landing, which is fine.
    expect(landsBlocked(pair, { q: 1, r: 0 }, [pair, other], [tile(1, 0)])).toBe(false);
  });
});

/** The pixels a drag moves a region by `offset` (the camera's zoom is 1 in tests). */
function pixels(offset: Cell): { x: number; y: number } {
  const from = center({ q: 0, r: 0 });
  const to = center(offset);
  return { x: to.x - from.x, y: to.y - from.y };
}

/** The first offset, nearest first, where `region` lands clear, or is refused when `refused`. */
function offsetWhere(region: Region, refused: boolean): Cell {
  const { regions, tiles } = fake.state;
  const near: Cell[] = [];
  for (let q = -4; q <= 4; q++) for (let r = -4; r <= 4; r++) near.push({ q, r });
  near.sort((a, b) => Math.abs(a.q) + Math.abs(a.r) + Math.abs(a.q + a.r) - (Math.abs(b.q) + Math.abs(b.r) + Math.abs(b.q + b.r)));
  const found = near.find(
    (o) => (o.q !== 0 || o.r !== 0) && landsBlocked(region, o, regions, tiles) === refused,
  );
  return found!;
}

function drag(tag: HTMLElement, offset: Cell) {
  const to = pixels(offset);
  fireEvent.pointerDown(tag, { button: 0, pointerId: 1, clientX: 0, clientY: 0 });
  fireEvent.pointerMove(tag, { pointerId: 1, clientX: to.x / 2, clientY: to.y / 2 });
  fireEvent.pointerMove(tag, { pointerId: 1, clientX: to.x, clientY: to.y });
}

describe("dragging a region by its tag", () => {
  test("moves it with its tiles", async () => {
    start();
    const region = fake.state.regions[0]!;
    // The floor's tag, not the rail's group of the same name (7b.21 item 197).
    const tag = (await screen.findAllByRole("button", { name: new RegExp(`^${region.name}`) })).find((b) => b.classList.contains("region-tag"))!;
    const before = tilesIn(region, fake.state.tiles).map((t) => t.key);
    const first = { ...region.cells[0]! };
    expect(before.length).toBeGreaterThan(0);
    const offset = offsetWhere(region, false);
    drag(tag, offset);
    expect(document.querySelectorAll(".ghost").length).toBe(region.cells.length);
    expect(document.querySelectorAll(".ghost.blocked").length).toBe(0);
    fireEvent.pointerUp(tag, { pointerId: 1 });
    fireEvent.click(tag);
    await waitFor(() => expect(fake.calls).toContain(`moveRegion ${region.id} ${offset.q},${offset.r}`));
    // Its tiles went with it, and the drag did not open the region for editing.
    const moved = useHive.getState().overview!.regions.find((r) => r.id === region.id)!;
    expect(moved.cells[0]).toEqual({ q: first.q + offset.q, r: first.r + offset.r });
    expect(tilesIn(moved, useHive.getState().overview!.tiles).map((t) => t.key).sort()).toEqual([...before].sort());
    expect(screen.queryByRole("toolbar", { name: "Edit region" })).toBeNull();
    expect(document.querySelectorAll(".ghost").length).toBe(0);
  });

  test("onto a stray tile or another region is refused, and the region stays", async () => {
    start();
    const region = fake.state.regions[0]!;
    const cells = structuredClone(region.cells);
    // The floor's tag, not the rail's group of the same name (7b.21 item 197).
    const tag = (await screen.findAllByRole("button", { name: new RegExp(`^${region.name}`) })).find((b) => b.classList.contains("region-tag"))!;
    const offset = offsetWhere(region, true);
    drag(tag, offset);
    expect(document.querySelectorAll(".ghost.blocked").length).toBe(region.cells.length);
    fireEvent.pointerUp(tag, { pointerId: 1 });
    expect(await screen.findByText(/the region would land on/)).toBeDefined();
    expect(useHive.getState().overview!.regions.find((r) => r.id === region.id)!.cells).toEqual(cells);
    await waitFor(() => expect(tag.style.transform).toBe(""));
  });

  test("a press without a drag still opens the region for editing", async () => {
    start();
    const region = fake.state.regions[0]!;
    // The floor's tag, not the rail's group of the same name (7b.21 item 197).
    const tag = (await screen.findAllByRole("button", { name: new RegExp(`^${region.name}`) })).find((b) => b.classList.contains("region-tag"))!;
    fireEvent.pointerDown(tag, { button: 0, pointerId: 1, clientX: 0, clientY: 0 });
    fireEvent.pointerMove(tag, { pointerId: 1, clientX: 2, clientY: 1 });
    fireEvent.pointerUp(tag, { pointerId: 1 });
    fireEvent.click(tag);
    expect(fake.calls.some((c) => c.startsWith("moveRegion"))).toBe(false);
    expect(await screen.findByRole("toolbar", { name: "Edit region" })).toBeDefined();
  });
});
