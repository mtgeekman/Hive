// Phase 7b.2, tool call tracking (enhancement tool-call-tracking; layouts decided 2026-10-23): a
// row's Open shows the call whole in the inspector, laid out for its tool's family; the right
// panel opens the session's calls as a table with each tool's totals, or as a timeline; a call
// there opens in the inspector, whose Back returns to it.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { CallRecord, Item, ReplyBlock, SessionPage, ToolCall, LiveState } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile, showEveryCall } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  showEveryCall(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const preview = (text: string, offset: number, fullLen = new TextEncoder().encode(text).length) => ({
  text,
  fullLen,
  source: { offset, len: 10, block: 0 },
});

let offset = 0;
function tool(id: string, name: string, input: object, out: string | null, extra: Partial<ToolCall> = {}): ToolCall & { kind: "tool" } {
  offset += 1000;
  return {
    kind: "tool",
    id,
    name,
    subject: null,
    agent: null,
    background: false,
    job: null,
    jobState: null,
    time: "2026-10-19T10:00:00.000Z",
    input: preview(JSON.stringify(input), offset),
    result:
      out === null
        ? null
        : { text: preview(out, offset + 500), isError: false, images: [], time: "2026-10-19T10:00:04.200Z", detail: null, launched: false, task: null },
    reports: [],
    ...extra,
  };
}

function reply(id: string, pos: number, blocks: ReplyBlock[]): Item {
  return { id, pos, time: null, abandoned: false, body: { kind: "reply", model: "claude-test", apiError: null, blocks } };
}

/** A scroll by the reader: jsdom moves the place and fires nothing of its own. */
function scrollTo(el: HTMLElement, left: number) {
  el.scrollLeft = left;
  fireEvent.scroll(el);
}

/** A session's live state with a turn working since `sinceMs`. */
function working(session: string, sinceMs: number): LiveState {
  return {
    session,
    revision: 1,
    textSeq: 0,
    process: { kind: "asleep" },
    turn: { kind: "working", sinceMs },
    model: null,
    mode: null,
    effort: null,
    typedModel: null,
    cards: [],
    decisions: [],
    sent: [],
    spendUsd: 0,
    local: null,
    agentCards: [],
    agents: [],
    agentOf: null,
    turns: 0,
    jobs: [],
    foreground: [],
    overlay: null,
    notice: null,
    refused: null,
    info: null,
    sites: [],
    proposals: [], elicitations: [],
  };
}

/** Opens atlas's latest session on one reply holding `calls`; the fake reads them as core would. */
async function openWith(calls: ToolCall[]) {
  const items = [reply("reply:x", 0, calls.map((c) => ({ ...c, kind: "tool" as const })))];
  const page: SessionPage = { session: "atlas-s0", items, more: false, complete: true };
  const open = fake.openSession.bind(fake);
  fake.openSession = async (s) => {
    await open(s);
    return page;
  };
  fake.toolCall = async (_s, id) => structuredClone(calls.find((c) => c.id === id)!);
  fake.toolCalls = async () =>
    calls.map(
      (c): CallRecord => ({
        id: c.id,
        name: c.name,
        subject: c.subject,
        item: "reply:x",
        started: c.time,
        ended: c.result?.time ?? null,
        failed: c.result?.isError ?? false,
        error: c.result?.isError ? c.result.text.text.split("\n")[0]! : null,
        job: c.job,
        inputBytes: c.input.fullLen,
        outputBytes: c.result?.text.fullLen ?? null,
      }),
    );
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  return screen.findByRole("region", { name: "Conversation" });
}

async function inspect(conversation: HTMLElement, name: string) {
  fireEvent.click(within(conversation).getByRole("button", { name: `Open ${name} in the inspector` }));
  return screen.findByRole("region", { name: new RegExp(`^Tool call `) });
}

const section = (sheet: HTMLElement, name: string) => within(sheet).getByRole("region", { name });

