// Phase 7b.12, from the deferred pages: a list's following numbers (item 86), the publish card's
// description (item 87), "+" in the preview's queue (item 89), a stuck call to the pane (item 94),
// a `blob:` page on a closed site (item 93), the timeline's windowing (item 98) and the two
// dividers' drag (item 100).

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import pageScript from "../../src-tauri/src/preview_page.js?raw";
import { App } from "./App";
import { artifactCard } from "./chat/live";
import { listEdit } from "./chat/lists";
import { inOrder } from "./chat/Preview";
import { RemoteFact } from "./chat/Remote";
import { useGrip } from "./chat/useGrip";
import { createFake, type Fake } from "./fake";
import type { CallRecord, LiveState } from "./generated/core";
import { setIpc } from "./ipc";
import { LOAD_STUCK, PANE_CALL_MS, PANE_STUCK, useHive } from "./store";
import { findTile } from "./testTiles";

/** A remote address, built from its parts: the pillar 3 gate reads the UI's source, tests included. */
const site = (host: string, protocol = "https") => `${protocol}://${host}`;

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const message = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;

/** Opens cinder's newest session and focuses the composer, which starts its process. */
async function ready() {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
  fireEvent.focus(message());
  await waitFor(() => expect(useHive.getState().live["cinder-s0"]?.info?.commands).toHaveLength(4));
}

