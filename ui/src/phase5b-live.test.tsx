// Phase 5b, the live chat against the fake shell: send and stream with rows that land from the
// transcript, the permission card, Stop and Esc, a session live elsewhere with Fork, a new
// session, Add project, the needs-you chip and the close dialog; and the chat's live rules.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { attach } from "./chat/Composer";
import {
  applyChanges,
  applyDeltas,
  cardSubject,
  onTheirWay,
  placeholder,
  targetFor,
  unlanded,
  waited,
} from "./chat/live";
import { createFake, type Fake } from "./fake";
import type { Item, LiveState } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { loaded } from "./test-items";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

function start() {
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  render(<App />);
}

const tile = findTile;
const calls = (prefix: string) => fake.calls.filter((c) => c.startsWith(prefix));
const message = () => screen.getByRole("textbox", { name: "Message" });

/** Opens cinder's newest session, which no process runs. */
async function openCinder() {
  start();
  fireEvent.click(await tile("cinder"));
  await screen.findByText("Reply 119");
  return "cinder-s0";
}

function item(id: string, pos: number, body: Item["body"]): Item {
  return { id, pos, time: null, abandoned: false, body };
}

function liveState(patch: Partial<LiveState>): LiveState {
  return {
    session: "s",
    revision: 1,
    textSeq: 0,
    process: { kind: "live", pid: 1, sinceMs: 0 },
    turn: { kind: "idle" },
    model: null,
    typedModel: null,
    mode: null,
    effort: null,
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
    ...patch,
  };
}

