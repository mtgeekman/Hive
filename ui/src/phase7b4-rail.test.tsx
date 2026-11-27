// Phase 7b.4, the chat's project rail (enhancements rail-sections and rail-names): the pinned
// projects first in the order pinned, then the live ones, then the rest, divided; each hex with a
// code unique among the projects shown; a toggle that opens the rail to each project's name and
// state, remembered across restarts; places kept while the pointer is on the rail; pins from the
// rail's menu and from the Hive view's tile menu, which marks a pinned tile.

import { TIP_DELAY } from "./chrome/Tip";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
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

const key = (name: string) => `E:\\dev\\${name}`;
const tile = findTile;

/** Opens atlas's latest session and returns the rail. */
async function openAtlas() {
  render(<App />);
  fireEvent.click(await tile("atlas"));
  return screen.findByRole("navigation", { name: "Projects" });
}

/** Each group of the rail and the projects in it, in order. */
function groups(rail: HTMLElement): Record<string, string[]> {
  const out: Record<string, string[]> = {};
  for (const g of within(rail).getAllByRole("group")) {
    out[g.getAttribute("aria-label")!] = [...g.querySelectorAll<HTMLElement>(".rail-item")].map((b) => b.getAttribute("aria-label")!.split(/[,(]/)[0]!.trim());
  }
  return out;
}

const item = (rail: HTMLElement, name: string) => within(rail).getByRole("button", { name: new RegExp(`^${name}\\b`) });

describe("the closed rail", () => {
  test("lists the live projects first, divided from the rest, each hex with its code", async () => {
    const rail = await openAtlas();
    const g = groups(rail);
    // The Chat entry sits above the projects in a group of its own (7b.40).
    expect(Object.keys(g)).toEqual(["Chat", "Live", "Other projects"]);
    expect(g.Live).toEqual(["atlas", "beacon"]);
    expect(g["Other projects"]![0]).toBe("cinder");
    expect(within(rail).getByRole("group", { name: "Other projects" }).querySelector(".rail-divider")).not.toBeNull();
    expect(within(rail).getByRole("group", { name: "Live" }).querySelector(".rail-divider")).toBeNull();
    // Codes, the full name on hover, the live marks (atlas busy, so pulsing).
    expect(item(rail, "atlas").textContent).toBe("AT");
    expect(item(rail, "delta-api").textContent).toBe("DA");
    fireEvent.pointerEnter(item(rail, "delta-api"));
    expect((await screen.findByRole("tooltip")).textContent).toBe("delta-api");
    fireEvent.pointerLeave(item(rail, "delta-api"));
    expect(item(rail, "atlas").querySelector(".rail-mark.pulse")).not.toBeNull();
    expect(item(rail, "beacon").querySelector(".rail-mark:not(.pulse)")).not.toBeNull();
    expect(item(rail, "cinder").querySelector(".rail-mark")).toBeNull();
    expect(item(rail, "atlas").getAttribute("aria-label")).toBe("atlas (current project), 1 live");
  });

  test("marks a project that needs the user honey, in the live section", async () => {
    const rail = await openAtlas();
    act(() => void fake.live.ask("cinder-s0", "git push"));
    // The pointer is not on the rail: it moves at once.
    await waitFor(() => expect(groups(rail).Live).toContain("cinder"));
    expect(item(rail, "cinder").querySelector(".rail-mark.waiting")).not.toBeNull();
  });
});

describe("pinning from the rail", () => {
  test("its menu pins a project to the top, in the order pinned, and unpins it", async () => {
    const rail = await openAtlas();
    fireEvent.contextMenu(item(rail, "ember"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Pin to the top of the rail" }));
    await waitFor(() => expect(groups(rail).Pinned).toEqual(["ember"]));
    expect(fake.calls).toContain(`setPinned ${key("ember")} true`);
    fireEvent.contextMenu(item(rail, "atlas"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Pin to the top of the rail" }));
    // The order pinned, and a pinned live project leaves the live section.
    await waitFor(() => expect(groups(rail).Pinned).toEqual(["ember", "atlas"]));
    expect(groups(rail).Live).toEqual(["beacon"]);
    fireEvent.contextMenu(item(rail, "ember"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Unpin from the rail" }));
    await waitFor(() => expect(groups(rail).Pinned).toEqual(["atlas"]));
    expect(screen.queryByRole("menu")).toBeNull();
  });

  test("Esc closes its menu, keeps the session, and gives the focus back to the hex", async () => {
    const rail = await openAtlas();
    const cinder = item(rail, "cinder");
    fireEvent.keyDown(cinder, { key: "F10", shiftKey: true });
    const choice = await screen.findByRole("menuitem", { name: "Pin to the top of the rail" });
    fireEvent.keyDown(choice, { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(document.activeElement).toBe(cinder);
    await new Promise((r) => setTimeout(r, 20));
    expect(useHive.getState().view.kind).toBe("session");
    expect(fake.calls.filter((c) => c.startsWith("setPinned"))).toEqual([]);
  });

  test("a press elsewhere closes its menu and pins nothing", async () => {
    const rail = await openAtlas();
    fireEvent.contextMenu(item(rail, "cinder"));
    await screen.findByRole("menu");
    fireEvent.pointerDown(document.querySelector(".rail-menu-catch")!);
    expect(screen.queryByRole("menu")).toBeNull();
    expect(fake.calls.filter((c) => c.startsWith("setPinned"))).toEqual([]);
  });
});

describe("the open rail", () => {
  test("the toggle opens it to each project's name and state, and it is remembered", async () => {
    const rail = await openAtlas();
    expect(rail.classList.contains("open")).toBe(false);
    fireEvent.click(within(rail).getByRole("button", { name: "Show project names" }));
    expect(rail.classList.contains("open")).toBe(true);
    expect(fake.calls).toContain("setRailOpen true");
    expect(item(rail, "atlas").textContent).toBe("ATatlas1 live");
    expect(item(rail, "cinder").textContent).toMatch(/^CIcinder\d+[a-z]+ ago$/);
    expect(within(rail).getAllByRole("group").map((g) => g.getAttribute("aria-label"))).toEqual(["Chat", "Live", "Recent"]);
    // Open, the name shows in the rail, so a hex has no tip.
    fireEvent.pointerEnter(item(rail, "atlas"));
    await new Promise((r) => setTimeout(r, TIP_DELAY + 50));
    expect(screen.queryByRole("tooltip")).toBeNull();
    fireEvent.pointerLeave(item(rail, "atlas"));
    fireEvent.click(within(rail).getByRole("button", { name: "Hide project names" }));
    expect(rail.classList.contains("open")).toBe(false);
    expect(fake.calls).toContain("setRailOpen false");
  });

  test("stays open as left when a zoom is picked before the settings are read", async () => {
    fake.settingsState = { ...fake.settingsState, version: 2, railOpen: true };
    let release!: () => void;
    const read = new Promise<void>((r) => (release = r));
    const settle = fake.settings.bind(fake);
    // The answer is the file as it was when asked, before the zoom reached it.
    fake.settings = async () => {
      const answer = await settle();
      await read;
      return answer;
    };
    render(<App />);
    await tile("atlas");
    act(() => useHive.getState().setTimelineZoom(50));
    await act(async () => release());
    await waitFor(() => expect(useHive.getState().settings?.railOpen).toBe(true));
    expect(useHive.getState().settings?.timelineZoom).toBe(50);
  });

  test("opens open when it was left open", async () => {
    fake.settingsState = { ...fake.settingsState, version: 2, railOpen: true };
    const rail = await openAtlas();
    await waitFor(() => expect(rail.classList.contains("open")).toBe(true));
    expect(within(rail).getByRole("button", { name: "Hide project names" }).getAttribute("aria-expanded")).toBe("true");
  });
});

describe("the rail's places", () => {
  test("stay put while the pointer is on the rail, and catch up when it leaves", async () => {
    const rail = await openAtlas();
    fireEvent.pointerEnter(rail);
    const next = structuredClone(useHive.getState().overview!);
    next.revision += 1;
    next.tiles.find((t) => t.name === "cinder")!.live = 1;
    act(() => fake.emitOverview(next));
    await waitFor(() => expect(item(rail, "cinder").querySelector(".rail-mark")).not.toBeNull());
    expect(groups(rail).Live).toEqual(["atlas", "beacon"]);
    expect(groups(rail)["Other projects"]![0]).toBe("cinder");
    fireEvent.pointerLeave(rail);
    await waitFor(() => expect(groups(rail).Live).toEqual(["atlas", "beacon", "cinder"]));
  });

  test("a pin asked for on the held rail moves at once", async () => {
    const rail = await openAtlas();
    fireEvent.pointerEnter(rail);
    fireEvent.contextMenu(item(rail, "ember"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Pin to the top of the rail" }));
    await waitFor(() => expect(groups(rail).Pinned).toEqual(["ember"]));
  });
});

describe("a pin from the Hive view", () => {
  test("the tile's menu pins it, the tile shows it, and the rail lists it first", async () => {
    render(<App />);
    fireEvent.contextMenu(await tile("cinder"));
    fireEvent.click(screen.getByRole("menuitem", { name: "Pin to the top of the rail" }));
    await waitFor(async () => expect((await tile("cinder")).getAttribute("aria-label")).toContain(", pinned"));
    expect((await tile("cinder")).querySelector(".tile-pin")).not.toBeNull();
    expect((await tile("atlas")).querySelector(".tile-pin")).toBeNull();
    fireEvent.click(await tile("atlas"));
    const rail = await screen.findByRole("navigation", { name: "Projects" });
    expect(groups(rail).Pinned).toEqual(["cinder"]);
    // And the tile's menu unpins it.
    fireEvent.click(screen.getByRole("button", { name: /^Back to the hive/ }));
    fireEvent.contextMenu(await tile("cinder"));
    fireEvent.click(screen.getByRole("menuitem", { name: "Unpin from the rail" }));
    await waitFor(async () => expect((await tile("cinder")).getAttribute("aria-label")).not.toContain(", pinned"));
  });
});
