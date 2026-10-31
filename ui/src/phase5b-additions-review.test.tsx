// Phase 5b, the review of the two items built after the third round (the follow of a session live
// elsewhere, and the composer's slash commands): its findings, A1 to A6. A3's draft scenario was
// refuted (a draft never has whereabouts, so it is never followed). B1 and B2 are the re-review's
// points on those fixes (the third round).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { FOLLOW_EVERY_MS } from "./chat/ChatView";
import { createFake, type Fake } from "./fake";
import type { CommandChoice } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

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

const tile = findTile;
const calls = (prefix: string) => fake.calls.filter((c) => c.startsWith(prefix));
const pause = (ms: number) => act(() => new Promise((r) => setTimeout(r, ms)));
const message = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;
const list = () => within(screen.getByRole("listbox", { name: "Slash commands" }));
const type = (text: string) => fireEvent.change(message(), { target: { value: text } });

async function open(project: string) {
  render(<App />);
  fireEvent.click(await tile(project));
  await screen.findByText("Reply 119");
}

/** Opens cinder's newest session and focuses the composer, which starts its process. */
async function ready() {
  await open("cinder");
  fireEvent.focus(message());
  await waitFor(() => expect(useHive.getState().live["cinder-s0"]?.info?.commands).toHaveLength(4));
}

describe("A1", () => {
  test("A1: a list Esc closed opens again for the same text later", async () => {
    await ready();
    type("/");
    fireEvent.keyDown(message(), { key: "Escape" });
    expect(screen.queryByRole("listbox")).toBeNull();
    type("hello");
    type("/");
    expect(screen.getByRole("listbox", { name: "Slash commands" })).toBeDefined();
  });
});

describe("A2", () => {
  test("A2: the list scrolls to the choice when it moves, not on every render", async () => {
    const scrolled: Element[] = [];
    Element.prototype.scrollIntoView = function (this: Element) {
      scrolled.push(this);
    };
    try {
      await ready();
      type("/");
      const before = scrolled.length;
      const current = useHive.getState().live["cinder-s0"]!;
      act(() => fake.live.emitState({ ...current, revision: current.revision + 1, spendUsd: 0.5 }));
      await waitFor(() => expect(useHive.getState().live["cinder-s0"]?.spendUsd).toBe(0.5));
      expect(scrolled).toHaveLength(before);
      fireEvent.keyDown(message(), { key: "ArrowDown" });
      expect(scrolled.at(-1)).toBe(list().getAllByRole("option")[1]);
    } finally {
      delete (Element.prototype as Partial<Element>).scrollIntoView;
    }
  });
});

describe("A3", () => {
  test("A3: a session Hive runs is followed on the engine's hints, not polled too", async () => {
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    fake.live.unknown = true;
    await open("cinder");
    // Live status unknown: Hive runs it only once the user resumes it anyway.
    act(() => void useHive.getState().send("cinder-s0", "go on", [], true));
    await waitFor(() => expect(useHive.getState().live["cinder-s0"]?.process.kind).toBe("live"));
    const before = calls("followSession").length;
    await pause(FOLLOW_EVERY_MS * 1.5);
    expect(calls("followSession")).toHaveLength(before);
  });

  test("A3: once Hive's process for it has ended, it is polled again", async () => {
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    fake.live.unknown = true;
    await open("cinder");
    act(() => void useHive.getState().send("cinder-s0", "go on", [], true));
    await waitFor(() => expect(useHive.getState().live["cinder-s0"]?.process.kind).toBe("live"));
    const current = useHive.getState().live["cinder-s0"]!;
    act(() =>
      fake.live.emitState({ ...current, revision: current.revision + 1, process: { kind: "asleep" }, turn: { kind: "idle" } }),
    );
    await waitFor(() => expect(useHive.getState().live["cinder-s0"]?.process.kind).toBe("asleep"));
    const before = calls("followSession").length;
    await waitFor(() => expect(calls("followSession").length).toBeGreaterThan(before), {
      timeout: FOLLOW_EVERY_MS * 2,
    });
  });
});

describe("A4", () => {
  test("A4: a follow still running is not asked for again", async () => {
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    fake.followSession = (session: string) => {
      fake.calls.push(`followSession ${session}`);
      return new Promise<void>(() => {});
    };
    await open("atlas");
    await pause(FOLLOW_EVERY_MS * 2.6);
    expect(calls("followSession")).toEqual(["followSession atlas-s0"]);
  });

  test("A4: the next read is asked for once the last has answered", async () => {
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    await open("atlas");
    await pause(FOLLOW_EVERY_MS * 2.6);
    expect(calls("followSession")).toEqual(["followSession atlas-s0", "followSession atlas-s0"]);
  });
});

