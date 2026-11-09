// Phase 7b.6's smaller fixes (decided 2026-10-28): each describe names its item.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { createFake, type Fake, projectNotes } from "./fake";
import type { PlanUsage } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const NOW = Date.now();
const HOUR = 3_600_000;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: NOW });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("item 37: each usage bar shows its percentage used", () => {
  function usage(five: number, fiveResets: number): PlanUsage {
    return {
      fiveHour: { used: five, resetsAt: Math.round(fiveResets / 1000) },
      sevenDay: { used: 0.524, resetsAt: Math.round((NOW + 76 * HOUR) / 1000) },
      seenMs: NOW - HOUR,
    };
  }
  const shown = (name: string) => screen.getByRole("meter", { name }).nextElementSibling?.textContent;

  test("beside each bar, rounded as the meter rounds it", async () => {
    fake.settingsState = { ...fake.settingsState, planUsage: usage(0.18, NOW + 2 * HOUR) };
    render(<App />);
    await findTile("cinder");
    await screen.findByRole("meter", { name: "5-hour limit" });
    expect(shown("5-hour limit")).toBe("18%");
    expect(shown("7-day limit")).toBe("52%");
  });

  test("a window that has started again shows 0%, as its bar is drawn empty", async () => {
    fake.settingsState = { ...fake.settingsState, planUsage: usage(0.9, NOW - HOUR) };
    render(<App />);
    await findTile("cinder");
    await screen.findByRole("meter", { name: "5-hour limit" });
    expect(shown("5-hour limit")).toBe("0%");
  });
});

describe("item 36: the composer resizes from its top edge", () => {
  /** The message box as drawn: `drawn` pixels tall unless its style says otherwise. */
  let drawn = 60;
  beforeEach(() => {
    drawn = 60;
    const real = HTMLElement.prototype.getBoundingClientRect;
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      if (!this.classList.contains("composer-input")) return real.call(this);
      const height = this.style.height ? parseFloat(this.style.height) : drawn;
      return { left: 0, top: 0, width: 600, height, x: 0, y: 0, right: 600, bottom: height, toJSON: () => ({}) } as DOMRect;
    });
  });

  async function session() {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    return screen.findByLabelText("Message");
  }
  const grip = () => screen.getByRole("separator", { name: "Message box height" });
  const heights = () => fake.calls.filter((c) => c.startsWith("setComposerHeight"));

  test("dragging the edge up makes the box taller as it moves, and keeps the height", async () => {
    const message = await session();
    fireEvent.pointerDown(grip(), { button: 0, pointerId: 1, clientY: 500 });
    fireEvent.pointerMove(grip(), { buttons: 1, pointerId: 1, clientY: 450 });
    expect(message.style.height).toBe("110px");
    expect(heights()).toEqual([]);
    fireEvent.pointerMove(grip(), { buttons: 1, pointerId: 1, clientY: 400 });
    fireEvent.pointerUp(grip(), { pointerId: 1, clientY: 400 });
    expect(heights()).toEqual(["setComposerHeight 160"]);
    expect(message.style.height).toBe("160px");
    await waitFor(() => expect(fake.settingsState.composerHeight).toBe(160));
  });

  test("dragging down makes it shorter, never below the smallest height", async () => {
    drawn = 200;
    await session();
    fireEvent.pointerDown(grip(), { button: 0, pointerId: 1, clientY: 300 });
    fireEvent.pointerUp(grip(), { pointerId: 1, clientY: 700 });
    expect(heights()).toEqual(["setComposerHeight 52"]);
  });

  test("never above six tenths of the window", async () => {
    await session();
    fireEvent.pointerDown(grip(), { button: 0, pointerId: 1, clientY: 700 });
    fireEvent.pointerUp(grip(), { pointerId: 1, clientY: -2000 });
    expect(heights()).toEqual([`setComposerHeight ${Math.floor(window.innerHeight * 0.6)}`]);
  });

  test("a kept height is drawn from the start, and a double click puts the default back", async () => {
    fake.settingsState = { ...fake.settingsState, composerHeight: 140 };
    const message = await session();
    await waitFor(() => expect(message.style.height).toBe("140px"));
    // Each half of the double click moves nothing and keeps nothing.
    for (let i = 0; i < 2; i++) {
      fireEvent.pointerDown(grip(), { button: 0, pointerId: 1, clientY: 300 });
      fireEvent.pointerUp(grip(), { pointerId: 1, clientY: 300 });
    }
    expect(heights()).toEqual([]);
    fireEvent.doubleClick(grip());
    expect(heights()).toEqual(["setComposerHeight null"]);
    expect(message.style.height).toBe("");
  });

  test("Up and Down move the edge from the keyboard", async () => {
    const message = await session();
    fireEvent.keyDown(grip(), { key: "ArrowUp" });
    await waitFor(() => expect(message.style.height).toBe("80px"));
    fireEvent.keyDown(grip(), { key: "ArrowDown" });
    fireEvent.keyDown(grip(), { key: "ArrowDown" });
    expect(heights()).toEqual(["setComposerHeight 80", "setComposerHeight 60", "setComposerHeight 52"]);
  });

  test("a height the shell refuses goes back to the one kept", async () => {
    fake.settingsState = { ...fake.settingsState, composerHeight: 140 };
    const message = await session();
    fake.setComposerHeight = async () => {
      throw "the height could not be kept";
    };
    fireEvent.pointerDown(grip(), { button: 0, pointerId: 1, clientY: 300 });
    fireEvent.pointerUp(grip(), { pointerId: 1, clientY: 250 });
    await waitFor(() => expect(useHive.getState().error).toContain("could not be kept"));
    await act(async () => {});
    expect(message.style.height).toBe("140px");
  });
});

