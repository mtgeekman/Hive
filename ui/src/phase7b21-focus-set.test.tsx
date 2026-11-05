// Phase 7b.21 item 207: more than one project in the Focus view. A rail group focuses as a set,
// and a project's view takes another by Add project; all their sessions share one field, each in
// its project's colour, moved by hand and kept under the set. Each session opens in its own
// project, and Back comes to the set again.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";
import { setKey } from "./focus/sets";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now(), projects: 6 });
  setIpc(fake);
});

afterEach(() => cleanup());

const keyOf = (name: string) => fake.state.tiles.find((t) => t.name === name)!.key;
const cores = () => [...document.querySelectorAll<HTMLButtonElement>(".focus-field button[data-session]")].map((b) => b.dataset.session);

/** The rail open, with a group of beacon and cinder. */
async function withGroup() {
  fake.state.groups = [{ id: "g1", name: "Pair", members: [keyOf("beacon"), keyOf("cinder")] }];
  render(<App />);
  const nav = await screen.findByRole("navigation", { name: "Projects" });
  fireEvent.click(within(nav).getByRole("button", { name: "Show project names" }));
  return nav;
}

async function focusPair() {
  const nav = await withGroup();
  fireEvent.contextMenu(within(nav).getByRole("button", { name: /^Pair, 2 projects/ }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Focus this group" }));
  await screen.findByRole("heading", { name: "Pair", level: 1 });
  await waitFor(() => expect(cores().length).toBe(5));
}

describe("item 207: a set of projects in the Focus view", () => {
  test("a group's menu focuses it: its projects' sessions on one field, named in the bar", async () => {
    await focusPair();
    expect(fake.calls).toContain(`focusSet ${keyOf("beacon")},${keyOf("cinder")} g1`);
    // beacon's two sessions and cinder's three.
    expect(cores().sort()).toEqual(["beacon-s0", "beacon-s1", "cinder-s0", "cinder-s1", "cinder-s2"]);
    const bar = screen.getByRole("list", { name: "Projects in this view" });
    expect(within(bar).getAllByRole("listitem").map((li) => li.textContent?.replace("×", ""))).toEqual(["beacon", "cinder"]);
  });

  test("a session opens in its own project, and Back comes to the set", async () => {
    await focusPair();
    fireEvent.doubleClick(screen.getByRole("button", { name: /^cinder session 2,/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ kind: "session", project: keyOf("cinder"), session: "cinder-s1" }));
    act(() => useHive.getState().back());
    expect(useHive.getState().view).toMatchObject({ kind: "focus", set: { group: "g1" } });
    expect(await screen.findByRole("heading", { name: "Pair", level: 1 })).toBeDefined();
  });

  test("Shift and an arrow move a session within the set, kept under the set", async () => {
    await focusPair();
    const cinder = screen.getByRole("button", { name: /^cinder session 1,/ });
    fireEvent.keyDown(cinder, { key: "ArrowRight", shiftKey: true });
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith(`placeSetSession ${keyOf("beacon")},${keyOf("cinder")} g1 cinder-s0 `))).toBe(true));
  });

  test("Add project grows a project's view into a set, and taking one out leaves its own view", async () => {
    render(<App />);
    fireEvent.keyDown(await findTile("beacon"), { key: "f" });
    await screen.findByRole("heading", { name: "beacon", level: 1 });
    fireEvent.change(screen.getByRole("combobox", { name: "Add a project to this view" }), { target: { value: keyOf("atlas") } });
    await screen.findByRole("heading", { name: "2 projects", level: 1 });
    expect(fake.calls).toContain(`focusSet ${keyOf("beacon")},${keyOf("atlas")} null`);
    fireEvent.click(screen.getByRole("button", { name: "Take atlas out of this view" }));
    expect(await screen.findByRole("heading", { name: "beacon", level: 1 })).toBeDefined();
    expect(useHive.getState().view).toEqual({ kind: "focus", project: keyOf("beacon") });
  });
});

describe("item 207: a set's key", () => {
  test("is core's: the group's id, else the projects' keys sorted behind p:", () => {
    expect(setKey({ projects: ["E:/b", "E:/a"], group: "g1", name: "Pair" })).toBe("g1");
    expect(setKey({ projects: ["E:/b", "E:/a"], group: null, name: "2 projects" })).toBe("p:E:/a|E:/b");
  });
});
