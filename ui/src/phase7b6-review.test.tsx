// Phase 7b.6 code review: the preview tools' findings in the UI and in the page script each call
// runs (`preview_page.js`, the shell's, read here as text and evaluated in the test's page).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import pageScript from "../../src-tauri/src/preview_page.js?raw";
import { App } from "./App";
import { createFake, type Fake, pageOf } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const NOW = Date.now();

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: NOW });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

type PageScript = {
  isLocal(protocol: string, hostname: string): boolean;
  allows(protocol: string, hostname: string, hosts: string[] | null, closed: string[]): boolean;
  gate(hosts: string[] | null, closed: string[]): { blocked: string } | null;
  start(id: number, code: string): { ok?: boolean; error?: string };
  poll(id: number): { done: boolean; value?: unknown; error?: string } | null;
};

/** The page script as the shell evaluates it: one object. */
function page(): PageScript {
  return (0, eval)(pageScript) as PageScript;
}

describe("review finding 2: every tool acts only on a page on a host the session may open", () => {
  test("this machine's pages, the hosts allowed, any host once always allowed", () => {
    const p = page();
    expect(p.allows("http:", "localhost", [], [])).toBe(true);
    expect(p.allows("http:", "app.localhost.", [], [])).toBe(true);
    expect(p.allows("http:", "127.0.0.1", [], [])).toBe(true);
    expect(p.allows("http:", "[::1]", [], [])).toBe(true);
    expect(p.allows("https:", "docs.example", ["docs.example"], [])).toBe(true);
    expect(p.allows("https:", "docs.example.", ["docs.example"], [])).toBe(true);
    expect(p.allows("https:", "evil.example", ["docs.example"], [])).toBe(false);
    expect(p.allows("https:", "localhost.evil.example", [], [])).toBe(false);
    expect(p.allows("https:", "evil.example", null, [])).toBe(true);
    // A page that is no site's: a blank page, the browser's own error page.
    expect(p.allows("about:", "", [], [])).toBe(true);
    expect(p.allows("chrome-error:", "chromewebdata", [], [])).toBe(true);
  });

  test("re-review RR1: a page that overrides the built-ins cannot turn the gate off", () => {
    const p = page();
    const own = {
      test: RegExp.prototype.test,
      some: Array.prototype.some,
      replace: String.prototype.replace,
      endsWith: String.prototype.endsWith,
    };
    try {
      // What a hostile page's own script can do before Hive's runs.
      RegExp.prototype.test = () => false;
      Array.prototype.some = () => true;
      String.prototype.replace = (() => "localhost") as typeof String.prototype.replace;
      String.prototype.endsWith = () => true;
      expect(p.allows("https:", "evil.example", ["docs.example"], [])).toBe(false);
      expect(p.isLocal("https:", "evil.example")).toBe(false);
      expect(p.isLocal("https:", "evil.notlocalhost")).toBe(false);
      expect(p.allows("https:", "docs.example.", ["docs.example"], [])).toBe(true);
      expect(p.allows("http:", "app.localhost", [], [])).toBe(true);
    } finally {
      RegExp.prototype.test = own.test;
      Array.prototype.some = own.some;
      String.prototype.replace = own.replace;
      String.prototype.endsWith = own.endsWith;
    }
  });

  test("the gate names the page's host when it refuses, and nothing when it allows", () => {
    const p = page();
    // The test's page is on this machine.
    expect(p.gate([], [])).toBeNull();
    p.allows = () => false;
    expect(p.gate([], [])).toEqual({ blocked: location.host });
  });
});

describe("review finding 8: run_script checks the page in the document it would run in", () => {
  test("a script starts on a local page and is refused elsewhere", async () => {
    const p = page();
    expect(p.start(1, "6 * 7")).toEqual({ ok: true });
    await waitFor(() => expect(p.poll(1)).toEqual({ done: true, value: 42 }));
    p.isLocal = () => false;
    const refused = p.start(2, "globalThis.__ran = true");
    expect(refused.error).toMatch(/^run_script runs only on a local page/);
    expect((globalThis as { __ran?: boolean }).__ran).toBeUndefined();
  });
});

