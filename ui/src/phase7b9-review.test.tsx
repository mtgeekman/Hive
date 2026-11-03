// Phase 7b.9's code review: each test names the finding it pins.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { forgetComposers } from "./chat/Composer";
import { createFake, type Fake } from "./fake";
import type { LiveState } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const session = "cinder-s0";
const cinder = "E:\\dev\\cinder";

beforeEach(() => {
  useHive.setState(initial, true);
  forgetComposers();
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function open(project: "cinder" | "atlas") {
  render(<App />);
  fireEvent.click(await findTile(project));
  await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
}

const box = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Message" });
/** What a drop or a drag over carries: a link has no files. Whether the event was left uncancelled. */
const address = "https://mods.vintagestory.localhost/show/mod/1";
const reads = (type: string) => (type === "text/plain" || type === "text/uri-list" ? address : "");
const link = { dataTransfer: { files: [], types: ["text/uri-list", "text/plain"], getData: reads, dropEffect: "copy" } };

describe("finding 1: a drop nothing takes would navigate the window", () => {
  test("a link dropped on the composer's toolbar is cancelled", async () => {
    await open("cinder");
    expect(fireEvent.drop(screen.getByRole("combobox", { name: "Model" }), link)).toBe(false);
  });

  test("on a box that cannot take it, it is cancelled too", async () => {
    await open("atlas");
    expect(box().disabled).toBe(true);
    expect(fireEvent.drop(box(), link)).toBe(false);
  });

  test("on the box, it goes in as text and is cancelled all the same", async () => {
    await open("cinder");
    expect(fireEvent.drop(box(), link)).toBe(false);
    await waitFor(() => expect(box().value).toBe(address));
  });
});

describe("finding 2: a file that cannot be read", () => {
  test("says so, and the others in the drop attach", async () => {
    await open("cinder");
    const folder = new File([""], "src", { type: "" });
    folder.text = () => Promise.reject(new Error("NotFoundError"));
    const good = new File(["hello"], "note.txt", { type: "text/plain" });
    fireEvent.drop(box(), { dataTransfer: { files: [folder, good], types: ["Files"] } });
    expect((await screen.findByRole("list", { name: "Attachments" })).textContent).toContain("note.txt");
    expect(screen.getByText(/src could not be read/)).toBeDefined();
  });
});

describe("finding 3: a composer that cannot send", () => {
  const file = () => new File(["hello"], "note.txt", { type: "text/plain" });

  test("takes no dropped file, and shows it cannot land", async () => {
    await open("atlas");
    const dataTransfer = { files: [file()], types: ["Files"], dropEffect: "copy" };
    fireEvent.dragOver(box(), { dataTransfer });
    expect(dataTransfer.dropEffect).toBe("none");
    fireEvent.drop(box(), { dataTransfer });
    await act(async () => {
      await new Promise((r) => setTimeout(r, 20));
    });
    expect(screen.queryByRole("list", { name: "Attachments" })).toBeNull();
  });
});

describe("finding 4: two messages on their way", () => {
  const say = (change: Partial<LiveState>, revision: number) =>
    act(() => fake.live.emitState({ ...fake.live.liveState(session)!, ...change, revision }));

  async function asleep() {
    await open("cinder");
    await act(() => fake.live.warm({ session, cwd: cinder, start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
    say({ process: { kind: "asleep" } }, 100);
    await waitFor(() => expect(useHive.getState().live[session]?.process.kind).toBe("asleep"));
  }
  const send = async (text: string) => {
    fireEvent.change(box(), { target: { value: text } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(box().value).toBe(""));
  };

  test("a refusal gives both back, oldest first", async () => {
    await asleep();
    fake.send = () => Promise.resolve();
    await send("first");
    await send("second");
    say({ process: { kind: "asleep" }, refused: { kind: "elsewhere" } }, 1000);
    await waitFor(() => expect(box().value).toBe("first\n\nsecond"));
  });

  test("a second send refused outright still leaves the first to a later refusal", async () => {
    await asleep();
    fake.send = () => Promise.resolve();
    await send("first");
    fake.send = () => Promise.reject(new Error("no process"));
    fireEvent.change(box(), { target: { value: "second" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(useHive.getState().error).toContain("no process"));
    expect(box().value).toBe("second");
    // The user gives up on the second, and the first is still held for the refusal.
    fireEvent.change(box(), { target: { value: "" } });
    say({ process: { kind: "asleep" }, refused: { kind: "elsewhere" } }, 1000);
    await waitFor(() => expect(box().value).toBe("first"));
  });
});

describe("finding 7: the tab showing stays in view", () => {
  /** A ResizeObserver the test fires, by the element observed. */
  function observers() {
    const seen = new Map<Element, () => void>();
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(private readonly fire: () => void) {}
        observe(el: Element) {
          seen.set(el, this.fire);
        }
        unobserve() {}
        disconnect() {}
      },
    );
    return seen;
  }
  const strip = () => screen.getByRole("tablist", { name: "Sessions in this project" });
  const current = () => strip().querySelector(".tab.current");

  test("when the strip narrows", async () => {
    const seen = observers();
    const into = vi.fn();
    Element.prototype.scrollIntoView = into;
    await open("cinder");
    into.mockClear();
    act(() => seen.get(strip())!());
    expect(into.mock.instances).toContain(current());
  });

  test("when the tabs move around it", async () => {
    const into = vi.fn();
    Element.prototype.scrollIntoView = into;
    await open("cinder");
    into.mockClear();
    await act(() => useHive.getState().setSessionPins(cinder, ["cinder-s2"]));
    await waitFor(() => expect(into.mock.instances).toContain(current()));
  });
});

describe("finding 8: a drag whose release was never heard", () => {
  const rect = (left: number, width: number) => ({ left, right: left + width, width, top: 0, bottom: 800, height: 800, x: left, y: 0, toJSON: () => ({}) });

  test("the divider stops following the mouse, and keeps nothing", async () => {
    await open("atlas");
    fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    const section = screen.getByRole("region", { name: "Preview" });
    vi.spyOn(section, "getBoundingClientRect").mockReturnValue(rect(550, 450));
    vi.spyOn(section.previousElementSibling!, "getBoundingClientRect").mockReturnValue(rect(0, 550));
    vi.spyOn(section.parentElement!, "getBoundingClientRect").mockReturnValue(rect(0, 1000));
    const grip = screen.getByRole("separator", { name: "Preview width" });
    const share = () => section.style.getPropertyValue("--preview-width");
    fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientX: 550 });
    fireEvent.pointerMove(grip, { buttons: 1, pointerId: 1, clientX: 400 });
    expect(share()).toBe("60%");
    fireEvent.pointerMove(grip, { buttons: 0, pointerId: 1, clientX: 300 });
    expect(share()).toBe("45%");
    fireEvent.pointerMove(grip, { buttons: 0, pointerId: 1, clientX: 200 });
    expect(share()).toBe("45%");
    expect(fake.calls.filter((c) => c.startsWith("setPreviewWidth"))).toEqual([]);
  });

  test("the composer's grip does too", async () => {
    await open("cinder");
    const grip = screen.getByRole("separator", { name: "Message box height" });
    fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientY: 500 });
    fireEvent.pointerMove(grip, { buttons: 1, pointerId: 1, clientY: 400 });
    expect(box().style.height).toBe("100px");
    fireEvent.pointerMove(grip, { buttons: 0, pointerId: 1, clientY: 300 });
    expect(box().style.height).toBe("");
    expect(fake.calls.filter((c) => c.startsWith("setComposerHeight"))).toEqual([]);
  });
});

describe("finding 9: the changed file's open mark", () => {
  test("holds when the sheet's path has another casing", async () => {
    await open("cinder");
    const row = await screen.findByRole("button", { name: /: see its edits$/ });
    const path = useHive.getState().facts[session]!.files[0]!.path;
    act(() => useHive.getState().openSheet({ session, kind: "file", path: path.toUpperCase() }));
    await within(document.body).findByRole("region", { name: /^Edits to / });
    expect(row.className).toContain("open");
  });
});

describe("re-review RR1: a drag whose release was never heard lets go of the mouse", () => {
  /** A grip that holds a capture, as a real one does: `fireEvent` under jsdom has none. */
  function capturing(grip: HTMLElement) {
    const release = vi.fn();
    grip.setPointerCapture = vi.fn();
    grip.hasPointerCapture = () => true;
    grip.releasePointerCapture = release;
    return release;
  }

  test("the divider", async () => {
    await open("atlas");
    fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    const grip = screen.getByRole("separator", { name: "Preview width" });
    const release = capturing(grip);
    fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientX: 550 });
    fireEvent.pointerMove(grip, { buttons: 0, pointerId: 1, clientX: 300 });
    expect(release).toHaveBeenCalledWith(1);
  });

  test("the composer's grip", async () => {
    await open("cinder");
    const grip = screen.getByRole("separator", { name: "Message box height" });
    const release = capturing(grip);
    fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientY: 500 });
    fireEvent.pointerMove(grip, { buttons: 0, pointerId: 1, clientY: 300 });
    expect(release).toHaveBeenCalledWith(1);
  });
});

