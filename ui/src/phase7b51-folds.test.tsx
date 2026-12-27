// 7b.51 (the user's requests of 2026-12-26): a run of tool calls folds to one line, switched by the
// message box and kept by session and project; and the messages Hive sends a session are left out
// of the list of yours until asked for.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { MessageJumps } from "./chat/Jumps";
import { foldLine, foldRows, foldsIn, rowHolding, rowOfMatch } from "./chat/folds";
import { hiveKey, ItemRow } from "./chat/ItemRow";
import { SentRow } from "./chat/LiveRows";
import { type Row, rows } from "./chat/rows";
import { Transcript } from "./chat/Transcript";
import { FoldRow, FoldSwitch } from "./chat/ToolFold";
import { createFake, type Fake } from "./fake";
import type { Item, ReplyBlock, ToolCall, ToolDetail } from "./generated/core";
import { setIpc } from "./ipc";
import { rowKey, useHive } from "./store";
import { findTile } from "./testTiles";

const SOURCE = { offset: 0, len: 0, block: 0 };
const call = (id: string, name = "Bash", more: { failed?: boolean; detail?: ToolDetail; subject?: string } = {}): { kind: "tool" } & ToolCall => ({
  kind: "tool",
  id,
  name,
  subject: more.subject ?? id,
  agent: null,
  background: false,
  job: null,
  jobState: null,
  time: "2026-12-26T10:00:00.000Z",
  input: { text: "{}", fullLen: 2, source: SOURCE },
  result: { text: { text: "", fullLen: 0, source: SOURCE }, isError: more.failed ?? false, images: [], time: null, detail: more.detail ?? null, launched: false, task: null },
  reports: [],
});
const text = (words: string): ReplyBlock => ({ kind: "text", text: words });
const thinking: ReplyBlock = { kind: "thinking", text: "hm" };
let pos = 0;
const reply = (id: string, ...blocks: ReplyBlock[]): Item => ({ id, pos: pos++, time: null, abandoned: false, body: { kind: "reply", model: null, blocks, apiError: null } });
const prompt = (id: string): Item => ({ id, pos: pos++, time: null, abandoned: false, body: { kind: "prompt", text: id, attachments: [], queued: false, source: null } });

const never = () => undefined;
/** Rows in short: `a` whole, `a[1-3]` a piece, `<x y>` a closed group of those calls, `<x y:` an open one. */
const short = (out: Row[]) =>
  out.map((r) =>
    r.kind === "item"
      ? r.item.id + (r.part ? `[${r.part.from}-${r.part.to}]` : "")
      : r.kind === "fold"
        ? `<${r.calls.map((c) => c.id).join(" ")}${r.open ? ":" : ">"}`
        : r.id,
  );
const fold = (items: Item[], opened: (id: string) => boolean | undefined = never, working = false) => foldRows(rows(items), opened, working);

describe("folding runs of tool calls", () => {
  test("a group runs from one text to the next across replies, thinking included", () => {
    const items = [prompt("p"), reply("a", thinking, text("On it."), call("1")), reply("b", call("2"), call("3")), reply("c", thinking, text("Done."))];
    expect(short(fold(items))).toEqual(["p", "a[0-2]", "<1 2 3>", "c[1-2]"]);
  });

  test("one call alone stays as it is, its reply whole", () => {
    const items = [reply("a", text("Look."), call("1")), reply("b", thinking, text("Seen."))];
    const out = fold(items);
    expect(short(out)).toEqual(["a", "b"]);
    expect(out[0]).toEqual({ kind: "item", item: items[0] });
  });

  test("a message, an answered question and a failed reply end a group and always show", () => {
    const asked = call("q", "AskUserQuestion", { detail: { kind: "answers", answers: [] } });
    const items = [reply("a", call("1"), call("2"), asked, call("3")), prompt("p"), reply("b", call("4"), call("5"))];
    expect(short(fold(items))).toEqual(["<1 2>", "a[2-4]", "p", "<4 5>"]);
  });

  test("the newest group is open only while the turn works, unless the user closed it", () => {
    const items = [reply("a", call("1"), call("2")), prompt("p"), reply("b", text("Hm."), call("3")), reply("c", call("4"))];
    expect(short(fold(items, never, true))).toEqual(["<1 2>", "p", "b[0-1]", "<3 4:", "b[1-2]", "c"]);
    expect(short(fold(items, never, false))).toEqual(["<1 2>", "p", "b[0-1]", "<3 4>"]);
    expect(short(fold(items, (id) => (id === "fold:3" ? false : undefined), true))).toEqual(["<1 2>", "p", "b[0-1]", "<3 4>"]);
    // Text after it, and it is the newest no longer.
    expect(short(fold([...items, reply("d", text("Done."))], never, true)).slice(-2)).toEqual(["<3 4>", "d"]);
  });

  test("the line names the calls and says what failed and what changed", () => {
    const patch: ToolDetail = { kind: "patch", added: 1, removed: 0, created: false, head: [], more: 0 };
    const calls = [
      call("1", "PowerShell"),
      call("2", "mcp__rustwiki__read_page"),
      call("3", "PowerShell", { failed: true }),
      call("4", "Edit", { detail: patch, subject: "a.ts" }),
      call("5", "Edit", { detail: patch, subject: "a.ts" }),
    ];
    expect(foldLine(calls)).toEqual({ names: "PowerShell ×2, read_page, Edit ×2", failed: 1, files: 1 });
  });

  test("a search's match and a kept place are found where folding put them", () => {
    const items = [reply("a", text("The rail is red."), call("1")), reply("b", call("2"))];
    const closed = fold(items);
    expect(short(closed)).toEqual(["a[0-1]", "<1 2>"]);
    expect(rowOfMatch(closed, "a", "RAIL")).toBe(0);
    expect(rowOfMatch(closed, "a", "npm")).toBe(1);
    expect(rowOfMatch(closed, "b", "npm")).toBe(1);
    const open = fold(items, () => true);
    expect(short(open)).toEqual(["a[0-1]", "<1 2:", "a[1-2]", "b"]);
    expect(rowOfMatch(open, "a", "npm")).toBe(2);
    expect(rowOfMatch(open, "b", "npm")).toBe(3);
    // The row at the top when the switch was pressed.
    expect(rowHolding(closed, "b")).toBe(1);
    expect(rowHolding(rows(items), "a#1")).toBe(0);
    expect(rowHolding(rows(items), "fold:2")).toBe(1);
    expect(rowHolding(closed, "gone")).toBe(-1);
  });
});

