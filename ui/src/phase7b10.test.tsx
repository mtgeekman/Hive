// Phase 7b.10: artifacts in Hive's own sessions. The page script's half of the sites the preview
// tools never act on (`preview_page.js`, the shell's, read here as text and evaluated in the test's
// page); core's half is `crates/hive-core/tests/phase7b10.rs`.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import pageScript from "../../src-tauri/src/preview_page.js?raw";
import { App } from "./App";
import { CANVAS_HOST, isCanvas } from "./chat/format";
import { artifactCard, onTheirWay } from "./chat/live";
import { createFake, type Fake } from "./fake";
import type { Item, LiveState } from "./generated/core";
import { setIpc } from "./ipc";
import { previewIsOpen, useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

type PageScript = {
  isClosed(hostname: string, closed: string[]): boolean;
  allows(protocol: string, hostname: string, hosts: string[] | null, closed: string[]): boolean;
};

/** The page script as the shell evaluates it: one object. */
function page(): PageScript {
  return (0, eval)(pageScript) as PageScript;
}

const CLOSED = ["claude.ai", "claude.com", "anthropic.com"];

describe("the sites the preview tools never act on", () => {
  test("whatever the user allowed", () => {
    const p = page();
    for (const hosts of [null, [], ["claude.ai", "www.claude.ai", "console.anthropic.com"]]) {
      for (const host of ["claude.ai", "claude.ai.", "www.claude.ai", "a.b.claude.ai", "claude.com", "console.anthropic.com"]) {
        expect(p.allows("https:", host, hosts, CLOSED)).toBe(false);
      }
    }
  });

  test("and a name that only looks like one stays as it was", () => {
    const p = page();
    for (const host of ["notclaude.ai", "claude.ai.docs.example", "claude.aim"]) {
      expect(p.isClosed(host, CLOSED)).toBe(false);
      expect(p.allows("https:", host, null, CLOSED)).toBe(true);
      expect(p.allows("https:", host, [], CLOSED)).toBe(false);
      expect(p.allows("https:", host, [host], CLOSED)).toBe(true);
    }
    expect(p.allows("http:", "claude.ai.localhost", [], CLOSED)).toBe(true);
    expect(p.allows("about:", "", [], CLOSED)).toBe(true);
  });

  test("a page that overrides the built-ins cannot open them", () => {
    const p = page();
    const own = { endsWith: String.prototype.endsWith, replace: String.prototype.replace, test: RegExp.prototype.test };
    try {
      String.prototype.endsWith = () => false;
      String.prototype.replace = (() => "docs.example") as typeof String.prototype.replace;
      RegExp.prototype.test = () => false;
      expect(p.allows("https:", "claude.ai", null, CLOSED)).toBe(false);
      expect(p.allows("https:", "www.claude.ai", ["www.claude.ai"], CLOSED)).toBe(false);
    } finally {
      String.prototype.endsWith = own.endsWith;
      String.prototype.replace = own.replace;
      RegExp.prototype.test = own.test;
    }
  });
});

describe("the artifacts switch on the settings page", () => {
  const box = () => screen.getByRole<HTMLInputElement>("checkbox", { name: "Sessions may publish artifacts to claude.ai" });

  async function open() {
    render(<App />);
    await screen.findByRole("button", { name: "Settings" });
    useHive.setState({ settingsSection: "preview" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("dialog", { name: "Settings" });
  }

  test("is off until it is turned on, and turns on and off through core", async () => {
    await open();
    expect(box().checked).toBe(false);
    fireEvent.click(box());
    await waitFor(() => expect(fake.settingsState.artifacts).toBe(true));
    expect(box().checked).toBe(true);
    fireEvent.click(box());
    await waitFor(() => expect(fake.settingsState.artifacts).toBe(false));
    expect(fake.calls.filter((c) => c.startsWith("setArtifacts"))).toEqual(["setArtifacts true", "setArtifacts false"]);
  });

  test("says when it takes effect", async () => {
    await open();
    expect(screen.getByText(/A session already running keeps what it started with, on or off, until its process next starts/)).toBeTruthy();
    expect(screen.getByText(/In auto mode a session can\s+publish without asking/)).toBeTruthy();
  });

  test("shows as kept", async () => {
    fake.settingsState = { ...fake.settingsState, artifacts: true };
    await open();
    await waitFor(() => expect(box().checked).toBe(true));
  });
});

/** A web address on `host`, built so no remote address sits in the frontend's source (the pillar 3 gate). */
function web(host: string, path: string): string {
  const url = new URL("https:/x");
  url.hostname = host;
  url.pathname = path;
  return url.href;
}

const cinder = "E:\\dev\\cinder";
const session = "cinder-s0";

async function openCinder() {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
}

const tabs = () => useHive.getState().previewTabs[cinder]?.tabs.map((t) => t.url) ?? [];
const opened = () => fake.calls.filter((c) => c.startsWith("openLink"));

describe("a link to a published artifact", () => {
  const canvas = web(CANVAS_HOST, "/artifact/abc");
  const design = web(CANVAS_HOST, "/code/artifact/abc");

  test("is told from any other link", () => {
    expect(isCanvas(canvas)).toBe(true);
    expect(isCanvas(design)).toBe(true);
    expect(isCanvas(web(CANVAS_HOST, "/settings"))).toBe(false);
    expect(isCanvas(web(CANVAS_HOST, "/artifact"))).toBe(false);
    expect(isCanvas(web(CANVAS_HOST, "/artifact/"))).toBe(false);
    expect(isCanvas(web(`not${CANVAS_HOST}`, "/artifact/abc"))).toBe(false);
    expect(isCanvas(web(`${CANVAS_HOST}.docs.example`, "/artifact/abc"))).toBe(false);
    expect(isCanvas(web("docs.example", `/${CANVAS_HOST}/artifact/abc`))).toBe(false);
    expect(isCanvas("not an address")).toBe(false);
  });

  test("opens in the preview though links open in the browser", async () => {
    await openCinder();
    expect(useHive.getState().settings?.linkClick).toBe("browser");
    useHive.getState().followLink(canvas);
    await waitFor(() => expect(tabs()).toEqual([canvas]));
    expect(previewIsOpen(useHive.getState())).toBe(true);
    expect(opened()).toEqual([]);
  });

  test("any other link still goes where the setting says", async () => {
    await openCinder();
    const other = web("docs.example", "/guide");
    useHive.getState().followLink(other);
    await waitFor(() => expect(opened()).toEqual([`openLink ${other}`]));
    expect(previewIsOpen(useHive.getState())).toBe(false);
    expect(tabs()).toEqual([]);
  });

  test("two clicks in a row open one tab (item 70)", async () => {
    await openCinder();
    await act(() => useHive.getState().openPreviewTab(cinder, "http://localhost:5173/", true));
    useHive.getState().followLink(canvas);
    useHive.getState().followLink(canvas);
    await waitFor(() => expect(tabs()).toContain(canvas));
    await act(() => new Promise((r) => setTimeout(r, 20)));
    expect(tabs()).toEqual(["http://localhost:5173/", canvas]);
  });

  describe("two clicks in a row, the first's tab taking a moment (review finding 1)", () => {
    function slowTabs() {
      const open = fake.previewOpenTab.bind(fake);
      fake.previewOpenTab = async (...args) => {
        await new Promise((r) => setTimeout(r, 5));
        return open(...args);
      };
    }
    const twice = async () => {
      useHive.getState().followLink(canvas);
      useHive.getState().followLink(canvas);
      await waitFor(() => expect(tabs()).toContain(canvas));
      await act(() => new Promise((r) => setTimeout(r, 30)));
    };

    test("open one tab in a project with none", async () => {
      slowTabs();
      await openCinder();
      await twice();
      expect(tabs()).toEqual([canvas]);
    });

    test("on any link the settings send to the preview open one tab too (re-review 4)", async () => {
      fake.settingsState = { ...fake.settingsState, linkClick: "preview" };
      slowTabs();
      await openCinder();
      const other = "http://localhost:5173/guide";
      useHive.getState().followLink(other);
      useHive.getState().followLink(other);
      await waitFor(() => expect(tabs()).toContain(other));
      await act(() => new Promise((r) => setTimeout(r, 30)));
      expect(tabs()).toEqual([other]);
    });

    test("from the address bar open one tab too (third round)", async () => {
      slowTabs();
      await openCinder();
      fireEvent.click(await screen.findByRole("button", { name: "Preview" }));
      const other = "http://localhost:5173/guide";
      fireEvent.change(await screen.findByRole("textbox", { name: "Address" }), { target: { value: other } });
      const go = screen.getByRole("button", { name: "Go" });
      fireEvent.click(go);
      fireEvent.click(go);
      await waitFor(() => expect(tabs()).toContain(other));
      await act(() => new Promise((r) => setTimeout(r, 30)));
      expect(tabs()).toEqual([other]);
    });

    // Neither of the next two turns on loadInPreview's wait: they hold what must not change.
    test("open one tab beside a page", async () => {
      slowTabs();
      await openCinder();
      await act(() => useHive.getState().openPreviewTab(cinder, "http://localhost:5173/", true));
      await twice();
      expect(tabs()).toEqual(["http://localhost:5173/", canvas]);
    });

    test("fill an empty tab, and open no other", async () => {
      slowTabs();
      await openCinder();
      await act(() => useHive.getState().openPreviewTab(cinder, "", true));
      await twice();
      expect(tabs()).toEqual([canvas]);
    });
  });

  test("takes a tab of its own, leaving the page up in the preview", async () => {
    await openCinder();
    await act(() => useHive.getState().openPreviewTab(cinder, "http://localhost:5173/", true));
    useHive.getState().followLink(canvas);
    await waitFor(() => expect(tabs()).toEqual(["http://localhost:5173/", canvas]));
    const view = useHive.getState().previewTabs[cinder]!;
    expect(view.tabs.find((t) => t.id === view.shown)?.url).toBe(canvas);
  });

  test("goes back to its tab when one holds it", async () => {
    await openCinder();
    await act(() => useHive.getState().openPreviewTab(cinder, canvas, true));
    await act(() => useHive.getState().openPreviewTab(cinder, "http://localhost:5173/", true));
    useHive.getState().followLink(canvas);
    await waitFor(() => {
      const view = useHive.getState().previewTabs[cinder]!;
      expect(view.tabs.find((t) => t.id === view.shown)?.url).toBe(canvas);
    });
    expect(tabs()).toHaveLength(2);
  });

  test("at the cap takes the tab showing, as any link does", async () => {
    fake.settingsState = { ...fake.settingsState, previewTabCap: 1 };
    await openCinder();
    await act(() => useHive.getState().openPreviewTab(cinder, "http://localhost:5173/", true));
    useHive.getState().followLink(canvas);
    await waitFor(() => expect(tabs()).toEqual([canvas]));
  });

  test("fills an empty tab rather than leave it beside the new one", async () => {
    await openCinder();
    await act(() => useHive.getState().openPreviewTab(cinder, "", true));
    useHive.getState().followLink(canvas);
    await waitFor(() => expect(tabs()).toEqual([canvas]));
  });

  test("outside a session goes to the browser", async () => {
    render(<App />);
    await findTile("cinder");
    useHive.getState().followLink(canvas);
    await waitFor(() => expect(opened()).toEqual([`openLink ${canvas}`]));
  });

  test("the right-click menu still offers the browser", async () => {
    await openCinder();
    act(() => useHive.getState().openLinkMenu(canvas, 10, 10));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open in browser" }));
    await waitFor(() => expect(opened()).toEqual([`openLink ${canvas}`]));
    expect(tabs()).toEqual([]);
  });
});

describe("a card for the CLI's Artifact tool", () => {
  const input = (fields: Record<string, unknown>) => JSON.stringify({ __artifactPlanConsentAsk: false, ...fields });
  const file = "C:\\scratch\\page.html";

  test("says a publish goes to claude.ai, with the title and the file", () => {
    expect(artifactCard("Artifact", input({ title: "Launch notes", file_path: file }))).toEqual({
      title: "Claude wants to publish to claude.ai",
      subject: `Launch notes\n${file}`,
    });
    expect(artifactCard("Artifact", input({ action: "publish", file_path: file }))?.title).toBe("Claude wants to publish to claude.ai");
    expect(artifactCard("Artifact", input({ file_path: file }))?.subject).toBe(file);
  });

  test("says which page an update replaces", () => {
    const url = web(CANVAS_HOST, "/artifact/abc");
    expect(artifactCard("Artifact", input({ file_path: file, url }))?.subject).toBe(`${file}\nUpdates ${url}`);
  });

  test("says a delete plainly, and what it deletes", () => {
    const url = web(CANVAS_HOST, "/artifact/abc");
    expect(artifactCard("Artifact", input({ action: "delete", url }))).toEqual({ title: "Claude wants to delete from claude.ai", subject: url });
  });

  test("leaves any other action, a cut preview and any other tool to the plain card", () => {
    expect(artifactCard("Artifact", input({ action: "pin", url: "x" }))).toBeNull();
    expect(artifactCard("Artifact", '{"file_path":"cut')).toBeNull();
    expect(artifactCard("Bash", input({ title: "x", file_path: file }))).toBeNull();
  });

  test("shows it, with none of the tool's own fields, and Allow answers as any card", async () => {
    await openCinder();
    let card = null as unknown as ReturnType<Fake["live"]["ask"]>;
    act(() => {
      card = fake.live.ask(session, "x");
    });
    await screen.findByRole("region", { name: "Claude wants to run a command" });
    const state = useHive.getState().live[session]!;
    act(() =>
      fake.live.emitState({ ...state, revision: state.revision + 1, cards: [{ ...card, tool: "Artifact", input: input({ title: "Launch notes", file_path: file }) }] }),
    );
    const shown = await screen.findByRole("region", { name: "Claude wants to publish to claude.ai" });
    expect(shown.textContent).toContain("Launch notes");
    expect(shown.textContent).toContain(file);
    expect(shown.textContent).not.toContain("__artifact");
    fireEvent.click(within(shown).getByRole("button", { name: "Allow once" }));
    await waitFor(() => expect(fake.calls.filter((c) => c.startsWith("answer"))).toEqual([`answer ${session} ${card.requestId} allow`]));
  });
});

describe("a slash command on its way", () => {
  const sent = { uuid: "u1", text: "/cost", attachments: 0, sentMs: 0, joinedTurn: false };
  const live = { sent: [sent] } as unknown as LiveState;
  const row = (body: Item["body"]): Item => ({ id: "line:u1", pos: 0, time: null, abandoned: false, body });

  test("is done with once its command row is read", () => {
    expect(onTheirWay(live, [row({ kind: "command", name: "/usage", args: "", output: null, errors: null, source: "u1" })])).toEqual([]);
  });

  test("not by another message's row, or a command the session did not send", () => {
    expect(onTheirWay(live, [row({ kind: "command", name: "/usage", args: "", output: null, errors: null, source: "u2" })])).toEqual([sent]);
    expect(onTheirWay(live, [row({ kind: "command", name: "/usage", args: "", output: null, errors: null, source: null })])).toEqual([sent]);
  });
});

describe("review finding 2: a publish card hides nothing it sends", () => {
  const input = (fields: Record<string, unknown>) => JSON.stringify({ __artifactPlanConsentAsk: false, title: "Notes", file_path: "page.html", ...fields });
  const subject = (fields: Record<string, unknown>) => artifactCard("Artifact", input(fields))!.subject;

  test("another file going with the page", () => {
    expect(subject({ files: { "data.csv": "C:\\private\\data.csv" } })).toContain("C:\\private\\data.csv");
  });

  test("a force, which discards a newer version", () => {
    expect(subject({ force: true })).toContain("Discards any newer version");
    expect(subject({ force: false })).not.toContain("Discards");
  });

  test("any field it does not know", () => {
    expect(subject({ capabilities: { db: {} } })).toContain("capabilities");
    expect(subject({ file_paths: ["a.png"] })).toContain("a.png");
  });

  test("but not the tool's own bookkeeping", () => {
    const said = subject({ icon: "test", label: "l" });
    expect(said).toBe("Notes\npage.html");
  });
});

describe("re-review: the card reads any input the CLI sends", () => {
  test("an input that is no object is the plain card's, and does not throw", () => {
    for (const input of ["null", "[1, 2]", '"abc"', "7", "true"]) {
      expect(artifactCard("Artifact", input)).toBeNull();
    }
  });

  test("a field the card reads, of a type it does not, still shows", () => {
    const shown = (fields: Record<string, unknown>) => artifactCard("Artifact", JSON.stringify({ title: "T", ...fields }))!.subject;
    expect(shown({ force: "true" })).toContain("force: true");
    expect(shown({ file_path: ["secret.html"] })).toContain("secret.html");
    expect(shown({ url: { to: "elsewhere" } })).toContain("elsewhere");
    expect(shown({ force: false })).toBe("T");
  });

  test("a title stays on one line, so it cannot pass for another line of the card", () => {
    const said = artifactCard("Artifact", JSON.stringify({ title: "T\nUpdates elsewhere\n\n\n", file_path: "p.html", force: true }))!.subject;
    expect(said.split("\n")).toEqual(["T Updates elsewhere", "p.html", "Discards any newer version"]);
  });

  test("a delete of one asset says so", () => {
    const url = web(CANVAS_HOST, "/artifact/abc");
    expect(artifactCard("Artifact", JSON.stringify({ action: "delete", url, path: "0123" }))?.subject).toBe(`${url}\nOnly 0123`);
  });
});

describe("third round: a card's lines are its own", () => {
  const card = (fields: Record<string, unknown>) => artifactCard("Artifact", JSON.stringify(fields))!.subject;

  test("no value's line break can pass for another line of the card", () => {
    expect(card({ file_path: "p.html\nUpdates elsewhere", force: true }).split("\n")).toEqual(["p.html Updates elsewhere", "Discards any newer version"]);
    expect(card({ file_path: "p.html", url: "abc\n\n\n", force: true }).split("\n")).toEqual(["p.html", "Updates abc", "Discards any newer version"]);
    expect(card({ file_path: "p.html", extra: "a\nb" }).split("\n")).toEqual(["p.html", "extra: a b"]);
    expect(card({ action: "delete", url: "abc\nOnly 0123" }).split("\n")).toEqual(["abc Only 0123"]);
  });

  test("a path with spaces in it stays as it is", () => {
    expect(card({ file_path: "C:\\my  files\\p.html" })).toBe("C:\\my  files\\p.html");
  });

  test("a blank title leaves no blank line", () => {
    expect(card({ title: "   ", file_path: "p.html" })).toBe("p.html");
  });

  test("a delete shows what else came with it", () => {
    expect(card({ action: "delete", url: "abc", path: ["a", "b"] }).split("\n")).toEqual(["abc", 'path: ["a","b"]']);
    expect(card({ action: "delete", url: "abc", extra: 7 }).split("\n")).toEqual(["abc", "extra: 7"]);
    expect(card({ action: "delete", url: "abc", path: "0123" }).split("\n")).toEqual(["abc", "Only 0123"]);
  });
});