describe("re-review RR2: the strip scrolled by the wheel", () => {
  const strip = () => screen.getByRole("tablist", { name: "Sessions in this project" });
  const names = () => within(strip()).getAllByRole("tab").map((t) => t.textContent);
  /** Reverses the project's tabs, as activity elsewhere or the user's own send reorders them. */
  async function reorder() {
    const before = names();
    const shown = useHive.getState().overview!;
    act(() =>
      fake.emitOverview({
        ...shown,
        revision: shown.revision + 1,
        tiles: shown.tiles.map((t) => (t.name === "cinder" ? { ...t, sessions: [...t.sessions].reverse() } : t)),
      }),
    );
    await waitFor(() => expect(names()).not.toEqual(before));
  }

  test("stays put when the tabs reorder", async () => {
    const into = vi.fn();
    Element.prototype.scrollIntoView = into;
    await open("cinder");
    fireEvent.wheel(strip(), { deltaY: 100 });
    into.mockClear();
    await reorder();
    expect(into).not.toHaveBeenCalled();
  });

  test("third round: not wheeled, a reorder brings the tab showing back", async () => {
    const into = vi.fn();
    Element.prototype.scrollIntoView = into;
    await open("cinder");
    into.mockClear();
    await reorder();
    expect(into.mock.instances).toContain(strip().querySelector(".tab.current"));
  });

  test("third round: a change of tab ends the wheel's hold", async () => {
    const into = vi.fn();
    Element.prototype.scrollIntoView = into;
    await open("cinder");
    fireEvent.wheel(strip(), { deltaY: 100 });
    await act(() => useHive.getState().openSession(cinder, "cinder-s1"));
    await waitFor(() => expect(strip().querySelector(".tab.current")?.getAttribute("data-session")).toBe("cinder-s1"));
    into.mockClear();
    await reorder();
    expect(into.mock.instances).toContain(strip().querySelector(".tab.current"));
  });
});

