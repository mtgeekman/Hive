// Phase 7b.24, item 248 (deferred from 7b.16; decided 2026-11-07): a chat header too narrow for its
// buttons beside the project's name folds Wiki, Repo, Agent Instructions, Active agents, Preview and
// Focus project into More; Notes, Commands and Back stay. jsdom lays nothing out, so the header's
// widths are given here, and ResizeObserver tells as the browser would.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { buttonsFit, TITLE_ROOM } from "./chat/HeaderMore";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { gitPaneOpen, previewIsOpen, useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
/** The header's width, and what all its buttons need: the real layout's at 1500 px with a pane. */
let headWidth = 607;
const FULL = 761;
/** What all the buttons need now: FULL, or another when a test changes them; and folded. */
let full = FULL;
let folded = 412;
let observers: { cb: (entries: unknown[]) => void; el: Element }[] = [];

class FakeObserver {
  constructor(private readonly cb: (entries: unknown[]) => void) {}
  observe(el: Element) {
    observers.push({ cb: this.cb, el });
  }
  disconnect() {
    observers = observers.filter((o) => o.cb !== this.cb);
  }
  unobserve() {}
}

/** Tells the observers of the elements of class `name` they changed size, as the browser would. */
const changed = (name: string) =>
  act(() => {
    observers.filter((o) => o.el.classList.contains(name)).forEach((o) => o.cb([]));
  });

const saved = {
  observer: globalThis.ResizeObserver,
  client: Object.getOwnPropertyDescriptor(HTMLElement.prototype, "clientWidth"),
  scroll: Object.getOwnPropertyDescriptor(HTMLElement.prototype, "scrollWidth"),
};

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  observers = [];
  headWidth = 607;
  full = FULL;
  folded = 412;
  globalThis.ResizeObserver = FakeObserver as unknown as typeof ResizeObserver;
  Object.defineProperty(HTMLElement.prototype, "clientWidth", {
    configurable: true,
    get(this: HTMLElement) {
      return this.classList.contains("project-head") ? headWidth : 0;
    },
  });
  Object.defineProperty(HTMLElement.prototype, "scrollWidth", {
    configurable: true,
    get(this: HTMLElement) {
      // Folded, the buttons need what the real layout measured: 412 px.
      return this.classList.contains("project-actions") ? (this.querySelector(".header-more") ? folded : full) : 0;
    },
  });
});

afterEach(() => {
  cleanup();
  globalThis.ResizeObserver = saved.observer;
  if (saved.client) Object.defineProperty(HTMLElement.prototype, "clientWidth", saved.client);
  if (saved.scroll) Object.defineProperty(HTMLElement.prototype, "scrollWidth", saved.scroll);
});

const head = () => screen.getByRole("heading", { level: 1 }).closest(".project-head") as HTMLElement;

async function inSession() {
  fake.notesState[fake.state.tiles[0]!.key] = { text: "", link: "http://localhost:8080/w/atlas", commands: [], pressEnter: true, repo: null };
  render(<App />);
  fireEvent.click(await findTile(fake.state.tiles[0]!.name));
  await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
}

const resize = (width: number) => {
  headWidth = width;
  changed("project-head");
};

