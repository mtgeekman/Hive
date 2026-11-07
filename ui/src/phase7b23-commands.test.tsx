// Phase 7b.23, item 241: a menu of the project's commands on the Commands button's arrow, so a
// command runs in two clicks. Sections are submenus; the menu only runs.

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { CommandsButton } from "./chrome/Commands";
import { projectNotes } from "./fake";
import type { ProjectCommand } from "./generated/core";
import { useHive } from "./store";

const initial = useHive.getState();
const PROJECT = "E:\\dev\\atlas";
const cmd = (name: string, section?: string): ProjectCommand => ({
  name,
  command: `run ${name}`,
  description: "",
  ...(section === undefined ? {} : { section }),
});

function show(commands: ProjectCommand[], pressEnter = true) {
  act(() => useHive.setState({ notes: { [PROJECT]: { ...projectNotes("", null, { commands }), pressEnter } } }));
  render(<CommandsButton project={PROJECT} />);
}

const arrow = () => screen.getByRole("button", { name: "Run a command" });
const menu = () => screen.queryByRole("menu", { name: "Run a command" });

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

describe("the Commands button's menu (item 241)", () => {
  test("opens from the arrow; the button itself still opens the dialog", () => {
    show([cmd("free")]);
    fireEvent.click(screen.getByRole("button", { name: "Commands" }));
    expect(useHive.getState().commandsOpen).toBe(PROJECT);
    expect(menu()).toBeNull();
    fireEvent.click(arrow());
    expect(menu()).not.toBeNull();
  });

  test("a command picked runs as the dialog's Run does, and the menu closes", () => {
    show([cmd("free")], false);
    fireEvent.click(arrow());
    fireEvent.click(within(menu()!).getByRole("menuitem", { name: /free/ }));
    expect(useHive.getState().terminalRun?.data).toBe("run free");
    expect(useHive.getState().dockOpen).toBe(true);
    expect(menu()).toBeNull();
  });

  test("Run presses Enter when the project says so", () => {
    show([cmd("free")], true);
    fireEvent.click(arrow());
    fireEvent.click(within(menu()!).getByRole("menuitem", { name: /free/ }));
    expect(useHive.getState().terminalRun?.data).toBe("run free\r");
  });

  test("a section is a submenu holding its commands", () => {
    show([cmd("a", "Build"), cmd("free"), cmd("b", "Build"), cmd("c", "Test")]);
    fireEvent.click(arrow());
    const top = menu()!;
    // Those with no section first, then a section each, in the dialog's order.
    expect(within(top).getAllByRole("menuitem").map((i) => i.getAttribute("aria-label") ?? i.textContent)).toEqual(["Run free", "Build", "Test"]);
    expect(screen.queryByRole("menu", { name: "Build" })).toBeNull();
    fireEvent.click(within(top).getByRole("menuitem", { name: "Build" }));
    const build = screen.getByRole("menu", { name: "Build" });
    expect(within(build).getAllByRole("menuitem").map((i) => i.getAttribute("aria-label"))).toEqual(["Run a", "Run b"]);
    fireEvent.click(within(build).getByRole("menuitem", { name: "Run b" }));
    expect(useHive.getState().terminalRun?.data).toBe("run b\r");
  });

  test("with no commands it says so and offers the dialog", () => {
    show([]);
    fireEvent.click(arrow());
    expect(within(menu()!).getByText("No commands yet")).toBeTruthy();
    fireEvent.click(within(menu()!).getByRole("menuitem", { name: "Open Commands" }));
    expect(useHive.getState().commandsOpen).toBe(PROJECT);
    expect(menu()).toBeNull();
  });

  test("the keyboard: Down opens it, arrows move, Right opens a section, Left and Esc go back", () => {
    show([cmd("free"), cmd("a", "Build")]);
    fireEvent.keyDown(arrow(), { key: "ArrowDown" });
    const top = menu()!;
    expect(document.activeElement).toBe(within(top).getByRole("menuitem", { name: "Run free" }));
    fireEvent.keyDown(document.activeElement!, { key: "ArrowDown" });
    const build = within(top).getByRole("menuitem", { name: "Build" });
    expect(document.activeElement).toBe(build);
    fireEvent.keyDown(build, { key: "ArrowRight" });
    expect(document.activeElement).toBe(within(screen.getByRole("menu", { name: "Build" })).getByRole("menuitem", { name: "Run a" }));
    fireEvent.keyDown(document.activeElement!, { key: "ArrowLeft" });
    expect(screen.queryByRole("menu", { name: "Build" })).toBeNull();
    expect(document.activeElement).toBe(build);
    // Esc closes the menu, and goes no further: what is under it (a dialog, a turn's Stop) never sees it.
    const under: string[] = [];
    const listen = (e: KeyboardEvent) => under.push(e.key);
    window.addEventListener("keydown", listen);
    try {
      fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    } finally {
      window.removeEventListener("keydown", listen);
    }
    expect(menu()).toBeNull();
    expect(document.activeElement).toBe(arrow());
    expect(under).toEqual([]);
  });

  test("the pointer crossing another item on its way into a section's commands keeps them open (the user's check)", () => {
    vi.useFakeTimers();
    try {
      show([cmd("a", "Build"), cmd("c", "Test")]);
      fireEvent.click(arrow());
      fireEvent.mouseEnter(screen.getByRole("menuitem", { name: "Build" }).parentElement!);
      expect(screen.getByRole("menu", { name: "Build" })).toBeTruthy();
      // On the way, diagonally, it passes over Test, then reaches Build's commands 200 ms later.
      fireEvent.mouseEnter(screen.getByRole("menuitem", { name: "Test" }).parentElement!);
      act(() => vi.advanceTimersByTime(200));
      fireEvent.mouseEnter(screen.getByRole("menu", { name: "Build" }));
      // Past when the switch to Test would have come: it never does.
      act(() => vi.advanceTimersByTime(150));
      expect(screen.queryByRole("menu", { name: "Test" })).toBeNull();
      act(() => vi.advanceTimersByTime(1000));
      expect(screen.getByRole("menu", { name: "Build" })).toBeTruthy();
      fireEvent.click(screen.getByRole("menuitem", { name: "Run a" }));
      expect(useHive.getState().terminalRun?.data).toBe("run a\r");
    } finally {
      vi.useRealTimers();
    }
  });

  test("the pointer resting on one of a section's commands keeps them open (the user's second check)", () => {
    vi.useFakeTimers();
    try {
      show([cmd("free"), cmd("a", "Build")]);
      fireEvent.click(arrow());
      fireEvent.mouseEnter(screen.getByRole("menuitem", { name: "Build" }).parentElement!);
      fireEvent.mouseEnter(screen.getByRole("menuitem", { name: "Run a" }));
      act(() => vi.advanceTimersByTime(1000));
      expect(screen.getByRole("menu", { name: "Build" })).toBeTruthy();
      // A command with no section, outside it, still closes it.
      fireEvent.mouseEnter(screen.getByRole("menuitem", { name: "Run free" }));
      act(() => vi.advanceTimersByTime(1000));
      expect(screen.queryByRole("menu", { name: "Build" })).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  test("7b.23 review finding 6: a switch on its way when the menu closes does not open a section later", () => {
    vi.useFakeTimers();
    try {
      show([cmd("a", "Build"), cmd("c", "Test")]);
      fireEvent.click(arrow());
      fireEvent.mouseEnter(screen.getByRole("menuitem", { name: "Build" }).parentElement!);
      fireEvent.mouseEnter(screen.getByRole("menuitem", { name: "Test" }).parentElement!);
      fireEvent.click(screen.getByRole("menuitem", { name: "Run a" }));
      act(() => vi.advanceTimersByTime(1000));
      fireEvent.click(arrow());
      expect(screen.queryByRole("menu", { name: "Test" })).toBeNull();
      expect(screen.queryByRole("menu", { name: "Build" })).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  test("re-review RR3: Esc closing a section ends a switch on its way too", () => {
    vi.useFakeTimers();
    try {
      show([cmd("a", "Build"), cmd("c", "Test")]);
      fireEvent.click(arrow());
      fireEvent.mouseEnter(screen.getByRole("menuitem", { name: "Build" }).parentElement!);
      fireEvent.mouseEnter(screen.getByRole("menuitem", { name: "Test" }).parentElement!);
      fireEvent.keyDown(window, { key: "Escape" });
      act(() => vi.advanceTimersByTime(1000));
      expect(menu()).not.toBeNull();
      expect(screen.queryByRole("menu", { name: "Test" })).toBeNull();
      expect(screen.queryByRole("menu", { name: "Build" })).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  test("resting on another section opens it after a moment", () => {
    vi.useFakeTimers();
    try {
      show([cmd("a", "Build"), cmd("c", "Test")]);
      fireEvent.click(arrow());
      fireEvent.mouseEnter(screen.getByRole("menuitem", { name: "Build" }).parentElement!);
      fireEvent.mouseEnter(screen.getByRole("menuitem", { name: "Test" }).parentElement!);
      act(() => vi.advanceTimersByTime(1000));
      expect(screen.queryByRole("menu", { name: "Build" })).toBeNull();
      expect(screen.getByRole("menu", { name: "Test" })).toBeTruthy();
    } finally {
      vi.useRealTimers();
    }
  });

  test("a press outside closes it", () => {
    show([cmd("free")]);
    fireEvent.click(arrow());
    fireEvent.mouseDown(document.body);
    expect(menu()).toBeNull();
  });
});