describe("the user's check R.2: a dragged link carries a made-up file", () => {
  /** As Chromium on Windows gives it: the address, and the page as "<title>.download". */
  const dragged = () => ({
    dataTransfer: {
      files: [new File(["<html></html>"], "Vintage Story Mod DB.download")],
      types: ["text/uri-list", "text/plain", "Files"],
      getData: reads,
      dropEffect: "copy",
    },
  });
  const settle = () => act(() => new Promise((r) => setTimeout(r, 20)));

  test("on the box it goes in as text, not as an attachment", async () => {
    await open("cinder");
    expect(fireEvent.drop(box(), dragged())).toBe(false);
    await waitFor(() => expect(box().value).toBe(address));
    await settle();
    expect(screen.queryByRole("list", { name: "Attachments" })).toBeNull();
  });

  test("it goes where the box's cursor is, over what is selected", async () => {
    await open("cinder");
    fireEvent.change(box(), { target: { value: "see xx here" } });
    box().setSelectionRange(4, 6);
    fireEvent.drop(box(), dragged());
    await waitFor(() => expect(box().value).toBe(`see ${address} here`));
  });

  test("text selected in the chat goes in the same way", async () => {
    await open("cinder");
    const words = { files: [], types: ["text/plain"], getData: (type: string) => (type === "text/plain" ? "some words" : ""), dropEffect: "copy" };
    expect(fireEvent.drop(box(), { dataTransfer: words })).toBe(false);
    await waitFor(() => expect(box().value).toBe("some words"));
  });

  test("on the toolbar it is cancelled, and attaches nothing", async () => {
    await open("cinder");
    expect(fireEvent.drop(screen.getByRole("combobox", { name: "Model" }), dragged())).toBe(false);
    await settle();
    expect(screen.queryByRole("list", { name: "Attachments" })).toBeNull();
    expect(box().value).toBe("");
  });
});

