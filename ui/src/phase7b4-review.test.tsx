// Phase 7b.4 review findings in the UI: the search's highlights placed by a lowercased copy's
// offsets (RV1), the notes panel opened before the notes were read (RV3), the highlights wiped
// by a second transcript (RV4), a reopened search not jumping (RV5), the search box keeping old
// words (RV6), a refused link later shown as saved (RV7), same-name codes swapping (RV10), the
// glance stripping underscores (RV11), note saves landing out of order (RV13), and the rail held
// by focus left on a clicked hex (RV14).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { railCodes } from "./chat/railRules";
import { noteLines } from "./chrome/Notes";
import { createFake, type Fake, projectNotes } from "./fake";
import type { Item, ProjectNotes } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

/** jsdom has no CSS Custom Highlight API: a registry that keeps what is set. */
class FakeHighlight {
  readonly ranges: Range[];
  constructor(...ranges: Range[]) {
    this.ranges = ranges;
  }
}
const registry = new Map<string, FakeHighlight>();
const g = globalThis as unknown as { CSS?: unknown; Highlight?: unknown };
const before = { css: g.CSS, highlight: g.Highlight };

// jsdom scrolls nothing (see phase7b4-search): an element keeps the position it is scrolled to.
const scrollTop = Object.getOwnPropertyDescriptor(Element.prototype, "scrollTop");
const scrollTo = Object.getOwnPropertyDescriptor(Element.prototype, "scrollTo");
const tops = new WeakMap<Element, number>();
let scrolledTo: number[] = [];

beforeAll(() => {
  g.CSS = { highlights: registry };
  g.Highlight = FakeHighlight;
  Object.defineProperty(Element.prototype, "scrollTop", {
    configurable: true,
    get(this: Element) {
      return tops.get(this) ?? 0;
    },
    set(this: Element, top: number) {
      tops.set(this, Math.max(0, top));
    },
  });
  Object.defineProperty(Element.prototype, "scrollTo", {
    configurable: true,
    value(this: Element, options?: ScrollToOptions) {
      if (options?.top !== undefined) {
        scrolledTo.push(options.top);
        this.scrollTop = options.top;
      }
      this.dispatchEvent(new Event("scroll"));
    },
  });
});

afterAll(() => {
  g.CSS = before.css;
  g.Highlight = before.highlight;
  if (scrollTop) Object.defineProperty(Element.prototype, "scrollTop", scrollTop);
  if (scrollTo) Object.defineProperty(Element.prototype, "scrollTo", scrollTo);
  else delete (Element.prototype as { scrollTo?: unknown }).scrollTo;
});