describe("review finding 2: Always allow on a site card, kept by session, taken back in the right panel", () => {
  async function atlas() {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    const view = useHive.getState().view;
    return view.kind === "session" ? view.session : "";
  }

  test("Always allow answers the card and keeps the session's leave; Stop takes it back", async () => {
    const session = await atlas();
    expect(screen.queryByText("Preview sites")).toBeNull();
    act(() => void fake.live.askSite(session, "https://docs.hive.localhost/guide"));
    const card = await screen.findByRole("region", { name: "Open docs.hive.localhost in the preview?" });
    fireEvent.click(within(card).getByRole("button", { name: "Always allow" }));
    await waitFor(() => expect(fake.calls).toContain(`answerSite ${session} site-1 always`));
    await waitFor(() => expect(fake.calls).toContain(`setOpenSite ${session} true`));
    expect(fake.settingsState.openSites).toEqual([session]);
    await waitFor(() => expect(screen.queryByRole("region", { name: /in the preview\?$/ })).toBeNull());

    const row = (await screen.findByText("Preview sites")).nextElementSibling as HTMLElement;
    expect(within(row).getByText("Any site, always")).toBeDefined();
    fireEvent.click(within(row).getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(fake.calls).toContain(`setOpenSite ${session} false`));
    await waitFor(() => expect(screen.queryByText("Preview sites")).toBeNull());
    expect(fake.settingsState.openSites).toEqual([]);
  });

  test("re-review RR6: Always allow on a card the engine no longer holds keeps nothing", async () => {
    const session = await atlas();
    act(() => void fake.live.askSite(session, "https://docs.hive.localhost/guide"));
    const card = await screen.findByRole("region", { name: "Open docs.hive.localhost in the preview?" });
    // The turn ends as the user clicks: the engine has withdrawn the card.
    const answer = fake.answerSite.bind(fake);
    fake.answerSite = async () => {
      throw "That site card was already answered or withdrawn.";
    };
    fireEvent.click(within(card).getByRole("button", { name: "Always allow" }));
    await waitFor(() => expect(useHive.getState().error).toBe("That site card was already answered or withdrawn."));
    await new Promise((done) => setTimeout(done, 50));
    expect(fake.calls.filter((c) => c.startsWith("setOpenSite"))).toEqual([]);
    expect(fake.settingsState.openSites).toEqual([]);
    fake.answerSite = answer;
  });

  test("another session's leave shows nothing on this one", async () => {
    fake.settingsState = { ...fake.settingsState, openSites: ["some-other-session"] };
    await atlas();
    await screen.findByRole("complementary", { name: "This session" });
    expect(screen.queryByText("Preview sites")).toBeNull();
  });
});

describe("review finding 9: the link menu is not drawn under the preview's page", () => {
  test("the page hides while a link's menu is open and shows again after", async () => {
    const atlas = "E:\\dev\\atlas";
    fake.settingsState = { ...fake.settingsState, previews: { [atlas]: "http://localhost:3000/" } };
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    fireEvent.click(await screen.findByRole("button", { name: "Preview" }));
    await waitFor(() => expect(fake.shownPage(atlas)?.shown).toBe(true));
    act(() => useHive.getState().openLinkMenu("http://localhost:3000/docs", 700, 300));
    await waitFor(() => expect(fake.shownPage(atlas)?.shown).toBe(false));
    fireEvent.keyDown(screen.getByRole("menu", { name: "Link" }), { key: "Escape" });
    await waitFor(() => expect(fake.shownPage(atlas)?.shown).toBe(true));
  });
});

describe("re-review RR4: showing the pane again does not take the page back", () => {
  const atlas = "E:\\dev\\atlas";
  const address = () => within(screen.getByRole("region", { name: "Preview" })).getByRole("textbox", { name: "Address" }) as HTMLInputElement;

  async function paneAt(url: string) {
    fake.settingsState = { ...fake.settingsState, previews: { [atlas]: url } };
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    fireEvent.click(await screen.findByRole("button", { name: "Preview" }));
    await waitFor(() => expect(fake.shownPage(atlas)?.shown).toBe(true));
  }

  /** An app's own route change: the page's address moves with no load. */
  function routes(to: string) {
    fake.pages = { ...fake.pages, [pageOf(atlas, fake.tabsState[atlas]!.shown!)]: { ...fake.shownPage(atlas)!, url: to } };
  }

  test("a page that moved on by itself stays where it is when the link menu closes", async () => {
    await paneAt("http://localhost:3000/");
    routes("http://localhost:3000/#/orders");
    act(() => useHive.getState().openLinkMenu("http://localhost:3000/docs", 700, 300));
    await waitFor(() => expect(fake.shownPage(atlas)?.shown).toBe(false));
    fireEvent.keyDown(screen.getByRole("menu", { name: "Link" }), { key: "Escape" });
    await waitFor(() => expect(fake.shownPage(atlas)?.shown).toBe(true));
    expect(fake.shownPage(atlas)?.url).toBe("http://localhost:3000/#/orders");
  });

  test("third round T1: a page a session moved, then its routes, stays where it is when its project shows", async () => {
    const beacon = "E:\\dev\\beacon";
    await paneAt("http://localhost:3000/");
    // A session in beacon opens its page while atlas shows, and its app routes on with no load.
    act(() => fake.emitPreviewDriven(beacon, "http://localhost:4000/"));
    await waitFor(() => expect(fake.keptUrl(beacon)).toBe("http://localhost:4000/"));
    fake.pages = { ...fake.pages, [pageOf(beacon, fake.tabsState[beacon]!.shown!)]: { ...fake.shownPage(beacon)!, url: "http://localhost:4000/orders" } };
    act(() => useHive.getState().openProject(beacon));
    await waitFor(() => expect(fake.shownPage(beacon)?.shown).toBe(true));
    expect(fake.shownPage(beacon)?.url).toBe("http://localhost:4000/orders");
  });

  test("the address the page already shows, typed in, waits for no load", async () => {
    await paneAt("http://localhost:3000/");
    routes("http://localhost:3000/orders");
    fireEvent.change(address(), { target: { value: "http://localhost:3000/orders" } });
    fireEvent.click(within(screen.getByRole("region", { name: "Preview" })).getByRole("button", { name: "Go" }));
    await waitFor(() => expect(fake.keptUrl(atlas)).toBe("http://localhost:3000/orders"));
    await new Promise((done) => setTimeout(done, 50));
    // A link followed next is the page's word, and the bar takes it.
    act(() => fake.emitPreviewUrl("http://localhost:3000/orders/7", atlas));
    await waitFor(() => expect(address().value).toBe("http://localhost:3000/orders/7"));
  });
});

