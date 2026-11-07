// Phase 7a re-review findings (the fix chain's own defects) against the fake: each test names the
// finding it pins. As in phase7-review.test.tsx, the fake screen stands in for xterm.js and
// answers a cursor-position query in what it prints; here it can also hold back the callback
// xterm runs once it has taken a write in, as a long replay does.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { TerminalOutput } from "./ipc";
import { useHive } from "./store";
import { setIpc } from "./ipc";
import { forgetScreens, type Screen, setScreenMaker } from "./terminal/terminals";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
let screens: FakeScreen[];

const CURSOR_ASKED = "\x1b[6n";
const CURSOR_AT = "\x1b[1;1R";

class FakeScreen implements Screen {
  readonly element = document.createElement("div");
  cols = 100;
  rows = 20;
  written = "";
  /** Writes whose taken-in callback is held back, while `hold` is set. */
  hold = false;
  held: (() => void)[] = [];
  private data: ((data: string) => void) | null = null;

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
    const text = typeof data === "string" ? data : new TextDecoder().decode(data);
    this.written += text;
    for (let i = text.indexOf(CURSOR_ASKED); i >= 0; i = text.indexOf(CURSOR_ASKED, i + 1)) this.data?.(CURSOR_AT);
    if (!done) return;
    if (this.hold) this.held.push(done);
    else done();
  }
  onData(handler: (data: string) => void) {
    this.data = handler;
  }
  onKey() {}
  selection() {
    return "";
  }
  clearSelection() {}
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
const answers = () => calls("terminalWrite").filter((c) => c.includes("[1;1R"));

async function chat(project: string) {
  fireEvent.click(await tile(project));
  await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
}

describe("Phase 7a re-review", () => {
  test("RR3: a start tells the shell its size once, though the start answers after its event", async () => {
    const real = fake.terminalStart;
    let release!: () => void;
    const late = new Promise<void>((resolve) => (release = resolve));
    fake.terminalStart = async (...args) => {
      await real(...args);
      // The terminal-state event is in; the command's answer comes later.
      await late;
    };
    render(<App />);
    await chat("cinder");
    fireEvent.click(toggle());
    fireEvent.click(await within(dock()).findByRole("button", { name: "Start terminal" }));
    await waitFor(() => expect(useHive.getState().terminals[key("cinder")]?.[0]?.state.kind).toBe("running"));
    // Time for the dock's effects to show the screen again.
    await new Promise((resolve) => setTimeout(resolve, 50));
    act(() => release());
    await new Promise((resolve) => setTimeout(resolve, 50));

    expect(calls("terminalResize")).toEqual([]);
  });

  test("RR4: a start that failed does not stop the screen attaching to the terminal", async () => {
    fake.terminalStart = async () => {
      throw "a terminal already runs in this project";
    };
    render(<App />);
    await chat("cinder");
    fireEvent.click(toggle());
    fireEvent.click(await within(dock()).findByRole("button", { name: "Start terminal" }));
    expect(await within(dock()).findByRole("alert")).toHaveProperty("textContent", "a terminal already runs in this project");

    // The terminal it refused for is the shell's own, now listed: the dock attaches to it.
    fake.terminal.seed(key("cinder"), "kept\r\n");
    act(() =>
      useHive.setState({
        terminals: { [key("cinder")]: { 0: { project: key("cinder"), tab: 0, shell: "pwsh.exe", shellId: "pwsh", state: { kind: "running" } } } },
      }),
    );

    await waitFor(() => expect(screens[0]!.written).toContain("kept"));
  });

  test("RR5: a Restart while a replay is still being taken in answers the new shell", async () => {
    fake.terminal.seed(key("cinder"), "old output\r\n");
    render(<App />);
    await chat("cinder");
    await waitFor(() => expect(useHive.getState().terminals[key("cinder")]).toBeDefined());
    // The old shell has ended; its replay is long, and not yet taken in when Restart is clicked.
    fake.terminal.exit(key("cinder"), 0);
    await waitFor(() => expect(useHive.getState().terminals[key("cinder")]?.[0]?.state.kind).toBe("exited"));
    setScreenMaker(async () => {
      const made = new FakeScreen();
      made.hold = true;
      screens.push(made);
      return made;
    });
    fireEvent.click(toggle());
    await waitFor(() => expect(screens[0]?.written).toContain("old output"));

    fireEvent.click(within(dock()).getByRole("button", { name: "Restart" }));
    await waitFor(() => expect(calls("terminalStart")).toHaveLength(1));
    act(() => fake.terminal.print(key("cinder"), CURSOR_ASKED));

    await waitFor(() => expect(answers()).toHaveLength(1));
  });

  // Pins an order the R3 test did not reach (the re-review's note); the R3 fix already holds it.
  test("R3, the other order: a replay that arrives after the attach answered is still not answered", async () => {
    fake.terminal.seed(key("cinder"), `PS> ${CURSOR_ASKED}`);
    const real = fake.terminalAttach;
    fake.terminalAttach = async (project, tab, output: TerminalOutput) => {
      // The command answers first; the replay's bytes come after, as a large one does.
      const pending: Uint8Array[] = [];
      let delivered = false;
      const count = await real(project, tab, (bytes: Uint8Array) => (delivered ? output(bytes) : pending.push(bytes)));
      setTimeout(() => {
        pending.forEach((bytes) => output(bytes));
        delivered = true;
      }, 20);
      return count;
    };
    render(<App />);
    await chat("cinder");
    await waitFor(() => expect(useHive.getState().terminals[key("cinder")]).toBeDefined());

    fireEvent.click(toggle());
    await waitFor(() => expect(screens[0]?.written).toContain("PS> "));

    expect(answers()).toEqual([]);
    act(() => fake.terminal.print(key("cinder"), CURSOR_ASKED));
    await waitFor(() => expect(answers()).toHaveLength(1));
  });
});