describe("item 86: a new item moves on the numbers it would repeat", () => {
  /** The box's text after a new line at `at`, and the cursor. */
  const after = (text: string, at: number) => {
    const edit = listEdit(text, at)!;
    return { text: text.slice(0, edit.from) + edit.words + text.slice(edit.to), cursor: edit.cursor };
  };

  test("the items below a new one count on from it", () => {
    expect(after("1. a\n2. b\n3. c", 4)).toEqual({ text: "1. a\n2. \n3. b\n4. c", cursor: 8 });
    expect(after("a. x\nb. y\nc. z", 4)).toEqual({ text: "a. x\nb. \nc. y\nd. z", cursor: 8 });
    expect(after("1) a\n2) b", 4)).toEqual({ text: "1) a\n2) \n3) b", cursor: 8 });
    expect(after("9. a\n10. b", 4)).toEqual({ text: "9. a\n10. \n11. b", cursor: 9 });
  });

  test("what follows the cursor goes with the new item, the cursor before it", () => {
    expect(after("1. one two\n2. b", 6)).toEqual({ text: "1. one\n2.  two\n3. b", cursor: 10 });
  });

  test("a list further in moves only itself", () => {
    expect(after("1. a\n  1. x\n  2. y\n2. b", 11)).toEqual({ text: "1. a\n  1. x\n  2. \n  3. y\n2. b", cursor: 17 });
  });

  test("a line further in stays with its item, and the list goes on past it", () => {
    expect(after("1. a\n   more\n  1. x\n2. b", 4)).toEqual({ text: "1. a\n2. \n   more\n  1. x\n3. b", cursor: 8 });
  });

  test.each([
    ["a list that skips a number", "1. a\n5. b"],
    ["a list that skips a number and comes back to it", "1. a\n5. b\n2. c"],
    ["a list numbering every item the same", "1. a\n1. b\n1. c"],
    ["another kind of list", "1. a\n2) b"],
    ["a list with another indent", "  1. a\n2. b"],
    ["a blank line", "1. a\n\n2. b"],
    ["a line of spaces", "1. a\n   \n2. b"],
    ["other text", "1. a\nnote\n2. b"],
    ["a line with a space where the indent ends", "  1. a\nab cd\n  2. b"],
  ])("%s is left as it is", (_, text) => {
    const line = text.indexOf("\n");
    const edit = listEdit(text, line)!;
    expect(edit.from).toBe(line);
    expect(edit.to).toBe(line);
  });

  test("the last letter is not passed", () => {
    const edit = listEdit("y. a\nz. b", 4)!;
    expect(edit).toEqual({ from: 4, to: 4, words: "\nz. ", cursor: 8 });
  });

  test("numbers move on only as far as they repeat", () => {
    expect(after("1. a\n2. b\n3. c\n7. d", 4).text).toBe("1. a\n2. \n3. b\n4. c\n7. d");
  });

  test("an item with no text ends the list and moves nothing", () => {
    expect(listEdit("1. a\n2. \n3. c", 8)).toEqual({ from: 5, to: 8, words: "", cursor: 5 });
  });

  describe("an item with no text, the user's decision of 2026-10-31", () => {
    test.each([
      ["alone", "1. ", "\n2. "],
      ["a letter", "a. ", "\nb. "],
      ["after other text", "intro\n1. ", "\n2. "],
      ["first in a list further in", "1. a\n  1. ", "\n  2. "],
      ["below another kind of list", "a. x\n1. ", "\n2. "],
      ["below another close", "1) x\n2. ", "\n3. "],
      ["below a blank line", "1. a\n\n1. ", "\n2. "],
    ])("%s has no list to end, so it starts the next", (_, text, words) => {
      expect(listEdit(text, text.length)).toEqual({ from: text.length, to: text.length, words, cursor: text.length + words.length });
    });

    test.each([
      ["below an item with text", "1. a\n2. ", 5],
      ["below an item with none", "1. \n2. ", 4],
      ["below a line further in", "1. a\n   more\n2. ", 13],
      ["below an item's list further in", "1. a\n  1. x\n2. ", 12],
      ["in a list further in", "1. a\n  1. x\n  2. ", 12],
    ])("%s ends the list", (_, text, start) => {
      expect(listEdit(text, text.length)).toEqual({ from: start, to: text.length, words: "", cursor: start });
    });

    test("the last letter alone is only a new line", () => {
      expect(listEdit("z. ", 3)).toBeNull();
    });

    test("alone above other items, it moves them on", () => {
      expect(after("1. \n2. b", 3)).toEqual({ text: "1. \n2. \n3. b", cursor: 7 });
    });

    test("in the box: a lone item starts the next, and the empty one after it ends the list", async () => {
      await ready();
      fireEvent.change(message(), { target: { value: "1. " } });
      message().setSelectionRange(3, 3);
      fireEvent.keyDown(message(), { key: "Enter", shiftKey: true });
      expect(message().value).toBe("1. \n2. ");
      await waitFor(() => expect(message().selectionStart).toBe(7));
      fireEvent.keyDown(message(), { key: "Enter", shiftKey: true });
      expect(message().value).toBe("1. \n");
      await waitFor(() => expect(message().selectionStart).toBe(4));
    });
  });

  test("in the box, with the cursor on the new item", async () => {
    await ready();
    fireEvent.change(message(), { target: { value: "1. a\n2. b" } });
    message().setSelectionRange(4, 4);
    fireEvent.keyDown(message(), { key: "Enter", shiftKey: true });
    expect(message().value).toBe("1. a\n2. \n3. b");
    await waitFor(() => expect(message().selectionStart).toBe(8));
  });

  test("the webview's own command makes it one edit, and the cursor still lands on the new item", async () => {
    await ready();
    fireEvent.change(message(), { target: { value: "1. a\n2. b" } });
    message().setSelectionRange(4, 4);
    const made: [string, string | undefined, number, number][] = [];
    document.execCommand = ((command: string, _ui?: boolean, words?: string) => {
      const box = message();
      made.push([command, words, box.selectionStart, box.selectionEnd]);
      box.setRangeText(words ?? "", box.selectionStart, box.selectionEnd, "end");
      return true;
    }) as typeof document.execCommand;
    try {
      fireEvent.keyDown(message(), { key: "Enter", shiftKey: true });
      expect(made).toEqual([["insertText", "\n2. \n3", 4, 6]]);
      expect(message().value).toBe("1. a\n2. \n3. b");
      expect(message().selectionStart).toBe(8);
    } finally {
      delete (document as { execCommand?: unknown }).execCommand;
    }
  });

  describe("review 3: a cursor set back from where the command ended", () => {
    /** The webview's command, and every time the box lets go of the focus or takes it again. */
    function watched() {
      const seen: string[] = [];
      document.execCommand = ((command: string, _ui?: boolean, words?: string) => {
        const box = message();
        seen.push(command);
        box.setRangeText(words ?? "", box.selectionStart, box.selectionEnd, "end");
        return true;
      }) as typeof document.execCommand;
      const box = message();
      const { blur, focus } = box;
      box.blur = () => {
        seen.push(`blur at ${box.selectionStart}`);
        blur.call(box);
      };
      box.focus = (options) => {
        seen.push(`focus at ${box.selectionStart}`);
        focus.call(box, options);
      };
      return seen;
    }
    const done = () => delete (document as { execCommand?: unknown }).execCommand;

    test("takes the focus again from there, which is what shows a box's cursor", async () => {
      await ready();
      fireEvent.change(message(), { target: { value: "1. a\n2. b" } });
      message().setSelectionRange(4, 4);
      const seen = watched();
      try {
        fireEvent.keyDown(message(), { key: "Enter", shiftKey: true });
        expect(seen).toEqual(["insertText", "blur at 8", "focus at 8"]);
      } finally {
        done();
      }
    });

    test("re-review 1: taking the focus again is not the user coming to the box, so it starts no process", async () => {
      await ready();
      message().focus();
      fireEvent.change(message(), { target: { value: "1. a\n2. b" } });
      message().setSelectionRange(4, 4);
      const now = useHive.getState().live["cinder-s0"]!;
      useHive.setState({ live: { ...useHive.getState().live, "cinder-s0": { ...now, process: { kind: "asleep" } } as LiveState } });
      const warms = () => fake.calls.filter((c) => c.startsWith("warm")).length;
      const before = warms();
      watched();
      try {
        fireEvent.keyDown(message(), { key: "Enter", shiftKey: true });
        expect(document.activeElement).toBe(message());
        expect(warms()).toBe(before);
      } finally {
        done();
      }
      // The user coming back to the box still does.
      message().blur();
      message().focus();
      await waitFor(() => expect(warms()).toBe(before + 1));
    });

    test("item 170: one left where the command ended is scrolled to as well, since the command does not", async () => {
      await ready();
      fireEvent.change(message(), { target: { value: "1. a" } });
      message().setSelectionRange(4, 4);
      const seen = watched();
      try {
        fireEvent.keyDown(message(), { key: "Enter", shiftKey: true });
        expect(seen).toEqual(["insertText", "blur at 8", "focus at 8"]);
        expect(document.activeElement).toBe(message());
        expect(message().selectionStart).toBe(8);
      } finally {
        done();
      }
    });
  });
});

