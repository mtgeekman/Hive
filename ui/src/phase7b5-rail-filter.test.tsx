// Phase 7b.5, item 31 (enhancement rail-filter): the open rail has a filter box at its top; typing
// narrows every section to the projects whose names match as Ctrl K matches them, keeping the
// sections and their order; Enter opens the first match, Esc clears the box, closing the rail
// clears it, and the closed rail has none.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { filterSections, railSections } from "./chat/railRules";
import { createFake } from "./fake";
import type { Tile } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();

beforeEach(() => {
  useHive.setState(initial, true);
  // The rail's sections without groups: the demo's region would show as one (7b.21 item 197,
  // tested in phase7b21-rail-groups).
  const fake = createFake({ now: Date.now() });
  fake.state.regions = [];
  setIpc(fake);
});

afterEach(() => cleanup());

const rail = () => screen.getByRole("navigation", { name: "Projects" });
const box = () => within(rail()).queryByRole<HTMLInputElement>("searchbox", { name: "Filter projects" });

/** The names in each group of the rail, in order. */
function groups(): Record<string, string[]> {
  const out: Record<string, string[]> = {};
  for (const g of within(rail()).getAllByRole("group")) {
    out[g.getAttribute("aria-label")!] = [...g.querySelectorAll<HTMLElement>(".rail-item")].map((b) => b.getAttribute("aria-label")!.split(/[,(]/)[0]!.trim());
  }
  return out;
}

/** The home screen with the rail open. */
async function openRail() {
  render(<App />);
  await findTile("atlas");
  fireEvent.click(within(rail()).getByRole("button", { name: "Show project names" }));
  await waitFor(() => expect(box()).not.toBeNull());
  return box()!;
}

describe("the rail's filter", () => {
  test("the closed rail has no box", async () => {
    render(<App />);
    await findTile("atlas");
    expect(box()).toBeNull();
  });

  test("narrows each section as the user types, keeping the sections and their order", async () => {
    const input = await openRail();
    const all = groups();
    expect(all.Live).toEqual(["atlas", "beacon"]);
    fireEvent.change(input, { target: { value: "a" } });
    const some = groups();
    // Every project shown has an "a"; none without one is left; the order is the section's own.
    for (const [name, list] of Object.entries(some)) {
      expect(list.every((n) => n.includes("a"))).toBe(true);
      expect(list).toEqual(all[name]!.filter((n) => n.includes("a")));
    }
    fireEvent.change(input, { target: { value: "cndr" } });
    expect(groups()).toEqual({ Recent: ["cinder"] });
  });

  test("a section with no match hides, and no match at all says so", async () => {
    const input = await openRail();
    fireEvent.change(input, { target: { value: "beac" } });
    expect(groups()).toEqual({ Live: ["beacon"] });
    fireEvent.change(input, { target: { value: "zzzz" } });
    expect(within(rail()).queryAllByRole("group")).toHaveLength(0);
    expect(within(rail()).getByText("No project matches")).not.toBeNull();
  });

  test("Enter opens the first match", async () => {
    const input = await openRail();
    fireEvent.change(input, { target: { value: "cndr" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(useHive.getState().view).toMatchObject({ kind: "session", project: "E:\\dev\\cinder" });
  });

  test("Esc clears the box and stays in the session; Esc again leaves as it always did", async () => {
    await openRail();
    fireEvent.click(within(rail()).getByRole("button", { name: /^atlas\b/ }));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    const input = box()!;
    fireEvent.change(input, { target: { value: "cin" } });
    fireEvent.keyDown(input, { key: "Escape" });
    expect(box()!.value).toBe("");
    expect(useHive.getState().view.kind).toBe("session");
    fireEvent.keyDown(box()!, { key: "Escape" });
    expect(useHive.getState().view.kind).toBe("hive");
  });

  test("closing the rail clears the box", async () => {
    const input = await openRail();
    fireEvent.change(input, { target: { value: "cin" } });
    fireEvent.click(within(rail()).getByRole("button", { name: "Hide project names" }));
    await waitFor(() => expect(box()).toBeNull());
    fireEvent.click(within(rail()).getByRole("button", { name: "Show project names" }));
    await waitFor(() => expect(box()).not.toBeNull());
    expect(box()!.value).toBe("");
    expect(Object.values(groups()).flat()).toContain("atlas");
  });
});

describe("filterSections", () => {
  const tile = (name: string, lastActiveMs: number, live = 0) => ({ key: name, name, lastActiveMs, live }) as unknown as Tile;
  const sections = railSections([tile("alpha", 3), tile("beta", 2, 1), tile("gamma", 1), tile("delta", 4)], ["gamma"], new Set());

  test("a blank query keeps every project", () => {
    expect(filterSections(sections, "  ")).toBe(sections);
  });

  test("matches letters in order, as Ctrl K does, and keeps each section's order", () => {
    const f = filterSections(sections, "ta");
    expect(f.pinned.map((t) => t.name)).toEqual([]);
    expect(f.live.map((t) => t.name)).toEqual(["beta"]);
    expect(f.rest.map((t) => t.name)).toEqual(["delta"]);
    expect(filterSections(sections, "GM").pinned.map((t) => t.name)).toEqual(["gamma"]);
    expect(filterSections(sections, "mg").pinned).toEqual([]);
  });
});
