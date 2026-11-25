// The 7b.24 review's UI findings, each pinned before its fix: a restarted tab keeps its shell (1),
// a proposed command's Run goes to a tab of its shell (2) and its card shows the shell (4), the
// link card covers the preview (5), and a bare hive:// link leaves a sentence's last stop out (7).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { linkedSession } from "./chat/hiveLinks";
import { ProposalRow } from "./chat/LiveRows";
import { Markdown } from "./chat/Markdown";
import { createFake, type Fake } from "./fake";
import type { ProjectCommand, ProposalCard } from "./generated/core";
import { setIpc } from "./ipc";
import { previewCovered, useHive } from "./store";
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

const tabNames = () => within(dock()).queryAllByRole("tab").filter((t) => t.closest("[aria-label=Terminals]")).map((t) => `${t.textContent?.trim()}${t.getAttribute("aria-selected") === "true" ? "*" : ""}`);

describe("7b.24 review", () => {
  test("finding 1: a tab restarted keeps the shell it ran, whatever the default says now", async () => {
    await first();
    await waitFor(() => expect(tabNames()).toEqual(["pwsh 1*"]));
    act(() => useHive.setState({ settings: { ...useHive.getState().settings!, defaultShell: "bash" } }));
    act(() => fake.terminal.exit(PROJECT, 0));
    fireEvent.click(await within(dock()).findByRole("button", { name: "Restart" }));
    await waitFor(() => expect(calls("terminalStart")).toHaveLength(2));
    expect(calls("terminalStart")[1]).toBe(`terminalStart ${PROJECT} pwsh ${PROJECT} 100x20`);
  });

  test("finding 2: Run on a proposed command goes to a tab of the shell it names", async () => {
    await first();
    const after: ProjectCommand = { name: "t", command: "ls -la", description: "", shell: "bash" };
    const card: ProposalCard = { requestId: "r1", project: PROJECT, change: { kind: "command", name: "t", before: null, after }, summary: null, sinceMs: 0 };
    render(<ProposalRow session="s" card={card} />);
    fireEvent.click(screen.getByRole("button", { name: "Run" }));
    await waitFor(() => expect(calls("terminalRun")).toHaveLength(1));
    expect(calls("terminalRun")[0]).toBe(`terminalRun ${PROJECT}#1 "ls -la"`);
    expect(calls("terminalStart")[1]).toBe(`terminalStart ${PROJECT}#1 bash ${PROJECT} 100x20`);
  });

  test("finding 4: a command's card shows the shell on each side", () => {
    const was: ProjectCommand = { name: "t", command: "ls", description: "", shell: "bash" };
    const after: ProjectCommand = { ...was, shell: "cmd" };
    const card: ProposalCard = { requestId: "r1", project: PROJECT, change: { kind: "command", name: "t", before: was, after }, summary: null, sinceMs: 0 };
    render(<ProposalRow session="s" card={card} />);
    expect(screen.getAllByText("Shell")).toHaveLength(2);
    expect(screen.getByText("bash")).toBeDefined();
    expect(screen.getByText("cmd")).toBeDefined();
  });

  test("finding 5: the link card covers the preview, as every dialog does", () => {
    act(() => useHive.setState({ linkCard: { kind: "elsewhere", session: "s", machine: null } }));
    expect(previewCovered(useHive.getState())).toBe(true);
    act(() => useHive.setState({ linkCard: null }));
    expect(previewCovered(useHive.getState())).toBe(false);
  });

  test("finding 7: a bare link at a sentence's end leaves the stop out", () => {
    render(<Markdown text="See hive://session/abc?uuid=5e8c-e6. Then hive://session/def, and hive://session/ghi?uuid=x1;" />);
    expect(screen.getAllByRole("link").map((a) => a.getAttribute("href"))).toEqual(["hive://session/abc?uuid=5e8c-e6", "hive://session/def", "hive://session/ghi?uuid=x1"]);
    expect(linkedSession("hive://session/def")).toBe("def");
  });

  test("re-review RR4: a tab first heard of as ended keeps the shell it ran", async () => {
    await first();
    // As after a reload: the tab is known again, its shell not recorded yet.
    act(() => useHive.setState({ termTabs: { [PROJECT]: { tabs: [0], shown: 0, next: 1 } }, settings: { ...useHive.getState().settings!, defaultShell: "bash" } }));
    act(() => fake.terminal.exit(PROJECT, 0));
    fireEvent.click(await within(dock()).findByRole("button", { name: "Restart" }));
    await waitFor(() => expect(calls("terminalStart")).toHaveLength(2));
    expect(calls("terminalStart")[1]).toBe(`terminalStart ${PROJECT} pwsh ${PROJECT} 100x20`);
  });

  test("the user's report: the Active agents pane's divider drags and steps, as the preview's does", async () => {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    fireEvent.click(screen.getByRole("button", { name: /^Active agents/ }));
    const pane = await screen.findByRole("region", { name: /^Active agents/ });
    const rect = (left: number, width: number) => ({ left, right: left + width, width, top: 0, bottom: 800, height: 800, x: left, y: 0, toJSON: () => ({}) });
    vi.spyOn(pane, "getBoundingClientRect").mockReturnValue(rect(550, 450));
    vi.spyOn(pane.previousElementSibling!, "getBoundingClientRect").mockReturnValue(rect(0, 550));
    vi.spyOn(pane.parentElement!, "getBoundingClientRect").mockReturnValue(rect(0, 1000));
    const grip = within(pane).getByRole("separator", { name: "Active agents width" });
    const share = () => pane.style.getPropertyValue("--preview-width");
    fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientX: 550 });
    fireEvent.pointerMove(grip, { buttons: 1, pointerId: 1, clientX: 400 });
    expect(share()).toBe("60%");
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: 400 });
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith("setPreviewWidth 600"))).toBe(true));
    fireEvent.keyDown(grip, { key: "ArrowLeft" });
    await waitFor(() => expect(fake.calls.filter((c) => c.startsWith("setPreviewWidth"))).toHaveLength(2));
  });
});