describe("item 35: the terminal's key on the settings page", () => {
  async function settingsPage() {
    render(<App />);
    await findTile("atlas");
    useHive.setState({ settingsSection: "terminal" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("dialog", { name: "Settings" });
    return screen.getByRole("button", { name: /^Terminal key/ });
  }
  const keyCalls = () => fake.calls.filter((c) => c.startsWith("setTerminalKey"));

  test("Ctrl+Alt is kept, with a word that it is AltGr on many layouts (item 73)", async () => {
    const button = await settingsPage();
    expect(screen.queryByText(/AltGr/)).toBeNull();
    fireEvent.click(button);
    fireEvent.keyDown(button, { key: "j", code: "KeyJ", ctrlKey: true, altKey: true });
    await waitFor(() => expect(fake.settingsState.terminalKey).toBe("Ctrl+Alt+KeyJ"));
    expect(await screen.findByText(/AltGr/)).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "Reset" }));
    await waitFor(() => expect(screen.queryByText(/AltGr/)).toBeNull());
  });

  test("shows Ctrl+` until another is chosen by pressing it", async () => {
    const button = await settingsPage();
    expect(button.textContent).toBe("Ctrl+`");
    expect(screen.queryByRole("button", { name: "Reset" })).toBeNull();
    fireEvent.click(button);
    expect(button.textContent).toBe("Press the keys…");
    // A modifier alone waits for the key.
    fireEvent.keyDown(button, { key: "Alt", code: "AltLeft", altKey: true });
    expect(keyCalls()).toEqual([]);
    fireEvent.keyDown(button, { key: "j", code: "KeyJ", altKey: true });
    expect(keyCalls()).toEqual(["setTerminalKey Alt+KeyJ"]);
    expect(button.textContent).toBe("Alt+J");
    await waitFor(() => expect(fake.settingsState.terminalKey).toBe("Alt+KeyJ"));
    fireEvent.click(screen.getByRole("button", { name: "Reset" }));
    await waitFor(() => expect(fake.settingsState.terminalKey).toBeNull());
    expect(button.textContent).toBe("Ctrl+`");
  });

  test("a refused combination says why and leaves the key as it was", async () => {
    fake.settingsState = { ...fake.settingsState, terminalKey: "Alt+KeyJ" };
    const button = await settingsPage();
    fireEvent.click(button);
    fireEvent.keyDown(button, { key: "c", code: "KeyC", ctrlKey: true });
    const page = screen.getByRole("dialog", { name: "Settings" });
    expect((await within(page).findByRole("alert")).textContent).toBe(
      "Ctrl+C: Ctrl with a letter alone is a control character the terminal's shell reads",
    );
    await waitFor(() => expect(button.textContent).toBe("Alt+J"));
    expect(fake.settingsState.terminalKey).toBe("Alt+KeyJ");
  });

  test("while it listens, the window's keys wait: Ctrl+K opens no search, Esc cancels and the page stays", async () => {
    const button = await settingsPage();
    fireEvent.click(button);
    fireEvent.keyDown(button, { key: "k", code: "KeyK", ctrlKey: true });
    expect(useHive.getState().paletteOpen).toBe(false);
    fireEvent.click(button);
    fireEvent.keyDown(button, { key: "Escape", code: "Escape" });
    expect(button.textContent).not.toBe("Press the keys…");
    expect(screen.queryByRole("dialog", { name: "Settings" })).not.toBeNull();
    expect(keyCalls()).toEqual(["setTerminalKey Ctrl+KeyK"]);
  });

  test("leaving the button stops it listening", async () => {
    const button = await settingsPage();
    fireEvent.click(button);
    fireEvent.blur(button);
    fireEvent.keyDown(button, { key: "j", code: "KeyJ", altKey: true });
    expect(keyCalls()).toEqual([]);
  });
});