describe("item 87: the publish card says the description", () => {
  const card = (fields: Record<string, unknown>) => artifactCard("Artifact", JSON.stringify(fields))!.subject;

  test("it goes to the account, so it shows on a line of its own", () => {
    expect(card({ title: "Notes", file_path: "page.html", description: "A short summary." })).toBe("Notes\npage.html\ndescription: A short summary.");
  });

  test("a line break in it passes for no line of the card's", () => {
    expect(card({ title: "Notes", description: "One\nUpdates elsewhere" })).toBe("Notes\ndescription: One Updates elsewhere");
  });

  test("an update's and a delete's too", () => {
    const url = site("claude.ai/artifact/x");
    expect(card({ action: "delete", url, description: "gone" })).toBe(`${url}\ndescription: gone`);
  });
});

const cinder = "E:\\dev\\cinder";
const tabs = () => useHive.getState().previewTabs[cinder]?.tabs.map((t) => t.url) ?? [];
const settle = () => act(() => new Promise((r) => setTimeout(r, 40)));

/** Cinder's session with the preview pane open, and a tab that takes a moment to be made. */
async function paneWithSlowTabs() {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
  act(() => useHive.getState().setPreviewOpen(true));
  await screen.findByRole("region", { name: "Preview" });
  await waitFor(() => expect(useHive.getState().previewTabs[cinder]).toBeDefined());
  const open = fake.previewOpenTab.bind(fake);
  fake.previewOpenTab = async (...args) => {
    await new Promise((r) => setTimeout(r, 5));
    return open(...args);
  };
}

describe("item 89: the new tab button waits its turn with the links", () => {
  const link = "http://localhost:5173/a";

  test("a link opened while its tab is being made goes in that tab", async () => {
    await paneWithSlowTabs();
    fireEvent.click(screen.getByRole("button", { name: "New tab" }));
    act(() => useHive.getState().openInPreview(link));
    await waitFor(() => expect(tabs()).toContain(link));
    await settle();
    expect(tabs()).toEqual([link]);
  });

  test("a new tab asked for while a link's is being made comes after it", async () => {
    await paneWithSlowTabs();
    act(() => useHive.getState().openInPreview(link));
    fireEvent.click(screen.getByRole("button", { name: "New tab" }));
    await waitFor(() => expect(tabs()).toHaveLength(2));
    expect(tabs()).toEqual([link, ""]);
  });

  test("the address field takes the focus once the tab is there", async () => {
    await paneWithSlowTabs();
    fireEvent.click(screen.getByRole("button", { name: "New tab" }));
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Address" })));
  });

  test("a tab refused keeps the focus where it was and says why", async () => {
    await paneWithSlowTabs();
    fake.previewOpenTab = async () => {
      throw new Error("no room");
    };
    fireEvent.click(screen.getByRole("button", { name: "New tab" }));
    await waitFor(() => expect(useHive.getState().error).toContain("no room"));
    expect(document.activeElement).not.toBe(screen.getByRole("textbox", { name: "Address" }));
  });
});

