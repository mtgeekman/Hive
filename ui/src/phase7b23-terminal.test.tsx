// Phase 7b.23, item 233: more than one terminal per project, as tabs in the dock, each a shell of
// its own. A Run goes to the tab shown; at most eight; none kept across a restart; a close asks
// first only while its shell runs a command. xterm.js needs WebGL, which jsdom lacks, so a fake
// screen stands in for it.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { TERM_TABS_MAX, termTabsOf, useHive } from "./store";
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
const tabs = () => within(dock()).queryAllByRole("tab").filter((t) => t.closest("[aria-label=Terminals]")).map((t) => `${t.getAttribute("aria-label")}${t.getAttribute("aria-selected") === "true" ? "*" : ""}`);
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

/** A second tab, made with +, its shell started. */
async function second() {
  fireEvent.click(within(dock()).getByRole("button", { name: "New terminal" }));
  await waitFor(() => expect(running(1)).toBe(true));
}

describe("the 7b.23 review's fixes for terminal tabs", () => {
  test("finding 1: a closed tab's screen is disposed, its WebGL context with it", async () => {
    await first();
    await second();
    fireEvent.click(within(dock()).getByRole("button", { name: "Close terminal 2" }));
    await waitFor(() => expect(tabs()).toEqual(["Terminal 1*"]));
    await waitFor(() => expect(screens[1]!.disposed).toBe(true));
    expect(screens[0]!.disposed).toBe(false);
  });

  test("finding 2: Esc dismisses the busy close's question, and stops no turn", async () => {
    await first();
    await second();
    fake.terminal.busy.add(`${PROJECT}#1`);
    fireEvent.click(within(dock()).getByRole("button", { name: "Close terminal 2" }));
    await within(dock()).findByRole("alertdialog");
    const before = fake.calls.length;
    fireEvent.keyDown(window, { key: "Escape" });
    expect(within(dock()).queryByRole("alertdialog")).toBeNull();
    expect(fake.calls.slice(before).filter((c) => /interrupt|terminalClose/.test(c))).toEqual([]);
    expect(useHive.getState().view.kind).toBe("session");
    expect(tabs()).toEqual(["Terminal 1", "Terminal 2*"]);
  });

  test("re-review RR2: the question's Esc yields to what is over it, and to a hidden dock", async () => {
    await first();
    await second();
    fake.terminal.busy.add(`${PROJECT}#1`);
    fireEvent.click(within(dock()).getByRole("button", { name: "Close terminal 2" }));
    await within(dock()).findByRole("alertdialog");
    // Settings over it: Esc is the page's, the question stays.
    act(() => useHive.setState({ settingsOpen: true }));
    fireEvent.keyDown(window, { key: "Escape" });
    expect(within(dock()).getByRole("alertdialog")).toBeTruthy();
    act(() => useHive.setState({ settingsOpen: false }));
    // The Commands dialog over it, third round: the dialog's.
    act(() => useHive.setState({ commandsOpen: PROJECT }));
    fireEvent.keyDown(window, { key: "Escape" });
    expect(within(dock()).getByRole("alertdialog")).toBeTruthy();
    act(() => useHive.setState({ commandsOpen: null }));
    // A hidden dock's question takes no key.
    act(() => useHive.getState().setDockOpen(false));
    const seen: string[] = [];
    const listen = (e: KeyboardEvent) => seen.push(e.key);
    window.addEventListener("keydown", listen);
    try {
      fireEvent.keyDown(window, { key: "Escape" });
    } finally {
      window.removeEventListener("keydown", listen);
    }
    expect(seen).toEqual(["Escape"]);
  });

  test("the user's word at the close: one Esc closes the Commands quick menu and leaves the question", async () => {
    await first();
    await second();
    fake.terminal.busy.add(`${PROJECT}#1`);
    fireEvent.click(within(dock()).getByRole("button", { name: "Close terminal 2" }));
    await within(dock()).findByRole("alertdialog");
    fireEvent.click(screen.getAllByRole("button", { name: "Run a command" })[0]!);
    expect(screen.getByRole("menu", { name: "Run a command" })).toBeTruthy();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("menu", { name: "Run a command" })).toBeNull();
    expect(within(dock()).getByRole("alertdialog")).toBeTruthy();
    // The next Esc is the question's.
    fireEvent.keyDown(window, { key: "Escape" });
    expect(within(dock()).queryByRole("alertdialog")).toBeNull();
  });

  test("the user's word at the close: hiding the dock lets the question go", async () => {
    await first();
    await second();
    fake.terminal.busy.add(`${PROJECT}#1`);
    fireEvent.click(within(dock()).getByRole("button", { name: "Close terminal 2" }));
    await within(dock()).findByRole("alertdialog");
    act(() => useHive.getState().setDockOpen(false));
    act(() => useHive.getState().setDockOpen(true));
    expect(within(dock()).queryByRole("alertdialog")).toBeNull();
    expect(tabs()).toEqual(["Terminal 1", "Terminal 2*"]);
  });

  test("finding 10: the question goes when its tab leaves the strip another way", async () => {
    await first();
    await second();
    fake.terminal.busy.add(`${PROJECT}#1`);
    fireEvent.click(within(dock()).getByRole("button", { name: "Close terminal 2" }));
    await within(dock()).findByRole("alertdialog");
    act(() => useHive.setState({ termTabs: { [PROJECT]: { tabs: [0], shown: 0, next: 2 } } }));
    expect(within(dock()).queryByRole("alertdialog")).toBeNull();
    expect(within(dock()).queryByText(/Terminal 0/)).toBeNull();
  });
});