describe("item 38: a chat link opens in the preview pane", () => {
  const key = (name: string) => `E:\\dev\\${name}`;
  const head = () => screen.getByRole("heading", { level: 1 }).closest(".project-head") as HTMLElement;

  /** atlas's session, with its notes open on two links: a web address and a mail one. */
  async function linkInNotes() {
    fake.notesState = {
      [key("atlas")]: projectNotes("See [the app](http://localhost:5173/app) or [mail](mailto:dev@hive.localhost).", ""),
    };
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await screen.findByRole("navigation", { name: "Projects" });
    fireEvent.click(within(head()).getByRole("button", { name: "Notes" }));
    const panel = await screen.findByRole("region", { name: "Notes for atlas" });
    const app = await within(panel).findByRole("link", { name: "the app" });
    return { app, mail: within(panel).getByRole("link", { name: "mail" }) };
  }
  const linkMenu = () => screen.queryByRole("menu", { name: "Link" });
  const pane = () => screen.queryByRole("region", { name: "Preview" });

  test("a right click offers the preview, the browser and a copy; the preview opens beside the session", async () => {
    const { app } = await linkInNotes();
    fireEvent.contextMenu(app, { clientX: 200, clientY: 150 });
    const menu = linkMenu()!;
    expect(within(menu).getAllByRole("menuitem").map((b) => b.textContent)).toEqual(["Open in the preview", "Open in browser", "Copy link"]);
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Open in the preview" }));
    expect(linkMenu()).toBeNull();
    await waitFor(() => expect(pane()).not.toBeNull());
    await waitFor(() => expect(fake.preview.url).toBe("http://localhost:5173/app"));
    expect(fake.keptUrl(key("atlas"))).toBe("http://localhost:5173/app");
    expect(fake.calls.filter((c) => c.startsWith("openLink"))).toEqual([]);
  });

  test("Open in browser and Copy link do as they say", async () => {
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    const { app } = await linkInNotes();
    fireEvent.contextMenu(app, { clientX: 200, clientY: 150 });
    fireEvent.click(within(linkMenu()!).getByRole("menuitem", { name: "Open in browser" }));
    expect(fake.calls).toContain("openLink http://localhost:5173/app");
    fireEvent.contextMenu(app, { clientX: 200, clientY: 150 });
    fireEvent.click(within(linkMenu()!).getByRole("menuitem", { name: "Copy link" }));
    expect(writeText).toHaveBeenCalledWith("http://localhost:5173/app");
    expect(pane()).toBeNull();
  });

  test("a link that is not a web address offers the browser only", async () => {
    const { mail } = await linkInNotes();
    fireEvent.contextMenu(mail, { clientX: 200, clientY: 150 });
    expect((within(linkMenu()!).getByRole("menuitem", { name: "Open in the preview" }) as HTMLButtonElement).disabled).toBe(true);
  });

  test("Esc and a press elsewhere close the menu, and Esc does nothing else", async () => {
    const { app } = await linkInNotes();
    fireEvent.contextMenu(app, { clientX: 200, clientY: 150 });
    fireEvent.keyDown(within(linkMenu()!).getByRole("menuitem", { name: "Open in the preview" }), { key: "Escape" });
    expect(linkMenu()).toBeNull();
    expect(screen.queryByRole("region", { name: "Notes for atlas" })).not.toBeNull();
    fireEvent.contextMenu(app, { clientX: 200, clientY: 150 });
    fireEvent.pointerDown(document.querySelector(".link-menu-catch")!);
    expect(linkMenu()).toBeNull();
  });

  test("a plain click opens the browser unless the settings say the preview", async () => {
    const { app, mail } = await linkInNotes();
    fireEvent.click(app);
    expect(fake.calls).toContain("openLink http://localhost:5173/app");
    expect(pane()).toBeNull();
    await act(() => useHive.getState().setLinkClick("preview"));
    expect(fake.settingsState.linkClick).toBe("preview");
    fireEvent.click(app);
    await waitFor(() => expect(pane()).not.toBeNull());
    expect(fake.calls.filter((c) => c === "openLink http://localhost:5173/app")).toHaveLength(1);
    // A mail link still goes to the browser.
    fireEvent.click(mail);
    expect(fake.calls).toContain("openLink mailto:dev@hive.localhost");
  });

  test("the settings page sets where a click opens", async () => {
    render(<App />);
    await findTile("atlas");
    useHive.setState({ settingsSection: "preview" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    const select = (await screen.findByRole("combobox", { name: "A link clicked opens in" })) as HTMLSelectElement;
    expect(select.value).toBe("browser");
    fireEvent.change(select, { target: { value: "preview" } });
    await waitFor(() => expect(fake.settingsState.linkClick).toBe("preview"));
  });

  test("outside a session a link's preview choice is off, and the menu closes when the view changes", async () => {
    const { app } = await linkInNotes();
    fireEvent.contextMenu(app, { clientX: 200, clientY: 150 });
    expect(linkMenu()).not.toBeNull();
    act(() => useHive.getState().back());
    await waitFor(() => expect(useHive.getState().view.kind).toBe("hive"));
    expect(linkMenu()).toBeNull();
    act(() => useHive.getState().openLinkMenu("http://localhost:5173/app", 10, 10));
    expect((within(linkMenu()!).getByRole("menuitem", { name: "Open in the preview" }) as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("item 34: the preview as a session's tools, in the UI", () => {
  const key = (name: string) => `E:\\dev\\${name}`;
  const pane = () => screen.queryByRole("region", { name: "Preview" });

  async function atlas() {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    const view = useHive.getState().view;
    return view.kind === "session" ? view.session : "";
  }

  test("a site card asks before a page on another host opens, and the answer reaches the engine", async () => {
    const session = await atlas();
    act(() => void fake.live.askSite(session, "https://docs.hive.localhost/guide"));
    const card = await screen.findByRole("region", { name: "Open docs.hive.localhost in the preview?" });
    expect(within(card).getByText("https://docs.hive.localhost/guide")).toBeDefined();
    // The session waits on the user, as with any card.
    expect(screen.getAllByText("Needs you").length).toBeGreaterThan(0);
    fireEvent.click(within(card).getByRole("button", { name: "Allow docs.hive.localhost" }));
    await waitFor(() => expect(fake.calls).toContain(`answerSite ${session} site-1 allow`));
    await waitFor(() => expect(screen.queryByRole("region", { name: /in the preview\?$/ })).toBeNull());
    act(() => void fake.live.askSite(session, "https://other.hive.localhost/"));
    fireEvent.click(within(await screen.findByRole("region", { name: "Open other.hive.localhost in the preview?" })).getByRole("button", { name: "Don't allow" }));
    await waitFor(() => expect(fake.calls).toContain(`answerSite ${session} site-2 deny`));
  });

  test("a session's call in the project in view keeps the address and opens the pane there", async () => {
    await atlas();
    expect(pane()).toBeNull();
    act(() => fake.emitPreviewDriven(key("atlas"), "http://localhost:5173/app"));
    await waitFor(() => expect(pane()).not.toBeNull());
    await waitFor(() => expect(fake.keptUrl(key("atlas"))).toBe("http://localhost:5173/app"));
    await waitFor(() => expect(fake.preview).toMatchObject({ shown: true, project: key("atlas"), url: "http://localhost:5173/app" }));
  });

  test("a call in another project keeps its address and opens nothing here", async () => {
    await atlas();
    act(() => fake.emitPreviewDriven(key("cinder"), "http://localhost:4000/"));
    await waitFor(() => expect(fake.keptUrl(key("cinder"))).toBe("http://localhost:4000/"));
    expect(pane()).toBeNull();
  });

  test("a page that loads while its pane is closed keeps the address, and the pane opens on it", async () => {
    fake.settingsState = { ...fake.settingsState, previews: { [key("atlas")]: "http://localhost:3000/" } };
    await atlas();
    // A session's link followed on atlas's hidden page.
    act(() => fake.emitPreviewUrl("http://localhost:3000/settings", key("atlas")));
    await waitFor(() => expect(fake.keptUrl(key("atlas"))).toBe("http://localhost:3000/settings"));
    fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    await waitFor(() => expect(fake.preview).toMatchObject({ shown: true, url: "http://localhost:3000/settings" }));
    expect((screen.getByRole("textbox", { name: "Address" }) as HTMLInputElement).value).toBe("http://localhost:3000/settings");
  });

  test("closing the pane closes the project's page; going to another project only hides it", async () => {
    fake.settingsState = {
      ...fake.settingsState,
      previews: { [key("atlas")]: "http://localhost:3000/", [key("cinder")]: "http://localhost:4000/" },
    };
    await atlas();
    fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    await waitFor(() => expect(fake.shownPage(key("atlas"))?.shown).toBe(true));
    act(() => useHive.getState().openProject(key("cinder")));
    // Each project keeps its own pane open or closed (the user, 2026-11-09): open cinder's.
    fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    await waitFor(() => expect(fake.shownPage(key("cinder"))?.shown).toBe(true));
    expect(fake.shownPage(key("atlas"))).toEqual({ url: "http://localhost:3000/", shown: false, asked: "http://localhost:3000/" });
    fireEvent.click(within(pane()!).getByRole("button", { name: "Close the preview" }));
    await waitFor(() => expect(fake.calls).toContain(`previewClose ${key("cinder")}`));
    expect(fake.shownPage(key("cinder"))).toBeUndefined();
    expect(fake.shownPage(key("atlas"))).toBeDefined();
  });
});
