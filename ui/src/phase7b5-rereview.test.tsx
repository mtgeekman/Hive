// Phase 7b.5's re-review of the review's fixes (2026-10-27): each test names the finding it pins.
// Written before the fixes, and seen failing on the code as it was.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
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
  setIpc(fake);
});

// A held call is always let go, so a failing test does not leave the pane's calls (one queue for
// the module) waiting behind it in the next.
const gates: (() => void)[] = [];

afterEach(() => {
  gates.splice(0).forEach((open) => open());
  cleanup();
  vi.restoreAllMocks();
});

const key = (name: string) => `E:\\dev\\${name}`;
const tick = (ms = 30) => act(async () => void (await new Promise((r) => setTimeout(r, ms))));

/** A gate a fake call can wait on, and its release. */
function gate() {
  let open!: () => void;
  const closed = new Promise<void>((resolve) => (open = resolve));
  gates.push(open);
  return { closed, open };
}

async function paneOn(previews: Record<string, string>) {
  fake.settingsState = { ...fake.settingsState, previews };
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  fireEvent.click(await screen.findByRole("button", { name: "Preview" }));
  await waitFor(() => expect(fake.preview.shown).toBe(true));
}

describe("RR1: a load event from the page before a switch is not the next project's", () => {
  test("switching between two projects that both keep an address, a late event from the first keeps nothing for the second", async () => {
    await paneOn({ [key("atlas")]: "http://localhost:3000/", [key("beacon")]: "http://localhost:4000/" });
    const held = gate();
    const show = fake.previewShow.bind(fake);
    fake.previewShow = async (project, tab, url, at, go) => {
      await held.closed;
      return show(project, tab, url, at, go);
    };
    act(() => useHive.getState().openProject(key("beacon")));
    // Each project keeps its own pane open or closed (the user, 2026-11-09): open beacon's.
    act(() => useHive.getState().setPreviewOpen(true));
    await tick();
    // atlas's page, still loading as the switch happens, starts its redirect.
    act(() => fake.emitPreviewUrl("http://localhost:3000/login", key("atlas")));
    await tick();
    expect(fake.keptUrl(key("beacon"))).toBe("http://localhost:4000/");
    held.open();
    await waitFor(() => expect(fake.preview.url).toBe("http://localhost:4000/"));
    // Once beacon's own page loads, a link followed there is kept for beacon.
    act(() => fake.emitPreviewUrl("http://localhost:4000/docs", key("beacon")));
    await waitFor(() => expect(fake.keptUrl(key("beacon"))).toBe("http://localhost:4000/docs"));
    // Since Phase 7b.6 each project has its own page, whose events name it: the redirect was
    // atlas's own, and atlas keeps it.
    expect(fake.keptUrl(key("atlas"))).toBe("http://localhost:3000/login");
  });
});

describe("RR2: placements waiting behind a slow one merge into the newest", () => {
  test("three moves while the first place is on its way send two places, the last at the newest spot", async () => {
    let rect = { left: 600, top: 80, width: 400, height: 500 };
    const real = HTMLElement.prototype.getBoundingClientRect;
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      if (!this.classList.contains("preview-surface")) return real.call(this);
      const { left, top, width, height } = rect;
      return { left, top, width, height, x: left, y: top, right: left + width, bottom: top + height, toJSON: () => ({}) } as DOMRect;
    });
    await paneOn({ [key("atlas")]: "http://localhost:3000/" });
    await tick(60);
    const held = gate();
    const place = fake.previewPlace.bind(fake);
    fake.previewPlace = async (project, tab, at) => {
      await held.closed;
      return place(project, tab, at);
    };
    const before = fake.calls.filter((c) => c.startsWith("previewPlace")).length;
    for (const left of [580, 560, 540]) {
      rect = { ...rect, left };
      await tick(60);
    }
    held.open();
    await tick(60);
    const places = fake.calls.filter((c) => c.startsWith("previewPlace")).slice(before);
    expect(places).toEqual(["previewPlace 580,80,400,500", "previewPlace 540,80,400,500"]);
  });
});

describe("RR3: an older choice's failure does not undo a newer one", () => {
  test("a colour that failed after a newer one was kept leaves the newer one shown", async () => {
    render(<App />);
    await findTile("atlas");
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("dialog", { name: "Settings" });
    // What core held before either choice: what a read that ran early would see.
    const early = structuredClone(fake.settingsState);
    fake.settings = async () => early;
    const held = gate();
    const setGround = fake.setChatGround.bind(fake);
    let first = true;
    fake.setChatGround = async (colour) => {
      if (first) {
        first = false;
        await held.closed;
        throw "the background holds until Hive closes, but was not saved: busy";
      }
      return setGround(colour);
    };
    fireEvent.click(screen.getByRole("radio", { name: "Slate" }));
    fireEvent.click(screen.getByRole("radio", { name: "Night blue" }));
    await tick();
    held.open();
    await waitFor(() => expect(useHive.getState().error).toContain("was not saved"));
    await tick();
    expect(useHive.getState().settings?.chatGround).toBe("#0c1626");
  });
});
