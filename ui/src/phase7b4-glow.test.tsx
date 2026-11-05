// Phase 7b.4, a live tile's glow (enhancement live-tile-glow): a project with a live session has a
// soft halo around its tile, blue, honey while a session there needs the user, drawn under every
// tile and moving with the tile (and with its region) while it is dragged; the rim still pulses.
// In the Focus view a session with a process up glows the same way around its hex.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { center } from "./hive/geometry";
import { tilesIn } from "./hive/regions";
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

const tile = findTile;
const key = (name: string) => `E:\\dev\\${name}`;
const glow = (name: string) => [...document.querySelectorAll<HTMLElement>(".glow")].find((g) => g.dataset.glow === key(name)) ?? null;

describe("a live tile's glow", () => {
  test("shows behind a live project's tile, honey while a session needs the user, and not otherwise", async () => {
    render(<App />);
    // The sample overview has atlas and beacon live.
    await tile("atlas");
    expect(glow("atlas")?.classList.contains("waiting")).toBe(false);
    expect(glow("beacon")).not.toBeNull();
    expect(glow("cinder")).toBeNull();
    // The rim still pulses as well.
    expect((await tile("atlas")).classList.contains("live")).toBe(true);
    act(() => void fake.live.ask("cinder-s0", "git push"));
    await waitFor(() => expect(glow("cinder")?.classList.contains("waiting")).toBe(true));
    // It sits where the tile does, the tile's size.
    const atlas = await tile("atlas");
    expect(glow("atlas")!.style.left).toBe(atlas.style.left);
    expect(glow("atlas")!.style.top).toBe(atlas.style.top);
  });

  test("is drawn under every tile, so no halo covers a neighbour", async () => {
    render(<App />);
    await tile("atlas");
    const glows = [...document.querySelectorAll(".glow")];
    const tiles = [...document.querySelectorAll(".tile")];
    expect(glows.length).toBe(2);
    for (const g of glows) for (const t of tiles) expect(g.compareDocumentPosition(t) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  test("moves with its tile while dragged, and comes back with it", async () => {
    render(<App />);
    const atlas = await tile("atlas");
    fireEvent.pointerDown(atlas, { button: 0, pointerId: 1, clientX: 0, clientY: 0 });
    fireEvent.pointerMove(atlas, { pointerId: 1, clientX: 165, clientY: 4 });
    expect(atlas.style.transform).not.toBe("");
    expect(glow("atlas")!.style.transform).toBe(atlas.style.transform);
    fireEvent.pointerCancel(atlas, { pointerId: 1 });
    expect(glow("atlas")!.style.transform).toBe("");
    // A drop: both settle together.
    fireEvent.pointerDown(atlas, { button: 0, pointerId: 2, clientX: 0, clientY: 0 });
    fireEvent.pointerMove(atlas, { pointerId: 2, clientX: 165, clientY: 4 });
    fireEvent.pointerUp(atlas, { pointerId: 2, clientX: 165, clientY: 4 });
    await waitFor(() => expect(atlas.style.transform).toBe(""));
    expect(glow("atlas")!.style.transform).toBe("");
  });

  test("moves with its region when the region is dragged by its tag", async () => {
    const region = fake.state.regions[0]!;
    const inside = tilesIn(region, fake.state.tiles);
    expect(inside.length).toBeGreaterThan(0);
    for (const t of fake.state.tiles) t.live = 0;
    inside[0]!.live = 1;
    const name = inside[0]!.name;
    render(<App />);
    // The floor's tag, not the rail's group of the same name (7b.21 item 197).
    const tag = (await screen.findAllByRole("button", { name: new RegExp(`^${region.name}`) })).find((b) => b.classList.contains("region-tag"))!;
    const moved = await tile(name);
    const step = center({ q: 0, r: 4 });
    fireEvent.pointerDown(tag, { button: 0, pointerId: 1, clientX: 0, clientY: 0 });
    fireEvent.pointerMove(tag, { pointerId: 1, clientX: step.x, clientY: step.y });
    expect(moved.style.transform).not.toBe("");
    expect(glow(name)!.style.transform).toBe(moved.style.transform);
    fireEvent.pointerCancel(tag, { pointerId: 1 });
    fireEvent.pointerUp(tag, { pointerId: 1 });
    await waitFor(() => expect(moved.style.transform).toBe(""));
    expect(glow(name)!.style.transform).toBe("");
  });
});

describe("a live session's glow in the Focus view", () => {
  const core = (name: string) => screen.findByRole("button", { name: new RegExp(`^${name},`) });
  const coreGlow = async (name: string) => (await core(name)).closest(".cluster")!.querySelector<HTMLElement>(".glow");

  test("shows around a session with a process up, honey while it needs the user, and not around one asleep", async () => {
    render(<App />);
    fireEvent.keyDown(await tile("beacon"), { key: "f" });
    await screen.findByRole("region", { name: "Sessions" });
    // beacon session 1 is up (idle elsewhere); session 2 sleeps.
    expect((await coreGlow("beacon session 1"))?.classList.contains("waiting")).toBe(false);
    expect(await coreGlow("beacon session 2")).toBeNull();
    // Drawn before the session's hex, so the hex covers all but the halo.
    const g = (await coreGlow("beacon session 1"))!;
    expect(g.compareDocumentPosition(await core("beacon session 1")) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    act(() => void fake.live.ask("beacon-s1", "git push"));
    await waitFor(async () => expect((await coreGlow("beacon session 2"))?.classList.contains("waiting")).toBe(true));
  });
});
