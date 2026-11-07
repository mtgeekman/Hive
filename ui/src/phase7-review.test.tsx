// Phase 7a review findings against the fake: each test names the finding it pins. The fake
// screen stands in for xterm.js (jsdom has no WebGL); it fits to a size the test sets, and like
// xterm it answers a cursor-position query in what it is given to print through its input.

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
let screens: FakeScreen[];

const CURSOR_ASKED = "\x1b[6n";
const CURSOR_AT = "\x1b[1;1R";

class FakeScreen implements Screen {
  readonly element = document.createElement("div");
  readonly input = document.createElement("textarea");
  cols = 100;
  rows = 20;
  /** The size the next fit takes, as the dock's size would give it. */
  fits = { cols: 100, rows: 20 };
  written = "";
  selected = "";
  private data: ((data: string) => void) | null = null;
  key: ((event: KeyboardEvent) => boolean) | null = null;

  constructor() {
    this.element.className = "terminal-screen";
    this.element.append(this.input);
  }
  show() {
    return true;
  }
  fit() {
    const changed = this.cols !== this.fits.cols || this.rows !== this.fits.rows;
    this.cols = this.fits.cols;
    this.rows = this.fits.rows;
    return changed;
  }
  write(data: Uint8Array | string, done?: () => void) {
    const text = typeof data === "string" ? data : new TextDecoder().decode(data);
    this.written += text;
    // xterm answers a terminal's query while it parses what it was given.
    for (let i = text.indexOf(CURSOR_ASKED); i >= 0; i = text.indexOf(CURSOR_ASKED, i + 1)) this.data?.(CURSOR_AT);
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
  focus() {}
  refresh() {}
  dispose() {}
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

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const tile = findTile;
const calls = (prefix: string) => fake.calls.filter((c) => c.startsWith(prefix));
const key = (name: string) => `E:\\dev\\${name}`;
const dock = () => screen.getByRole("region", { name: "Terminal" });
const toggle = () => within(dock()).getByRole("button", { name: /Terminal/ });

async function chat(project: string) {
  fireEvent.click(await tile(project));
  await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
}

async function started(project: string): Promise<FakeScreen> {
  render(<App />);
  await chat(project);
  fireEvent.click(toggle());
  fireEvent.click(await within(dock()).findByRole("button", { name: "Start terminal" }));
  await waitFor(() => expect(useHive.getState().terminals[key(project)]?.[0]?.state.kind).toBe("running"));
  return screens[0]!;
}

describe("Phase 7a review", () => {
  test("R1: a screen shown at a new size tells the shell its size", async () => {
    const shown = await started("cinder");
    expect(calls("terminalStart")).toEqual([`terminalStart ${key("cinder")} ${key("cinder")} 100x20`]);
    fireEvent.click(within(dock()).getByRole("button", { name: "Hide" }));
    // While hidden, the dock was made taller (or the window larger).
    shown.fits = { cols: 120, rows: 30 };

    fireEvent.click(toggle());

    await waitFor(() => expect(calls("terminalResize")).toEqual([`terminalResize ${key("cinder")} 120x30`]));
  });

  test("R3: a replay after a reload does not answer the queries it holds", async () => {
    fake.terminal.seed(key("cinder"), `PS> ${CURSOR_ASKED}`);
    render(<App />);
    await chat("cinder");
    await waitFor(() => expect(useHive.getState().terminals[key("cinder")]).toBeDefined());

    fireEvent.click(toggle());
    await waitFor(() => expect(screens[0]?.written).toContain("PS> "));

    expect(calls("terminalWrite")).toEqual([]);
    // A query printed after the replay is answered: the screen is not muted for good.
    act(() => fake.terminal.print(key("cinder"), CURSOR_ASKED));
    await waitFor(() => expect(calls("terminalWrite")).toEqual([`terminalWrite ${key("cinder")} ${JSON.stringify(CURSOR_AT)}`]));
  });

  test("R5: Ctrl+C copies a selection once and clears it, so the next Ctrl+C interrupts", async () => {
    const shown = await started("cinder");
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    const ctrlC = () => shown.key!(new KeyboardEvent("keydown", { key: "c", code: "KeyC", ctrlKey: true }));
    shown.selected = "an error line";

    expect(ctrlC()).toBe(false);
    expect(writeText).toHaveBeenCalledWith("an error line");
    expect(ctrlC()).toBe(true);
  });

  test("R6: the close dialog says closing ends the console programs, for one terminal and several", async () => {
    render(<App />);
    await tile("cinder");

    act(() => fake.live.askClose({ sessions: false, remote: false, terminals: [key("cinder")], unsaved: false }));
    expect(
      await screen.findByText("A command is running in the terminal of cinder. Closing Hive ends the console programs running there."),
    ).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "Keep Hive open" }));
    act(() => fake.live.askClose({ sessions: true, remote: false, terminals: [key("cinder"), key("beacon")], unsaved: false }));
    expect(
      await screen.findByText(
        "A session is working or waiting on you, and a command is running in the terminals of cinder, beacon. Closing Hive stops the session and ends the console programs running there.",
      ),
    ).toBeDefined();
  });

  test("R10: an attach that failed is tried again the next time the dock shows", async () => {
    fake.terminal.seed(key("cinder"), "kept\r\n");
    const real = fake.terminalAttach;
    let refused = 0;
    fake.terminalAttach = async (project, tab, output) => {
      if (refused++ === 0) throw "not ready";
      return real(project, tab, output);
    };
    render(<App />);
    await chat("cinder");
    await waitFor(() => expect(useHive.getState().terminals[key("cinder")]).toBeDefined());
    fireEvent.click(toggle());
    expect(await within(dock()).findByRole("alert")).toHaveProperty("textContent", "not ready");

    fireEvent.click(within(dock()).getByRole("button", { name: "Hide" }));
    fireEvent.click(toggle());

    await waitFor(() => expect(screens[0]!.written).toContain("kept"));
  });

  test("R14: with the dock's own button focused, Ctrl+K still opens the palette", async () => {
    await started("cinder");
    const end = within(dock()).getByRole("button", { name: "End" });
    end.focus();

    fireEvent.keyDown(end, { key: "k", ctrlKey: true });

    expect(useHive.getState().paletteOpen).toBe(true);
  });
});
