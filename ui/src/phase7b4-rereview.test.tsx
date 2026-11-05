// Phase 7b.4 re-review findings in the UI: a Remote Control bridge lost and found again (RR1), the
// highlights not redrawn when a row opens (RR2), the rail held by a menu closed from the keyboard
// (RR3), the glance's double marks inside names and code (RR4), a link's refusal kept after the
// kept link is put back (RR5), the notes panel stuck when the notes could not be read (RR6), and an
// older save's answer dropped when the newer save failed (RR7).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { noteLines } from "./chrome/Notes";
import { createFake, type Fake, projectNotes } from "./fake";
import type { ProjectNotes } from "./generated/core";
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

beforeAll(() => {
  g.CSS = { highlights: registry };
  g.Highlight = FakeHighlight;
});

afterAll(() => {
  g.CSS = before.css;
  g.Highlight = before.highlight;
});

beforeEach(() => {
  useHive.setState(initial, true);
  registry.clear();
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

async function notesPanel() {
  const head = screen.getByRole("heading", { level: 1 }).closest(".project-head") as HTMLElement;
  fireEvent.click(within(head).getByRole("button", { name: "Notes" }));
  return screen.findByRole("region", { name: "Notes for atlas" });
}

describe("RR1: a bridge lost and found again", () => {
  test("says why while lost, and keeps its link", async () => {
    await openAtlas();
    act(() => void fake.live.warm({ session: "atlas-s0", cwd: "E:\\dev\\atlas", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
    await waitFor(() => expect(useHive.getState().live["atlas-s0"]?.process.kind).toBe("live"));
    const state = useHive.getState().live["atlas-s0"]!;
    const lost = { state: "failed", url: "https://remote-control.localhost/session", detail: "OAuth token unavailable" };
    act(() => fake.live.emitState({ ...state, remote: lost, revision: state.revision + 1 }));
    const panel = screen.getByRole("complementary", { name: "This session" });
    await waitFor(() => expect(panel.querySelector(".remote-state")?.textContent).toBe("Lost · OAuth token unavailable"));
    expect(within(panel).getByRole("button", { name: "Open link" })).toBeDefined();
  });
});

describe("RR2: a row opened", () => {
  test("has the words found in it highlighted", async () => {
    const conversation = await openAtlas();
    fireEvent.keyDown(window, { key: "f", ctrlKey: true });
    fireEvent.change(screen.getByRole("searchbox", { name: "Search this session" }), { target: { value: "list_empty_repo" } });
    // Only in the Bash rows' output, which shows when a row is open; the newest is shown.
    await waitFor(() => expect(conversation.querySelector(".chat-line.search-current")?.getAttribute("data-key")).toBe("reply:atlas-s0-r115"));
    const here = () => (registry.get("hive-search-current")?.ranges ?? []).map((r) => r.toString());
    expect(here()).toEqual([]);
    const row = conversation.querySelector('[data-key="reply:atlas-s0-r115"]') as HTMLElement;
    fireEvent.click(within(row).getByRole("button", { name: /cargo test -p core stash/ }));
    await waitFor(() => expect(here()).toEqual(["list_empty_repo"]));
  });
});

describe("RR3: the rail's menu closed from the keyboard", () => {
  test("leaves the rail's places to catch up", async () => {
    // Without groups: the demo's region would show as one (7b.21 item 197).
    fake.state.regions = [];
    await openAtlas();
    const rail = screen.getByRole("navigation", { name: "Projects" });
    const cinder = within(rail).getByRole("button", { name: /^cinder\b/ });
    fireEvent.keyDown(cinder, { key: "F10", shiftKey: true });
    fireEvent.keyDown((await screen.findAllByRole("menuitem"))[0]!, { key: "Escape" });
    const next = structuredClone(useHive.getState().overview!);
    next.revision += 1;
    next.tiles.find((t) => t.name === "cinder")!.live = 1;
    act(() => fake.emitOverview(next));
    fireEvent.pointerEnter(rail);
    const live = within(rail).getByRole("group", { name: "Live" });
    await waitFor(() => expect(within(live).queryByRole("button", { name: /^cinder\b/ })).not.toBeNull());
  });
});

describe("RR4: the glance's double marks", () => {
  test("are taken only around words, never inside names or code", () => {
    expect(noteLines("filter(author__name__startswith=x) my__var__name `__init__.py` __done__")).toEqual(["filter(author__name__startswith=x) my__var__name __init__.py done"]);
  });
});

describe("RR5: the kept link put back", () => {
  test("clears the refusal", async () => {
    fake.notesState = { [key("atlas")]: projectNotes("x", "https://wiki.localhost/a") };
    await openAtlas();
    const panel = await notesPanel();
    const field = within(panel).getByRole("textbox", { name: "Wiki page" });
    fireEvent.change(field, { target: { value: "wiki/a" } });
    fireEvent.blur(field);
    expect(await within(panel).findByText("wiki/a is not an http or https address")).toBeDefined();
    fireEvent.change(field, { target: { value: "https://wiki.localhost/a" } });
    fireEvent.blur(field);
    await waitFor(() => expect(within(panel).queryByText(/is not an http or https address/)).toBeNull());
  });
});

describe("RR6: notes that could not be read", () => {
  test("say so in the panel instead of reading forever", async () => {
    fake.notes = async () => {
      throw "notes.json is locked";
    };
    await openAtlas();
    const panel = await notesPanel();
    expect(await within(panel).findByText("Hive could not read the notes: notes.json is locked")).toBeDefined();
    expect(within(panel).queryByRole("textbox", { name: "Notes" })).toBeNull();
  });
});

describe("RR7: an older save's answer", () => {
  test("is kept when the newer save failed", async () => {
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
    const refused = await act(() => useHive.getState().saveNotes(key("atlas"), "newer", "not a link"));
    expect(refused).toContain("not an http or https address");
    release();
    await act(() => older);
    expect(useHive.getState().notes?.[key("atlas")]?.text).toBe("older");
  });
});
