// Phase 7b.8: the eighth dogfooding batch. Each test names the item it pins.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { placed, Tip, TIP_CHAIN, TIP_DELAY } from "./chrome/Tip";
import { App } from "./App";
import { createFake, type Fake, projectNotes } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";
import { TAB_COUNT, tabsFor } from "./chat/Tabs";
import type { LiveState, SessionSummary } from "./generated/core";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
});

/** Attaches a text file named `name` through the composer's picker. */
async function attachFile(name: string) {
  const picker = screen.getByLabelText("Attach files");
  fireEvent.change(picker, { target: { files: [new File(["hello"], name, { type: "text/plain" })] } });
  return within(await screen.findByRole("list", { name: "Attachments" })).findByText(name);
}

const attachments = () => screen.queryByRole("list", { name: "Attachments" });

describe("item 51: the composer keeps a session's attachments while another shows", () => {
  test("an attachment survives a switch to another session and back", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    await attachFile("notes.txt");

    fireEvent.click(screen.getByRole("tab", { name: /cinder session 2/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s1" }));
    expect(attachments()).toBeNull();

    fireEvent.click(screen.getByRole("tab", { name: /cinder session 1/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    expect(within(attachments()!).getByText("notes.txt")).toBeDefined();
  });

  // A rule pin: the composer clears what it sent, and submit forgets it too, so no one line kills it.
  test("a sent attachment is not given back on the return", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    await attachFile("sent.txt");
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(attachments()).toBeNull());

    fireEvent.click(screen.getByRole("tab", { name: /cinder session 2/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s1" }));
    fireEvent.click(screen.getByRole("tab", { name: /cinder session 1/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    expect(attachments()).toBeNull();
  });

  test("an attachment removed before the switch stays removed", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    await attachFile("dropped.txt");
    fireEvent.click(screen.getByRole("button", { name: "Remove dropped.txt" }));
    expect(attachments()).toBeNull();

    fireEvent.click(screen.getByRole("tab", { name: /cinder session 2/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s1" }));
    fireEvent.click(screen.getByRole("tab", { name: /cinder session 1/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    expect(attachments()).toBeNull();
  });

  test("a message sent as the user leaves is not given back, its text or its attachment", async () => {
    let release = async () => {};
    const send = fake.send;
    fake.send = (target, message) =>
      new Promise<void>((done) => {
        release = () => send(target, message).then(done);
      });
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    await attachFile("leaving.txt");
    fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "on my way out" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));

    fireEvent.click(screen.getByRole("tab", { name: /cinder session 2/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s1" }));
    await release();
    // The send answers, and the composer that sent it finishes after it, before the return.
    await new Promise((settled) => setTimeout(settled, 0));

    fireEvent.click(screen.getByRole("tab", { name: /cinder session 1/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    expect(attachments()).toBeNull();
    expect((screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement).value).toBe("");
  });
});

describe("item 50: Hive's own tooltip", () => {
  afterEach(() => vi.useRealTimers());

  const tipped = () =>
    render(
      <>
        <Tip text="Start a new session">
          <button type="button">+</button>
        </Tip>
        <Tip text="Fold the panel">
          <button type="button">F</button>
        </Tip>
      </>,
    );

  test("it shows after the delay on hover, describes the control, and goes on leaving", () => {
    vi.useFakeTimers();
    tipped();
    const plus = screen.getByRole("button", { name: "+" });
    fireEvent.pointerEnter(plus);
    act(() => vi.advanceTimersByTime(TIP_DELAY - 1));
    expect(screen.queryByRole("tooltip")).toBeNull();
    act(() => vi.advanceTimersByTime(1));
    const tip = screen.getByRole("tooltip");
    expect(tip.textContent).toBe("Start a new session");
    expect(plus.getAttribute("aria-describedby")).toBe(tip.id);
    fireEvent.pointerLeave(plus);
    expect(screen.queryByRole("tooltip")).toBeNull();
    expect(plus.getAttribute("aria-describedby")).toBeNull();
  });

  test("a pointer that leaves before the delay shows nothing", () => {
    vi.useFakeTimers();
    tipped();
    const plus = screen.getByRole("button", { name: "+" });
    fireEvent.pointerEnter(plus);
    fireEvent.pointerLeave(plus);
    act(() => vi.advanceTimersByTime(TIP_DELAY * 2));
    expect(screen.queryByRole("tooltip")).toBeNull();
  });

  test("moving to the next control shows its tip at once, and not after the chain runs out", () => {
    vi.useFakeTimers();
    tipped();
    const plus = screen.getByRole("button", { name: "+" });
    const fold = screen.getByRole("button", { name: "F" });
    fireEvent.pointerEnter(plus);
    act(() => vi.advanceTimersByTime(TIP_DELAY));
    fireEvent.pointerLeave(plus);
    fireEvent.pointerEnter(fold);
    expect(screen.getByRole("tooltip").textContent).toBe("Fold the panel");
    fireEvent.pointerLeave(fold);
    act(() => vi.advanceTimersByTime(TIP_CHAIN));
    fireEvent.pointerEnter(plus);
    expect(screen.queryByRole("tooltip")).toBeNull();
  });

  test("a press and Esc close it, and the control's own handlers still run", () => {
    vi.useFakeTimers();
    let clicked = 0;
    let entered = 0;
    render(
      <Tip text="Copy the command">
        <button type="button" onClick={() => clicked++} onPointerEnter={() => entered++}>
          Copy
        </button>
      </Tip>,
    );
    const copy = screen.getByRole("button", { name: "Copy" });
    fireEvent.pointerEnter(copy);
    act(() => vi.advanceTimersByTime(TIP_DELAY));
    fireEvent.pointerDown(copy);
    fireEvent.click(copy);
    expect(screen.queryByRole("tooltip")).toBeNull();
    expect(clicked).toBe(1);
    expect(entered).toBe(1);
    act(() => vi.advanceTimersByTime(TIP_CHAIN));
    fireEvent.pointerEnter(copy);
    act(() => vi.advanceTimersByTime(TIP_DELAY));
    expect(document.querySelector(".tip")).not.toBeNull();
    fireEvent.keyDown(window, { key: "Escape" });
    // Gone, not only hidden: a role query skips a hidden tip.
    expect(document.querySelector(".tip")).toBeNull();
  });
});

/** Sessions `x0` (newest) to `x<n-1>`, as a tile lists them. */
function summaries(n: number): SessionSummary[] {
  return Array.from({ length: n }, (_, i) => ({
    id: `x${i}`,
    title: `x${i}`,
    lastPrompt: null,
    modifiedMs: 1_000_000 - i,
    live: "notLive",
  })) as SessionSummary[];
}
const idsOf = (list: SessionSummary[]) => list.map((s) => s.id);

describe("item 46 and 47: the strip's tabs, pinned and hidden", () => {
  test("pins come first in their order and the newest fill the rest of the strip", () => {
    const strip = tabsFor(summaries(10), "x0", ["x7", "x3"]);
    expect(idsOf(strip.shown)).toEqual(["x7", "x3", "x0", "x1", "x2", "x4"]);
    expect(strip.pins).toBe(2);
    expect(strip.shown).toHaveLength(TAB_COUNT);
    expect(idsOf(strip.older)).toEqual(["x5", "x6", "x8", "x9"]);
  });

  test("the session showing replaces the last unpinned tab, never a pin", () => {
    const strip = tabsFor(summaries(10), "x9", ["x7"]);
    expect(idsOf(strip.shown)).toEqual(["x7", "x0", "x1", "x2", "x3", "x9"]);
  });

  test("with the strip full of pins every pin shows, and the session showing after them", () => {
    const pins = ["x1", "x2", "x3", "x4", "x5", "x6", "x7"];
    const strip = tabsFor(summaries(10), "x9", pins);
    expect(idsOf(strip.shown)).toEqual([...pins, "x9"]);
    expect(idsOf(strip.older)).toEqual(["x0", "x8"]);
  });

  test("a pin whose session is gone is left out", () => {
    expect(idsOf(tabsFor(summaries(3), "x0", ["gone", "x2"]).shown)).toEqual(["x2", "x0", "x1"]);
  });

  test("a hidden session leaves the strip and the older list, unless it is the one showing", () => {
    const strip = tabsFor(summaries(8), "x0", [], ["x1", "x7"]);
    expect(idsOf(strip.shown)).not.toContain("x1");
    expect(idsOf(strip.older)).not.toContain("x7");
    expect(idsOf(strip.hidden)).toEqual(["x1", "x7"]);
    const showing = tabsFor(summaries(8), "x1", [], ["x1", "x7"]);
    expect(idsOf(showing.shown)).toContain("x1");
    expect(idsOf(showing.hidden)).toEqual(["x7"]);
  });
});

/** Opens cinder (sessions 1 to 3), on its newest session. */
async function cinder() {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
}
const tabNames = () => screen.getAllByRole("tab").map((t) => t.querySelector(".tab-name")!.textContent);
const menuItem = (name: string) => within(screen.getByRole("menu", { name: "Session tab" })).getByRole("menuitem", { name });

describe("item 46 and 47 in the chat: the tab's right-click menu", () => {
  test("Pin moves a tab to the left and keeps it; Unpin puts it back", async () => {
    await cinder();
    expect(tabNames()).toEqual(["cinder session 1", "cinder session 2", "cinder session 3"]);
    fireEvent.contextMenu(screen.getByRole("tab", { name: /cinder session 3/ }));
    fireEvent.click(menuItem("Pin"));
    await waitFor(() => expect(tabNames()).toEqual(["cinder session 3", "cinder session 1", "cinder session 2"]));
    expect(fake.settingsState.pinnedSessions["E:\\dev\\cinder"]).toEqual(["cinder-s2"]);
    expect(screen.queryByRole("menu", { name: "Session tab" })).toBeNull();

    fireEvent.contextMenu(screen.getByRole("tab", { name: /cinder session 3/ }));
    fireEvent.click(menuItem("Unpin"));
    await waitFor(() => expect(tabNames()).toEqual(["cinder session 1", "cinder session 2", "cinder session 3"]));
    expect(fake.settingsState.pinnedSessions["E:\\dev\\cinder"]).toBeUndefined();
  });

  /** Lays each tab out a hundred pixels wide, left to right, as the strip draws them. */
  function layOutTabs() {
    return vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      const at = [...document.querySelectorAll(".tab")].indexOf(this);
      return new DOMRect(Math.max(at, 0) * 100, 0, 100, 44);
    });
  }
  const dragTab = (name: RegExp, from: number, to: number, button = 0) => {
    const tab = screen.getByRole("tab", { name });
    fireEvent.pointerDown(tab, { button, pointerId: 1, clientX: from, clientY: 10 });
    fireEvent.pointerMove(tab, { pointerId: 1, clientX: to, clientY: 10 });
    fireEvent.pointerUp(tab, { button, pointerId: 1, clientX: to, clientY: 10 });
    // A browser sends a click for the left button only.
    if (button === 0) fireEvent.click(tab);
  };
  const atlasPins = () => fake.settingsState.pinnedSessions["E:\\dev\\cinder"];

  // By pointer events, as the rail's hexes: HTML5 drag and drop never reaches a page in Tauri's
  // webview on Windows (the user's check 46.2, 2026-10-30), though events fired by hand did.
  test("pinned tabs drag to reorder among themselves by the pointer, and an unpinned one does not move them", async () => {
    await cinder();
    for (const name of [/cinder session 2/, /cinder session 3/]) {
      fireEvent.contextMenu(screen.getByRole("tab", { name }));
      fireEvent.click(menuItem("Pin"));
    }
    await waitFor(() => expect(tabNames()).toEqual(["cinder session 2", "cinder session 3", "cinder session 1"]));
    const rects = layOutTabs();
    // The "+" is the first tab, so session 2 is at 100 to 200 and session 3 at 200 to 300.
    dragTab(/cinder session 3/, 250, 120);
    await waitFor(() => expect(tabNames()).toEqual(["cinder session 3", "cinder session 2", "cinder session 1"]));
    expect(atlasPins()).toEqual(["cinder-s2", "cinder-s1"]);
    // The drag was no click: the session showing stays.
    expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" });

    // Past the last pin, it goes to the end of the pins.
    dragTab(/cinder session 3/, 150, 900);
    await waitFor(() => expect(atlasPins()).toEqual(["cinder-s1", "cinder-s2"]));

    // An unpinned tab does not drag, a right button does not, and a move under the threshold is a click.
    const unpinned = screen.getByRole("tab", { name: /cinder session 1/ });
    fireEvent.pointerDown(unpinned, { button: 0, pointerId: 1, clientX: 350, clientY: 10 });
    fireEvent.pointerMove(unpinned, { pointerId: 1, clientX: 120, clientY: 10 });
    expect(document.querySelector(".tab.dragging")).toBeNull();
    fireEvent.pointerUp(unpinned, { button: 0, pointerId: 1, clientX: 120, clientY: 10 });
    expect(atlasPins()).toEqual(["cinder-s1", "cinder-s2"]);
    dragTab(/cinder session 3/, 250, 120, 2);
    expect(atlasPins()).toEqual(["cinder-s1", "cinder-s2"]);
    dragTab(/cinder session 3/, 250, 251);
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s2" }));
    expect(atlasPins()).toEqual(["cinder-s1", "cinder-s2"]);

    // A drag the system cancels moves nothing.
    const tab = screen.getByRole("tab", { name: /cinder session 3/ });
    fireEvent.pointerDown(tab, { button: 0, pointerId: 1, clientX: 250, clientY: 10 });
    fireEvent.pointerMove(tab, { pointerId: 1, clientX: 120, clientY: 10 });
    fireEvent.pointerCancel(tab, { pointerId: 1, clientX: 120, clientY: 10 });
    await act(async () => {});
    expect(atlasPins()).toEqual(["cinder-s1", "cinder-s2"]);
    rects.mockRestore();
  });

  test("Hide takes a tab to the older menu's Hidden section, whose right-click menu shows it again", async () => {
    await cinder();
    fireEvent.contextMenu(screen.getByRole("tab", { name: /cinder session 3/ }));
    fireEvent.click(menuItem("Pin"));
    fireEvent.contextMenu(screen.getByRole("tab", { name: /cinder session 3/ }));
    fireEvent.click(menuItem("Hide"));
    await waitFor(() => expect(tabNames()).toEqual(["cinder session 1", "cinder session 2"]));
    // Hiding unpinned it.
    expect(fake.settingsState.pinnedSessions["E:\\dev\\cinder"]).toBeUndefined();

    fireEvent.click(screen.getByRole("button", { name: "Hidden (1)" }));
    const hidden = screen.getByRole("group", { name: "Hidden sessions" });
    fireEvent.contextMenu(within(hidden).getByRole("menuitem", { name: /cinder session 3/ }));
    fireEvent.click(menuItem("Unhide"));
    await waitFor(() => expect(tabNames()).toEqual(["cinder session 1", "cinder session 2", "cinder session 3"]));
    expect(fake.settingsState.hiddenSessions["E:\\dev\\cinder"]).toBeUndefined();
  });

  test("a hidden session opened from the Hidden section shows in the strip while it shows", async () => {
    await cinder();
    fireEvent.contextMenu(screen.getByRole("tab", { name: /cinder session 2/ }));
    fireEvent.click(menuItem("Hide"));
    await waitFor(() => expect(tabNames()).toEqual(["cinder session 1", "cinder session 3"]));
    fireEvent.click(screen.getByRole("button", { name: "Hidden (1)" }));
    fireEvent.click(within(screen.getByRole("group", { name: "Hidden sessions" })).getByRole("menuitem", { name: /cinder session 2/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s1" }));
    expect(tabNames()).toContain("cinder session 2");
    // It looks hidden, and says so and how to bring it back (the user's check 47.1, 2026-10-30).
    const shownHidden = screen.getByRole("tab", { name: /cinder session 2/ });
    expect(shownHidden.classList.contains("hidden-session")).toBe(true);
    expect(screen.getByRole("tab", { name: /cinder session 1/ }).classList.contains("hidden-session")).toBe(false);
    fireEvent.pointerEnter(shownHidden);
    expect((await screen.findByRole("tooltip")).textContent).toBe("cinder session 2\nHidden. Right-click to unhide");
    fireEvent.pointerLeave(shownHidden);
    fireEvent.click(screen.getByRole("tab", { name: /cinder session 1/ }));
    await waitFor(() => expect(tabNames()).toEqual(["cinder session 1", "cinder session 3"]));
  });

  test("Esc closes the right-click menu and stays in the chat", async () => {
    await cinder();
    fireEvent.contextMenu(screen.getByRole("tab", { name: /cinder session 2/ }));
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("menu", { name: "Session tab" })).toBeNull();
    expect(useHive.getState().view.kind).toBe("session");
  });

  test("a hidden session that needs the user is shown again", async () => {
    await cinder();
    fireEvent.contextMenu(screen.getByRole("tab", { name: /cinder session 3/ }));
    fireEvent.click(menuItem("Hide"));
    await waitFor(() => expect(tabNames()).toHaveLength(2));
    const waiting = {
      session: "cinder-s2", revision: 1, process: { kind: "live", pid: 1 }, turn: { kind: "idle" }, model: null,
      mode: null, effort: null, decisions: [], sent: [], spendUsd: 0, turns: 0, jobs: [], overlay: null,
      notice: null, refused: null, info: null, sites: [], proposals: [], elicitations: [],
      cards: [{ requestId: "r1" }],
    } as unknown as LiveState;
    act(() => useHive.setState({ live: { ...useHive.getState().live, "cinder-s2": waiting } }));
    await waitFor(() => expect(tabNames()).toContain("cinder session 3"));
    expect(fake.settingsState.hiddenSessions["E:\\dev\\cinder"]).toBeUndefined();
  });
});

describe("item 49: New session is a \"+\" tab", () => {
  test("the \"+\" at the strip's left starts a session, and the header has no New session button", async () => {
    await cinder();
    const strip = screen.getByRole("tablist", { name: "Sessions in this project" });
    const plus = within(strip).getByRole("button", { name: "New session" });
    expect(strip.firstElementChild?.contains(plus)).toBe(true);
    expect(within(head()).queryByRole("button", { name: "New session" })).toBeNull();
    fireEvent.click(plus);
    await waitFor(() => expect(Object.keys(useHive.getState().drafts)).toHaveLength(1));
    expect(useHive.getState().view).toMatchObject({ session: Object.keys(useHive.getState().drafts)[0] });
  });
});

const head = () => screen.getByRole("heading", { level: 1 }).closest(".project-head") as HTMLElement;

describe("item 48: the commands' own dialog", () => {
  const three = [
    { name: "test", command: "cargo test", description: "All but the UI." },
    { name: "lint", command: "npm run lint", description: "" },
    { name: "dev", command: "npm run dev", description: "The app against the fake." },
  ];
  const names = () => fake.notesState["E:\\dev\\atlas"]?.commands.map((c) => c.name);

  async function dialog() {
    fake.notesState["E:\\dev\\atlas"] = projectNotes("# Atlas", null, { commands: three });
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    fireEvent.click(within(head()).getByRole("button", { name: "Commands" }));
    return screen.findByRole("dialog", { name: "Commands for atlas" });
  }
  const row = (box: HTMLElement, name: string) => within(box).getByRole("group", { name: `Command ${name}` });

  test("it opens from Commands beside Notes, and the notes panel has no tabs left", async () => {
    const box = await dialog();
    expect(within(box).getAllByRole("group").map((g) => g.getAttribute("aria-label"))).toEqual([
      "Command test",
      "Command lint",
      "Command dev",
    ]);
    fireEvent.click(within(head()).getByRole("button", { name: "Notes" }));
    const panel = await screen.findByRole("region", { name: "Notes for atlas" });
    expect(within(panel).queryByRole("tab")).toBeNull();
  });

  test("a name with a description is a chip that unfolds it, and one without is plain", async () => {
    const box = await dialog();
    const chip = within(row(box, "test")).getByRole("button", { name: "test" });
    expect(chip.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(chip);
    expect(within(row(box, "test")).getByText("All but the UI.")).toBeDefined();
    fireEvent.click(chip);
    expect(within(row(box, "test")).queryByText("All but the UI.")).toBeNull();
    expect(within(row(box, "lint")).queryByRole("button", { name: "lint" })).toBeNull();
    expect(within(row(box, "lint")).getByText("lint")).toBeDefined();
  });

  test("hovering the name shows the description as a tooltip", async () => {
    const box = await dialog();
    fireEvent.pointerEnter(within(row(box, "dev")).getByRole("button", { name: "dev" }));
    expect((await screen.findByRole("tooltip")).textContent).toBe("The app against the fake.");
  });

  test("the row's menu moves a command up and down, and cannot move past either end", async () => {
    const box = await dialog();
    fireEvent.click(within(box).getByRole("button", { name: "More for test" }));
    expect((within(box).getByRole("menuitem", { name: "Move up" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(within(box).getByRole("menuitem", { name: "Move down" }));
    await waitFor(() => expect(names()).toEqual(["lint", "test", "dev"]));
    fireEvent.click(within(box).getByRole("button", { name: "More for dev" }));
    expect((within(box).getByRole("menuitem", { name: "Move down" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(within(box).getByRole("menuitem", { name: "Move up" }));
    await waitFor(() => expect(names()).toEqual(["lint", "dev", "test"]));
  });

  test("Edit turns its row into the form in place", async () => {
    const box = await dialog();
    fireEvent.click(within(box).getByRole("button", { name: "More for lint" }));
    fireEvent.click(within(box).getByRole("menuitem", { name: "Edit" }));
    const form = within(box).getByRole("form", { name: "Edit lint" });
    // In the row's place: the second of the list's rows, the row itself gone.
    const list = within(box).getByRole("list", { name: "Commands" });
    expect(Array.from(list.children).indexOf(form.closest("li")!)).toBe(1);
    expect(within(box).queryByRole("group", { name: "Command lint" })).toBeNull();
    expect(within(box).queryByRole("button", { name: "Add command" })).not.toBeNull();
  });

  test("Esc closes the row's menu, then the dialog, and stays in the chat", async () => {
    const box = await dialog();
    fireEvent.click(within(box).getByRole("button", { name: "More for test" }));
    fireEvent.keyDown(window, { key: "Escape" });
    expect(within(box).queryByRole("menu")).toBeNull();
    expect(screen.getByRole("dialog", { name: "Commands for atlas" })).toBeDefined();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("dialog", { name: "Commands for atlas" })).toBeNull();
    expect(useHive.getState().view.kind).toBe("session");
  });

  test("the Focus bar opens it too", async () => {
    fake.notesState["E:\\dev\\atlas"] = projectNotes("# Atlas", null, { commands: three });
    render(<App />);
    await findTile("atlas");
    act(() => useHive.getState().openFocus("E:\\dev\\atlas"));
    fireEvent.click(await screen.findByRole("button", { name: "Commands" }));
    expect(await screen.findByRole("dialog", { name: "Commands for atlas" })).toBeDefined();
  });
});

describe("item 52: the preview pane's tabs", () => {
  const atlas = "E:\\dev\\atlas";
  const pane = () => screen.getByRole("region", { name: "Preview" });
  const strip = () => within(pane()).getByRole("tablist", { name: "Preview tabs" });
  const labels = () => within(strip()).getAllByRole("tab").map((t) => t.textContent);
  const selected = () => within(strip()).getAllByRole("tab").find((t) => t.getAttribute("aria-selected") === "true")?.textContent;

  async function paneWith(pages: string[], shown = 0, cap: number | null = null) {
    fake.settingsState = { ...fake.settingsState, previewTabs: { [atlas]: { pages, shown } }, previewTabCap: cap };
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    await waitFor(() => expect(within(pane()).queryAllByRole("tab").length).toBe(pages.length));
  }

  test("each kept tab is in the strip, the one kept showing, and a click shows another's page", async () => {
    await paneWith(["http://localhost:3000/", "http://localhost:4000/docs"], 1);
    expect(labels()).toEqual(["localhost:3000", "localhost:4000/docs"]);
    expect(selected()).toBe("localhost:4000/docs");
    await waitFor(() => expect(fake.preview).toMatchObject({ shown: true, url: "http://localhost:4000/docs" }));
    fireEvent.click(within(strip()).getByRole("tab", { name: "localhost:3000" }));
    await waitFor(() => expect(fake.preview).toMatchObject({ shown: true, url: "http://localhost:3000/" }));
    expect(selected()).toBe("localhost:3000");
    // Each tab is a page of its own: the other's is kept, hidden.
    const pages = Object.entries(fake.pages).filter(([k]) => k.startsWith(`${atlas}#`));
    expect(pages.map(([, p]) => [p.url, p.shown])).toEqual(
      expect.arrayContaining([
        ["http://localhost:3000/", true],
        ["http://localhost:4000/docs", false],
      ]),
    );
    expect(fake.settingsState.previewTabs[atlas]).toBeDefined();
    expect(fake.tabsState[atlas]!.shown).toBe(fake.tabsState[atlas]!.tabs[0]!.id);
  });

  test("+ opens an empty tab with the address field focused, and Go loads it there", async () => {
    await paneWith(["http://localhost:3000/"]);
    fireEvent.click(within(strip()).getByRole("button", { name: "New tab" }));
    await waitFor(() => expect(labels()).toEqual(["localhost:3000", "New tab"]));
    const field = within(pane()).getByRole("textbox", { name: "Address" }) as HTMLInputElement;
    await waitFor(() => expect(document.activeElement).toBe(field));
    expect(field.value).toBe("");
    expect(within(pane()).getByText(/Type an address above/)).toBeDefined();
    fireEvent.change(field, { target: { value: "http://localhost:5000/" } });
    fireEvent.click(within(pane()).getByRole("button", { name: "Go" }));
    await waitFor(() => expect(labels()).toEqual(["localhost:3000", "localhost:5000"]));
    await waitFor(() => expect(fake.preview).toMatchObject({ shown: true, url: "http://localhost:5000/" }));
  });

  test("at the cap + is disabled", async () => {
    await paneWith(["http://localhost:3000/", "http://localhost:4000/"], 0, 2);
    expect((within(strip()).getByRole("button", { name: "New tab" }) as HTMLButtonElement).disabled).toBe(true);
  });

  test("closing the shown tab shows its right neighbour; a middle click closes too; the last closes the pane", async () => {
    await paneWith(["http://localhost:1000/", "http://localhost:2000/", "http://localhost:3000/"], 1);
    fireEvent.click(within(strip()).getByRole("button", { name: "Close localhost:2000" }));
    await waitFor(() => expect(labels()).toEqual(["localhost:1000", "localhost:3000"]));
    expect(selected()).toBe("localhost:3000");
    fireEvent(within(strip()).getByRole("tab", { name: "localhost:1000" }), new MouseEvent("auxclick", { bubbles: true, button: 1 }));
    await waitFor(() => expect(labels()).toEqual(["localhost:3000"]));
    fireEvent.click(within(strip()).getByRole("button", { name: "Close localhost:3000" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Preview" })).toBeNull());
    expect(fake.tabsState[atlas]!.tabs).toEqual([]);
  });

  test("a session's call in a project with no tabs opens one, and the pane opens on it", async () => {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    // The pane open on no tabs: what it read is the tabs as they were, and the shell's word of
    // the tab the call opened is what puts it in the strip.
    fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    await waitFor(() => expect(useHive.getState().previewTabs[atlas]?.tabs).toEqual([]));
    act(() => fake.emitPreviewDriven(atlas, "http://localhost:5173/app"));
    await waitFor(() => expect(labels()).toEqual(["localhost:5173/app"]));
    expect(fake.keptUrl(atlas)).toBe("http://localhost:5173/app");
  });
});

describe("item 52: new windows, titles and the cap", () => {
  const atlas = "E:\\dev\\atlas";
  const pane = () => screen.getByRole("region", { name: "Preview" });
  const strip = () => within(pane()).getByRole("tablist", { name: "Preview tabs" });
  const labels = () => within(strip()).getAllByRole("tab").map((t) => t.textContent);
  const selected = () => within(strip()).getAllByRole("tab").find((t) => t.getAttribute("aria-selected") === "true")?.textContent;

  async function paneWith(pages: string[], cap: number | null = null) {
    fake.settingsState = { ...fake.settingsState, previewTabs: { [atlas]: { pages, shown: 0 } }, previewTabCap: cap };
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    await waitFor(() => expect(within(pane()).queryAllByRole("tab").length).toBe(pages.length));
  }
  const firstTab = () => fake.tabsState[atlas]!.tabs[0]!.id;

  test("a page's title names its tab and its close button", async () => {
    await paneWith(["http://localhost:3000/"]);
    act(() => fake.emitPreviewTitle(atlas, firstTab(), "  Orders - Atlas  "));
    await waitFor(() => expect(labels()).toEqual(["Orders - Atlas"]));
    expect(within(strip()).getByRole("button", { name: "Close Orders - Atlas" })).toBeDefined();
  });

  test("a link that opens a new window opens a new tab, which shows", async () => {
    await paneWith(["http://localhost:3000/"]);
    act(() => fake.emitNewWindow(atlas, firstTab(), "http://localhost:3000/help"));
    await waitFor(() => expect(labels()).toEqual(["localhost:3000", "localhost:3000/help"]));
    expect(selected()).toBe("localhost:3000/help");
    await waitFor(() => expect(fake.preview).toMatchObject({ shown: true, url: "http://localhost:3000/help" }));
    // From a tab that does not show, it opens behind (review F5).
    act(() => fake.emitNewWindow(atlas, firstTab(), "http://localhost:3000/more"));
    await waitFor(() => expect(labels()).toContain("localhost:3000/more"));
    expect(selected()).toBe("localhost:3000/help");
  });

  test("at the cap the new window's address loads in the tab it came from", async () => {
    await paneWith(["http://localhost:3000/"], 1);
    await waitFor(() => expect(fake.preview).toMatchObject({ shown: true, url: "http://localhost:3000/" }));
    act(() => fake.emitNewWindow(atlas, firstTab(), "http://localhost:3000/help"));
    await waitFor(() => expect(fake.keptUrl(atlas)).toBe("http://localhost:3000/help"));
    expect(labels()).toEqual(["localhost:3000/help"]);
  });

  test("the settings page sets the cap, and the strip's + follows it", async () => {
    await paneWith(["http://localhost:3000/", "http://localhost:4000/"]);
    const plus = () => within(strip()).getByRole("button", { name: "New tab" }) as HTMLButtonElement;
    expect(plus().disabled).toBe(false);
    useHive.setState({ settingsSection: "preview" });
    act(() => useHive.getState().setSettingsOpen(true));
    const cap = (await screen.findByRole("combobox", { name: "Preview tabs a project may hold" })) as HTMLSelectElement;
    expect(cap.value).toBe("8");
    fireEvent.change(cap, { target: { value: "2" } });
    await waitFor(() => expect(fake.settingsState.previewTabCap).toBe(2));
    act(() => useHive.getState().setSettingsOpen(false));
    await waitFor(() => expect(plus().disabled).toBe(true));
  });
});

describe("item 50: where a tip goes", () => {
  const room = { width: 1000, height: 800 };
  const size = { width: 100, height: 20 };
  const box = (left: number, top: number, right: number, bottom: number) => ({ left, top, right, bottom });
  const page = box(400, 100, 1000, 800);

  test("below the control, centred; above when below would leave the window; kept inside it", () => {
    expect(placed(box(100, 50, 120, 70), size, room, null)).toEqual({ left: 60, top: 76 });
    expect(placed(box(100, 770, 120, 790), size, room, null)).toEqual({ left: 60, top: 744 });
    expect(placed(box(0, 50, 20, 70), size, room, null).left).toBe(6);
    expect(placed(box(980, 50, 1000, 70), size, room, null).left).toBe(894);
  });

  test("off the preview page: above a control over the page, as in the pane's bar", () => {
    expect(placed(box(500, 70, 520, 90), size, room, page)).toEqual({ left: 460, top: 44 });
  });

  test("off the preview page: beside it, on the control's side", () => {
    // The chat's side: the centred tip would reach the page, and above or below it still would.
    expect(placed(box(370, 300, 390, 320), size, room, page)).toEqual({ left: 294, top: 326 });
    // The right panel's side, with the page ending short of it.
    const middle = box(300, 100, 700, 800);
    expect(placed(box(710, 300, 730, 320), size, room, middle)).toEqual({ left: 706, top: 326 });
  });

  test("a tip clear of the page stays where it was", () => {
    expect(placed(box(100, 300, 120, 320), size, room, page)).toEqual({ left: 60, top: 326 });
  });

  test("the first spot's other side off the window is not taken: beside the page instead", () => {
    // Over the page's left edge, at the window's top: above would leave the window.
    const top = box(350, 0, 370, 2);
    expect(placed(top, { width: 100, height: 200 }, room, box(400, 0, 1000, 800))).toEqual({ left: 294, top: 8 });
  });
});

describe("item 50: the tip in the app", () => {
  const atlas = "E:\\dev\\atlas";
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  test("keyboard focus shows a tip at once, and a click's focus does not", () => {
    render(
      <Tip text="Copy the command">
        <button type="button">Copy</button>
      </Tip>,
    );
    const copy = screen.getByRole("button", { name: "Copy" });
    const visible = vi.spyOn(copy, "matches").mockReturnValue(false);
    fireEvent.focus(copy);
    expect(document.querySelector(".tip")).toBeNull();
    fireEvent.blur(copy);
    visible.mockReturnValue(true);
    fireEvent.focus(copy);
    expect(screen.getByRole("tooltip").textContent).toBe("Copy the command");
    fireEvent.blur(copy);
    expect(document.querySelector(".tip")).toBeNull();
  });

  /** Lays the page out: the pane's surface, a control over it in the bar, and the tip's size. */
  function layOut() {
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      const rect = (left: number, top: number, width: number, height: number) => new DOMRect(left, top, width, height);
      if (this.classList.contains("preview-surface")) return rect(100, 100, 400, 400);
      if (this.classList.contains("tip")) return rect(0, 0, 80, 20);
      return rect(200, 60, 20, 20);
    });
  }

  async function paneOpen() {
    fake.settingsState = { ...fake.settingsState, previewTabs: { [atlas]: { pages: ["http://localhost:3000/"], shown: 0 } } };
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    return screen.findByRole("button", { name: "Reload" });
  }

  test("over the shown page a tip goes above its control, and with the page covered it does not", async () => {
    const reload = await paneOpen();
    layOut();
    fireEvent.pointerEnter(reload);
    const tip = await screen.findByRole("tooltip");
    await waitFor(() => expect(tip.style.top).toBe("34px"));
    fireEvent.pointerLeave(reload);

    // The commands dialog hides the page, so a tip may be drawn where the page was.
    act(() => useHive.getState().openCommands(atlas));
    await waitFor(() => expect(fake.preview.shown).toBe(false));
    fireEvent.pointerEnter(reload);
    const covered = await screen.findByRole("tooltip");
    await waitFor(() => expect(covered.style.top).toBe("86px"));
  });

  test("the commands dialog hides the preview's page, and it shows again after", async () => {
    await paneOpen();
    await waitFor(() => expect(fake.preview.shown).toBe(true));
    act(() => useHive.getState().openCommands(atlas));
    await waitFor(() => expect(fake.preview.shown).toBe(false));
    act(() => useHive.getState().closeCommands());
    await waitFor(() => expect(fake.preview.shown).toBe(true));
  });

  /** The tip a control shows, read past the delay. */
  function tipOf(control: Element) {
    fireEvent.pointerEnter(control);
    act(() => vi.advanceTimersByTime(TIP_DELAY));
    const text = screen.getByRole("tooltip").textContent;
    fireEvent.pointerLeave(control);
    act(() => vi.advanceTimersByTime(TIP_CHAIN));
    return text;
  }
  const button = (name: string | RegExp) => screen.getByRole("button", { name });

  test("the list approved 2026-10-30: the chat's controls", async () => {
    fake.settingsState = { ...fake.settingsState, previewTabs: { [atlas]: { pages: ["http://localhost:3000/"], shown: 0 } } };
    fake.notesState[atlas] = projectNotes("# Atlas", "http://localhost:9/wiki", {
      commands: [{ name: "test", command: "cargo test", description: "" }],
    });
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    await screen.findByRole("button", { name: "Wiki" });
    act(() => useHive.setState({ dockOpen: true, sideJobs: 2 }));
    act(() => useHive.setState({ waiting: [{ project: atlas, session: "atlas-s0" }] as never }));
    fireEvent.click(button("Preview"));
    await screen.findByRole("tablist", { name: "Preview tabs" });
    act(() => useHive.getState().openSearch("atlas-s0"));
    await screen.findByRole("search", { name: "Search this session" });

    vi.useFakeTimers();
    const wanted: [Element, string][] = [
      [button("Hive, all projects"), "Back to the hive"],
      [button("Settings"), "Settings"],
      [document.querySelector(".chip.needs-you")!, "Go to the session waiting on you"],
      [screen.getByText("2 side jobs"), "Side jobs running across your sessions"],
      [button("Notes"), "This project's notes, wiki link and repository link"],
      [button("Commands"), "This project's commands, to copy or run"],
      [button("Wiki"), "http://localhost:9/wiki"],
      [button("Preview"), "A browser beside the session"],
      [button("Focus project"), "This project's sessions and side jobs on one view"],
      [screen.getByRole("tab", { name: /atlas session 1/ }), "atlas session 1\nRight-click to pin or hide"],
      [button("Show project names"), "Show project names"],
      [button("Attach"), "Attach a file, an image or a PDF"],
      [screen.getByRole("combobox", { name: "Model" }), "The model for this session"],
      [screen.getByRole("combobox", { name: "Effort" }), "How much effort the model puts in"],
      [screen.getByRole("combobox", { name: "Permission mode" }), "What Claude may do without asking"],
      [button("List your messages"), "List your messages"],
      [screen.getByRole("separator", { name: "Message box height" }), "Drag to resize the message box; double-click for its default height"],
      [button("Fold the right panel"), "Fold the right panel"],
      [button("Side jobs"), "Fold this section"],
      [button(/^Context:/), "What fills the context"],
      [button("Compact"), "While the session's process runs and no turn does"],
      [button("Tool calls as a table"), "Tool calls as a table"],
      [button("Tool calls on a timeline"), "Tool calls on a timeline"],
      [button("Previous match"), "Previous match (Shift+Enter)"],
      [button("Next match"), "Next match (Enter)"],
      [button("Close search"), "Close (Esc)"],
      [button("Back"), "Back"],
      [button("Forward"), "Forward"],
      [button("Reload"), "Reload"],
      [button("Close the preview"), "Close the preview"],
      [screen.getByRole("tab", { name: "localhost:3000" }), "http://localhost:3000/"],
      [button("Close localhost:3000"), "Close this tab"],
      [button("Hide"), "Hide the dock; the terminal keeps running"],
    ];
    wanted.push([screen.getAllByRole("button", { name: /^Open .* in the inspector/ })[0]!, "Open this call in the inspector"]);
    for (const [control, text] of wanted) expect([control.textContent, tipOf(control)]).toEqual([control.textContent, text]);
    vi.useRealTimers();
  });

  test("the list approved 2026-10-30: the up and down arrows, a folded panel, the older button", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().messages["cinder-s0"]?.length ?? 0).toBeGreaterThan(0));
    act(() => void useHive.getState().setFolded("E:\\dev\\cinder", "panel", true));
    fireEvent.contextMenu(screen.getByRole("tab", { name: /cinder session 2/ }));
    fireEvent.click(within(screen.getByRole("menu", { name: "Session tab" })).getByRole("menuitem", { name: "Hide" }));
    await screen.findByRole("button", { name: "Hidden (1)" });

    vi.useFakeTimers();
    expect(tipOf(button("Show the right panel"))).toBe("Show the right panel");
    expect(tipOf(button("Hidden (1)"))).toBe("Older and hidden sessions in this project");
    expect(tipOf(button("Your next message"))).toBe("No message of yours below");
    const oldest = useHive.getState().messages["cinder-s0"]!;
    expect(tipOf(button("Your previous message"))).toBe(oldest[oldest.length - 1]!.line);
    vi.useRealTimers();
  });

  test("the list approved 2026-10-30: the hive view's footer and the commands dialog", async () => {
    fake.notesState[atlas] = projectNotes("# Atlas", null, { commands: [{ name: "test", command: "cargo test", description: "" }] });
    render(<App />);
    await findTile("atlas");
    vi.useFakeTimers();
    expect(tipOf(button("Fit"))).toBe("Fit every tile in view (Ctrl 0)");
    expect(tipOf(button("Add project"))).toBe("Add a folder as a project");
    expect(tipOf(button("New region"))).toBe("Paint a named area of the hive");
    expect(tipOf(button("Tidy by activity"))).toBe("Sort each region by most recent activity");
    vi.useRealTimers();

    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    await screen.findByRole("button", { name: "Commands" });
    act(() => useHive.getState().openCommands(atlas));
    const box = await screen.findByRole("dialog", { name: "Commands for atlas" });
    vi.useFakeTimers();
    expect(tipOf(within(box).getByRole("button", { name: "Copy the command line" }))).toBe("Copy the command line");
    expect(tipOf(within(box).getByText("Run presses Enter"))).toBe("Run types the command; with this on it also presses Enter");
    vi.useRealTimers();
  });
});