describe("the inspector", () => {
  test("a row's Open shows a shell's call whole: its facts, its command, stdout and stderr apart", async () => {
    const conversation = await openWith([tool("t1", "Bash", { command: "cargo test", description: "Run the tests" }, "ok\nwarning: one", { subject: "cargo test" })]);
    const sheet = await inspect(conversation, "Bash");
    expect(sheet.getAttribute("aria-label")).toBe("Tool call Bash");
    expect(within(sheet).getByText("4.2s")).toBeDefined();
    expect(within(sheet).getByText("done")).toBeDefined();
    const request = section(sheet, "Request");
    expect(request.querySelector(".code-block")?.textContent).toContain("cargo test");
    expect(within(request).getByText("Run the tests")).toBeDefined();
    const response = section(sheet, "Response");
    expect(await within(response).findByText("stdout at 1500")).toBeDefined();
    expect(within(response).getByText("stderr")).toBeDefined();
    expect(within(response).getByText("warning: one")).toBeDefined();
  });

  test("a request cut in the row is read whole", async () => {
    const long = "x".repeat(50);
    const call = tool("t1", "Grep", { pattern: long }, "a.rs");
    call.input = preview('{"pattern": "xx', call.input.source.offset, 5000);
    fake.payload = async () => ({ kind: "text", text: JSON.stringify({ pattern: "the whole pattern" }) });
    const conversation = await openWith([call]);
    const sheet = await inspect(conversation, "Grep");
    expect(await within(section(sheet, "Request")).findByText("the whole pattern")).toBeDefined();
  });

  test("an MCP tool: its server and tool, its arguments in rows, a JSON response indented", async () => {
    const conversation = await openWith([tool("t1", "mcp__codegraph__get_callers", { symbol: "layout_lanes", depth: 2 }, '{"callers":[{"name":"grid"}]}')]);
    const sheet = await inspect(conversation, "mcp__codegraph__get_callers");
    expect(sheet.getAttribute("aria-label")).toBe("Tool call codegraph · get_callers");
    const request = section(sheet, "Request");
    expect(within(request).getByText("symbol")).toBeDefined();
    expect(within(request).getByText("layout_lanes")).toBeDefined();
    expect(within(request).getByText("2")).toBeDefined();
    expect(section(sheet, "Response").querySelector(".code-block")?.textContent).toContain('"callers": [');
  });

  test("rustwiki: the page, and a page read shown as Markdown under its front matter", async () => {
    const page = '---\ntitle: "Spec"\ntags: [hive]\n---\n\n# Spec\n\nSome **pillars**.';
    const conversation = await openWith([tool("t1", "mcp__rustwiki__read_page", { path: "claude/projects/hive/spec", section: "Pillars" }, page)]);
    const sheet = await inspect(conversation, "mcp__rustwiki__read_page");
    expect(within(section(sheet, "Request")).getByText("claude/projects/hive/spec")).toBeDefined();
    const response = section(sheet, "Response");
    expect(within(response).getByRole("heading", { name: "Spec" })).toBeDefined();
    expect(within(response).getByText("pillars").tagName).toBe("STRONG");
    expect(within(response).getByText("[hive]")).toBeDefined();
  });

  test("rustwiki: an edit's old and new text as a diff, new content as Markdown", async () => {
    const conversation = await openWith([
      tool("t1", "mcp__rustwiki__replace_text", { path: "a/b", edits: [{ old_text: "before", new_text: "after" }], summary: "fix" }, "replaced 1"),
      tool("t2", "mcp__rustwiki__write_page", { path: "a/c", content: "# New page\n\n**Body**", summary: "add" }, "written"),
    ]);
    let sheet = await inspect(conversation, "mcp__rustwiki__replace_text");
    let request = section(sheet, "Request");
    expect(within(request).getByText("-before")).toBeDefined();
    expect(within(request).getByText("+after")).toBeDefined();
    fireEvent.click(within(conversation).getByRole("button", { name: "Open mcp__rustwiki__write_page in the inspector" }));
    sheet = await screen.findByRole("region", { name: "Tool call rustwiki · write_page" });
    request = section(sheet, "Request");
    expect(within(request).getByRole("heading", { name: "New page" })).toBeDefined();
    expect(within(request).getByText("Body").tagName).toBe("STRONG");
  });

  // 7b.22, item 231: only write_page sends a whole page; a section tool's content is a section's
  // body, so lines that look like front matter there are text.
  test("item 231: front matter is read off write_page's content only, not a section tool's", async () => {
    const looks = "---\ntitle: not front matter\n---\nBody";
    const conversation = await openWith([
      tool("t1", "mcp__rustwiki__edit_section", { path: "a/b", section: "x", content: looks, summary: "s" }, "edited"),
      tool("t2", "mcp__rustwiki__write_page", { path: "a/c", content: looks, summary: "w" }, "written"),
    ]);
    let sheet = await inspect(conversation, "mcp__rustwiki__edit_section");
    expect(section(sheet, "Request").querySelector("pre.front-matter")).toBeNull();
    fireEvent.click(within(conversation).getByRole("button", { name: "Open mcp__rustwiki__write_page in the inspector" }));
    sheet = await screen.findByRole("region", { name: "Tool call rustwiki · write_page" });
    expect(section(sheet, "Request").querySelector("pre.front-matter")).not.toBeNull();
  });

  test("an edit: its old and new text as a diff, its file by its path", async () => {
    const conversation = await openWith([
      tool("t1", "Edit", { file_path: "E:\\dev\\atlas\\src\\a.rs", old_string: "fn a() {}", new_string: "fn b() {}" }, "updated", { subject: "E:\\dev\\atlas\\src\\a.rs" }),
    ]);
    const sheet = await inspect(conversation, "Edit");
    const request = section(sheet, "Request");
    expect(within(request).getByText("-fn a() {}")).toBeDefined();
    expect(within(request).getByText("+fn b() {}")).toBeDefined();
    expect(within(request).getAllByText(/src[\\/]a\.rs$/).length).toBeGreaterThan(0);
  });

  test("another tool: its input as indented JSON; a failed result as an error", async () => {
    const conversation = await openWith([
      tool("t1", "TodoWrite", { todos: [{ content: "one", status: "pending" }] }, "Todo list broke", {
        result: { text: preview("Todo list broke", 9000), isError: true, images: [], time: null, detail: null, launched: false, task: null },
      }),
    ]);
    const sheet = await inspect(conversation, "TodoWrite");
    // The whole input as one object, its keys in it.
    expect(section(sheet, "Request").querySelector(".code-block")?.textContent).toContain('"todos": [');
    expect(within(sheet).getByText("failed")).toBeDefined();
    expect(within(section(sheet, "Response")).getByText("Todo list broke").closest(".tool-error")).not.toBeNull();
  });

  test("Copy takes the whole request, indented", async () => {
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
    const conversation = await openWith([tool("t1", "Bash", { command: "ls" }, "a")]);
    const sheet = await inspect(conversation, "Bash");
    await act(async () => void fireEvent.click(within(sheet).getByRole("button", { name: "Copy request" })));
    expect(writeText).toHaveBeenCalledWith('{\n  "command": "ls"\n}');
  });
});