describe("A5", () => {
  test("A5: Enter sends a slash word the list only loosely matches", async () => {
    await ready();
    type("/view");
    expect(list().getAllByRole("option").map((o) => o.textContent)).toEqual(["/review [pr]Review a pull request"]);
    fireEvent.keyDown(message(), { key: "Enter" });
    await waitFor(() => expect(calls("send")).toEqual(["send cinder-s0 resume /view"]));
  });

  test("A5: Enter completes a choice the arrows made", async () => {
    await ready();
    type("/view");
    fireEvent.keyDown(message(), { key: "ArrowDown" });
    fireEvent.keyDown(message(), { key: "Enter" });
    expect(message().value).toBe("/review ");
    expect(calls("send")).toEqual([]);
  });

  test("A5: typing again forgets the arrows' choice", async () => {
    await ready();
    type("/view");
    fireEvent.keyDown(message(), { key: "ArrowDown" });
    type("/vie");
    fireEvent.keyDown(message(), { key: "Enter" });
    await waitFor(() => expect(calls("send")).toEqual(["send cinder-s0 resume /vie"]));
  });

  test("A5: a command the pointer chose is completed by Enter", async () => {
    await ready();
    type("/view");
    fireEvent.pointerEnter(list().getByRole("option"));
    fireEvent.keyDown(message(), { key: "Enter" });
    expect(message().value).toBe("/review ");
  });

  test("A5: a name the typed word begins is completed whatever its case", async () => {
    await ready();
    type("/COM");
    fireEvent.keyDown(message(), { key: "Enter" });
    expect(message().value).toBe("/compact ");
  });
});

describe("A6", () => {
  test("A6: the list closes when the message can no longer be sent", async () => {
    await ready();
    type("/co");
    expect(screen.getByRole("listbox", { name: "Slash commands" })).toBeDefined();
    act(() =>
      useHive.setState((s) => ({ whereabouts: { ...s.whereabouts, "cinder-s0": { kind: "elsewhere", busy: false } } })),
    );
    expect(message().disabled).toBe(true);
    expect(screen.queryByRole("listbox")).toBeNull();
  });
});

describe("B1", () => {
  test("B1: typing scrolls the list back to its top choice", async () => {
    const scrolled: Element[] = [];
    Element.prototype.scrollIntoView = function (this: Element) {
      scrolled.push(this);
    };
    try {
      await ready();
      type("/");
      const before = scrolled.length;
      // The list scrolled by hand meanwhile; the choice is the top one before and after.
      type("/c");
      expect(scrolled).toHaveLength(before + 1);
      expect(scrolled.at(-1)).toBe(list().getAllByRole("option")[0]);
    } finally {
      delete (Element.prototype as Partial<Element>).scrollIntoView;
    }
  });
});

describe("B2", () => {
  test("B2: a message given back after a refusal starts the list afresh", async () => {
    await ready();
    const current = useHive.getState().live["cinder-s0"]!;
    const commands: CommandChoice[] = [
      { name: "review", description: null, hint: null, aliases: [] },
      { name: "security-review", description: null, hint: null, aliases: [] },
    ];
    act(() =>
      fake.live.emitState({ ...current, revision: current.revision + 1, info: { ...current.info!, commands } }),
    );
    await waitFor(() => expect(useHive.getState().live["cinder-s0"]?.info?.commands).toHaveLength(2));
    type("/review");
    fireEvent.keyDown(message(), { key: "ArrowDown" });
    // A session gone to sleep, whose resume the engine answers and then refuses.
    const before = useHive.getState().live["cinder-s0"]!;
    act(() => fake.live.emitState({ ...before, revision: before.revision + 1, process: { kind: "asleep" } }));
    fake.send = async (target, sending) => void fake.calls.push(`send ${target.session} ${target.start.kind} ${sending.text}`);
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(message().value).toBe(""));
    const sent = useHive.getState().live["cinder-s0"]!;
    act(() =>
      fake.live.emitState({
        ...sent,
        revision: sent.revision + 1,
        process: { kind: "asleep" },
        turn: { kind: "idle" },
        notice: "Live status is unknown, so Hive did not resume this session.",
        refused: { kind: "unknown" },
        // The fake's send put its own four back.
        info: { ...sent.info!, commands },
      }),
    );
    await waitFor(() => expect(message().value).toBe("/review"));
    fireEvent.keyDown(message(), { key: "Enter" });
    expect(message().value).not.toBe("/security-review ");
    await waitFor(() => expect(calls("send")).toEqual(["send cinder-s0 resume /review", "send cinder-s0 resume /review"]));
  });
});