describe("the user's check R.3: the word on a file that was not attached", () => {
  test("can be dismissed, and what did attach stays", async () => {
    await open("cinder");
    const folder = new File([""], "src", { type: "" });
    folder.text = () => Promise.reject(new Error("NotFoundError"));
    const good = new File(["hello"], "note.txt", { type: "text/plain" });
    fireEvent.drop(box(), { dataTransfer: { files: [folder, good], types: ["Files"] } });
    const word = (await screen.findByText(/src could not be read/)).closest(".composer-notice") as HTMLElement;
    fireEvent.click(within(word).getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByText(/src could not be read/)).toBeNull();
    expect(screen.getByRole("list", { name: "Attachments" }).textContent).toContain("note.txt");
  });
});

describe("third round: text dropped with Windows's line ends", () => {
  const words = (said: string) => ({
    dataTransfer: { files: [], types: ["text/plain"], getData: (type: string) => (type === "text/plain" ? said : ""), dropEffect: "copy" },
  });

  test("a second drop lands after the first", async () => {
    await open("cinder");
    fireEvent.drop(box(), words("one\r\ntwo"));
    await waitFor(() => expect(box().selectionStart).toBe(7));
    fireEvent.drop(box(), words("X"));
    await waitFor(() => expect(box().value).toBe("one\ntwoX"));
  });

  test("the cursor lands after what went in", async () => {
    await open("cinder");
    fireEvent.change(box(), { target: { value: "see  here" } });
    box().setSelectionRange(4, 4);
    fireEvent.drop(box(), words("a\r\nb\r\nc"));
    await waitFor(() => expect(box().value).toBe("see a\nb\nc here"));
    await waitFor(() => expect(box().selectionStart).toBe(9));
  });
});

describe("third round: an image dragged from a page", () => {
  const dragged = () => ({
    dataTransfer: {
      files: [new File(["x"], "photo.png", { type: "image/png" })],
      types: ["text/uri-list", "text/html", "Files"],
      getData: reads,
      dropEffect: "copy",
    },
  });

  test("attaches on the box, and its address stays out", async () => {
    await open("cinder");
    fireEvent.drop(box(), dragged());
    expect(await within(await screen.findByRole("list", { name: "Attachments" })).findByRole("img", { name: "photo.png" })).toBeDefined();
    expect(box().value).toBe("");
  });

  test("attaches on the toolbar", async () => {
    await open("cinder");
    fireEvent.drop(screen.getByRole("combobox", { name: "Model" }), dragged());
    expect(await within(await screen.findByRole("list", { name: "Attachments" })).findByRole("img", { name: "photo.png" })).toBeDefined();
  });
});

describe("third round: the drag's first moment over an element", () => {
  test("is cancelled on the composer's toolbar", async () => {
    await open("cinder");
    expect(fireEvent.dragEnter(screen.getByRole("combobox", { name: "Model" }), link)).toBe(false);
  });

  test("is cancelled outside the composer", async () => {
    await open("cinder");
    expect(fireEvent.dragEnter(document.body, link)).toBe(false);
  });
});