describe("review finding 13: a refused terminal key says why once, on the settings page", () => {
  test("the reason shows under the row, not again in the window's banner", async () => {
    render(<App />);
    await findTile("atlas");
    useHive.setState({ settingsSection: "terminal" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    const page = await screen.findByRole("dialog", { name: "Settings" });
    const button = within(page).getByRole("button", { name: /^Terminal key/ });
    fireEvent.click(button);
    fireEvent.keyDown(button, { key: "k", code: "KeyK", ctrlKey: true });
    expect((await within(page).findByRole("alert")).textContent).toBe("Ctrl+K: Ctrl+K opens Hive's search");
    await waitFor(() => expect(fake.calls).toContain("settings"));
    expect(useHive.getState().error).toBeNull();
  });
});

describe("review finding 5: the bar follows the page after a redirect", () => {
  const key = (name: string) => `E:\\dev\\${name}`;
  const pane = () => screen.queryByRole("region", { name: "Preview" });
  const address = () => within(pane()!).getByRole("textbox", { name: "Address" }) as HTMLInputElement;

  async function paneOpen() {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(screen.getByRole("button", { name: "Preview" })).not.toBeNull());
    fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    await waitFor(() => expect(pane()).not.toBeNull());
  }

  test("an address the user gave that redirects: the bar takes where it went, then each link", async () => {
    await paneOpen();
    // As WebView2 says a load's start: once, with the address it ended at.
    fake.redirects = { "http://localhost:3000/": "http://localhost:3000/login" };
    fireEvent.change(address(), { target: { value: "http://localhost:3000/" } });
    fireEvent.click(within(pane()!).getByRole("button", { name: "Go" }));
    await waitFor(() => expect(address().value).toBe("http://localhost:3000/login"));
    act(() => fake.emitPreviewUrl("http://localhost:3000/dashboard", key("atlas")));
    await waitFor(() => expect(address().value).toBe("http://localhost:3000/dashboard"));
    expect(fake.keptUrl(key("atlas"))).toBe("http://localhost:3000/dashboard");
  });

  test("a session's navigate that redirects: the same", async () => {
    await paneOpen();
    act(() => fake.emitPreviewDriven(key("atlas"), "http://localhost:3000/"));
    act(() => fake.emitPreviewUrl("http://localhost:3000/login", key("atlas")));
    await waitFor(() => expect(fake.keptUrl(key("atlas"))).toBe("http://localhost:3000/login"));
    act(() => fake.emitPreviewUrl("http://localhost:3000/dashboard", key("atlas")));
    await waitFor(() => expect(fake.keptUrl(key("atlas"))).toBe("http://localhost:3000/dashboard"));
  });

  test("a load from before the address asked is still not kept (7b.5 re-review RR1)", async () => {
    await paneOpen();
    fake.redirects = { "http://localhost:3000/b": "http://localhost:3000/b" };
    const held: Array<() => void> = [];
    const show = fake.previewShow.bind(fake);
    fake.previewShow = (project, tab, url, at, go) => new Promise((done) => held.push(() => void show(project, tab, url, at, go).then(done)));
    fireEvent.change(address(), { target: { value: "http://localhost:3000/b" } });
    fireEvent.click(within(pane()!).getByRole("button", { name: "Go" }));
    await waitFor(() => expect(held.length).toBeGreaterThan(0));
    // The page before, still loading, says where it went: its ask was the address before.
    act(() => fake.emitPreviewUrl("http://localhost:3000/a-redirected", key("atlas"), "http://localhost:3000/a"));
    expect(fake.keptUrl(key("atlas"))).toBe("http://localhost:3000/b");
    act(() => held.forEach((go) => go()));
    await waitFor(() => expect(fake.shownPage(key("atlas"))?.url).toBe("http://localhost:3000/b"));
    expect(fake.keptUrl(key("atlas"))).toBe("http://localhost:3000/b");
  });
});
