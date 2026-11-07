// Phase 7b.24, item 249, in the dock: a card's line the shell refused to take was not typed, so
// the card gets its Run back. xterm.js needs WebGL, which jsdom lacks, so a fake screen stands in.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { forgetScreens, type Screen, setScreenMaker } from "./terminal/terminals";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
let screens: FakeScreen[];

class FakeScreen implements Screen {
  readonly element = document.createElement("div");
  readonly cols = 100;
  readonly rows = 20;
  written = "";
  constructor() {
    this.element.className = "terminal-screen";
  }
  show() {
    return true;
  }
  fit() {
    return false;
  }
  write(data: Uint8Array | string, done?: () => void) {
    this.written += typeof data === "string" ? data : new TextDecoder().decode(data);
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
  disposed = false;
  dispose() {
    this.disposed = true;
  }
}

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  forgetScreens();
  screens = [];
  setScreenMaker(async () => {
    const made = new FakeScreen();
    screens.push(made);
    return made;
  });
});

afterEach(() => cleanup());

const PROJECT = "E:\\dev\\cinder";
const calls = (prefix: string) => fake.calls.filter((c) => c.startsWith(prefix));
const dock = () => screen.getByRole("region", { name: "Terminal" });
const running = (tab: number) => useHive.getState().terminals[PROJECT]?.[tab]?.state.kind === "running";

/** The chat on cinder, the dock open and its first terminal started. */
async function first() {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
  fireEvent.click(within(dock()).getByRole("button", { name: /Terminal/ }));
  fireEvent.click(await within(dock()).findByRole("button", { name: "Start terminal" }));
  await waitFor(() => expect(running(0)).toBe(true));
}

describe("item 249 in the dock", () => {
  test("a card's line the shell refused gets the card's Run back", async () => {
    await first();
    fake.terminalRun = async () => {
      throw new Error("the terminal has ended");
    };
    act(() => useHive.getState().runCard(PROJECT, "cargo test", "r1"));
    expect(useHive.getState().typedCards).toEqual({ r1: true });
    await waitFor(() => expect(useHive.getState().typedCards).toEqual({}));
  });

  test("a line typed keeps its Typed", async () => {
    await first();
    act(() => useHive.getState().runCard(PROJECT, "cargo test", "r1"));
    await waitFor(() => expect(calls("terminalRun")).toHaveLength(1));
    await act(async () => {});
    expect(useHive.getState().typedCards).toEqual({ r1: true });
  });
});
