// Phase 7b.8: the eighth dogfooding batch. Each test names the item it pins.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { Tip, TIP_CHAIN, TIP_DELAY } from "./chrome/Tip";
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

  test("pinned tabs drag to reorder among themselves, and an unpinned one does not move them", async () => {
    await cinder();
    for (const name of [/cinder session 2/, /cinder session 3/]) {
      fireEvent.contextMenu(screen.getByRole("tab", { name }));
      fireEvent.click(menuItem("Pin"));
    }
    await waitFor(() => expect(tabNames().slice(0, 2)).toEqual(["cinder session 2", "cinder session 3"]));
    fireEvent.dragStart(screen.getByRole("tab", { name: /cinder session 3/ }));
    fireEvent.drop(screen.getByRole("tab", { name: /cinder session 2/ }));
    await waitFor(() => expect(tabNames()).toEqual(["cinder session 3", "cinder session 2", "cinder session 1"]));

    // An unpinned tab is not draggable, and a drop on it moves nothing.
    const unpinned = screen.getByRole("tab", { name: /cinder session 1/ });
    expect(unpinned.getAttribute("draggable")).toBe("false");
    const second = screen.getByRole("tab", { name: /cinder session 2/ });
    fireEvent.dragStart(second);
    fireEvent.drop(unpinned);
    // As a browser does: the drag ends on the tab it started from, wherever it was dropped.
    fireEvent.dragEnd(second);
    fireEvent.dragStart(unpinned);
    fireEvent.drop(screen.getByRole("tab", { name: /cinder session 3/ }));
    expect(tabNames()).toEqual(["cinder session 3", "cinder session 2", "cinder session 1"]);
    expect(fake.settingsState.pinnedSessions["E:\\dev\\cinder"]).toEqual(["cinder-s2", "cinder-s1"]);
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
      notice: null, refused: null, info: null, sites: [], proposals: [],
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
    act(() => useHive.getState().setSettingsOpen(true));
    const cap = (await screen.findByRole("combobox", { name: "Preview tabs a project may hold" })) as HTMLSelectElement;
    expect(cap.value).toBe("8");
    fireEvent.change(cap, { target: { value: "2" } });
    await waitFor(() => expect(fake.settingsState.previewTabCap).toBe(2));
    act(() => useHive.getState().setSettingsOpen(false));
    await waitFor(() => expect(plus().disabled).toBe(true));
  });
});
