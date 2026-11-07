// Phase 7b.3 review findings in the UI: a usage report gone stale shown as current (RV2), a failed
// context read left saying it was reading (RV3), the context bar counting what is not in the
// context (RV4), a skill sheet that never read again after its first read failed (RV5), a side
// job's row that lost its result's images (RV8), and Esc closing the image before the close
// dialog (RV10); from the re-review, Esc typed in the terminal never reaching either (RR1).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { clearThumbnails, setShrink } from "./chat/thumbnails";
import { createFake, type Fake } from "./fake";
import type { AttachmentRef, ContextBreakdown, Item, ToolCall } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { forgetScreens, type Screen, setScreenMaker } from "./terminal/terminals";
import { findTile, getTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const NOW = Date.now();
const HOUR = 3_600_000;

beforeEach(() => {
  useHive.setState(initial, true);
  clearThumbnails();
  setShrink(async (base64) => `data:image/webp;base64,THUMB-${base64}`);
});

afterEach(() => cleanup());

const at = (s: number) => new Date(NOW + s * 1000).toISOString();
const preview = (text: string, offset: number, fullLen = text.length) => ({ text, fullLen, source: { offset, len: 64, block: 0 } });

async function start(setup?: (fake: Fake) => void) {
  fake = createFake({ now: NOW });
  setup?.(fake);
  setIpc(fake);
  render(<App />);
  await findTile("atlas");
}

async function openAtlas(setup?: (fake: Fake) => void, items?: Item[]) {
  await start((f) => {
    setup?.(f);
    if (items) {
      const open = f.openSession.bind(f);
      f.openSession = async (s) => {
        await open(s);
        return { session: "atlas-s0", items, more: false, complete: true };
      };
    }
  });
  fireEvent.click(getTile("atlas"));
  return screen.findByRole("region", { name: "Conversation" });
}

describe("RV2: a usage report gone stale", () => {
  test("says when it was seen once it is old, and a window started again since reads empty", async () => {
    await start();
    act(() =>
      fake.live.emitUsage({
        fiveHour: { used: 0.85, resetsAt: Math.round((NOW - HOUR) / 1000) },
        sevenDay: { used: 0.4, resetsAt: Math.round((NOW + 50 * HOUR) / 1000) },
        seenMs: NOW - 8 * HOUR,
      }),
    );
    const five = await screen.findByRole("meter", { name: "5-hour limit" });
    expect(five.getAttribute("aria-valuenow")).toBe("0");
    expect(five.getAttribute("aria-valuetext")).toMatch(/has started again since \(85% used before\) · as of 8h ago$/);
    const seven = screen.getByRole("meter", { name: "7-day limit" });
    expect(seven.getAttribute("aria-valuetext")).toMatch(/· as of 8h ago$/);
    expect(five.closest(".chip")!.className).toContain("stale");
  });
});

const part = (name: string, tokens: number, kind = "used") => ({ name, tokens, kind, group: null, path: null });

function breakdown(): ContextBreakdown {
  return {
    session: "atlas-s0",
    total: 20_432,
    max: 1_000_000,
    autoCompactAt: 967_000,
    parts: [part("System prompt", 3276), part("System tools (deferred)", 15_502, "deferred"), part("Messages", 10), part("Autocompact buffer", 33_000, "buffer"), part("Free space", 946_568, "free")],
    messages: [],
    skills: [],
    memoryFiles: [],
    mcpTools: [],
    agents: [],
    readMs: NOW,
  };
}

async function liveAtlas() {
  await openAtlas();
  act(() => void fake.live.warm({ session: "atlas-s0", cwd: "E:\\dev\\atlas", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
  await waitFor(() => expect(useHive.getState().live["atlas-s0"]?.info).toBeTruthy());
  return screen.getByRole("complementary", { name: "This session" });
}

describe("RV3: a context read that failed", () => {
  test("says why in the panel, not that it is reading", async () => {
    const panel = await liveAtlas();
    fake.readContext = async (session) => {
      fake.calls.push(`readContext ${session}`);
      const state = useHive.getState().live[session]!;
      fake.live.emitState({ ...state, contextFailed: "The CLI did not answer Hive's get_context_usage request within 30 s.", revision: state.revision + 1 });
    };
    fireEvent.click(within(panel).getByRole("button", { name: /^Context/ }));
    expect(await within(panel).findByText(/did not answer/)).toBeDefined();
    expect(within(panel).queryByText(/Reading the context/)).toBeNull();
  });
});

describe("RV4: the context bar", () => {
  test("fills with what is in the context only, not deferred tools or the buffer", async () => {
    const panel = await liveAtlas();
    fake.readContext = async () => fake.live.emitContext(breakdown());
    fireEvent.click(within(panel).getByRole("button", { name: /^Context/ }));
    await within(panel).findByRole("list", { name: "What fills the context" });
    const segments = [...panel.querySelectorAll(".context-seg")] as HTMLElement[];
    expect(segments.map((s) => s.className)).toEqual(["context-seg used", "context-seg used"]);
    const filled = segments.reduce((sum, s) => sum + parseFloat(s.style.width), 0);
    // The used parts: 3,276 + 10 tokens of 1M.
    expect(filled).toBeCloseTo(0.3286, 4);
  });
});

function call(id: string, name: string, extra: Partial<ToolCall>): ToolCall {
  return {
    id,
    name,
    subject: null,
    agent: null,
    background: false,
    job: null,
    jobState: null,
    time: at(0),
    input: preview("{}", 100),
    result: { text: preview("done", 200), isError: false, images: [], time: at(1), detail: null, launched: false, task: null },
    reports: [],
    ...extra,
  };
}

const reply = (id: string, pos: number, calls: ToolCall[]): Item => ({
  id,
  pos,
  time: at(0),
  abandoned: false,
  body: { kind: "reply", model: null, apiError: null, blocks: calls.map((c) => ({ ...c, kind: "tool" as const })) },
});

describe("RV5: a skill sheet whose first read failed", () => {
  test("reads again when the session grows", async () => {
    let fail = true;
    const conversation = await openAtlas(
      (f) => {
        f.openSkill = async (session, job, from) => {
          f.calls.push(`openSkill ${session} ${job} ${from ?? "all"}`);
          if (fail) throw `session ${session} is not open`;
          return { kind: "turn", instructions: null, items: [reply("reply:k", 0, [])], ended: false };
        };
      },
      [reply("reply:x", 0, [call("s1", "Skill", { subject: "doc-reconcile" })])],
    );
    fireEvent.click(within(conversation).getByRole("button", { name: "See what doc-reconcile did" }));
    const sheet = await screen.findByRole("region", { name: "skill doc-reconcile" });
    expect(await within(sheet).findByText(/is not open/)).toBeDefined();
    fail = false;
    act(() => {
      const state = useHive.getState().sessions["atlas-s0"]!;
      useHive.setState({ sessions: { ...useHive.getState().sessions, "atlas-s0": { ...state, items: [...state.items] } } });
    });
    await waitFor(() => expect(within(sheet).queryByText(/is not open/)).toBeNull());
    expect(fake.calls.filter((c) => c.startsWith("openSkill"))).toEqual(["openSkill atlas-s0 s1 all", "openSkill atlas-s0 s1 all"]);
  });
});

describe("RV8: a side job's row", () => {
  test("shows its result's images", async () => {
    const image: AttachmentRef = { kind: "image", mediaType: "image/png", title: null, source: { offset: 200, len: 64, block: 0, part: 1 } };
    const conversation = await openAtlas(
      (f) => {
        f.payload = async () => ({ kind: "data", mediaType: "image/png", base64: "IMG" });
      },
      [
        reply("reply:x", 0, [
          call("t1", "Agent", {
            subject: "take a screenshot",
            agent: "general-purpose",
            job: "agent",
            jobState: "failed",
            result: { text: preview("It failed.", 200), isError: true, images: [image], time: at(1), detail: null, launched: false, task: null },
          }),
        ]),
      ],
    );
    const row = within(conversation).getByText("take a screenshot").closest(".job-row") as HTMLElement;
    expect(await within(row).findByRole("img", { name: /^Image 1 of 1/ })).toBeDefined();
  });
});

describe("RV10: Esc", () => {
  test("answers the close dialog before it closes the image", async () => {
    const image: AttachmentRef = { kind: "image", mediaType: "image/png", title: null, source: { offset: 200, len: 64, block: 0, part: 1 } };
    const conversation = await openAtlas(
      (f) => {
        f.payload = async () => ({ kind: "data", mediaType: "image/png", base64: "IMG" });
      },
      [reply("reply:x", 0, [call("t1", "mcp__browser__screenshot", { result: { text: preview("Took it.", 200), isError: false, images: [image], time: at(1), detail: null, launched: false, task: null } })])],
    );
    fireEvent.click(await within(conversation).findByRole("button", { name: /^Open image 1 of 1/ }));
    await screen.findByRole("dialog", { name: /^Image 1 of 1/ });
    act(() => fake.live.askClose());
    await screen.findByRole("alertdialog");
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(screen.getByRole("dialog", { name: /^Image 1 of 1/ })).toBeDefined();
  });
});

describe("RR1 (re-review): Esc typed in the terminal", () => {
  /**
   * The terminal's screen as xterm 6 handles a key: the screen's key handler sees it first; a key
   * the terminal takes goes to the shell and its event is cancelled (xterm's `cancel`:
   * preventDefault and stopPropagation), so the window never sees it.
   */
  class XtermLike implements Screen {
    readonly element = document.createElement("div");
    readonly input = document.createElement("textarea");
    readonly cols = 100;
    readonly rows = 20;
    /** Keys the shell got. */
    shell: string[] = [];
    private key: ((event: KeyboardEvent) => boolean) | null = null;
    constructor() {
      this.element.className = "terminal-screen";
      this.element.append(this.input);
      this.input.addEventListener("keydown", (e) => {
        if (this.key?.(e) === false) return;
        this.shell.push(e.key);
        e.preventDefault();
        e.stopPropagation();
      });
    }
    show() {
      return true;
    }
    fit() {
      return false;
    }
    write(_data: Uint8Array | string, done?: () => void) {
      done?.();
    }
    onData() {}
    onKey(handler: (event: KeyboardEvent) => boolean) {
      this.key = handler;
    }
    selection() {
      return "";
    }
    clearSelection() {}
    focus() {}
    refresh() {}
    dispose() {}
  }

  let shown: XtermLike[];

  /** Opens atlas's session with `items`, and its terminal started in the dock. */
  async function withTerminal(setup?: (fake: Fake) => void, items?: Item[]) {
    forgetScreens();
    shown = [];
    setScreenMaker(async () => {
      const made = new XtermLike();
      shown.push(made);
      return made;
    });
    const conversation = await openAtlas(setup, items);
    const dock = screen.getByRole("region", { name: "Terminal" });
    fireEvent.click(within(dock).getByRole("button", { name: /Terminal/ }));
    fireEvent.click(await within(dock).findByRole("button", { name: "Start terminal" }));
    await waitFor(() => expect(shown).toHaveLength(1));
    await waitFor(() => expect(Object.values(useHive.getState().terminals).flatMap((tabs) => Object.values(tabs)).some((t) => t.state.kind === "running")).toBe(true));
    return conversation;
  }

  const escapeInTerminal = () => fireEvent.keyDown(shown[0]!.input, { key: "Escape" });

  test("closes the image over the window, and the shell never gets it", async () => {
    const image: AttachmentRef = { kind: "image", mediaType: "image/png", title: null, source: { offset: 200, len: 64, block: 0, part: 1 } };
    const conversation = await withTerminal(
      (f) => {
        f.payload = async () => ({ kind: "data", mediaType: "image/png", base64: "IMG" });
      },
      [reply("reply:x", 0, [call("t1", "mcp__browser__screenshot", { result: { text: preview("Took it.", 200), isError: false, images: [image], time: at(1), detail: null, launched: false, task: null } })])],
    );
    fireEvent.click(await within(conversation).findByRole("button", { name: /^Open image 1 of 1/ }));
    await screen.findByRole("dialog", { name: /^Image 1 of 1/ });
    escapeInTerminal();
    await waitFor(() => expect(screen.queryByRole("dialog", { name: /^Image/ })).toBeNull());
    expect(shown[0]!.shell).toEqual([]);
  });

  test("answers the close dialog", async () => {
    await withTerminal();
    act(() => fake.live.askClose());
    await screen.findByRole("alertdialog");
    escapeInTerminal();
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(shown[0]!.shell).toEqual([]);
  });

  test("goes to the shell when nothing is over the window", async () => {
    await withTerminal();
    escapeInTerminal();
    expect(shown[0]!.shell).toEqual(["Escape"]);
    await new Promise((r) => setTimeout(r, 20));
    expect(useHive.getState().view.kind).toBe("session");
  });
});