describe("the live rules", () => {
  const prompt = (id: string, pos: number, source: string | null = null) =>
    item(id, pos, { kind: "prompt", text: id, attachments: [], queued: false, source });

  test("a change upserts in file order, skips an item before the window, and removes", () => {
    const shown = [prompt("b", 2000), prompt("c", 3000)];
    const next = applyChanges(shown, [
      { op: "upsert", item: prompt("d", 4000) },
      { op: "upsert", item: prompt("a", 1000) },
      { op: "upsert", item: { ...prompt("b", 2000), abandoned: true } },
      { op: "remove", id: "c" },
    ]);
    expect(next.map((i) => i.id)).toEqual(["b", "d"]);
    expect(next[0]!.abandoned).toBe(true);
    // Old valid input: no change gives back the same list.
    expect(applyChanges(shown, [])).toBe(shown);
  });

  test("streamed text appends per block, and another reply starts afresh", () => {
    const delta = (messageId: string, index: number, text: string) => ({
      session: "s",
      messageId,
      index,
      kind: "text",
      tool: null,
      text,
      seq: 0,
    });
    const one = applyDeltas(null, [delta("m1", 0, "Hel"), delta("m1", 1, "B"), delta("m1", 0, "lo")]);
    expect(one?.blocks.map((b) => b.text)).toEqual(["Hello", "B"]);
    const two = applyDeltas(one, [delta("m2", 0, "new")]);
    expect(two).toEqual({ messageId: "m2", blocks: [{ index: 0, kind: "text", text: "new", tool: null }] });
  });

  test("a reply's streamed blocks hide as its lines land, one block per line", () => {
    const overlay = {
      messageId: "m1",
      blocks: [
        { index: 0, kind: "thinking", text: "", tool: null },
        { index: 1, kind: "text", text: "Done.", tool: null },
      ],
    };
    expect(unlanded(overlay, [])).toHaveLength(2);
    const landed = item("reply:m1", 0, {
      kind: "reply",
      model: null,
      apiError: null,
      blocks: [{ kind: "thinking", text: "" }],
    });
    expect(unlanded(overlay, [landed]).map((b) => b.index)).toEqual([1]);
  });

  test("a sent message shows until a row with its id is read", () => {
    const live = liveState({
      sent: [
        { uuid: "u1", text: "one", attachments: 0, sentMs: 0, joinedTurn: false },
        { uuid: "u2", text: "two", attachments: 0, sentMs: 0, joinedTurn: true },
      ],
    });
    expect(onTheirWay(live, [prompt("line:u1", 0, "u1")]).map((p) => p.uuid)).toEqual(["u2"]);
  });

  test("the composer's placeholder follows what the session is doing", () => {
    expect(placeholder(undefined, undefined)).toBe("Message to resume this session");
    expect(placeholder(liveState({}), undefined)).toBe("Reply to Claude");
    expect(placeholder(liveState({ turn: { kind: "working", sinceMs: 0 } }), undefined)).toBe(
      "Send a message into this turn",
    );
    const card = { requestId: "r", toolUseId: null, tool: "Bash", title: null, description: null, input: "{}", rule: null, blockedPath: null, sinceMs: 0, agentId: null, questions: [] };
    expect(placeholder(liveState({ cards: [card] }), undefined)).toBe("Reply, or answer the request above");
    expect(placeholder(undefined, { project: "p", cwd: "E:\\p", start: { kind: "new" } })).toBe("Message to start this session");
  });

  test("a target resumes unless the session is a draft", () => {
    expect(targetFor("s", "E:\\p", undefined, undefined).start).toEqual({ kind: "resume" });
    const draft = { project: "p", cwd: "E:\\q", start: { kind: "fork" as const, from: "old" } };
    const target = targetFor("s", "E:\\p", draft, { model: "haiku", effort: "low", mode: null }, true);
    expect(target).toEqual({
      session: "s",
      cwd: "E:\\q",
      start: { kind: "fork", from: "old" },
      model: "haiku",
      effort: "low",
      mode: null,
      resumeUnknown: true,
      // Only a new session names a server (item 259).
      local: null,
    });
  });

  test("a card shows the command, and how long it has waited", () => {
    expect(cardSubject('{"command":"git commit -m x","description":"Commit"}')).toBe("git commit -m x");
    expect(cardSubject('{"command":"cut')).toBe('{"command":"cut');
    expect(waited(0, 59_000)).toBe("waiting 59s");
    expect(waited(0, 3 * 60_000)).toBe("waiting 3m");
  });

  test("attachments are images, PDFs or text, within the API's sizes", async () => {
    const png = await attach(new File([new Uint8Array([1, 2, 3])], "a.png", { type: "image/png" }));
    expect(typeof png !== "string" && png.attachment).toEqual({ kind: "image", mediaType: "image/png", data: "AQID" });
    const big = await attach(new File([new Uint8Array(5 * 1024 * 1024 + 1)], "big.png", { type: "image/png" }));
    expect(big).toContain("5 MB");
    const pdf = await attach(new File(["%PDF"], "doc.pdf", { type: "application/pdf" }));
    expect(typeof pdf !== "string" && pdf.attachment.kind).toBe("pdf");
    const text = await attach(new File(["notes"], "notes.md", { type: "" }));
    expect(typeof text !== "string" && text.attachment).toEqual({ kind: "text", title: "notes.md", text: "notes" });
    const binary = await attach(new File([new Uint8Array([0, 159, 146, 150])], "x.bin"));
    expect(binary).toContain("not a text file");
  });
});