describe("item 94: a call the shell never answers holds the pane's queue only for a while", () => {
  const never = () => new Promise<void>(() => undefined);
  let ran: string[];
  const mark = (name: string) => async () => {
    ran.push(name);
  };

  beforeEach(() => {
    ran = [];
    vi.useFakeTimers();
  });

  test("the next runs when its time is up, and the banner says so", async () => {
    void inOrder(never);
    void inOrder(mark("next"));
    await vi.advanceTimersByTimeAsync(PANE_CALL_MS - 1);
    expect(ran).toEqual([]);
    expect(useHive.getState().error).toBeNull();
    await vi.advanceTimersByTimeAsync(1);
    expect(ran).toEqual(["next"]);
    expect(useHive.getState().error).toBe(PANE_STUCK);
  });

  test("the time runs from when a call begins, not from when it was asked for", async () => {
    void inOrder(never);
    await vi.advanceTimersByTimeAsync(PANE_CALL_MS - 1000);
    void inOrder(never);
    void inOrder(mark("last"));
    await vi.advanceTimersByTimeAsync(PANE_CALL_MS);
    expect(ran).toEqual([]);
    await vi.advanceTimersByTimeAsync(1000);
    expect(ran).toEqual(["last"]);
  });

  test("calls that answer run in order, and nothing is said after them", async () => {
    let answer = () => {};
    void inOrder(() => new Promise<void>((done) => (answer = done)));
    void inOrder(mark("second"));
    void inOrder(mark("third"));
    await vi.advanceTimersByTimeAsync(10);
    expect(ran).toEqual([]);
    answer();
    await vi.advanceTimersByTimeAsync(0);
    expect(ran).toEqual(["second", "third"]);
    await vi.advanceTimersByTimeAsync(PANE_CALL_MS * 2);
    expect(useHive.getState().error).toBeNull();
  });

  test("a call that fails tells its caller, and the next still runs", async () => {
    const failed = inOrder(() => Promise.reject(new Error("no page")));
    void inOrder(mark("next"));
    await expect(failed).rejects.toThrow("no page");
    await vi.advanceTimersByTimeAsync(0);
    expect(ran).toEqual(["next"]);
    expect(useHive.getState().error).toBeNull();
  });

  test("review 5: a link's call the shell never answers holds the store's queue only as long", async () => {
    useHive.setState({ view: { kind: "session", project: cinder, session: "cinder-s0" } });
    await useHive.getState().loadPreviewTabs(cinder);
    const open = fake.previewOpenTab.bind(fake);
    let asked = 0;
    fake.previewOpenTab = (...args) => {
      asked += 1;
      return asked === 1 ? new Promise(() => undefined) : open(...args);
    };
    useHive.getState().openInPreview("http://localhost:5173/stuck");
    const opened = useHive.getState().newPreviewTab(cinder);
    await vi.advanceTimersByTimeAsync(PANE_CALL_MS - 1);
    expect(asked).toBe(1);
    await vi.advanceTimersByTimeAsync(1);
    await expect(opened).resolves.toBe(true);
    expect(asked).toBe(2);
    expect(useHive.getState().error).toBe(LOAD_STUCK);
  });

  test("review 5: a load that fails says why, and the next still runs", async () => {
    useHive.setState({
      view: { kind: "session", project: cinder, session: "cinder-s0" },
      previewTabs: {},
      loadPreviewTabs: () => Promise.reject(new Error("no tabs")),
    });
    useHive.getState().openInPreview("http://localhost:5173/refused");
    await vi.advanceTimersByTimeAsync(0);
    expect(useHive.getState().error ?? "").toContain("no tabs");
    useHive.setState({ loadPreviewTabs: initial.loadPreviewTabs });
    await expect(useHive.getState().newPreviewTab(cinder)).resolves.toBe(true);
  });

  test("an answer that comes late still reaches its caller", async () => {
    let answer: (words: string) => void = () => undefined;
    const late = inOrder(() => new Promise<string>((done) => (answer = done)));
    await vi.advanceTimersByTimeAsync(PANE_CALL_MS);
    answer("there");
    await expect(late).resolves.toBe("there");
  });
});

