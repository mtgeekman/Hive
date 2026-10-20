// Phase 5b, the two items built after the review: the read-only view of a session live elsewhere
// follows its transcript, and the composer lists the session's slash commands.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { FOLLOW_EVERY_MS } from "./chat/ChatView";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const tile = (name: string) => screen.findByRole("button", { name: new RegExp(`^${name},`) });
const calls = (prefix: string) => fake.calls.filter((c) => c.startsWith(prefix));
const pause = (ms: number) => act(() => new Promise((r) => setTimeout(r, ms)));

async function open(project: string) {
  render(<App />);
  fireEvent.click(await tile(project));
  await screen.findByText("Reply 119");
}

describe("phase 5b additions: following a session live elsewhere", () => {
  test("its transcript is read every second while it is in view, and not once it is left", async () => {
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    await open("atlas");
    expect(await screen.findByText("Read only")).toBeDefined();
    await waitFor(() => expect(calls("followSession")).toEqual(["followSession atlas-s0"]), {
      timeout: FOLLOW_EVERY_MS * 2,
    });
    fireEvent.click(screen.getByRole("button", { name: /Back to the hive/ }));
    const after = calls("followSession").length;
    await pause(FOLLOW_EVERY_MS * 1.5);
    expect(calls("followSession")).toHaveLength(after);
  });

  test("nothing is read while Hive does not have focus", async () => {
    vi.spyOn(document, "hasFocus").mockReturnValue(false);
    await open("atlas");
    expect(await screen.findByText("Read only")).toBeDefined();
    await pause(FOLLOW_EVERY_MS * 1.5);
    expect(calls("followSession")).toEqual([]);
  });

  test("a session with no process elsewhere is not polled", async () => {
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    await open("cinder");
    await pause(FOLLOW_EVERY_MS * 1.5);
    expect(calls("followSession")).toEqual([]);
  });

  test("a session whose live status is unknown is followed too", async () => {
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    fake.live.unknown = true;
    await open("cinder");
    await waitFor(() => expect(calls("followSession")).toEqual(["followSession cinder-s0"]), {
      timeout: FOLLOW_EVERY_MS * 2,
    });
  });
});

