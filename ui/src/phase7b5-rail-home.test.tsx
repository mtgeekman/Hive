// Phase 7b.5, item 29 (enhancement rail-on-home): the project rail stands beside the Hive view as
// it does beside a session, with the same sections and codes and one open state for both; no
// project is current there; a click opens the project; the pointer on a hex lifts its tile.

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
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
  // The rail's sections without groups: the demo's region would show as one (7b.21 item 197,
  // tested in phase7b21-rail-groups).
  fake.state.regions = [];
  setIpc(fake);
});

afterEach(() => cleanup());

const rail = () => screen.getByRole("navigation", { name: "Projects" });
const item = (name: string) => within(rail()).getByRole("button", { name: new RegExp(`^${name}\\b`) });

async function home() {
  render(<App />);
  await findTile("atlas");
  return rail();
}

describe("the rail on the home screen", () => {
  test("shows the chat's sections and codes, with no project current", async () => {
    const r = await home();
    const groups = within(r).getAllByRole("group").map((g) => g.getAttribute("aria-label"));
    // The Chat entry above the projects (7b.40), on the home screen too.
    expect(groups).toEqual(["Chat", "Live", "Other projects"]);
    expect(item("atlas").textContent).toBe("AT");
    expect(r.querySelector(".rail-item.current")).toBeNull();
    expect(item("atlas").getAttribute("aria-label")).not.toContain("current project");
  });

  test("a click on a hex opens that project's latest session", async () => {
    await home();
    fireEvent.click(item("cinder"));
    expect(useHive.getState().view).toMatchObject({ kind: "session", project: "E:\\dev\\cinder" });
    // The session's own rail marks it current; the home rail is gone with the view.
    // Not merely hidden: unmounted, which is what lets a lifted tile go.
    expect(document.querySelectorAll("nav.rail")).toHaveLength(1);
    expect(item("cinder").getAttribute("aria-current")).toBe("true");
  });

  test("opened on the home screen, the rail is open beside the session too", async () => {
    await home();
    fireEvent.click(within(rail()).getByRole("button", { name: "Show project names" }));
    await screen.findByRole("button", { name: "Hide project names" });
    expect(rail().classList.contains("open")).toBe(true);
    fireEvent.click(item("atlas"));
    expect(useHive.getState().view.kind).toBe("session");
    expect(rail().classList.contains("open")).toBe(true);
  });

  test("the pointer on a hex lifts its tile, and leaving puts it back", async () => {
    await home();
    const tile = await findTile("cinder");
    const resting = tile.style.background;
    fireEvent.pointerEnter(item("cinder"));
    expect(useHive.getState().railHover).toBe("E:\\dev\\cinder");
    expect(tile.style.background).not.toBe(resting);
    fireEvent.pointerLeave(item("cinder"));
    expect(useHive.getState().railHover).toBeNull();
    expect(tile.style.background).toBe(resting);
  });

  test("a lifted tile is let go when the view changes under the pointer", async () => {
    await home();
    fireEvent.pointerEnter(item("cinder"));
    act(() => useHive.getState().openProject("E:\\dev\\atlas"));
    expect(useHive.getState().railHover).toBeNull();
  });

  test("the session's rail lifts no tile", async () => {
    await home();
    fireEvent.click(item("atlas"));
    fireEvent.pointerEnter(item("cinder"));
    expect(useHive.getState().railHover).toBeNull();
  });
});