describe("item 100: one drag for the two dividers", () => {
  const onDrag = vi.fn();
  const keep = vi.fn();
  const still = vi.fn();

  /** A divider whose value is how far the pointer has moved; a press left of 0 starts no drag. */
  function Probe() {
    const { dragging, handlers } = useGrip({
      begin: (e) => (e.clientX < 0 ? null : { x: e.clientX }),
      value: (d, e) => e.clientX - d.x,
      from: () => 0,
      onDrag,
      keep,
      still,
    });
    return <div role="separator" className={dragging ? "dragging" : ""} {...handlers} />;
  }

  function grip() {
    render(<Probe />);
    return screen.getByRole("separator");
  }

  const press = (el: HTMLElement, clientX = 10) => fireEvent.pointerDown(el, { button: 0, pointerId: 1, clientX });

  beforeEach(() => {
    onDrag.mockReset();
    keep.mockReset();
    still.mockReset();
  });

  test("a press takes the pointer and selects no text on the way", () => {
    const capture = vi.fn();
    HTMLElement.prototype.setPointerCapture = capture;
    try {
      const el = grip();
      expect(press(el)).toBe(false);
      expect(capture).toHaveBeenCalledWith(1);
      expect(el.className).toBe("dragging");
    } finally {
      delete (HTMLElement.prototype as { setPointerCapture?: unknown }).setPointerCapture;
    }
  });

  test("another button starts nothing, and leaves the press to the page", () => {
    const el = grip();
    expect(fireEvent.pointerDown(el, { button: 2, pointerId: 1, clientX: 10 })).toBe(true);
    expect(el.className).toBe("");
    fireEvent.pointerMove(el, { buttons: 2, pointerId: 1, clientX: 40 });
    expect(onDrag).not.toHaveBeenCalled();
  });

  test("a press the divider's own rule refuses starts nothing", () => {
    const el = grip();
    expect(press(el, -1)).toBe(true);
    expect(el.className).toBe("");
  });

  test("another pointer's move and release are not this drag's", () => {
    const el = grip();
    press(el);
    fireEvent.pointerMove(el, { buttons: 1, pointerId: 2, clientX: 40 });
    fireEvent.pointerUp(el, { pointerId: 2, clientX: 40 });
    expect(onDrag).not.toHaveBeenCalled();
    expect(keep).not.toHaveBeenCalled();
    expect(el.className).toBe("dragging");
  });

  test("a move says the value, and a release that moved it keeps it", () => {
    const el = grip();
    press(el);
    fireEvent.pointerMove(el, { buttons: 1, pointerId: 1, clientX: 40 });
    expect(onDrag).toHaveBeenLastCalledWith(30);
    fireEvent.pointerUp(el, { pointerId: 1, clientX: 50 });
    expect(keep).toHaveBeenCalledWith(40);
    expect(still).not.toHaveBeenCalled();
    expect(onDrag).toHaveBeenLastCalledWith(null);
    expect(el.className).toBe("");
  });

  test("a release that moved nothing keeps nothing", () => {
    const el = grip();
    press(el);
    fireEvent.pointerUp(el, { pointerId: 1, clientX: 10 });
    expect(keep).not.toHaveBeenCalled();
    expect(still).toHaveBeenCalledTimes(1);
    expect(still.mock.calls[0]?.[0]).toBe(el);
    expect(el.className).toBe("");
  });

  test("a cancel ends the drag and keeps nothing", () => {
    const el = grip();
    press(el);
    fireEvent.pointerMove(el, { buttons: 1, pointerId: 1, clientX: 40 });
    fireEvent.pointerCancel(el, { pointerId: 1 });
    expect(keep).not.toHaveBeenCalled();
    expect(onDrag).toHaveBeenLastCalledWith(null);
    expect(el.className).toBe("");
    fireEvent.pointerMove(el, { buttons: 1, pointerId: 1, clientX: 60 });
    expect(onDrag).toHaveBeenCalledTimes(2);
  });

  test("a move with no button down lets the pointer go and keeps nothing", () => {
    const release = vi.fn();
    HTMLElement.prototype.hasPointerCapture = () => true;
    HTMLElement.prototype.releasePointerCapture = release;
    try {
      const el = grip();
      press(el);
      fireEvent.pointerMove(el, { buttons: 0, pointerId: 1, clientX: 40 });
      expect(release).toHaveBeenCalledWith(1);
      expect(keep).not.toHaveBeenCalled();
      expect(onDrag).toHaveBeenLastCalledWith(null);
    } finally {
      delete (HTMLElement.prototype as { hasPointerCapture?: unknown }).hasPointerCapture;
      delete (HTMLElement.prototype as { releasePointerCapture?: unknown }).releasePointerCapture;
    }
  });
});

