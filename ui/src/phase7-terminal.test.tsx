// Phase 7, the terminal dock against the fake: where it shows, that switching views and
// projects starts nothing (pillar 2), starting and typing in order, Ctrl+` and the keys the
// terminal keeps, an ended terminal and Restart, End, a reload attaching, and the close dialog.
// xterm.js needs WebGL, which jsdom lacks, so a fake screen stands in for it.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { forgetScreens, NO_WEBGL, type Screen, setScreenMaker } from "./terminal/terminals";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
let screens: FakeScreen[];
let drawable: boolean;

class FakeScreen implements Screen {
  readonly element = document.createElement("div");
  /** Where the screen's keys land, as xterm's own hidden textarea. */
  readonly input = document.createElement("textarea");
  readonly cols = 100;
  readonly rows = 20;
  written = "";
  selected = "";
  focused = 0;
  private data: ((data: string) => void) | null = null;
  key: ((event: KeyboardEvent) => boolean) | null = null;

  constructor() {
    this.element.className = "terminal-screen";
    this.input.setAttribute("aria-label", "Terminal input");
    this.element.append(this.input);
  }
  show() {
    return drawable;
  }
  fit() {
    return false;
  }
  write(data: Uint8Array | string, done?: () => void) {
    this.written += typeof data === "string" ? data : new TextDecoder().decode(data);
    done?.();
  }
  onData(handler: (data: string) => void) {
    this.data = handler;
  }
  onKey(handler: (event: KeyboardEvent) => boolean) {
    this.key = handler;
  }
  selection() {
    return this.selected;
  }
  clearSelection() {
    this.selected = "";
  }
  focus() {
    this.focused += 1;
  }
  refresh() {}
  dispose() {}
  /** Keys typed into the terminal, as xterm hands them on. */
  type(text: string) {
    this.data?.(text);
  }
}

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  forgetScreens();
  screens = [];
  drawable = true;
  setScreenMaker(async () => {
    const made = new FakeScreen();
    screens.push(made);
    return made;
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const tile = findTile;
const calls = (prefix: string) => fake.calls.filter((c) => c.startsWith(prefix));
const key = (name: string) => `E:\\dev\\${name}`;
const dock = () => screen.getByRole("region", { name: "Terminal" });
const toggle = () => within(dock()).getByRole("button", { name: /Terminal/ });
const ctrlBackquote = (target: Window | Element = window) =>
  fireEvent.keyDown(target, { key: "`", code: "Backquote", ctrlKey: true });

/** Opens `project`'s newest session in the chat. */
async function chat(project: string) {
  fireEvent.click(await tile(project));
  await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
}

/** Opens the dock and starts `project`'s terminal with its Start button. */
async function started(project: string): Promise<FakeScreen> {
  render(<App />);
  await chat(project);
  fireEvent.click(toggle());
  fireEvent.click(await within(dock()).findByRole("button", { name: "Start terminal" }));
  await waitFor(() => expect(calls("terminalStart")).toHaveLength(1));
  await waitFor(() => expect(useHive.getState().terminals[key(project)]?.[0]?.state.kind).toBe("running"));
  return screens[0]!;
}

describe("the terminal dock", () => {
  test("shows under the chat and the Focus view, never the Hive view", async () => {
    render(<App />);
    await tile("cinder");
    expect(screen.queryByRole("region", { name: "Terminal" })).toBeNull();
    await chat("cinder");
    expect(within(dock()).getByText(/cinder/)).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "Focus project" }));
    await screen.findByRole("heading", { name: "cinder", level: 1 });
    expect(dock()).toBeDefined();
  });

  test("switching views and projects starts no terminal (pillar 2)", async () => {
    render(<App />);
    await chat("cinder");
    fireEvent.click(toggle());
    expect(await within(dock()).findByRole("button", { name: "Start terminal" })).toBeDefined();
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(useHive.getState().view.kind).toBe("hive"));
    await chat("beacon");
    fireEvent.click(screen.getByRole("button", { name: "Focus project" }));
    await screen.findByRole("heading", { name: "beacon", level: 1 });
    fireEvent.keyDown(window, { key: "Escape" });
    await chat("cinder");

    expect(calls("terminalStart")).toEqual([]);
    expect(screens).toEqual([]);
  });

  test("Start runs the project's terminal in its folder at the screen's size, and shows its output", async () => {
    const shown = await started("cinder");

    expect(calls("terminalStart")).toEqual([`terminalStart ${key("cinder")} ${key("cinder")} 100x20`]);
    await waitFor(() => expect(shown.written).toContain(`PS ${key("cinder")}> `));
    // The shell by its name (item 243 changed it from the program, pwsh.exe).
    expect(within(dock()).getByText(/PowerShell 7/)).toBeDefined();
    expect(within(dock()).getByText(/running/)).toBeDefined();
    expect(shown.focused).toBeGreaterThan(0);
  });

  test("typing reaches the shell in order, one write at a time", async () => {
    const shown = await started("cinder");
    fake.terminal.hold = true;

    shown.type("e");
    shown.type("c");
    shown.type("ho");
    await waitFor(() => expect(calls("terminalWrite")).toHaveLength(1));
    expect(calls("terminalWrite")).toEqual([`terminalWrite ${key("cinder")} "e"`]);
    fake.terminal.hold = false;
    act(() => fake.terminal.release());

    await waitFor(() => expect(calls("terminalWrite")).toHaveLength(2));
    expect(calls("terminalWrite")[1]).toBe(`terminalWrite ${key("cinder")} "cho"`);
    await waitFor(() => expect(shown.written).toContain("echo"));
  });

  test("Ctrl+` opens the dock and starts a terminal when none runs, then hides the dock", async () => {
    render(<App />);
    await chat("cinder");

    ctrlBackquote();
    await waitFor(() => expect(calls("terminalStart")).toHaveLength(1));
    expect(useHive.getState().dockOpen).toBe(true);
    await waitFor(() => expect(useHive.getState().terminals[key("cinder")]?.[0]?.state.kind).toBe("running"));
    ctrlBackquote(screens[0]!.input);
    expect(useHive.getState().dockOpen).toBe(false);
    const before = screens[0]!.focused;
    ctrlBackquote();

    await waitFor(() => expect(screens[0]!.focused).toBeGreaterThan(before));
    expect(calls("terminalStart")).toHaveLength(1);
  });

  test("Ctrl+` does nothing in the Hive view", async () => {
    render(<App />);
    await tile("cinder");

    ctrlBackquote();

    expect(useHive.getState().dockOpen).toBe(false);
    expect(calls("terminalStart")).toEqual([]);
  });

  test("Ctrl+K and Esc typed in the terminal stay with it", async () => {
    const shown = await started("cinder");

    fireEvent.keyDown(shown.input, { key: "k", ctrlKey: true });
    fireEvent.keyDown(shown.input, { key: "Escape" });

    expect(useHive.getState().paletteOpen).toBe(false);
    expect(useHive.getState().view.kind).toBe("session");
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    expect(useHive.getState().paletteOpen).toBe(true);
  });

  test("Ctrl+C copies a selection, else goes to the shell; Ctrl+V and Ctrl+` are not the terminal's", async () => {
    const shown = await started("cinder");
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    const press = (key: string, code: string) =>
      shown.key!(new KeyboardEvent("keydown", { key, code, ctrlKey: true }));

    expect(press("c", "KeyC")).toBe(true);
    expect(writeText).not.toHaveBeenCalled();
    shown.selected = "copied text";
    expect(press("c", "KeyC")).toBe(false);
    expect(writeText).toHaveBeenCalledWith("copied text");
    expect(press("v", "KeyV")).toBe(false);
    expect(press("`", "Backquote")).toBe(false);
    expect(press("k", "KeyK")).toBe(true);
  });

  test("an ended terminal says how it ended, and Restart starts it again", async () => {
    const shown = await started("cinder");

    act(() => fake.terminal.exit(key("cinder"), 3));

    expect(await within(dock()).findByText(/ended, exit code 3/)).toBeDefined();
    fireEvent.click(within(dock()).getByRole("button", { name: "Restart" }));
    await waitFor(() => expect(calls("terminalStart")).toHaveLength(2));
    await waitFor(() => expect(within(dock()).getByText(/running/)).toBeDefined());
    expect(screens).toHaveLength(1);
    expect(shown.written.match(/PS /g)).toHaveLength(2);
  });

  test("End ends the running terminal", async () => {
    await started("cinder");

    fireEvent.click(within(dock()).getByRole("button", { name: "End" }));

    await waitFor(() => expect(calls("terminalEnd")).toEqual([`terminalEnd ${key("cinder")}`]));
    expect(await within(dock()).findByText(/ended, exit code 127/)).toBeDefined();
  });

  test("End and Restart say what they do (7b.8 item 50)", async () => {
    await started("cinder");
    const end = within(dock()).getByRole("button", { name: "End" });
    fireEvent.pointerEnter(end);
    expect((await screen.findByRole("tooltip")).textContent).toBe("End the terminal's shell");
    fireEvent.pointerLeave(end);
    fireEvent.click(end);
    const restart = await within(dock()).findByRole("button", { name: "Restart" });
    fireEvent.pointerEnter(restart);
    expect((await screen.findByRole("tooltip")).textContent).toBe("Start a new shell");
    fireEvent.pointerLeave(restart);
  });

  test("after a reload, the dock attaches to the terminal the shell still runs", async () => {
    fake.terminal.seed(key("cinder"), "kept output\r\n");
    render(<App />);
    await chat("cinder");
    await waitFor(() => expect(useHive.getState().terminals[key("cinder")]).toBeDefined());

    fireEvent.click(toggle());

    await waitFor(() => expect(calls("terminalAttach")).toEqual([`terminalAttach ${key("cinder")}`]));
    await waitFor(() => expect(screens[0]!.written).toContain("kept output"));
    expect(calls("terminalStart")).toEqual([]);
  });

  test("a project whose folder Hive does not know cannot start one", async () => {
    const cinder = fake.state.tiles.find((t) => t.key === key("cinder"))!;
    cinder.path = null;
    render(<App />);
    await chat("cinder");

    fireEvent.click(toggle());

    expect(within(dock()).getByText(/does not know this project's folder/)).toBeDefined();
    expect(within(dock()).queryByRole("button", { name: "Start terminal" })).toBeNull();
    ctrlBackquote();
    ctrlBackquote();
    expect(calls("terminalStart")).toEqual([]);
  });

  test("a window that cannot draw the terminal says why and starts nothing", async () => {
    drawable = false;
    render(<App />);
    await chat("cinder");
    fireEvent.click(toggle());

    fireEvent.click(await within(dock()).findByRole("button", { name: "Start terminal" }));

    expect(await within(dock()).findByRole("alert")).toHaveProperty("textContent", NO_WEBGL);
    expect(calls("terminalStart")).toEqual([]);
  });

  test("closing while a terminal runs a command asks, naming its project", async () => {
    render(<App />);
    await tile("cinder");

    act(() => fake.live.askClose({ sessions: false, remote: false, terminals: [key("cinder")], unsaved: false }));

    const dialog = await screen.findByRole("alertdialog", { name: "Close Hive?" });
    expect(
      within(dialog).getByText(
        "A command is running in the terminal of cinder. Closing Hive ends the console programs running there.",
      ),
    ).toBeDefined();
    fireEvent.click(within(dialog).getByRole("button", { name: "Keep Hive open" }));
    act(() => fake.live.askClose({ sessions: true, remote: false, terminals: [key("cinder"), key("beacon")], unsaved: false }));
    expect(
      await screen.findByText(
        "A session is working or waiting on you, and a command is running in the terminals of cinder, beacon. Closing Hive stops the session and ends the console programs running there.",
      ),
    ).toBeDefined();
  });
});

