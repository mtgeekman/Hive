// Phase 7b.45, t548 (the user's report of 2026-12-04): resizing the terminal repeated its last
// lines. A drag fitted xterm.js at every frame and told the shell each size; ConPTY repaints its
// whole screen for each size it is told, and a repaint landing after xterm.js had taken the next
// size left its lines in the scrollback again (replayed with xterm.js on ConPTY's recorded bytes,
// 2026-12-04). The screen and the shell now take the size once, when the resizing has settled.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { forgetScreens, type Screen, setScreenMaker } from "./terminal/terminals";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
let fits = 0;
let size = { cols: 100, rows: 20 };

class FakeScreen implements Screen {
  readonly element = document.createElement("div");
  get cols() {
    return size.cols;
  }
  get rows() {
    return size.rows;
  }
  show() {
    return true;
  }
  fit() {
    fits += 1;
    return true;
  }
  write(_data: Uint8Array | string, done?: () => void) {
    done?.();
  }
  onData() {}
  onKey() {}
  selection() {
    return "";
  }
  clearSelection() {}
  focus() {}
  refresh() {}
  dispose() {}
}

/** The observers made, with what each watches. */
let observers: { callback: ResizeObserverCallback; watched: Element[] }[];

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  forgetScreens();
  fits = 0;
  size = { cols: 100, rows: 20 };
  observers = [];
  vi.stubGlobal(
    "ResizeObserver",
    class {
      private entry: { callback: ResizeObserverCallback; watched: Element[] };
      constructor(callback: ResizeObserverCallback) {
        this.entry = { callback, watched: [] };
        observers.push(this.entry);
      }
      observe(el: Element) {
        this.entry.watched.push(el);
      }
      unobserve() {}
      disconnect() {
        this.entry.watched = [];
      }
    },
  );
  setScreenMaker(async () => new FakeScreen());
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const dock = () => screen.getByRole("region", { name: "Terminal" });

describe("7b.45: the terminal takes a new size once the resizing settles", () => {
  test("a drag's many sizes fit the screen and tell the shell once, at the end", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    fireEvent.click(within(dock()).getByRole("button", { name: /Terminal/ }));
    fireEvent.click(await within(dock()).findByRole("button", { name: "Start terminal" }));
    await waitFor(() => expect(Object.values(useHive.getState().terminals)[0]?.[0]?.state.kind).toBe("running"));
    const host = dock().querySelector(".terminal-host")!;
    const hostObserver = () => observers.find((o) => o.watched.includes(host));
    await waitFor(() => expect(hostObserver()).toBeDefined());
    await new Promise((resolve) => setTimeout(resolve, 300));
    const before = { fits, told: fake.calls.filter((c) => c.startsWith("terminalResize")).length };
    for (let rows = 21; rows <= 30; rows++) {
      size = { cols: 100, rows };
      act(() => hostObserver()!.callback([], {} as ResizeObserver));
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
    expect(fits - before.fits).toBe(0);
    await new Promise((resolve) => setTimeout(resolve, 300));
    expect(fits - before.fits).toBe(1);
    const told = fake.calls.filter((c) => c.startsWith("terminalResize")).slice(before.told);
    expect(told).toHaveLength(1);
    expect(told[0]).toContain("30");
  });
});