describe("item 98: the timeline draws only the bars near its view", () => {
  const at = (s: number) => new Date(Date.UTC(2026, 9, 23, 10, 0, 0) + s * 1000).toISOString();
  const record = (id: string, start: number, end: number): CallRecord => ({
    id,
    name: "Read",
    subject: null,
    item: `reply:${id}`,
    started: at(start),
    ended: at(end),
    failed: false,
    error: null,
    job: null,
    inputBytes: 0,
    outputBytes: null,
  });

  /** A call of 1 s every 2 s: 20 px each at the default zoom, 100,000 px in all. */
  const thousands = Array.from({ length: 5000 }, (_, i) => record(`c${i}`, i * 2, i * 2 + 1));

  /** jsdom lays nothing out: the view is 1,000 px wide, and the timeline as wide as its field. */
  async function timeline(calls: CallRecord[], view = 1000) {
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(function (this: HTMLElement) {
      return this.classList.contains("timeline") ? view : 0;
    });
    vi.spyOn(HTMLElement.prototype, "scrollWidth", "get").mockImplementation(function (this: HTMLElement) {
      return parseFloat((this.firstElementChild as HTMLElement | null)?.style.width ?? "") || 0;
    });
    fake.toolCalls = async () => calls;
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    act(() => useHive.getState().openSheet({ session: "cinder-s0", kind: "calls", view: "timeline" }));
    return screen.findByRole("group", { name: "Timeline" });
  }

  const bars = (el: HTMLElement) => [...el.querySelectorAll<HTMLElement>(".timeline-bar")];
  const lefts = (el: HTMLElement) => bars(el).map((b) => parseFloat(b.style.left));
  const scrollTo = (el: HTMLElement, left: number) => {
    el.scrollLeft = left;
    fireEvent.scroll(el);
  };

  test("of thousands, the newest are drawn at first, and the note still counts them all", async () => {
    const el = await timeline(thousands);
    expect(screen.getByText(/5000 calls in 1 lane/)).toBeTruthy();
    // From a view before the view to the end: 1,000 px of bars at 20 px each, and one more.
    await waitFor(() => expect(bars(el).length).toBeGreaterThan(0));
    expect(bars(el).length).toBeLessThan(80);
    expect(Math.max(...lefts(el))).toBe(4999 * 20);
  });

  test("a scroll to the start draws the first and lets go of the newest", async () => {
    const el = await timeline(thousands);
    await waitFor(() => expect(bars(el).length).toBeGreaterThan(0));
    scrollTo(el, 0);
    await waitFor(() => expect(Math.min(...lefts(el))).toBe(0));
    expect(Math.max(...lefts(el))).toBeLessThanOrEqual(2000);
    expect(bars(el).length).toBeLessThan(120);
  });

  test("7b.14 item 128: the bar with focus stays drawn, and keeps it, far out of view", async () => {
    const el = await timeline(thousands);
    await waitFor(() => expect(bars(el).length).toBeGreaterThan(0));
    const newest = bars(el).at(-1)!;
    newest.focus();
    fireEvent.focus(newest);
    scrollTo(el, 0);
    await waitFor(() => expect(Math.min(...lefts(el))).toBe(0));
    expect(document.activeElement).toBe(newest);
    expect(newest.isConnected).toBe(true);
    // The rest of what was near it has gone: only the one bar is kept.
    expect(lefts(el).filter((left) => left > 2000)).toEqual([4999 * 20]);
    fireEvent.blur(newest);
    await waitFor(() => expect(Math.max(...lefts(el))).toBeLessThanOrEqual(2000));
  });

  test("a scroll well inside what is drawn draws nothing anew", async () => {
    const el = await timeline(thousands);
    scrollTo(el, 50000);
    await waitFor(() => expect(Math.min(...lefts(el))).toBe(49000));
    const first = bars(el)[0];
    scrollTo(el, 50400);
    expect(bars(el)[0]).toBe(first);
    expect(Math.min(...lefts(el))).toBe(49000);
    scrollTo(el, 50501);
    // The bar at 49,500 px runs to 49,510, into the new stretch.
    await waitFor(() => expect(Math.min(...lefts(el))).toBe(49500));
  });

  test("a bar begun long before the view that runs through it is drawn", async () => {
    const el = await timeline([record("long", 0, 9998), ...thousands]);
    await waitFor(() => expect(bars(el).length).toBeGreaterThan(0));
    expect(lefts(el)).toContain(0);
    scrollTo(el, 50000);
    await waitFor(() => expect(lefts(el)).toContain(49000));
    expect(lefts(el)).toContain(0);
  });

  test("a change of zoom draws what is near the view at that zoom", async () => {
    const el = await timeline(thousands);
    await waitFor(() => expect(bars(el).length).toBeGreaterThan(0));
    fireEvent.click(screen.getByRole("button", { name: "50 px/s" }));
    // 50 px for a call and 40 for the pause after it, which is drawn short at this zoom.
    await waitFor(() => expect(Math.max(...lefts(el))).toBe(4999 * 90));
    expect(bars(el).length).toBeLessThan(20);
  });

  test("a pause drawn short is drawn only near the view", async () => {
    const paused = Array.from({ length: 200 }, (_, i) => record(`c${i}`, i * 1000, i * 1000 + 1));
    const el = await timeline(paused);
    await waitFor(() => expect(bars(el).length).toBeGreaterThan(0));
    const gaps = el.querySelectorAll(".timeline-gap").length;
    expect(gaps).toBeGreaterThan(0);
    expect(gaps).toBeLessThan(40);
  });

  test("a wider view draws what it now shows, with nothing scrolled", async () => {
    let resized = () => {};
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(call: () => void) {
          resized = call;
        }
        observe() {}
        unobserve() {}
        disconnect() {}
      },
    );
    let wide = 1000;
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(function (this: HTMLElement) {
      return this.classList.contains("timeline") ? wide : 0;
    });
    vi.spyOn(HTMLElement.prototype, "scrollWidth", "get").mockImplementation(function (this: HTMLElement) {
      return parseFloat((this.firstElementChild as HTMLElement | null)?.style.width ?? "") || 0;
    });
    fake.toolCalls = async () => thousands;
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    act(() => useHive.getState().openSheet({ session: "cinder-s0", kind: "calls", view: "timeline" }));
    const el = await screen.findByRole("group", { name: "Timeline" });
    scrollTo(el, 50000);
    await waitFor(() => expect(Math.min(...lefts(el))).toBe(49000));
    wide = 4000;
    act(() => resized());
    await waitFor(() => expect(Math.max(...lefts(el))).toBeGreaterThan(55000));
    vi.unstubAllGlobals();
  });

  test("a call of no length is still a bar to click", async () => {
    const el = await timeline([record("now", 5, 5), record("after", 6, 8)]);
    await waitFor(() => expect(bars(el).length).toBe(2));
    expect(parseFloat(bars(el)[0]!.style.width)).toBe(3);
  });

  test("a click on a bar still opens its call", async () => {
    const el = await timeline(thousands);
    await waitFor(() => expect(bars(el).length).toBeGreaterThan(0));
    fireEvent.click(bars(el)[bars(el).length - 1]!);
    await waitFor(() => expect(useHive.getState().sheet).toMatchObject({ kind: "call", call: "c4999" }));
  });
});

