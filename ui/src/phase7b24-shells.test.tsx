// Phase 7b.24, item 243: a choice of shell for a terminal tab (decided 2026-11-07). + opens a tab in
// the default the Settings page sets; the arrow beside it in any shell found; a tab shows its
// shell's short name in its colour; a command that names a shell runs in a tab of that shell.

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

const tabNames = () => within(dock()).queryAllByRole("tab").filter((t) => t.closest("[aria-label=Terminals]")).map((t) => `${t.textContent?.trim()}${t.getAttribute("aria-selected") === "true" ? "*" : ""}`);
const tabClass = (name: string) => within(dock()).getByRole("tab", { name }).className;

describe("item 243: a shell for each terminal tab", () => {
  test("a tab shows its shell's short name, in a class for its colour", async () => {
    await first();
    await waitFor(() => expect(tabNames()).toEqual(["pwsh 1*"]));
    expect(tabClass("Terminal 1")).toBe("shell-pwsh");
    expect(within(dock()).getByText(/PowerShell 7/)).toBeDefined();
  });

  test("+ opens a tab in the default the Settings page set", async () => {
    await first();
    act(() => useHive.setState({ settings: { ...useHive.getState().settings!, defaultShell: "bash" } }));
    fireEvent.click(within(dock()).getByRole("button", { name: "New terminal" }));
    await waitFor(() => expect(calls("terminalStart")).toHaveLength(2));
    expect(calls("terminalStart")[1]).toBe(`terminalStart ${PROJECT}#1 bash ${PROJECT} 100x20`);
    await waitFor(() => expect(tabNames()).toEqual(["pwsh 1", "bash 2*"]));
  });

  test("a default not on this machine is the platform's", async () => {
    await first();
    act(() => useHive.setState({ settings: { ...useHive.getState().settings!, defaultShell: "fish" } }));
    fireEvent.click(within(dock()).getByRole("button", { name: "New terminal" }));
    await waitFor(() => expect(calls("terminalStart")).toHaveLength(2));
    expect(calls("terminalStart")[1]).toBe(`terminalStart ${PROJECT}#1 ${PROJECT} 100x20`);
  });

  test("the arrow lists the shells found and opens a tab in the one picked; Esc closes it and stops no turn", async () => {
    await first();
    const arrow = within(dock()).getByRole("button", { name: "New terminal in a shell" });
    fireEvent.click(arrow);
    const menu = within(dock()).getByRole("menu", { name: "Shells" });
    expect(within(menu).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["PowerShell 7", "Windows PowerShell", "Git Bash", "Command Prompt", "Default shell…"]);
    const before = fake.calls.length;
    fireEvent.keyDown(window, { key: "Escape" });
    expect(within(dock()).queryByRole("menu")).toBeNull();
    expect(fake.calls.slice(before).filter((c) => /interrupt/.test(c))).toEqual([]);
    expect(useHive.getState().view.kind).toBe("session");
    fireEvent.click(arrow);
    fireEvent.click(within(dock()).getByRole("menuitem", { name: "Command Prompt" }));
    await waitFor(() => expect(calls("terminalStart")).toHaveLength(2));
    expect(calls("terminalStart")[1]).toBe(`terminalStart ${PROJECT}#1 cmd ${PROJECT} 100x20`);
    await waitFor(() => expect(tabNames()).toEqual(["pwsh 1", "cmd 2*"]));
    expect(tabClass("Terminal 2")).toBe("shell-cmd");
  });

  test("a command naming a shell runs in a tab of it, opening one when none runs it", async () => {
    await first();
    act(() => useHive.getState().runCommand(PROJECT, "ls -la", true, "bash"));
    await waitFor(() => expect(calls("terminalRun")).toEqual([`terminalRun ${PROJECT}#1 "ls -la\\r"`]));
    expect(calls("terminalStart")[1]).toBe(`terminalStart ${PROJECT}#1 bash ${PROJECT} 100x20`);
    // With the PowerShell tab shown, the next goes to the bash tab, and shows it; no new tab.
    fireEvent.click(within(dock()).getByRole("tab", { name: "Terminal 1" }));
    act(() => useHive.getState().runCommand(PROJECT, "pwd", true, "bash"));
    await waitFor(() => expect(calls("terminalRun")).toHaveLength(2));
    expect(calls("terminalRun")[1]).toBe(`terminalRun ${PROJECT}#1 "pwd\\r"`);
    expect(calls("terminalStart")).toHaveLength(2);
    await waitFor(() => expect(tabNames()).toEqual(["pwsh 1", "bash 2*"]));
    // One naming the shown tab's shell, or none, stays in the tab shown.
    act(() => useHive.getState().runCommand(PROJECT, "git status", true));
    await waitFor(() => expect(calls("terminalRun")).toHaveLength(3));
    expect(calls("terminalRun")[2]).toBe(`terminalRun ${PROJECT}#1 "git status\\r"`);
  });

  test("a command naming a shell not on this machine runs nowhere, and says so", async () => {
    await first();
    act(() => useHive.getState().runCommand(PROJECT, "ls", true, "fish"));
    expect(useHive.getState().terminalRun).toBeNull();
    expect(useHive.getState().error).toMatch(/fish, which is not on this machine/);
  });
});

describe("item 243: where a shell is chosen", () => {
  test("the Settings page sets the shell + opens new tabs in", async () => {
    await first();
    useHive.setState({ settingsSection: "terminal" });
    act(() => useHive.setState({ settingsOpen: true }));
    const row = await screen.findByLabelText("New terminals run");
    expect([...(row as HTMLSelectElement).options].map((o) => o.textContent)).toEqual(["PowerShell 7 (the default)", "Windows PowerShell", "Git Bash", "Command Prompt"]);
    fireEvent.change(row, { target: { value: "bash" } });
    await waitFor(() => expect(fake.calls).toContain("setDefaultShell bash"));
    expect(useHive.getState().settings?.defaultShell).toBe("bash");
    fireEvent.change(row, { target: { value: "" } });
    await waitFor(() => expect(fake.calls).toContain("setDefaultShell null"));
  });

  test("a command's form names the shell it runs in, and an edit keeps it", async () => {
    await first();
    const head = screen.getByRole("heading", { level: 1 }).closest(".project-head") as HTMLElement;
    fireEvent.click(within(head).getByRole("button", { name: "Commands" }));
    const panel = await screen.findByRole("dialog", { name: /^Commands for/ });
    fireEvent.click(within(panel).getByRole("button", { name: "Add command" }));
    let form = within(panel).getByRole("form", { name: "New command" });
    fireEvent.change(within(form).getByLabelText("Name"), { target: { value: "list" } });
    fireEvent.change(within(form).getByLabelText("Command line"), { target: { value: "ls -la" } });
    fireEvent.change(within(form).getByLabelText("Runs in"), { target: { value: "bash" } });
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    const saved = () => Object.values(fake.notesState).flatMap((n) => n.commands).find((c) => c.name === "list");
    await waitFor(() => expect(saved()?.shell).toBe("bash"));
    fireEvent.click(within(panel).getByRole("button", { name: "More for list" }));
    fireEvent.click(within(panel).getByRole("menuitem", { name: "Edit" }));
    form = within(panel).getByRole("form", { name: "Edit list" });
    expect((within(form).getByLabelText("Runs in") as HTMLSelectElement).value).toBe("bash");
    fireEvent.change(within(form).getByLabelText("Command line"), { target: { value: "ls" } });
    fireEvent.click(within(form).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(saved()?.command).toBe("ls"));
    expect(saved()?.shell).toBe("bash");
  });
});
