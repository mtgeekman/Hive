// Phase 7b.24, item 250: the Settings page in sections (decided 2026-11-07), picked from a list down
// its left side: it opens on the section shown last this run, a search box finds a setting in any
// section, the list moves by the arrows, and another place may open a section (the usage bars,
// the dock's shell menu). Every setting behaves as before; their own tests find them by label.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { SECTIONS, settingsMatching } from "./chrome/Settings";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

const page = () => screen.getByRole("dialog", { name: "Settings" });
const tabs = () => within(page()).getAllByRole("tab");
const shownSection = () => within(page()).getByRole("tabpanel");

async function openPage() {
  render(<App />);
  await findTile("atlas");
  await waitFor(() => expect(useHive.getState().shells.length).toBeGreaterThan(0));
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  await screen.findByRole("dialog", { name: "Settings" });
}

/** The labels of the settings the section shown holds. */
function labelsShown(): string[] {
  return [...shownSection().querySelectorAll(".settings-row > span:first-child, .settings-prompt > span:first-child")].map((s) => s.textContent ?? "");
}

describe("item 250: the Settings page in sections", () => {
  test("lists its eleven sections and opens on Conversation, showing one at a time", async () => {
    await openPage();
    expect(tabs().map((t) => t.textContent)).toEqual(["Conversation", "Sessions", "Local models", "Preview and links", "Usage", "Terminal", "Projects", "Agent Instructions", "Features", "Hive's tools", "About"]);
    expect(within(shownSection()).getByRole("heading", { level: 2 }).textContent).toBe("Conversation");
    expect(within(page()).queryByRole("combobox", { name: "Model" })).toBeNull();
    fireEvent.click(within(page()).getByRole("tab", { name: "Sessions" }));
    expect(within(shownSection()).getByRole("combobox", { name: "Model" })).toBeDefined();
    expect(within(page()).queryByRole("combobox", { name: "Font" })).toBeNull();
  });

  test("each section's search labels are its settings' own", async () => {
    await openPage();
    for (const s of SECTIONS) {
      fireEvent.click(within(page()).getByRole("tab", { name: s.label }));
      await waitFor(() => expect(within(shownSection()).getByRole("heading", { level: 2 }).textContent).toBe(s.label));
      const shown = labelsShown();
      for (const setting of s.settings) expect(shown, `${s.label}: ${setting}`).toContain(setting);
    }
  });

  test("reopens on the section shown last this run", async () => {
    await openPage();
    fireEvent.click(within(page()).getByRole("tab", { name: "Usage" }));
    fireEvent.click(within(page()).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog", { name: "Settings" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("dialog", { name: "Settings" });
    expect(within(page()).getByRole("tab", { name: "Usage" }).getAttribute("aria-selected")).toBe("true");
  });

  test("the arrows move along the list, Home and End go to its ends, and Esc closes the page", async () => {
    await openPage();
    const first = within(page()).getByRole("tab", { name: "Conversation" });
    expect(first.tabIndex).toBe(0);
    expect(within(page()).getByRole("tab", { name: "Sessions" }).tabIndex).toBe(-1);
    first.focus();
    fireEvent.keyDown(first, { key: "ArrowDown" });
    expect(document.activeElement?.textContent).toBe("Sessions");
    expect(within(shownSection()).getByRole("heading", { level: 2 }).textContent).toBe("Sessions");
    fireEvent.keyDown(document.activeElement!, { key: "End" });
    expect(within(shownSection()).getByRole("heading", { level: 2 }).textContent).toBe("About");
    fireEvent.keyDown(document.activeElement!, { key: "ArrowDown" });
    expect(within(shownSection()).getByRole("heading", { level: 2 }).textContent).toBe("Conversation");
    fireEvent.keyDown(document.activeElement!, { key: "ArrowUp" });
    expect(within(shownSection()).getByRole("heading", { level: 2 }).textContent).toBe("About");
    fireEvent.keyDown(document.activeElement!, { key: "Home" });
    expect(within(shownSection()).getByRole("heading", { level: 2 }).textContent).toBe("Conversation");
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("dialog", { name: "Settings" })).toBeNull();
  });

  test("the search finds a setting in any section, and a hit shows it there with the focus on it", async () => {
    await openPage();
    const search = within(page()).getByRole("searchbox", { name: "Search settings" });
    fireEvent.change(search, { target: { value: "shell" } });
    const found = within(page()).getByRole("region", { name: "Settings found" });
    const hit = within(found).getByRole("button", { name: /New terminals run/ });
    expect(hit.textContent).toBe("New terminals runTerminal");
    fireEvent.click(hit);
    expect(within(page()).getByRole("tab", { name: "Terminal" }).getAttribute("aria-selected")).toBe("true");
    await waitFor(() => expect(document.activeElement).toBe(within(shownSection()).getByRole("combobox", { name: "New terminals run" })));
    fireEvent.change(search, { target: { value: "nothing like it" } });
    expect(within(page()).getByText("No setting matches")).toBeDefined();
  });

  test("the search matches a label or its section's name, in the list's order", () => {
    expect(settingsMatching("  ")).toEqual([]);
    expect(settingsMatching("WIDTH").map((h) => h.setting)).toEqual(["Width"]);
    expect(settingsMatching("about").map((h) => h.setting)).toEqual(["Version", "Hive's files", "Licences"]);
    // In other words than the label's.
    expect(settingsMatching("bash").map((h) => h.setting)).toEqual(["New terminals run"]);
  });

  test("About names Hive's version and Claude Code's, and keeps the licences", async () => {
    await openPage();
    fireEvent.click(within(page()).getByRole("tab", { name: "About" }));
    expect(await within(shownSection()).findByText("Hive 0.9.0")).toBeDefined();
    expect(within(shownSection()).getByRole("button", { name: "Show third-party notices" })).toBeDefined();
  });
});

describe("item 250: a section opened from elsewhere", () => {
  test("the usage bars open Usage", async () => {
    fake.settingsState = { ...fake.settingsState, planUsage: { fiveHour: { used: 0.2, resetsAt: null }, sevenDay: { used: 0.3, resetsAt: null }, seenMs: Date.now() } } as never;
    render(<App />);
    await findTile("atlas");
    const bar = await screen.findByRole("meter", { name: "5-hour limit" });
    fireEvent.click(bar);
    await screen.findByRole("dialog", { name: "Settings" });
    expect(within(page()).getByRole("tab", { name: "Usage" }).getAttribute("aria-selected")).toBe("true");
  });

  test("the dock's shell menu opens Terminal", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    await waitFor(() => expect(useHive.getState().shells.length).toBeGreaterThan(0));
    act(() => useHive.getState().setDockOpen(true));
    const dock = screen.getByRole("region", { name: "Terminal" });
    fireEvent.click(within(dock).getByRole("button", { name: "New terminal in a shell" }));
    fireEvent.click(within(dock).getByRole("menuitem", { name: "Default shell…" }));
    await screen.findByRole("dialog", { name: "Settings" });
    expect(within(page()).getByRole("tab", { name: "Terminal" }).getAttribute("aria-selected")).toBe("true");
  });

  test("Optimize's box opens Agent Instructions with the focus in it", async () => {
    render(<App />);
    await findTile("atlas");
    act(() => useHive.getState().openSettingsAt("optimize"));
    await screen.findByRole("dialog", { name: "Settings" });
    expect(within(page()).getByRole("tab", { name: "Agent Instructions" }).getAttribute("aria-selected")).toBe("true");
    await waitFor(() => expect(document.activeElement).toBe(within(shownSection()).getByRole("textbox", { name: "What Optimize asks the session" })));
  });
});