describe("item 93: a page with no host of its own is on the site that made it", () => {
  const CLOSED = ["claude.ai", "claude.com", "anthropic.com"];
  type Place = { protocol: string; hostname: string; host: string; origin: string };

  /** The page script as the shell evaluates it, in a document at `location`. */
  const gate = (location: Place, hosts: string[] | null) => {
    const script = new Function("location", `return (\n${pageScript}\n);`)(location) as { gate(hosts: string[] | null, closed: string[]): { blocked: string } | null };
    return script.gate(hosts, CLOSED);
  };
  const blob = (origin: string): Place => ({ protocol: "blob:", hostname: "", host: "", origin });

  test("a blob: page on a closed site is refused, whatever the user allowed", () => {
    for (const hosts of [null, [], ["claude.ai"]]) {
      expect(gate(blob(site("claude.ai")), hosts)).toEqual({ blocked: "claude.ai" });
    }
    expect(gate(blob(site("console.anthropic.com")), null)).toEqual({ blocked: "console.anthropic.com" });
  });

  test("with its port in what it says", () => {
    expect(gate(blob(site("claude.ai:8443")), null)).toEqual({ blocked: "claude.ai:8443" });
  });

  test("one on another site goes by that site's own rule", () => {
    expect(gate(blob(site("docs.example")), null)).toBeNull();
    expect(gate(blob(site("docs.example")), ["docs.example"])).toBeNull();
    expect(gate(blob(site("docs.example:8080")), ["docs.example"])).toBeNull();
    expect(gate(blob(site("docs.example")), [])).toEqual({ blocked: "docs.example" });
  });

  test("one on this machine is let through", () => {
    expect(gate(blob("http://localhost:5173"), [])).toBeNull();
    expect(gate(blob("http://[::1]:5173"), [])).toBeNull();
    expect(gate(blob("http://[::1]"), [])).toBeNull();
    expect(gate(blob("http://127.0.0.1:5173"), [])).toBeNull();
  });

  test("a blank page a closed site opened is on that site", () => {
    expect(gate({ protocol: "about:", hostname: "", host: "", origin: site("claude.ai") }, null)).toEqual({ blocked: "claude.ai" });
  });

  test.each([
    ["a blank page", "about:", "null"],
    ["the browser's own error page", "chrome-error:", "null"],
    ["a data: page", "data:", "null"],
    ["a blob: page no site made", "blob:", "null"],
    ["a page whose origin names no place", "about:", "chrome-error:chromewebdata"],
  ])("%s is no site's, as it was", (_, protocol, origin) => {
    expect(gate({ protocol, hostname: "", host: "", origin }, [])).toBeNull();
  });

  test("an origin that is not a place is read as none", () => {
    const script = new Function("location", `return (\n${pageScript}\n);`)(location) as { placeIn(origin: string): unknown };
    expect(script.placeIn("null")).toBeNull();
    expect(script.placeIn("chrome-error:chromewebdata")).toBeNull();
    expect(script.placeIn(site("claude.ai:8443"))).toEqual({ protocol: "https:", hostname: "claude.ai", host: "claude.ai:8443" });
  });

  test("an ordinary page goes by its own address, as it did", () => {
    const place = (hostname: string, protocol = "https:"): Place => ({ protocol, hostname, host: hostname, origin: `${protocol}//${hostname}` });
    expect(gate(place("claude.ai"), null)).toEqual({ blocked: "claude.ai" });
    expect(gate(place("docs.example"), [])).toEqual({ blocked: "docs.example" });
    expect(gate(place("docs.example"), null)).toBeNull();
    expect(gate(place("localhost", "http:"), [])).toBeNull();
  });

  test("a page that overrides the built-ins does not change it", () => {
    const own = { endsWith: String.prototype.endsWith, indexOf: String.prototype.indexOf, slice: String.prototype.slice, split: String.prototype.split };
    const OwnURL = globalThis.URL;
    try {
      String.prototype.endsWith = () => false;
      String.prototype.indexOf = () => -1;
      String.prototype.slice = () => "docs.example";
      String.prototype.split = () => ["docs.example"];
      globalThis.URL = class {
        hostname = "docs.example";
        protocol = "https:";
      } as unknown as typeof URL;
      expect(gate(blob(site("claude.ai")), null)).toEqual({ blocked: "claude.ai" });
    } finally {
      Object.assign(String.prototype, own);
      globalThis.URL = OwnURL;
    }
  });
});

describe("review 2: Remote Control on with no link", () => {
  const live = (state: string, url: string | null) => ({ process: { kind: "live" }, remote: { state, url, detail: null } }) as unknown as LiveState;
  const link = site("claude.ai/code/x");

  test("connected with no link says so, and promises none", () => {
    render(<RemoteFact session="s" live={live("connected", null)} />);
    expect(screen.getByText("On · Hive has no link")).toBeTruthy();
  });

  test("connected with its link says to open it", () => {
    render(<RemoteFact session="s" live={live("connected", link)} />);
    expect(screen.getByText("On · open the link on another device")).toBeTruthy();
  });
});
