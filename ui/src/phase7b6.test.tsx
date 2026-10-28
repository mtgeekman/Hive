// Phase 7b.6's smaller fixes (decided 2026-10-28): each describe names its item.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { PlanUsage } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const NOW = Date.now();
const HOUR = 3_600_000;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: NOW });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("item 37: each usage bar shows its percentage used", () => {
  function usage(five: number, fiveResets: number): PlanUsage {
    return {
      fiveHour: { used: five, resetsAt: Math.round(fiveResets / 1000) },
      sevenDay: { used: 0.524, resetsAt: Math.round((NOW + 76 * HOUR) / 1000) },
      seenMs: NOW - HOUR,
    };
  }
  const shown = (name: string) => screen.getByRole("meter", { name }).nextElementSibling?.textContent;

  test("beside each bar, rounded as the meter rounds it", async () => {
    fake.settingsState = { ...fake.settingsState, planUsage: usage(0.18, NOW + 2 * HOUR) };
    render(<App />);
    await findTile("cinder");
    await screen.findByRole("meter", { name: "5-hour limit" });
    expect(shown("5-hour limit")).toBe("18%");
    expect(shown("7-day limit")).toBe("52%");
  });

  test("a window that has started again shows 0%, as its bar is drawn empty", async () => {
    fake.settingsState = { ...fake.settingsState, planUsage: usage(0.9, NOW - HOUR) };
    render(<App />);
    await findTile("cinder");
    await screen.findByRole("meter", { name: "5-hour limit" });
    expect(shown("5-hour limit")).toBe("0%");
  });
});

describe("item 36: the composer resizes from its top edge", () => {
  /** The message box as drawn: `drawn` pixels tall unless its style says otherwise. */
  let drawn = 60;
  beforeEach(() => {
    drawn = 60;
    const real = HTMLElement.prototype.getBoundingClientRect;
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      if (!this.classList.contains("composer-input")) return real.call(this);
      const height = this.style.height ? parseFloat(this.style.height) : drawn;
      return { left: 0, top: 0, width: 600, height, x: 0, y: 0, right: 600, bottom: height, toJSON: () => ({}) } as DOMRect;
    });
  });

  async function session() {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    return screen.findByLabelText("Message");
  }
  const grip = () => screen.getByRole("separator", { name: "Message box height" });
  const heights = () => fake.calls.filter((c) => c.startsWith("setComposerHeight"));

  test("dragging the edge up makes the box taller as it moves, and keeps the height", async () => {
    const message = await session();
    fireEvent.pointerDown(grip(), { button: 0, pointerId: 1, clientY: 500 });
    fireEvent.pointerMove(grip(), { pointerId: 1, clientY: 450 });
    expect(message.style.height).toBe("110px");
    expect(heights()).toEqual([]);
    fireEvent.pointerMove(grip(), { pointerId: 1, clientY: 400 });
    fireEvent.pointerUp(grip(), { pointerId: 1, clientY: 400 });
    expect(heights()).toEqual(["setComposerHeight 160"]);
    expect(message.style.height).toBe("160px");
    await waitFor(() => expect(fake.settingsState.composerHeight).toBe(160));
  });

  test("dragging down makes it shorter, never below the smallest height", async () => {
    drawn = 200;
    await session();
    fireEvent.pointerDown(grip(), { button: 0, pointerId: 1, clientY: 300 });
    fireEvent.pointerUp(grip(), { pointerId: 1, clientY: 700 });
    expect(heights()).toEqual(["setComposerHeight 52"]);
  });

  test("never above six tenths of the window", async () => {
    await session();
    fireEvent.pointerDown(grip(), { button: 0, pointerId: 1, clientY: 700 });
    fireEvent.pointerUp(grip(), { pointerId: 1, clientY: -2000 });
    expect(heights()).toEqual([`setComposerHeight ${Math.floor(window.innerHeight * 0.6)}`]);
  });

  test("a kept height is drawn from the start, and a double click puts the default back", async () => {
    fake.settingsState = { ...fake.settingsState, composerHeight: 140 };
    const message = await session();
    await waitFor(() => expect(message.style.height).toBe("140px"));
    // Each half of the double click moves nothing and keeps nothing.
    for (let i = 0; i < 2; i++) {
      fireEvent.pointerDown(grip(), { button: 0, pointerId: 1, clientY: 300 });
      fireEvent.pointerUp(grip(), { pointerId: 1, clientY: 300 });
    }
    expect(heights()).toEqual([]);
    fireEvent.doubleClick(grip());
    expect(heights()).toEqual(["setComposerHeight null"]);
    expect(message.style.height).toBe("");
  });

  test("Up and Down move the edge from the keyboard", async () => {
    const message = await session();
    fireEvent.keyDown(grip(), { key: "ArrowUp" });
    await waitFor(() => expect(message.style.height).toBe("80px"));
    fireEvent.keyDown(grip(), { key: "ArrowDown" });
    fireEvent.keyDown(grip(), { key: "ArrowDown" });
    expect(heights()).toEqual(["setComposerHeight 80", "setComposerHeight 60", "setComposerHeight 52"]);
  });

  test("a height the shell refuses goes back to the one kept", async () => {
    fake.settingsState = { ...fake.settingsState, composerHeight: 140 };
    const message = await session();
    fake.setComposerHeight = async () => {
      throw "the height could not be kept";
    };
    fireEvent.pointerDown(grip(), { button: 0, pointerId: 1, clientY: 300 });
    fireEvent.pointerUp(grip(), { pointerId: 1, clientY: 250 });
    await waitFor(() => expect(useHive.getState().error).toContain("could not be kept"));
    await act(async () => {});
    expect(message.style.height).toBe("140px");
  });
});