describe("the session's calls", () => {
  const calls = () => [
    tool("t1", "Bash", { command: "ls" }, "a", { subject: "ls" }),
    tool("t2", "Read", { file_path: "a.rs" }, "1\tfn main", { subject: "a.rs", time: "2026-10-19T10:00:01.000Z" }),
    tool("t3", "Bash", { command: "cargo test" }, "ok", { subject: "cargo test", time: "2026-10-19T10:00:02.000Z" }),
    tool("t4", "Agent", { description: "map callers", prompt: "Find **every** caller" }, "done", {
      subject: "map callers",
      agent: "Explore",
      job: "agent",
      jobState: "done",
      reports: [{ time: null, text: "Found **3** callers." }],
    }),
  ];

  test("a table: each tool's totals, the calls newest first, a tool's own on its name", async () => {
    await openWith(calls());
    fireEvent.click(screen.getByRole("button", { name: "Tool calls as a table" }));
    const sheet = await screen.findByRole("region", { name: "Tool calls in this session" });
    const per = await within(sheet).findByRole("table", { name: "Calls per tool" });
    const rows = within(per).getAllByRole("row").slice(1).map((r) => r.textContent);
    expect(rows[0]).toContain("Bash");
    expect(rows[0]).toContain("2");
    const list = within(sheet).getByRole("table", { name: "Calls" });
    expect(within(list).getAllByRole("row")).toHaveLength(5);
    fireEvent.click(within(per).getByRole("button", { name: "Bash" }));
    expect(within(list).getAllByRole("row")).toHaveLength(3);
    expect(within(sheet).getByText("2 calls to Bash, the newest first")).toBeDefined();
  });

  test("a call opens in the inspector, and Back returns to the table", async () => {
    await openWith(calls());
    fireEvent.click(screen.getByRole("button", { name: "Tool calls as a table" }));
    const sheet = await screen.findByRole("region", { name: "Tool calls in this session" });
    fireEvent.click(await within(sheet).findByRole("button", { name: /^Agent map callers/ }));
    const inspector = await screen.findByRole("region", { name: "Tool call Agent" });
    const request = section(inspector, "Request");
    expect(within(request).getByText("every").tagName).toBe("STRONG");
    expect(within(section(inspector, "Response")).getByText("3").tagName).toBe("STRONG");
    fireEvent.click(within(inspector).getByRole("button", { name: "Back to the calls" }));
    expect(await screen.findByRole("table", { name: "Calls per tool" })).toBeDefined();
  });

  test("a timeline: calls in lanes; a bar opens its call, and Back returns to the timeline", async () => {
    await openWith(calls());
    fireEvent.click(screen.getByRole("button", { name: "Tool calls on a timeline" }));
    const timeline = await screen.findByRole("group", { name: "Timeline" });
    // The bars; since 7b.45 an Agent bar has an expand button beside it too.
    const bars = within(timeline)
      .getAllByRole("button")
      .filter((b) => b.classList.contains("timeline-bar"));
    expect(bars).toHaveLength(4);
    expect(within(timeline).getAllByRole("button", { name: "Show the subagent's calls" })).toHaveLength(bars.filter((b) => /^Agent/.test(b.getAttribute("aria-label") ?? "")).length);
    // All four ran from 10:00:00 to 10:00:04.2, so each takes a lane of its own.
    expect(new Set(bars.map((b) => b.style.top)).size).toBe(4);
    fireEvent.click(within(timeline).getByRole("button", { name: /^Read a\.rs/ }));
    const inspector = await screen.findByRole("region", { name: "Tool call Read" });
    fireEvent.click(within(inspector).getByRole("button", { name: "Back to the calls" }));
    expect(await screen.findByRole("group", { name: "Timeline" })).toBeDefined();
  });

  test("with no call running the timeline does not tick each second (review finding 6)", async () => {
    const started = new Date(Date.now() - 2000).toISOString();
    await openWith([tool("t1", "Bash", { command: "ls" }, "ok", { time: started })]);
    act(() => fake.live.emitState(working("atlas-s0", Date.parse(started) - 1000)));
    const everySecond = vi.spyOn(window, "setInterval");
    fireEvent.click(screen.getByRole("button", { name: "Tool calls on a timeline" }));
    await screen.findByRole("group", { name: "Timeline" });
    expect(everySecond.mock.calls.filter(([, ms]) => ms === 1000)).toEqual([]);
  });

  test("a running call's bar grows while the sheet is open (item 69)", async () => {
    const started = new Date(Date.now() - 2000).toISOString();
    await openWith([tool("t1", "Bash", { command: "sleep" }, null, { time: started })]);
    act(() => fake.live.emitState(working("atlas-s0", Date.parse(started) - 1000)));
    fireEvent.click(screen.getByRole("button", { name: "Tool calls on a timeline" }));
    const timeline = await screen.findByRole("group", { name: "Timeline" });
    const bar = within(timeline).getByRole("button", { name: /running$/ }) as HTMLElement;
    const before = parseFloat(bar.style.width);
    await waitFor(() => expect(parseFloat(bar.style.width)).toBeGreaterThan(before), { timeout: 2500 });
  });

  test("the timeline opens at its newest end", async () => {
    // jsdom lays nothing out: the timeline is 5000 px of calls.
    vi.spyOn(HTMLElement.prototype, "scrollWidth", "get").mockReturnValue(5000);
    await openWith(calls());
    fireEvent.click(screen.getByRole("button", { name: "Tool calls on a timeline" }));
    const timeline = await screen.findByRole("group", { name: "Timeline" });
    expect(timeline.scrollLeft).toBe(5000);
  });

  describe("a change of zoom keeps the reader's place", () => {
    /** jsdom lays nothing out: the view is 100 px wide, and the timeline as wide as its field. */
    function laidOut() {
      vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(100);
      vi.spyOn(HTMLElement.prototype, "scrollWidth", "get").mockImplementation(function (this: HTMLElement) {
        return parseFloat((this.firstElementChild as HTMLElement | null)?.style.width ?? "") || 0;
      });
    }
    /** One call of 100 s: 1,008 px of field at 10 px/s, and 5,008 px at 50. */
    const long = () => [
      tool("t1", "Bash", { command: "long" }, "ok", {
        time: "2026-10-19T10:00:00.000Z",
        result: { text: preview("ok", 1), isError: false, images: [], time: "2026-10-19T10:01:40.000Z", detail: null, launched: false, task: null },
      }),
    ];
    async function atTenPx() {
      laidOut();
      await openWith(long());
      fireEvent.click(screen.getByRole("button", { name: "Tool calls on a timeline" }));
      return screen.findByRole("group", { name: "Timeline" });
    }

    test("at the end it stays at the end", async () => {
      const timeline = await atTenPx();
      expect(timeline.scrollWidth).toBe(1008);
      scrollTo(timeline, 908);
      fireEvent.click(screen.getByRole("button", { name: "50 px/s" }));
      await waitFor(() => expect(timeline.scrollWidth).toBe(5008));
      expect(timeline.scrollLeft).toBe(5008);
    });

    test("elsewhere the moment in the middle of the view stays there", async () => {
      const timeline = await atTenPx();
      // The middle is at 500 px, which is 50 s in.
      scrollTo(timeline, 450);
      fireEvent.click(screen.getByRole("button", { name: "50 px/s" }));
      await waitFor(() => expect(timeline.scrollWidth).toBe(5008));
      expect(timeline.scrollLeft).toBe(2450);
    });

    test("the zoom already showing moves nothing", async () => {
      const timeline = await atTenPx();
      scrollTo(timeline, 450);
      fireEvent.click(screen.getByRole("button", { name: "10 px/s" }));
      expect(timeline.scrollLeft).toBe(450);
    });
  });

  describe("as a running call's bar grows", () => {
    async function running() {
      vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(100);
      vi.spyOn(HTMLElement.prototype, "scrollWidth", "get").mockImplementation(function (this: HTMLElement) {
        return parseFloat((this.firstElementChild as HTMLElement | null)?.style.width ?? "") || 0;
      });
      const started = new Date(Date.now() - 60_000).toISOString();
      await openWith([tool("t1", "Bash", { command: "ping" }, null, { time: started })]);
      act(() => fake.live.emitState(working("atlas-s0", Date.parse(started) - 1000)));
      fireEvent.click(screen.getByRole("button", { name: "Tool calls on a timeline" }));
      return screen.findByRole("group", { name: "Timeline" });
    }

    test("a reader at the end stays at the end", async () => {
      const timeline = await running();
      const opened = timeline.scrollWidth;
      expect(timeline.scrollLeft).toBe(opened);
      await waitFor(() => expect(timeline.scrollWidth).toBeGreaterThan(opened), { timeout: 2500 });
      expect(timeline.scrollLeft).toBe(timeline.scrollWidth);
    });

    test("a reader who scrolled away stays there", async () => {
      const timeline = await running();
      const opened = timeline.scrollWidth;
      scrollTo(timeline, 50);
      await waitFor(() => expect(timeline.scrollWidth).toBeGreaterThan(opened), { timeout: 2500 });
      expect(timeline.scrollLeft).toBe(50);
    });

    test("a press of the zoom already showing leaves no place behind for the growth to go to", async () => {
      const timeline = await running();
      const opened = timeline.scrollWidth;
      scrollTo(timeline, 50);
      fireEvent.click(screen.getByRole("button", { name: "10 px/s" }));
      scrollTo(timeline, 200);
      await waitFor(() => expect(timeline.scrollWidth).toBeGreaterThan(opened), { timeout: 2500 });
      expect(timeline.scrollLeft).toBe(200);
    });

    test("a reader who comes back to the end stays there again", async () => {
      const timeline = await running();
      scrollTo(timeline, 50);
      scrollTo(timeline, timeline.scrollWidth - 100);
      const back = timeline.scrollWidth;
      await waitFor(() => expect(timeline.scrollWidth).toBeGreaterThan(back), { timeout: 2500 });
      expect(timeline.scrollLeft).toBe(timeline.scrollWidth);
    });
  });

  test("calls are read again as the session grows", async () => {
    await openWith(calls());
    fireEvent.click(screen.getByRole("button", { name: "Tool calls as a table" }));
    await screen.findByRole("table", { name: "Calls per tool" });
    const reads = vi.fn();
    const read = fake.toolCalls.bind(fake);
    fake.toolCalls = async (s) => {
      reads();
      return read(s);
    };
    act(() => {
      const state = useHive.getState().sessions["atlas-s0"]!;
      useHive.setState({ sessions: { ...useHive.getState().sessions, "atlas-s0": { ...state, items: [...state.items] } } });
    });
    await waitFor(() => expect(reads).toHaveBeenCalled());
  });
});