describe("the live chat", () => {
  test("a message streams, then its rows land from the transcript", async () => {
    const session = await openCinder();
    fireEvent.change(message(), { target: { value: "make it faster" } });
    fireEvent.keyDown(message(), { key: "Enter" });
    await waitFor(() => expect(calls("send")).toEqual([`send ${session} resume make it faster`]));
    expect(await screen.findByText("Sending…")).toBeDefined();
    expect(screen.getByText(/Working · .* · Esc to interrupt/)).toBeDefined();
    act(() => fake.live.reply(session, "Here is the faster loop."));
    await waitFor(() => expect(loaded(session).slice(-2)).toEqual(["make it faster", "Here is the faster loop."]));
    await waitFor(() => expect(screen.queryByText("Sending…")).toBeNull());
    expect(screen.queryByText(/Esc to interrupt/)).toBeNull();
    expect(screen.getAllByText("$0.42").length).toBeGreaterThan(0);
    expect((message() as HTMLTextAreaElement).value).toBe("");
  });

  // The user's report of 2027-01-01: an agent's first message showed as on its way, at the bottom,
  // until the chat was scrolled back to its row; several stacked up so.
  test("messages above the page shown are not still on their way; one that waits is", async () => {
    const session = await openCinder();
    const send = async (text: string) => {
      fireEvent.change(message(), { target: { value: text } });
      fireEvent.keyDown(message(), { key: "Enter" });
      await waitFor(() => expect(calls("send").at(-1)).toContain(text));
      return fake.live.liveState(session)!.sent.at(-1)!.uuid;
    };
    const sent = [await send("the first prompt"), await send("and a second")];
    const last = loaded(session).length;
    const pos = (useHive.getState().sessions[session]!.items.at(-1)?.pos ?? 0) + 1000;
    const landed = sent.map((uuid, i) => item(`line:${uuid}`, pos + i, { kind: "prompt", text: `landed ${i}`, attachments: [], queued: i > 0, source: uuid }));
    const replies = Array.from({ length: 60 }, (_, i) =>
      item(`reply:late-${i}`, pos + 100 + i, { kind: "reply", model: null, apiError: null, blocks: [{ kind: "text", text: `late ${i}` }] }),
    );
    act(() => fake.live.grow(session, [...landed, ...replies]));
    await waitFor(() => expect(loaded(session).length).toBe(last + 62));
    await send("still waiting");
    // Opened afresh, the newest page starts below both rows.
    act(() => {
      useHive.setState({ sessions: {} });
      useHive.getState().loadSession(session);
    });
    await waitFor(() => expect(loaded(session)).toHaveLength(50));
    await waitFor(() => expect(screen.getAllByText("Sending…")).toHaveLength(1));
    expect(screen.getByText("still waiting")).toBeDefined();
    // On a file so long that its start is not read yet, the page taken once it is says so.
    const open = fake.openSession;
    fake.openSession = async (s) => {
      const page = await open(s);
      delete page.sentBefore;
      return { ...page, complete: false };
    };
    act(() => {
      useHive.setState({ sessions: {} });
      useHive.getState().loadSession(session);
    });
    await waitFor(() => expect(screen.getAllByText("Sending…")).toHaveLength(3));
    act(() => fake.finishHistory(session));
    await waitFor(() => expect(screen.getAllByText("Sending…")).toHaveLength(1));
    // And so does an earlier page read before then (7b.54 review finding 2).
    act(() => {
      useHive.setState({ sessions: {} });
      useHive.getState().loadSession(session);
    });
    await waitFor(() => expect(screen.getAllByText("Sending…")).toHaveLength(3));
    const before = useHive.getState().sessions[session]!.items[0]!;
    fake.earlier = async (s) => ({ session: s, items: [{ ...before, id: "reply:above", pos: before.pos - 1 }], more: true, complete: false, sentBefore: sent });
    await act(() => useHive.getState().earlier(session));
    await waitFor(() => expect(screen.getAllByText("Sending…")).toHaveLength(1));
    // A page with nothing in it yet names none, and takes back nothing said before.
    fake.earlier = async (s) => ({ session: s, items: [], more: true, complete: false });
    await act(() => useHive.getState().earlier(session));
    expect(useHive.getState().sessions[session]!.waiting).toBe(true);
    expect(screen.getAllByText("Sending…")).toHaveLength(1);
  });

  test("Shift and Enter starts a new line instead of sending", async () => {
    await openCinder();
    fireEvent.change(message(), { target: { value: "one" } });
    fireEvent.keyDown(message(), { key: "Enter", shiftKey: true });
    expect(calls("send")).toEqual([]);
  });

  test("focusing the composer starts the session's process", async () => {
    const session = await openCinder();
    fireEvent.focus(message());
    await waitFor(() => expect(calls("warm")).toEqual([`warm ${session} resume`]));
    expect(await screen.findByText("Live · pid 4242")).toBeDefined();
  });

  test("the permission card answers the CLI, and the chip counts it", async () => {
    const session = await openCinder();
    act(() => void fake.live.ask(session, "git commit -m wip", "Bash(git commit:*)"));
    const card = await screen.findByRole("region", { name: "Claude wants to run a command" });
    expect(within(card).getByText("git commit -m wip")).toBeDefined();
    expect(within(card).getByText("waiting 1m")).toBeDefined();
    // The button says only what it does; the rule it adds is the card's own line (7b.39, task
    // t505: a long command made the button's label overflow).
    expect(within(card).getByRole("button", { name: "Always allow" })).toBeDefined();
    expect(within(card).getByText("Bash(git commit:*)").closest(".card-rule")).not.toBeNull();
    expect(await screen.findByText("1 needs you")).toBeDefined();
    expect(message().getAttribute("placeholder")).toBe("Reply, or answer the request above");
    fireEvent.click(within(card).getByRole("button", { name: "Allow once" }));
    await waitFor(() => expect(calls("answer")).toEqual([`answer ${session} req-1 allow`]));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Claude wants to run a command" })).toBeNull());
    expect(screen.queryByText("1 needs you")).toBeNull();
  });

  test("a card with no suggested rule offers no Always allow", async () => {
    const session = await openCinder();
    act(() => void fake.live.ask(session, "rm -rf build"));
    const card = await screen.findByRole("region", { name: "Claude wants to run a command" });
    expect(within(card).queryByRole("button", { name: /Always allow/ })).toBeNull();
    fireEvent.click(within(card).getByRole("button", { name: "Deny" }));
    await waitFor(() => expect(calls("answer")).toEqual([`answer ${session} req-1 deny`]));
  });

  test("Esc stops a running turn, and goes back to the hive once nothing runs", async () => {
    const session = await openCinder();
    fireEvent.change(message(), { target: { value: "long job" } });
    fireEvent.keyDown(message(), { key: "Enter" });
    await screen.findByText(/Esc to interrupt/);
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(calls("interrupt")).toEqual([`interrupt ${session}`]));
    await waitFor(() => expect(screen.queryByText(/Esc to interrupt/)).toBeNull());
    expect(useHive.getState().view.kind).toBe("session");
    fireEvent.keyDown(window, { key: "Escape" });
    expect(useHive.getState().view.kind).toBe("hive");
  });

  test("Stop stops the turn; a message sent mid-turn joins it", async () => {
    const session = await openCinder();
    fireEvent.change(message(), { target: { value: "first" } });
    fireEvent.keyDown(message(), { key: "Enter" });
    await screen.findByRole("button", { name: "Stop" });
    expect(message().getAttribute("placeholder")).toBe("Send a message into this turn");
    fireEvent.change(message(), { target: { value: "also this" } });
    fireEvent.keyDown(message(), { key: "Enter" });
    expect(await screen.findByText("Sent while Claude was working")).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(calls("interrupt")).toEqual([`interrupt ${session}`]));
  });

  test("a session live elsewhere is read-only, and Fork goes on in Hive", async () => {
    start();
    fireEvent.click(await tile("atlas"));
    await screen.findByText("Reply 119");
    expect(await screen.findByText("Read only")).toBeDefined();
    expect(message()).toHaveProperty("disabled", true);
    fireEvent.click(screen.getByRole("button", { name: "Fork into Hive" }));
    const view = useHive.getState().view;
    expect(view.kind === "session" && view.session).not.toBe("atlas-s0");
    expect(await screen.findByText(/A fork: the conversation so far is copied/)).toBeDefined();
    fireEvent.change(message(), { target: { value: "carry on" } });
    fireEvent.keyDown(message(), { key: "Enter" });
    const fork = view.kind === "session" ? view.session : "";
    await waitFor(() => expect(calls("send")).toEqual([`send ${fork} fork carry on`]));
  });

  test("a new session starts on its first message and then resumes", async () => {
    const before = await openCinder();
    fireEvent.click(screen.getByRole("button", { name: "New session" }));
    const view = useHive.getState().view;
    const session = view.kind === "session" ? view.session : "";
    expect(session).not.toBe(before);
    expect(screen.getByRole("tab", { name: /New session/ })).toBeDefined();
    expect(screen.getByText(/A new session in E:\\dev\\cinder/)).toBeDefined();
    fireEvent.change(message(), { target: { value: "hello" } });
    fireEvent.keyDown(message(), { key: "Enter" });
    await waitFor(() => expect(calls("send")).toEqual([`send ${session} new hello`]));
    act(() => fake.live.reply(session, "Hi."));
    await waitFor(() => expect(loaded(session)).toEqual(["hello", "Hi."]));
    // Its transcript exists now: the next start resumes it.
    expect(useHive.getState().drafts[session]).toBeUndefined();
  });

  test("Add project asks for a folder and opens a new session there", async () => {
    start();
    await tile("atlas");
    fireEvent.click(screen.getByRole("button", { name: "Add project" }));
    await waitFor(() => expect(calls("pickFolder")).toEqual(["pickFolder"]));
    expect(await screen.findByText(/A new session in E:\\dev\\new-project/)).toBeDefined();
    expect(screen.getByRole("heading", { name: "new-project" })).toBeDefined();
  });

  test("a cancelled folder picker opens nothing", async () => {
    start();
    await tile("atlas");
    fake.live.folder = null;
    fireEvent.click(screen.getByRole("button", { name: "Add project" }));
    await waitFor(() => expect(calls("pickFolder")).toEqual(["pickFolder"]));
    expect(useHive.getState().view.kind).toBe("hive");
  });

  test("closing while a session works asks first", async () => {
    start();
    await tile("atlas");
    act(() => fake.live.askClose());
    const dialog = await screen.findByRole("alertdialog", { name: "Close Hive?" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Keep Hive open" }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(calls("quit")).toEqual([]);
    act(() => fake.live.askClose());
    fireEvent.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Close Hive" }));
    await waitFor(() => expect(calls("quit")).toEqual(["quit"]));
  });

  // 7b.53: the shell asks in its own box when the page never says so.
  test("the page says when its close question shows, for every press", async () => {
    start();
    await tile("atlas");
    expect(calls("closeShown")).toEqual([]);
    act(() => fake.live.askClose());
    await screen.findByRole("alertdialog", { name: "Close Hive?" });
    await waitFor(() => expect(calls("closeShown")).toHaveLength(1));
    act(() => fake.live.askClose());
    await waitFor(() => expect(calls("closeShown")).toHaveLength(2));
  });

  test("text streamed in one frame is applied in one change", async () => {
    const session = await openCinder();
    let changes = 0;
    const off = useHive.subscribe((s, prev) => {
      if (s.overlays !== prev.overlays) changes++;
    });
    act(() => {
      for (const word of ["one ", "two ", "three"]) fake.live.stream(session, "m-batch", word);
    });
    await waitFor(() => expect(useHive.getState().overlays[session]?.blocks[0]?.text).toBe("one two three"));
    off();
    expect(changes).toBe(1);
  });

  test("a live state that arrives before the frame keeps its text once, not twice", async () => {
    const session = await openCinder();
    const reply = { messageId: "m-race", blocks: [{ index: 0, kind: "text", text: "Hello world", tool: null }] };
    const delta = (seq: number, text: string) => ({ session, messageId: "m-race", index: 0, kind: "text", tool: null, text, seq });
    act(() => {
      fake.live.emitText(delta(1, "Hello"));
      fake.live.emitText(delta(2, " world"));
      // Before the next frame, the engine's newer state arrives, holding that text already: its
      // textSeq says so (numbered since 7b.22's item 222).
      fake.live.emitState(liveState({ session, revision: 99, overlay: reply, textSeq: 2 }));
    });
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(useHive.getState().overlays[session]?.blocks[0]?.text).toBe("Hello world");
  });
});