describe("phase 5b additions: the composer's slash commands", () => {
  const message = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;
  const list = () => within(screen.getByRole("listbox", { name: "Slash commands" }));
  const options = () => list().getAllByRole("option").map((o) => o.textContent);
  const type = (text: string) => fireEvent.change(message(), { target: { value: text } });

  /** Opens cinder's newest session and focuses the composer, which starts its process. */
  async function ready() {
    await open("cinder");
    fireEvent.focus(message());
    await waitFor(() => expect(useHive.getState().live["cinder-s0"]?.info?.commands).toHaveLength(4));
  }

  test("a leading slash lists the session's commands, narrowed as you type", async () => {
    await ready();
    type("/");
    expect(screen.getByRole("listbox", { name: "Slash commands" })).toBeDefined();
    expect(options()).toEqual([
      "/compactCompact the conversation",
      "/contextShow what fills the context window",
      "/costShow the session's spend",
      "/review [pr]Review a pull request",
    ]);
    type("/rev");
    expect(options()).toEqual(["/review [pr]Review a pull request"]);
    type("/zzz");
    expect(screen.queryByRole("listbox")).toBeNull();
  });

  test("only a first word that starts with a slash lists them", async () => {
    await ready();
    type("fix /co");
    expect(screen.queryByRole("listbox")).toBeNull();
    type("/compact now");
    expect(screen.queryByRole("listbox")).toBeNull();
    type("/co");
    expect(screen.getByRole("listbox")).toBeDefined();
    fireEvent.blur(message());
    expect(screen.queryByRole("listbox")).toBeNull();
  });

  test("the arrows move the choice, and Enter completes it without sending", async () => {
    await ready();
    type("/co");
    // Ranked as Ctrl K ranks: equal matches, the shorter name first.
    expect(options()).toEqual([
      "/costShow the session's spend",
      "/compactCompact the conversation",
      "/contextShow what fills the context window",
    ]);
    const first = list().getAllByRole("option")[0]!;
    expect(first.getAttribute("aria-selected")).toBe("true");
    expect(message().getAttribute("aria-activedescendant")).toBe(first.id);
    fireEvent.keyDown(message(), { key: "ArrowDown" });
    const second = list().getAllByRole("option")[1]!;
    expect(second.getAttribute("aria-selected")).toBe("true");
    expect(message().getAttribute("aria-activedescendant")).toBe(second.id);
    fireEvent.keyDown(message(), { key: "ArrowUp" });
    fireEvent.keyDown(message(), { key: "ArrowUp" });
    // Wraps to the last.
    expect(list().getAllByRole("option").at(-1)!.getAttribute("aria-selected")).toBe("true");
    fireEvent.keyDown(message(), { key: "ArrowDown" });
    fireEvent.keyDown(message(), { key: "ArrowDown" });
    fireEvent.keyDown(message(), { key: "Enter" });
    expect(message().value).toBe("/compact ");
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(calls("send")).toEqual([]);
  });

  test("typing starts the choice at the top again", async () => {
    await ready();
    type("/");
    fireEvent.keyDown(message(), { key: "ArrowDown" });
    type("/c");
    expect(list().getAllByRole("option")[0]!.getAttribute("aria-selected")).toBe("true");
  });

  test("the choice is scrolled into view", async () => {
    const scrolled: Element[] = [];
    Element.prototype.scrollIntoView = function (this: Element) {
      scrolled.push(this);
    };
    try {
      await ready();
      type("/");
      fireEvent.keyDown(message(), { key: "ArrowDown" });
      expect(scrolled.at(-1)).toBe(list().getAllByRole("option")[1]);
    } finally {
      delete (Element.prototype as Partial<Element>).scrollIntoView;
    }
  });

  test("Tab completes; Enter on a whole command sends it", async () => {
    await ready();
    type("/rev");
    fireEvent.keyDown(message(), { key: "Tab" });
    expect(message().value).toBe("/review ");
    type("/compact");
    fireEvent.keyDown(message(), { key: "Enter" });
    await waitFor(() => expect(calls("send")).toEqual(["send cinder-s0 resume /compact"]));
  });

  test("a click completes the command", async () => {
    await ready();
    type("/");
    const cost = list().getByRole("option", { name: /^\/cost/ });
    // The press keeps the focus in the message, so the list stays for the click.
    expect(fireEvent.mouseDown(cost)).toBe(false);
    fireEvent.click(cost);
    expect(message().value).toBe("/cost ");
  });

  test("Esc closes the list and does nothing else, until the text changes", async () => {
    await ready();
    type("/co");
    fireEvent.keyDown(message(), { key: "Escape" });
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(useHive.getState().view.kind).toBe("session");
    type("/com");
    expect(options()).toEqual(["/compactCompact the conversation"]);
  });

  test("Esc on the list does not interrupt a working turn", async () => {
    await ready();
    type("go on");
    fireEvent.keyDown(message(), { key: "Enter" });
    await screen.findByRole("button", { name: "Stop" });
    type("/co");
    fireEvent.keyDown(message(), { key: "Escape" });
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(calls("interrupt")).toEqual([]);
    fireEvent.keyDown(message(), { key: "Escape" });
    await waitFor(() => expect(calls("interrupt")).toEqual(["interrupt cinder-s0"]));
  });

  test("no list before the process has said which commands it takes", async () => {
    await ready();
    const current = useHive.getState().live["cinder-s0"]!;
    act(() => fake.live.emitState({ ...current, revision: current.revision + 1, info: null }));
    await waitFor(() => expect(useHive.getState().live["cinder-s0"]?.info).toBeNull());
    type("/");
    expect(screen.queryByRole("listbox")).toBeNull();
  });
});