describe("item 35: the terminal's key on the settings page", () => {
  async function settingsPage() {
    render(<App />);
    await findTile("atlas");
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("dialog", { name: "Settings" });
    return screen.getByRole("button", { name: /^Terminal key/ });
  }
  const keyCalls = () => fake.calls.filter((c) => c.startsWith("setTerminalKey"));

  test("shows Ctrl+` until another is chosen by pressing it", async () => {
    const button = await settingsPage();
    expect(button.textContent).toBe("Ctrl+`");
    expect(screen.queryByRole("button", { name: "Reset" })).toBeNull();
    fireEvent.click(button);
    expect(button.textContent).toBe("Press the keys…");
    // A modifier alone waits for the key.
    fireEvent.keyDown(button, { key: "Alt", code: "AltLeft", altKey: true });
    expect(keyCalls()).toEqual([]);
    fireEvent.keyDown(button, { key: "j", code: "KeyJ", altKey: true });
    expect(keyCalls()).toEqual(["setTerminalKey Alt+KeyJ"]);
    expect(button.textContent).toBe("Alt+J");
    await waitFor(() => expect(fake.settingsState.terminalKey).toBe("Alt+KeyJ"));
    fireEvent.click(screen.getByRole("button", { name: "Reset" }));
    await waitFor(() => expect(fake.settingsState.terminalKey).toBeNull());
    expect(button.textContent).toBe("Ctrl+`");
  });

  test("a refused combination says why and leaves the key as it was", async () => {
    fake.settingsState = { ...fake.settingsState, terminalKey: "Alt+KeyJ" };
    const button = await settingsPage();
    fireEvent.click(button);
    fireEvent.keyDown(button, { key: "c", code: "KeyC", ctrlKey: true });
    const page = screen.getByRole("dialog", { name: "Settings" });
    expect((await within(page).findByRole("alert")).textContent).toBe(
      "Ctrl+C: Ctrl with a letter alone is a control character the terminal's shell reads",
    );
    await waitFor(() => expect(button.textContent).toBe("Alt+J"));
    expect(fake.settingsState.terminalKey).toBe("Alt+KeyJ");
  });

  test("while it listens, the window's keys wait: Ctrl+K opens no search, Esc cancels and the page stays", async () => {
    const button = await settingsPage();
    fireEvent.click(button);
    fireEvent.keyDown(button, { key: "k", code: "KeyK", ctrlKey: true });
    expect(useHive.getState().paletteOpen).toBe(false);
    fireEvent.click(button);
    fireEvent.keyDown(button, { key: "Escape", code: "Escape" });
    expect(button.textContent).not.toBe("Press the keys…");
    expect(screen.queryByRole("dialog", { name: "Settings" })).not.toBeNull();
    expect(keyCalls()).toEqual(["setTerminalKey Ctrl+KeyK"]);
  });

  test("leaving the button stops it listening", async () => {
    const button = await settingsPage();
    fireEvent.click(button);
    fireEvent.blur(button);
    fireEvent.keyDown(button, { key: "j", code: "KeyJ", altKey: true });
    expect(keyCalls()).toEqual([]);
  });
});