const initial = useHive.getState();
let fake: Fake;
beforeEach(async () => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  const settings = await fake.settings();
  act(() => useHive.setState({ settings }));
});
afterEach(cleanup);

describe("the switch by the message box", () => {
  test("a session keeps its own choice, and one never picked in follows its project", () => {
    const at = (project: string, session: string) => foldsIn(useHive.getState().settings, project, session);
    expect(at("P", "s1")).toBe(true);
    act(() => useHive.setState({ view: { kind: "session", project: "P", session: "s1" }, expanded: { [rowKey("s1", "fold:1")]: true, [rowKey("s1", "1")]: true } }));
    render(<FoldSwitch session="s1" />);
    const button = screen.getByRole("button", { name: "Fold tools" });
    expect(button.getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(button);
    expect(button.getAttribute("aria-pressed")).toBe("false");
    expect(fake.calls).toContain("setToolFolds P s1 false");
    expect([at("P", "s1"), at("P", "s2"), at("Q", "s3")]).toEqual([false, false, true]);
    // Groups opened by hand start over; a call's own row stays as it was.
    expect(useHive.getState().expanded).toEqual({ [rowKey("s1", "1")]: true });
    act(() => useHive.getState().setToolFolds("P", "s2", true));
    expect([at("P", "s1"), at("P", "s2"), at("P", "s4")]).toEqual([false, true, true]);
  });

  test("a group's line opens it, and closes one open while the turn works", () => {
    const line = { kind: "fold" as const, id: "fold:1", items: [], calls: [call("1"), call("2", "Read", { failed: true })], open: false };
    const { rerender } = render(<FoldRow session="s" line={line} />);
    const head = screen.getByRole("button", { name: /2 tool calls.*Bash, Read.*1 failed/ });
    fireEvent.click(head);
    expect(useHive.getState().expanded[rowKey("s", "fold:1")]).toBe(true);
    rerender(<FoldRow session="s" line={{ ...line, open: true }} />);
    fireEvent.click(head);
    expect(useHive.getState().expanded[rowKey("s", "fold:1")]).toBe(false);
  });
});

describe("Hive's messages in the list of yours", () => {
  const message = (item: string, at: number, fromHive: boolean) => ({ item, pos: at, line: item, time: null, fromHive });

  test("left out of the list and the buttons until its checkbox shows them, which is kept", async () => {
    act(() => useHive.setState({ messages: { s: [message("mine", 1, false), message("Agent 1 asks: Bash", 2, true)] }, messagesOpen: "s" }));
    render(<MessageJumps session="s" />);
    const list = screen.getByRole("dialog");
    const listed = () => within(list).queryAllByRole("listitem").map((l) => l.textContent);
    expect(listed()).toEqual(["mine"]);
    fireEvent.click(screen.getByRole("checkbox", { name: "Show Hive's messages" }));
    expect(listed()).toEqual(["mine", "HiveAgent 1 asks: Bash"]);
    await waitFor(() => expect(fake.calls).toContain("setShowHiveMessages true"));
  });

  test("the list still opens where only Hive wrote, and has no checkbox where it never did", () => {
    act(() => useHive.setState({ messages: { s: [message("news", 1, true)] }, messagesOpen: "s" }));
    const { unmount } = render(<MessageJumps session="s" />);
    expect((screen.getByRole("button", { name: "List your messages" }) as HTMLButtonElement).disabled).toBe(false);
    expect((screen.getByRole("button", { name: "Your previous message" }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText("Only Hive has sent messages here.")).toBeTruthy();
    unmount();
    act(() => useHive.setState({ messages: { s: [message("mine", 1, false)] } }));
    render(<MessageJumps session="s" />);
    expect(screen.queryByRole("checkbox")).toBeNull();
  });
});

describe("in the chat", () => {
  test("a run shows as one line, opens to its rows, and a search's match inside opens it", async () => {
    const items = [prompt("Go"), reply("a", text("On it."), call("ls one"), call("ls two")), reply("b", text("Done."))];
    const open = fake.openSession.bind(fake);
    fake.openSession = async (s) => {
      await open(s);
      return { session: "atlas-s0", items, more: false, complete: true };
    };
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    const chat = await screen.findByRole("region", { name: "Conversation" });
    const line = await within(chat).findByRole("button", { name: /^2 tool calls/ });
    const row = () => within(chat).queryByRole("button", { name: /^Bash ls two/ });
    expect(row()).toBeNull();
    expect(within(chat).getByText("On it.")).toBeTruthy();
    fireEvent.click(line);
    expect(row()).not.toBeNull();
    fireEvent.click(within(chat).getByRole("button", { name: /^2 tool calls/ }));
    expect(row()).toBeNull();
    act(() =>
      useHive.setState({
        search: { ...useHive.getState().search!, session: "atlas-s0", query: "ls two", current: 0, hits: [{ item: "a", pos: items[1]!.pos, before: "", found: "ls two", after: "", whole: null }] },
      }),
    );
    await waitFor(() => expect(row()).not.toBeNull());
    expect(chat.querySelector(".chat-line.search-current")).not.toBeNull();
    // The switch shows every call, with no line above them.
    fireEvent.click(screen.getByRole("button", { name: "Fold tools" }));
    expect(within(chat).queryByRole("button", { name: /^2 tool calls/ })).toBeNull();
    expect(row()).not.toBeNull();
  });
});

describe("a message of Hive's in the chat", () => {
  const TEXT = "[From Hive, not the user: news of an agent you started.]\n\nAgent 0b1c2d3e-4f50 waits on an answer.";
  const TOLD = "Agent 0b1c2d3e asks: Run a command";
  const item = (id: string, words: string, told?: string): Item => ({
    id: `line:${id}`,
    pos: pos++,
    time: null,
    abandoned: false,
    body: { kind: "prompt", text: words, attachments: [], queued: true, source: id, ...(told ? { told } : {}) },
  });

  test("is one line until opened, on its way and once read, and the user's own shows whole", () => {
    const sent = { uuid: "u1", text: TEXT, attachments: 0, sentMs: 0, joinedTurn: true, told: TOLD };
    const { rerender, container } = render(<SentRow session="s" prompt={sent} />);
    const head = () => screen.getByRole("button", { name: new RegExp(TOLD) });
    expect(head().getAttribute("aria-expanded")).toBe("false");
    expect(container.textContent).not.toContain("waits on an answer");
    fireEvent.click(head());
    expect(container.textContent).toContain("waits on an answer");
    // The row read from the transcript takes its place, still open.
    rerender(<ItemRow session="s" item={item("u1", TEXT, TOLD)} root={null} />);
    expect(container.textContent).toContain("waits on an answer");
    fireEvent.click(head());
    expect(container.textContent).not.toContain("waits on an answer");
    rerender(<ItemRow session="s" item={item("u2", "Fix the rail.")} root={null} />);
    expect(container.querySelector(".prompt-text")?.textContent).toBe("Fix the rail.");
    expect(screen.queryByRole("button", { name: /Hive/ })).toBeNull();
  });

  test("opens for a search's match in it", async () => {
    const mine = item("u1", TEXT, TOLD);
    act(() =>
      useHive.setState({
        sessions: { s: { items: [mine], more: false, loading: false } as never },
        search: { session: "s", query: "waits", current: 0, hits: [{ item: mine.id, pos: mine.pos, whole: null }] } as never,
      }),
    );
    render(<Transcript session="s" root={null} />);
    await waitFor(() => expect(useHive.getState().expanded[hiveKey("s", "u1")]).toBe(true));
  });
});