// Phase 7b.6, item 35 (decided 2026-10-28): the dock's key is a setting, for when another
// program's system-wide hotkey takes Ctrl+`.
describe("the dock's key as a setting", () => {
  const altJ = (target: Window | Element = window) => fireEvent.keyDown(target, { key: "j", code: "KeyJ", altKey: true });

  test("a chosen key toggles the dock from the window and from the terminal; Ctrl+` no longer does", async () => {
    fake.settingsState = { ...fake.settingsState, terminalKey: "Alt+KeyJ" };
    const shown = await started("cinder");
    expect(useHive.getState().dockOpen).toBe(true);
    altJ(shown.input);
    expect(useHive.getState().dockOpen).toBe(false);
    altJ();
    expect(useHive.getState().dockOpen).toBe(true);
    ctrlBackquote();
    expect(useHive.getState().dockOpen).toBe(true);
    // The same key with another modifier held is not it.
    fireEvent.keyDown(window, { key: "J", code: "KeyJ", altKey: true, shiftKey: true });
    expect(useHive.getState().dockOpen).toBe(true);
    fireEvent.pointerEnter(within(dock()).getByRole("button", { name: /Terminal/ }));
    expect((await screen.findByRole("tooltip")).textContent).toBe("Show or hide the terminal (Alt+J)");
  });

  test("the terminal hands the chosen key to Hive and keeps Ctrl+` for the shell", async () => {
    fake.settingsState = { ...fake.settingsState, terminalKey: "Ctrl+Shift+KeyY" };
    const shown = await started("cinder");
    const press = (init: KeyboardEventInit) => shown.key!(new KeyboardEvent("keydown", init));

    expect(press({ key: "Y", code: "KeyY", ctrlKey: true, shiftKey: true })).toBe(false);
    expect(press({ key: "`", code: "Backquote", ctrlKey: true })).toBe(true);
    expect(press({ key: "y", code: "KeyY", ctrlKey: true })).toBe(true);
    // The rest of what the terminal keeps is unchanged.
    expect(press({ key: "v", code: "KeyV", ctrlKey: true })).toBe(false);
  });

  test("a function key alone can be the dock's key", async () => {
    fake.settingsState = { ...fake.settingsState, terminalKey: "F9" };
    const shown = await started("cinder");
    expect(shown.key!(new KeyboardEvent("keydown", { key: "F9", code: "F9" }))).toBe(false);
    fireEvent.keyDown(window, { key: "F9", code: "F9" });
    expect(useHive.getState().dockOpen).toBe(false);
  });
});