describe("terminal tabs (item 233)", () => {
  test("+ makes a tab with a shell of its own, shown; each tab shows its own screen", async () => {
    await first();
    expect(tabs()).toEqual(["Terminal 1*"]);
    await second();
    expect(tabs()).toEqual(["Terminal 1", "Terminal 2*"]);
    expect(calls("terminalStart")).toEqual([`terminalStart ${PROJECT} ${PROJECT} 100x20`, `terminalStart ${PROJECT}#1 ${PROJECT} 100x20`]);
    const host = dock().querySelector(".terminal-host")!;
    expect(host.firstElementChild).toBe(screens[1]!.element);
    fireEvent.click(within(dock()).getByRole("tab", { name: "Terminal 1" }));
    await waitFor(() => expect(host.firstElementChild).toBe(screens[0]!.element));
    // Switching tabs starts nothing.
    expect(calls("terminalStart")).toHaveLength(2);
  });

  test("a Run goes to the tab shown", async () => {
    await first();
    await second();
    act(() => useHive.getState().runCommand(PROJECT, "cargo test", true));
    await waitFor(() => expect(calls("terminalRun")).toEqual([`terminalRun ${PROJECT}#1 "cargo test\\r"`]));
    fireEvent.click(within(dock()).getByRole("tab", { name: "Terminal 1" }));
    act(() => useHive.getState().runCommand(PROJECT, "git status", true));
    await waitFor(() => expect(calls("terminalRun")).toHaveLength(2));
    expect(calls("terminalRun")[1]).toBe(`terminalRun ${PROJECT} "git status\\r"`);
  });

  test("an idle tab closes at once; the one to its right shows, and its number is never used again", async () => {
    await first();
    await second();
    fireEvent.click(within(dock()).getByRole("tab", { name: "Terminal 1" }));
    fireEvent.click(within(dock()).getByRole("button", { name: "Close terminal 1" }));
    await waitFor(() => expect(tabs()).toEqual(["Terminal 1*"]));
    expect(calls("terminalClose")).toEqual([`terminalClose ${PROJECT}`]);
    expect(termTabsOf(useHive.getState(), PROJECT)).toMatchObject({ tabs: [1], shown: 1, next: 2 });
    // Its shell goes with it (7b.24 review); the open tab keeps the one it ran.
    expect(termTabsOf(useHive.getState(), PROJECT).shells).toEqual({ 1: "pwsh" });
    expect(useHive.getState().terminals[PROJECT]?.[0]).toBeUndefined();
    // The last tab has no close.
    expect(within(dock()).queryByRole("button", { name: /Close terminal/ })).toBeNull();
    fireEvent.click(within(dock()).getByRole("button", { name: "New terminal" }));
    await waitFor(() => expect(running(2)).toBe(true));
    fireEvent.click(within(dock()).getByRole("button", { name: "New terminal" }));
    await waitFor(() => expect(running(3)).toBe(true));
    // The middle one, shown, closes: the one to its right shows, not the first.
    fireEvent.click(within(dock()).getByRole("tab", { name: "Terminal 2" }));
    fireEvent.click(within(dock()).getByRole("button", { name: "Close terminal 2" }));
    await waitFor(() => expect(termTabsOf(useHive.getState(), PROJECT)).toMatchObject({ tabs: [1, 3], shown: 3, next: 4 }));
  });

  test("a tab running a command asks first, and Keep it keeps it", async () => {
    await first();
    await second();
    fake.terminal.busy.add(`${PROJECT}#1`);
    fireEvent.click(within(dock()).getByRole("button", { name: "Close terminal 2" }));
    const ask = await within(dock()).findByRole("alertdialog", { name: "Close a terminal that runs a command" });
    expect(within(ask).getByText(/Terminal 2 runs a command/)).toBeTruthy();
    expect(calls("terminalClose")).toEqual([]);
    fireEvent.click(within(ask).getByRole("button", { name: "Keep it" }));
    expect(within(dock()).queryByRole("alertdialog")).toBeNull();
    expect(tabs()).toEqual(["Terminal 1", "Terminal 2*"]);
    fireEvent.click(within(dock()).getByRole("button", { name: "Close terminal 2" }));
    fireEvent.click(within(await within(dock()).findByRole("alertdialog")).getByRole("button", { name: "Close it" }));
    await waitFor(() => expect(tabs()).toEqual(["Terminal 1*"]));
    expect(calls("terminalClose")).toEqual([`terminalClose ${PROJECT}#1`]);
  });

  test(`no more than ${TERM_TABS_MAX} tabs`, async () => {
    await first();
    for (let i = 1; i < TERM_TABS_MAX; i++) act(() => useHive.getState().addTermTab(PROJECT));
    expect(termTabsOf(useHive.getState(), PROJECT).tabs).toHaveLength(TERM_TABS_MAX);
    expect((within(dock()).getByRole("button", { name: "New terminal" }) as HTMLButtonElement).disabled).toBe(true);
    act(() => useHive.getState().addTermTab(PROJECT));
    expect(termTabsOf(useHive.getState(), PROJECT).tabs).toHaveLength(TERM_TABS_MAX);
  });

  test("after a reload, the tabs core still runs come back, and a late end of a closed one is let go", async () => {
    fake.terminal.seed(PROJECT, "first\r\n");
    fake.terminal.seed(PROJECT, "third\r\n", 2);
    render(<App />);
    await waitFor(() => expect(termTabsOf(useHive.getState(), PROJECT).tabs).toEqual([0, 2]));
    expect(termTabsOf(useHive.getState(), PROJECT).next).toBe(3);
    // Late news of tab 1's end, closed before: below next, not in the strip.
    act(() => useHive.setState({ termTabs: { [PROJECT]: { tabs: [0, 2], shown: 0, next: 3 } } }));
    fake.terminal.seed(PROJECT, "", 1);
    fake.terminal.exit(PROJECT, 0, 1);
    await new Promise((r) => setTimeout(r, 0));
    expect(termTabsOf(useHive.getState(), PROJECT).tabs).toEqual([0, 2]);
    expect(useHive.getState().terminals[PROJECT]?.[1]).toBeUndefined();
  });
});

describe("Esc as the busy close's question appears (CI's check:windows, 2026-11-09)", () => {
  // On a slow runner, finding 2's test pressed Esc between the question landing on the screen and
  // its Esc listener being added, a passive effect React runs a moment later; App's Esc then left
  // the session, taking the dock with it. Esc pressed the instant the question shows is its.
  test("Esc pressed the moment the question shows dismisses it and leaves the session in view", async () => {
    await first();
    await second();
    fake.terminal.busy.add(`${PROJECT}#1`);
    const region = dock();
    let pressed = false;
    const watch = new MutationObserver(() => {
      if (pressed || !region.querySelector("[role=alertdialog]")) return;
      pressed = true;
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    });
    watch.observe(region, { childList: true, subtree: true });
    fireEvent.click(within(region).getByRole("button", { name: "Close terminal 2" }));
    await waitFor(() => expect(pressed).toBe(true));
    watch.disconnect();
    await act(async () => {});
    expect(useHive.getState().view.kind).toBe("session");
    expect(within(dock()).queryByRole("alertdialog")).toBeNull();
    expect(tabs()).toEqual(["Terminal 1", "Terminal 2*"]);
  });
});