describe("item 248: the header's buttons beside the project's name", () => {
  test("fit when the header holds them and a short name", () => {
    expect(buttonsFit(FULL + TITLE_ROOM, FULL)).toBe(true);
    expect(buttonsFit(FULL + TITLE_ROOM - 1, FULL)).toBe(false);
    // The real layout's widths (2026-11-07): 2560 px fits, 1500 px with a pane does not.
    expect(buttonsFit(1190, FULL)).toBe(true);
    expect(buttonsFit(607, FULL)).toBe(false);
  });

  test("a narrow header folds the rest into More, and a wide one shows them all again", async () => {
    await inSession();
    const bar = within(head());
    await waitFor(() => expect(bar.getByRole("button", { name: /^More/ })).toBeDefined());
    for (const name of ["Notes", "Commands", /^Back to/]) expect(bar.getByRole("button", { name })).toBeDefined();
    for (const name of ["Wiki", /^Active agents/, "Git", "Preview", "Focus project", /^Agent Instructions/]) expect(bar.queryByRole("button", { name })).toBeNull();
    resize(1190);
    await waitFor(() => expect(bar.queryByRole("button", { name: /^More/ })).toBeNull());
    for (const name of ["Wiki", /^Active agents/, "Git", "Preview", "Focus project", /^Agent Instructions/]) expect(bar.getByRole("button", { name })).toBeDefined();
    // Narrow again: the full width read while they showed is kept, so a header with room for the
    // folded buttons but not for all of them stays folded.
    resize(607);
    await waitFor(() => expect(bar.getByRole("button", { name: /^More/ })).toBeDefined());
    resize(700);
    expect(bar.getByRole("button", { name: /^More/ })).toBeDefined();
  });

  test("More holds them, each doing what its button does, and Esc closes it and stops no turn", async () => {
    await inSession();
    const bar = within(head());
    fireEvent.click(await bar.findByRole("button", { name: /^More/ }));
    const menu = bar.getByRole("menu", { name: "More" });
    expect([...menu.querySelectorAll("[role^=menuitem]")].map((m) => m.textContent)).toEqual(["Wiki", "Agent Instructions", expect.stringMatching(/^Active agents( \(\d+ running\))?$/), "Git", "Preview", "Focus project"]);
    // Since 7b.28 (item 265) Git is one of them too.
    fireEvent.click(within(menu).getByRole("menuitemcheckbox", { name: "Git" }));
    expect(gitPaneOpen(useHive.getState())).toBe(true);
    fireEvent.click(await bar.findByRole("button", { name: /^More/ }));
    fireEvent.click(within(bar.getByRole("menu", { name: "More" })).getByRole("menuitemcheckbox", { name: "Preview" }));
    expect(previewIsOpen(useHive.getState())).toBe(true);
    expect(bar.queryByRole("menu")).toBeNull();
    fireEvent.click(bar.getByRole("button", { name: /^More/ }));
    expect(within(bar.getByRole("menu")).getByRole("menuitemcheckbox", { name: "Preview" }).getAttribute("aria-checked")).toBe("true");
    fireEvent.keyDown(window, { key: "Escape" });
    expect(bar.queryByRole("menu")).toBeNull();
    expect(useHive.getState().view.kind).toBe("session");
    fireEvent.click(bar.getByRole("button", { name: /^More/ }));
    fireEvent.click(within(bar.getByRole("menu")).getByRole("menuitem", { name: "Wiki" }));
    await waitFor(() => expect(fake.calls).toContain("openLink http://localhost:8080/w/atlas"));
    fireEvent.click(bar.getByRole("button", { name: /^More/ }));
    fireEvent.click(within(bar.getByRole("menu")).getByRole("menuitem", { name: "Focus project" }));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("focus"));
  });

  test("review finding 6: buttons that grow while all show fold them, and another project is measured anew", async () => {
    await inSession();
    const bar = within(head());
    resize(1190);
    await waitFor(() => expect(bar.queryByRole("button", { name: /^More/ })).toBeNull());
    // A Spend chip, or a project's Wiki and Repo, make the buttons wider with the header as it was.
    full = 1000;
    changed("project-actions");
    await waitFor(() => expect(bar.getByRole("button", { name: /^More/ })).toBeDefined());
    // Another project whose buttons fit: measured again, not held to the last one's width.
    full = 400;
    const other = fake.state.tiles.find((t) => t.sessions.length > 0 && t.key !== fake.state.tiles[0]!.key)!;
    act(() => useHive.getState().openSession(other.key, other.sessions[0]!.id));
    await waitFor(() => expect(within(head()).queryByRole("button", { name: /^More/ })).toBeNull());
  });

  test("re-review RR2: buttons that change while folded are measured without unfolding", async () => {
    await inSession();
    const bar = within(head());
    resize(700);
    await waitFor(() => expect(bar.getByRole("button", { name: /^More/ })).toBeDefined());
    // Watched as the DOM changes: an unfold to measure would show every button for a frame.
    let unfolded = false;
    const watch = new MutationObserver(() => {
      if (!head().querySelector(".header-more")) unfolded = true;
    });
    watch.observe(head(), { childList: true, subtree: true });
    // A Spend chip in the folded buttons grows by 38: all of them now need 799, still too wide.
    folded = 450;
    full = 799;
    changed("project-actions");
    await act(async () => {});
    expect(unfolded).toBe(false);
    // It shrinks by 150 instead: all of them would need 611, which fits in 900, so they unfold.
    resize(900);
    folded = 300;
    changed("project-actions");
    await waitFor(() => expect(bar.queryByRole("button", { name: /^More/ })).toBeNull());
    watch.disconnect();
  });

  test("third round: the Wiki link taken away while folded measures the buttons again", async () => {
    await inSession();
    const bar = within(head());
    resize(800);
    await waitFor(() => expect(bar.getByRole("button", { name: /^More/ })).toBeDefined());
    // Wiki is in More, so the folded width does not change; its going does.
    full = 500;
    const key = fake.state.tiles[0]!.key;
    act(() => useHive.setState({ notes: { ...useHive.getState().notes, [key]: { ...useHive.getState().notes![key]!, link: null } } }));
    await waitFor(() => expect(bar.queryByRole("button", { name: /^More/ })).toBeNull());
  });
});
