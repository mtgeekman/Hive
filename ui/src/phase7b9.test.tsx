// Phase 7b.9: the ninth batch from daily use. Each block names its item.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import chatCss from "./chat/chat.css?raw";
import { forgetComposers } from "./chat/Composer";
import { samePath } from "./chat/format";
import { createFake, type Fake } from "./fake";
import type { LiveState } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const session = "cinder-s0";

beforeEach(() => {
  useHive.setState(initial, true);
  forgetComposers();
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

async function openCinder() {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
}

const box = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Message" });

describe("item 54: a refused resume does not lose the message", () => {
  const away = async () => {
    fireEvent.click(screen.getByRole("tab", { name: /cinder session 2/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s1" }));
  };
  const back = async () => {
    fireEvent.click(screen.getByRole("tab", { name: /cinder session 1/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session }));
  };
  const say = (change: Partial<LiveState>, revision: number) =>
    act(() => fake.live.emitState({ ...fake.live.liveState(session)!, ...change, revision }));
  /** The engine's later word on a send it answered: a resume it refused. */
  const refuse = () => say({ process: { kind: "asleep" }, refused: { kind: "elsewhere" } }, 1000);

  /** Cinder's session asleep, with a state the store holds, and a send the engine only answers. */
  async function asleep() {
    await openCinder();
    await act(() => fake.live.warm({ session, cwd: "E:\\dev\\cinder", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
    say({ process: { kind: "asleep" } }, 100);
    await waitFor(() => expect(useHive.getState().live[session]?.process.kind).toBe("asleep"));
    fake.send = () => Promise.resolve();
  }

  /** Sends a message with a file dropped on the composer; the box empties. */
  async function sendWithFile() {
    const file = new File(["some text"], "shot.txt", { type: "text/plain" });
    fireEvent.drop(box().closest(".composer-area")!, { dataTransfer: { files: [file], types: ["Files"] } });
    await screen.findByRole("list", { name: "Attachments" });
    fireEvent.change(box(), { target: { value: "on my way" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(box().value).toBe(""));
  }

  test("refused after the user left, the message and its file are back on their return", async () => {
    await asleep();
    await sendWithFile();
    await away();
    refuse();
    await back();
    await waitFor(() => expect(box().value).toBe("on my way"));
    expect(screen.getByRole("list", { name: "Attachments" }).textContent).toContain("shot.txt");
  });

  test("refused with the user there, the message is back at once", async () => {
    await asleep();
    await sendWithFile();
    refuse();
    await waitFor(() => expect(box().value).toBe("on my way"));
  });

  test("refused before the send answers, the send's end does not clear it", async () => {
    await asleep();
    let answer = () => {};
    fake.send = () => new Promise((yes) => (answer = yes));
    fireEvent.change(box(), { target: { value: "on my way" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    refuse();
    await act(async () => answer());
    await waitFor(() => expect(box().value).toBe("on my way"));
  });

  test("a process that ran it while the user was away keeps it from coming back", async () => {
    await asleep();
    await sendWithFile();
    await away();
    say({ process: { kind: "live", pid: 1, sinceMs: 0 } }, 200);
    say({ process: { kind: "asleep" }, refused: { kind: "elsewhere" } }, 201);
    await back();
    await waitFor(() => expect(useHive.getState().live[session]?.refused).not.toBeNull());
    expect(box().value).toBe("");
  });

  test("a refusal older than the message does not give it back", async () => {
    await asleep();
    say({ process: { kind: "asleep" }, refused: { kind: "elsewhere" } }, 150);
    await waitFor(() => expect(useHive.getState().live[session]?.refused).not.toBeNull());
    // The send answers before the state that clears the old refusal arrives.
    await sendWithFile();
    expect(box().value).toBe("");
  });
});

describe("item 55: a typed /model is kept for the next start", () => {
  const liveNow = async () => {
    await openCinder();
    act(() => void fake.live.warm({ session, cwd: "E:\\dev\\cinder", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
    await waitFor(() => expect(useHive.getState().live[session]?.process.kind).toBe("live"));
  };

  test("it becomes the session's choice, with no pick made before", async () => {
    await liveNow();
    act(() => fake.live.emitState({ ...fake.live.liveState(session)!, typedModel: "claude-sonnet-5", revision: 1000 }));
    await waitFor(() => expect(useHive.getState().choices[session]?.model).toBe("claude-sonnet-5"));
  });

  test("it replaces a pick, and the picker shows a model its list does not name", async () => {
    await liveNow();
    act(() => useHive.getState().setModel(session, "opus"));
    act(() => fake.live.emitState({ ...fake.live.liveState(session)!, typedModel: "claude-sonnet-5", revision: 1000 }));
    await waitFor(() => expect(useHive.getState().choices[session]?.model).toBe("claude-sonnet-5"));
    const picker = screen.getByRole<HTMLSelectElement>("combobox", { name: "Model" });
    expect(picker.value).toBe("claude-sonnet-5");
    expect(within(picker).getByRole("option", { name: "claude-sonnet-5" })).toBeTruthy();
  });

  test("a pick after it stands while the same typed model is still reported", async () => {
    await liveNow();
    act(() => fake.live.emitState({ ...fake.live.liveState(session)!, typedModel: "claude-sonnet-5", revision: 1000 }));
    await waitFor(() => expect(useHive.getState().choices[session]?.model).toBe("claude-sonnet-5"));
    act(() => useHive.getState().setModel(session, "opus"));
    act(() => fake.live.emitState({ ...fake.live.liveState(session)!, typedModel: "claude-sonnet-5", revision: 1001 }));
    expect(useHive.getState().choices[session]?.model).toBe("opus");
  });
});

describe("item 56: one file under two casings", () => {
  test("two paths are the same file as Windows compares them, as in core", () => {
    expect(samePath("E:\\p\\src\\A.rs", "e:/p/SRC/a.rs")).toBe(true);
    expect(samePath("E:\\p\\a.rs", "E:\\p\\a.rst")).toBe(false);
  });
});

describe("item 57: the session tab strip", () => {
  const strip = () => screen.getByRole("tablist", { name: "Sessions in this project" });

  test("it hides its scrollbar", () => {
    const rule = /\.tabs \{[^}]*\}/.exec(chatCss)![0];
    expect(rule).toContain("scrollbar-width: none");
  });

  test("the wheel scrolls it sideways", async () => {
    await openCinder();
    fireEvent.wheel(strip(), { deltaY: 120 });
    expect(strip().scrollLeft).toBe(120);
  });

  test("the tab showing is brought into view when it changes", async () => {
    const into = vi.fn();
    Element.prototype.scrollIntoView = into;
    await openCinder();
    into.mockClear();
    const other = within(strip()).getByRole("tab", { name: /cinder session 2/ });
    fireEvent.click(other);
    await waitFor(() => expect(into.mock.instances).toContain(other));
    expect(into).toHaveBeenCalledWith({ block: "nearest", inline: "nearest" });
  });
});

describe("item 59: Open from a file's edits", () => {
  async function callFromEdits() {
    await openCinder();
    fireEvent.click(await screen.findByRole("button", { name: /: see its edits$/ }));
    const edits = await screen.findByRole("region", { name: /^Edits to / });
    const path = useHive.getState().facts[session]!.files[0]!.path;
    fireEvent.click(within(edits).getAllByRole("button", { name: /in the inspector$/ })[0]!);
    return { path, call: await screen.findByRole("region", { name: /^Tool call / }) };
  }

  test("Back returns to that file's edits", async () => {
    const { path, call } = await callFromEdits();
    fireEvent.click(within(call).getByRole("button", { name: "Back to the edits" }));
    expect(useHive.getState().sheet).toEqual({ session, kind: "file", path });
    await screen.findByRole("region", { name: /^Edits to / });
  });

  test("a call opened from the chat has no such Back", async () => {
    await openCinder();
    const open = (await screen.findAllByRole("button", { name: /in the inspector$/ }))[0]!;
    fireEvent.click(open);
    const call = await screen.findByRole("region", { name: /^Tool call / });
    expect(within(call).queryByRole("button", { name: "Back to the edits" })).toBeNull();
  });
});

describe("item 53: a file dropped outside the composer", () => {
  const dropped = (target: Element, type: "dragOver" | "drop") => {
    const dataTransfer = { files: [new File(["x"], "x.txt")], types: ["Files"], dropEffect: "copy" };
    const kept = fireEvent[type](target, { dataTransfer });
    return { prevented: !kept, effect: dataTransfer.dropEffect };
  };

  test("does not take the window to it, and says it cannot land", async () => {
    await openCinder();
    const elsewhere = screen.getByRole("tablist", { name: "Sessions in this project" });
    expect(dropped(elsewhere, "dragOver")).toEqual({ prevented: true, effect: "none" });
    expect(dropped(elsewhere, "drop").prevented).toBe(true);
    expect(screen.queryByRole("list", { name: "Attachments" })).toBeNull();
  });

  test("on the composer it can land, and it attaches", async () => {
    await openCinder();
    expect(dropped(box(), "dragOver")).toEqual({ prevented: true, effect: "copy" });
    dropped(box(), "drop");
    expect((await screen.findByRole("list", { name: "Attachments" })).textContent).toContain("x.txt");
  });
});

describe("item 58: the banner's notice", () => {
  test("Dismiss asks core to clear that notice, by its text", async () => {
    fake.state = { ...fake.state, layoutNotice: "The layout file could not be read, so it was set aside." };
    render(<App />);
    const banner = (await screen.findByText(/could not be read/)).closest(".banner") as HTMLElement;
    fireEvent.click(within(banner).getByRole("button", { name: "Dismiss" }));
    await waitFor(() => expect(screen.queryByText(/could not be read/)).toBeNull());
    expect(fake.calls).toContain("dismissNotice The layout file could not be read, so it was set aside.");
  });
});

describe("item 61: the preview pane's divider", () => {
  const rect = (left: number, width: number) => ({ left, right: left + width, width, top: 0, bottom: 800, height: 800, x: left, y: 0, toJSON: () => ({}) });
  const widths = () => fake.calls.filter((c) => c.startsWith("setPreviewWidth"));

  /** A 1000 px chat: the conversation from 0, the pane from 550. */
  async function pane() {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    const section = screen.getByRole("region", { name: "Preview" });
    vi.spyOn(section, "getBoundingClientRect").mockReturnValue(rect(550, 450));
    vi.spyOn(section.previousElementSibling!, "getBoundingClientRect").mockReturnValue(rect(0, 550));
    vi.spyOn(section.parentElement!, "getBoundingClientRect").mockReturnValue(rect(0, 1000));
    return { section, grip: screen.getByRole("separator", { name: "Preview width" }) };
  }
  const dragTo = (grip: HTMLElement, x: number) => {
    fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientX: 550 });
    fireEvent.pointerMove(grip, { buttons: 1, pointerId: 1, clientX: x });
  };
  const share = (section: HTMLElement) => section.style.getPropertyValue("--preview-width");

  test("opens at 45%", async () => {
    const { section } = await pane();
    expect(share(section)).toBe("45%");
  });

  test("a drag moves the pane as it goes, and keeps the width at its end", async () => {
    const { section, grip } = await pane();
    dragTo(grip, 400);
    expect(share(section)).toBe("60%");
    expect(widths()).toEqual([]);
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: 400 });
    expect(widths()).toEqual(["setPreviewWidth 600"]);
    await waitFor(() => expect(fake.settingsState.previewWidth).toBe(600));
    expect(share(section)).toBe("60%");
  });

  test("the conversation keeps 360 px and the pane 320 px", async () => {
    const { grip } = await pane();
    dragTo(grip, 100);
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: 100 });
    expect(widths()).toEqual(["setPreviewWidth 640"]);
    dragTo(grip, 950);
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: 950 });
    expect(widths()).toEqual(["setPreviewWidth 640", "setPreviewWidth 320"]);
  });

  test("a click keeps nothing, a double click puts the default back", async () => {
    fake.settingsState = { ...fake.settingsState, previewWidth: 450 };
    const { grip } = await pane();
    dragTo(grip, 550);
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: 550 });
    expect(widths()).toEqual([]);
    fireEvent.doubleClick(grip);
    expect(widths()).toEqual(["setPreviewWidth null"]);
  });

  test("Left and Right move it from the keyboard", async () => {
    const { section, grip } = await pane();
    fireEvent.keyDown(grip, { key: "ArrowLeft" });
    expect(widths()).toEqual(["setPreviewWidth 470"]);
    await waitFor(() => expect(fake.settingsState.previewWidth).toBe(470));
    vi.spyOn(section, "getBoundingClientRect").mockReturnValue(rect(530, 470));
    fireEvent.keyDown(grip, { key: "ArrowRight" });
    expect(widths()).toEqual(["setPreviewWidth 470", "setPreviewWidth 450"]);
  });

  test("the keys step from the width drawn, not a share the window has no room for", async () => {
    const { section, grip } = await pane();
    vi.spyOn(section, "getBoundingClientRect").mockReturnValue(rect(653, 347));
    fireEvent.keyDown(grip, { key: "ArrowRight" });
    expect(widths()).toEqual(["setPreviewWidth 327"]);
  });

  test("a click off the pane's exact edge moves nothing, and a drag goes by how far it moved", async () => {
    const { section, grip } = await pane();
    fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientX: 546 });
    fireEvent.pointerMove(grip, { buttons: 1, pointerId: 1, clientX: 546 });
    expect(share(section)).toBe("45%");
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: 546 });
    expect(widths()).toEqual([]);
    fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientX: 546 });
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: 446 });
    expect(widths()).toEqual(["setPreviewWidth 550"]);
  });

  test("a plain click takes the focus for the arrow keys; a drag leaves it where it was", async () => {
    const { section, grip } = await pane();
    const field = within(section).getByRole("textbox", { name: "Address" });
    field.focus();
    dragTo(grip, 400);
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: 400 });
    expect(document.activeElement).toBe(field);
    dragTo(grip, 550);
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: 550 });
    expect(document.activeElement).toBe(grip);
  });

  test("the stylesheet lets only the pane give way", () => {
    // Every side pane's rule since 7b.36 (`.side-pane`), the preview's included.
    expect(/\.side-pane \{[^}]*flex: 0 1 max\(var\(--preview-min\), var\(--preview-width\)\)/.test(chatCss)).toBe(true);
    expect(/\.chat-view:has\(\.preview\) \.chat-main \{[^}]*min-width: var\(--chat-min\)/.test(chatCss)).toBe(true);
    // The right panel keeps its width, so the divider follows the pointer, and folded it stays a strip.
    expect(/\.chat-view:has\(\.preview\) \.right-panel:not\(\.folded\) \{[^}]*flex: 0 0 320px/.test(chatCss)).toBe(true);
  });

  test("the divider lies over the sheet, whose side of the pane's edge it is on", () => {
    const layer = (rule: string) => Number(new RegExp(`${rule} \\{[^}]*z-index: (\\d+)`).exec(chatCss)![1]);
    expect(layer("\\.preview-grip")).toBeGreaterThan(layer("\\.sheet"));
  });
});