beforeEach(() => {
  useHive.setState(initial, true);
  registry.clear();
  scrolledTo = [];
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

const key = (name: string) => `E:\\dev\\${name}`;
const tile = findTile;

async function openAtlas() {
  render(<App />);
  fireEvent.click(await tile("atlas"));
  return screen.findByRole("region", { name: "Conversation" });
}

async function find(words: string) {
  fireEvent.keyDown(window, { key: "f", ctrlKey: true });
  const input = screen.getByRole("searchbox", { name: "Search this session" });
  fireEvent.change(input, { target: { value: words } });
  await waitFor(() => expect(fake.calls).toContain(`search atlas-s0 ${words}`));
  return input;
}

const drawn = (name: string) => (registry.get(name)?.ranges ?? []).map((r) => r.toString());

describe("RV1: the words found are highlighted where they are", () => {
  test("even after a character whose lowercase is longer", async () => {
    const items: Item[] = [
      { id: "line:p1", pos: 0, time: null, abandoned: false, body: { kind: "prompt", text: "\u0130stanbul has a stash", attachments: [], queued: false, source: null } },
    ];
    const open = fake.openSession.bind(fake);
    fake.openSession = async (s) => {
      await open(s);
      return { session: s, items, more: false, complete: true };
    };
    fake.search = async (session, query) => {
      fake.calls.push(`search ${session} ${query}`);
      return { hits: [{ item: "line:p1", pos: 0, before: "\u0130stanbul has a ", found: "stash", after: "", whole: null }], total: 1, complete: true };
    };
    await openAtlas();
    await find("stash");
    await waitFor(() => expect(drawn("hive-search-current")).toEqual(["stash"]));
  });
});

describe("RV4: a second transcript", () => {
  test("leaves the conversation's highlights alone", async () => {
    await openAtlas();
    await find("prompt 11");
    await waitFor(() => expect(drawn("hive-search").length + drawn("hive-search-current").length).toBe(5));
    const panel = screen.getByRole("complementary", { name: "This session" });
    fireEvent.click(within(panel).getByRole("button", { name: /^Explore/ }));
    await screen.findByText("Working on it.");
    await new Promise((r) => setTimeout(r, 50));
    expect(drawn("hive-search").length + drawn("hive-search-current").length).toBe(5);
    act(() => useHive.getState().closeSheet());
    await new Promise((r) => setTimeout(r, 50));
    expect(drawn("hive-search").length + drawn("hive-search-current").length).toBe(5);
  });
});

describe("RV5: a search reopened with the same words", () => {
  test("goes to its match again", async () => {
    const conversation = await openAtlas();
    await find("Prompt 4 in");
    await waitFor(() => expect(conversation.querySelector(".chat-line.search-current")?.getAttribute("data-key")).toBe("line:atlas-s0-p4"));
    const jumps = scrolledTo.filter((t) => t < 500).length;
    expect(jumps).toBeGreaterThan(0);
    fireEvent.keyDown(window, { key: "Escape" });
    // The reader goes back down.
    conversation.scrollTop = 100_000;
    fireEvent.scroll(conversation);
    await find("Prompt 4 in");
    await waitFor(() => expect(scrolledTo.filter((t) => t < 500).length).toBeGreaterThan(jumps));
  });
});

describe("RV6: the search box reopened", () => {
  test("is empty, as its search is", async () => {
    await openAtlas();
    await find("stash");
    fireEvent.keyDown(window, { key: "Escape" });
    fireEvent.keyDown(window, { key: "f", ctrlKey: true });
    expect((screen.getByRole("searchbox", { name: "Search this session" }) as HTMLInputElement).value).toBe("");
  });
});

describe("RV3: the notes panel opened before the notes are read", () => {
  test("waits for them, so typing never replaces them", async () => {
    fake.notesState = { [key("atlas")]: projectNotes("Kept from before.", "https://wiki.localhost/atlas") };
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const read = fake.notes.bind(fake);
    fake.notes = async () => {
      await gate;
      return read();
    };
    await openAtlas();
    const head = screen.getByRole("heading", { level: 1 }).closest(".project-head") as HTMLElement;
    fireEvent.click(within(head).getByRole("button", { name: "Notes" }));
    const reading = await screen.findByRole("region", { name: "Notes for atlas" });
    expect(within(reading).queryByRole("textbox", { name: "Notes" })).toBeNull();
    expect(within(reading).getByText("Reading the notes…")).toBeDefined();
    await act(async () => release());
    const panel = await screen.findByRole("region", { name: "Notes for atlas" });
    expect(await within(panel).findByText("Kept from before.")).toBeDefined();
    expect((within(panel).getByRole("textbox", { name: "Wiki page" }) as HTMLInputElement).value).toBe("https://wiki.localhost/atlas");
  });
});

describe("RV7: a link refused", () => {
  test("still says so after the notes are saved", async () => {
    await openAtlas();
    const head = screen.getByRole("heading", { level: 1 }).closest(".project-head") as HTMLElement;
    fireEvent.click(within(head).getByRole("button", { name: "Notes" }));
    const panel = await screen.findByRole("region", { name: "Notes for atlas" });
    const field = within(panel).getByRole("textbox", { name: "Wiki page" });
    fireEvent.change(field, { target: { value: "wiki/atlas" } });
    fireEvent.blur(field);
    expect(await within(panel).findByText("wiki/atlas is not an http or https address")).toBeDefined();
    fireEvent.change(within(panel).getByRole("textbox", { name: "Notes" }), { target: { value: "more" } });
    await waitFor(() => expect(fake.calls.filter((c) => c.startsWith("setNotes")).at(-1)).toBe(`setNotes ${key("atlas")} "more" ""`));
    await new Promise((r) => setTimeout(r, 50));
    expect(within(panel).getByText("wiki/atlas is not an http or https address")).toBeDefined();
  });
});

describe("RV13: note saves answered out of order", () => {
  test("leave the newer notes kept", async () => {
    await openAtlas();
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const save = fake.setNotes.bind(fake);
    fake.setNotes = async (k, text, link): Promise<ProjectNotes> => {
      const kept = await save(k, text, link);
      if (text === "older") await gate;
      return kept;
    };
    const older = useHive.getState().saveNotes(key("atlas"), "older", "");
    await act(() => useHive.getState().saveNotes(key("atlas"), "newer", ""));
    release();
    await act(() => older);
    expect(useHive.getState().notes?.[key("atlas")]?.text).toBe("newer");
  });
});

describe("RV10: two projects of the same name", () => {
  test("keep their codes whichever is more recent", () => {
    const a = { key: "E:\\a\\hive", name: "hive" };
    const b = { key: "E:\\b\\Hive", name: "Hive" };
    const one = railCodes([a, b]);
    const two = railCodes([b, a]);
    expect(one).toEqual(["HIV1", "HIV2"]);
    expect(two).toEqual(["HIV2", "HIV1"]);
  });
});

describe("RV11: the glance at the notes", () => {
  test("keeps underscores in names and drops only Markdown's marks", () => {
    expect(noteLines("fix stash_drop in `git_ops.rs` **now**, _then_ the __rest__")).toEqual(["fix stash_drop in git_ops.rs now, then the rest"]);
  });
});

describe("RV14: a rail hex clicked", () => {
  test("does not hold the rail's places once the pointer has left", async () => {
    // Without groups: the demo's region would show as one (7b.21 item 197).
    fake.state.regions = [];
    await openAtlas();
    const rail = screen.getByRole("navigation", { name: "Projects" });
    const cinder = within(rail).getByRole("button", { name: /^cinder\b/ });
    fireEvent.focus(cinder);
    const next = structuredClone(useHive.getState().overview!);
    next.revision += 1;
    next.tiles.find((t) => t.name === "cinder")!.live = 1;
    act(() => fake.emitOverview(next));
    await waitFor(() => {
      const live = within(rail).getByRole("group", { name: "Live" });
      expect(within(live).queryByRole("button", { name: /^cinder\b/ })).not.toBeNull();
    });
  });
});
