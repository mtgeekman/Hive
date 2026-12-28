// 7b.52 (the user's request of 2026-12-26): the messages sessions leave the user stay in a pane over
// every project until answered or dismissed; a reply goes to the session, quoting the message.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { InboxMessage, LiveState } from "./generated/core";
import { setIpc } from "./ipc";
import { replyText, useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
let focus: { mockReturnValue(v: boolean): unknown };

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  focus = vi.spyOn(document, "hasFocus").mockReturnValue(true);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

async function atlas() {
  render(<App />);
  await findTile("atlas");
  return useHive.getState().overview!.tiles.find((t) => t.name === "atlas")!;
}
const message = (project: string, session: string, more: Partial<InboxMessage> = {}): InboxMessage => ({
  id: "m1",
  project,
  session,
  title: "Schema choice",
  text: "Two ways to store it.",
  wantsAnswer: true,
  atMs: 1_000,
  read: false,
  standing: "open",
  ...more,
});
const liveState = (session: string): LiveState => ({
  session,
  revision: 900,
  textSeq: 0,
  process: { kind: "asleep" },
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
  proposals: [],
  elicitations: [],
});
const button = () => screen.getByRole("button", { name: /^Messages from sessions/ });
const pane = () => screen.queryByRole("region", { name: "Messages from sessions" });

describe("the messages sessions leave", () => {
  test("one is counted and marked at once, and read only in front of the user", async () => {
    const tile = await atlas();
    expect(button().textContent).toBe("Messages");
    focus.mockReturnValue(false);
    act(() => fake.leaveMessage(message(tile.key, tile.sessions[0]!.id)));
    expect(button().getAttribute("aria-label")).toBe("Messages from sessions: 1, 1 unread");
    expect((await findTile("atlas")).textContent).toContain("1 message");
    fireEvent.click(button());
    expect(within(pane()!).getByText("Two ways to store it.")).toBeDefined();
    expect(within(pane()!).getByText("atlas")).toBeDefined();
    expect(fake.calls).not.toContain("readInbox");
    act(() => void window.dispatchEvent(new Event("focus")));
    await waitFor(() => expect(button().getAttribute("aria-label")).toBe("Messages from sessions: 1, 0 unread"));
    // Read, it is still there.
    expect(within(pane()!).getByText("Schema choice")).toBeDefined();
  });

  test("in a session the pane stands in the right panel's place, and is a column elsewhere", async () => {
    const tile = await atlas();
    fireEvent.click(button());
    expect(pane()!.parentElement!.className).toBe("workspace");
    act(() => useHive.getState().openSession(tile.key, tile.sessions[0]!.id));
    // Straight before the panel, which the stylesheet then hides (`.inbox-pane + .right-panel`).
    await waitFor(() => expect(pane()!.nextElementSibling?.getAttribute("aria-label")).toBe("This session"));
    expect(pane()!.classList.contains("right-panel")).toBe(true);
    expect(screen.getAllByRole("region", { name: "Messages from sessions" })).toHaveLength(1);
    fireEvent.click(within(pane()!).getByRole("button", { name: "Close" }));
    expect(pane()).toBeNull();
    expect(screen.getByRole("complementary", { name: "This session" })).toBeDefined();
  });

  test("a reply goes to its session quoting it, and takes it away", async () => {
    const tile = await atlas();
    const session = tile.sessions[0]!.id;
    act(() => fake.leaveMessage(message(tile.key, session)));
    fireEvent.click(button());
    const box = screen.getByRole("textbox", { name: "Reply to Schema choice" });
    fireEvent.change(box, { target: { value: "The second." } });
    // Closed and opened again, what was typed is kept.
    fireEvent.click(button());
    expect(pane()).toBeNull();
    fireEvent.click(button());
    const again = screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Reply to Schema choice" });
    expect(again.value).toBe("The second.");
    const send = vi.spyOn(fake, "send");
    fireEvent.keyDown(again, { key: "Enter" });
    await waitFor(() => expect(fake.calls).toContain("closeInbox m1 true"));
    expect(send).toHaveBeenCalledTimes(1);
    const [target, outgoing] = send.mock.calls[0]!;
    expect(target.session).toBe(session);
    expect(outgoing.text).toBe("In reply to the message you left me:\n\n> Schema choice\n> Two ways to store it.\n\nThe second.");
    await waitFor(() => expect(screen.queryByText("Schema choice")).toBeNull());
    expect(useHive.getState().inboxDrafts).toEqual({});
  });

  test("a reply whose session is then refused keeps the message and the words", async () => {
    const tile = await atlas();
    const session = tile.sessions[0]!.id;
    act(() => fake.leaveMessage(message(tile.key, session)));
    fireEvent.click(button());
    const box = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Reply to Schema choice" });
    fireEvent.change(box(), { target: { value: "The second." } });
    // The engine takes the send, then finds the session open in a terminal.
    const send = vi.spyOn(fake, "send").mockResolvedValue(undefined);
    fireEvent.click(within(pane()!).getByRole("button", { name: "Reply" }));
    await waitFor(() => expect(send).toHaveBeenCalled());
    const live = (more: Partial<LiveState>) => fake.live.emitState({ ...liveState(session), ...more });
    act(() => live({ revision: 901, process: { kind: "starting" } }));
    act(() => live({ revision: 902, process: { kind: "asleep" }, refused: { kind: "elsewhere" }, notice: "This session is open in a terminal." }));
    await waitFor(() => expect(useHive.getState().error).toContain("This session is open in a terminal."));
    expect(fake.calls).not.toContain("closeInbox m1 true");
    await waitFor(() => expect(box().disabled).toBe(false));
    expect(box().value).toBe("The second.");
    // Once it runs, the same reply goes and the message with it.
    fireEvent.click(within(pane()!).getByRole("button", { name: "Reply" }));
    await waitFor(() => expect(send).toHaveBeenCalledTimes(2));
    expect(fake.calls).not.toContain("closeInbox m1 true");
    act(() => live({ revision: 903, process: { kind: "live", pid: 1, sinceMs: 1 } }));
    await waitFor(() => expect(fake.calls).toContain("closeInbox m1 true"));
  });

  test("a Codex session has the reply once its turn runs, and one reply goes at a time", async () => {
    const tile = await atlas();
    const session = tile.sessions[0]!.id;
    act(() => {
      fake.leaveMessage(message(tile.key, session));
      useHive.setState({ drafts: { [session]: { project: tile.key, cwd: tile.path, start: { kind: "resume" }, engine: "codex" } } as unknown as ReturnType<typeof useHive.getState>["drafts"] });
    });
    fireEvent.click(button());
    fireEvent.change(screen.getByRole("textbox", { name: "Reply to Schema choice" }), { target: { value: "The second." } });
    const send = vi.spyOn(fake, "send").mockResolvedValue(undefined);
    const reply = () => screen.getByRole<HTMLButtonElement>("button", { name: /^(Reply|Sending…)$/ });
    fireEvent.click(reply());
    await waitFor(() => expect(send).toHaveBeenCalledTimes(1));
    // Its process runs, its thread not yet open; the pane opened again sends nothing more.
    act(() => fake.live.emitState({ ...liveState(session), revision: 901, process: { kind: "live", pid: 1, sinceMs: 1 } }));
    fireEvent.click(button());
    fireEvent.click(button());
    expect(reply().disabled).toBe(true);
    await act(async () => void (await useHive.getState().replyInbox(message(tile.key, session), "The second.")));
    expect(send).toHaveBeenCalledTimes(1);
    expect(fake.calls).not.toContain("closeInbox m1 true");
    act(() => fake.live.emitState({ ...liveState(session), revision: 902, refused: { kind: "failed" }, notice: "no rollout found" }));
    await waitFor(() => expect(useHive.getState().error).toContain("no rollout found"));
    await waitFor(() => expect(reply().disabled).toBe(false));
    fireEvent.click(reply());
    await waitFor(() => expect(send).toHaveBeenCalledTimes(2));
    act(() => fake.live.emitState({ ...liveState(session), revision: 903, process: { kind: "live", pid: 1, sinceMs: 1 }, turn: { kind: "working", sinceMs: 1 } }));
    await waitFor(() => expect(fake.calls).toContain("closeInbox m1 true"));
  });

  test("a Codex process that quits or restarts before its turn gives the reply back", async () => {
    const tile = await atlas();
    const session = tile.sessions[0]!.id;
    act(() => {
      fake.leaveMessage(message(tile.key, session));
      useHive.setState({ drafts: { [session]: { project: tile.key, cwd: tile.path, start: { kind: "resume" }, engine: "codex" } } as unknown as ReturnType<typeof useHive.getState>["drafts"] });
    });
    fireEvent.click(button());
    fireEvent.change(screen.getByRole("textbox", { name: "Reply to Schema choice" }), { target: { value: "The second." } });
    const send = vi.spyOn(fake, "send").mockResolvedValue(undefined);
    const reply = () => screen.getByRole<HTMLButtonElement>("button", { name: /^(Reply|Sending…)$/ });
    const live = { kind: "live", pid: 1, sinceMs: 1 } as const;
    fireEvent.click(reply());
    await waitFor(() => expect(send).toHaveBeenCalledTimes(1));
    act(() => fake.live.emitState({ ...liveState(session), revision: 901, process: live }));
    act(() => fake.live.emitState({ ...liveState(session), revision: 902, notice: "codex ended by itself" }));
    await waitFor(() => expect(useHive.getState().error).toContain("codex ended by itself"));
    await waitFor(() => expect(reply().disabled).toBe(false));
    // A restart drops the message while a process stays up.
    fireEvent.click(reply());
    await waitFor(() => expect(send).toHaveBeenCalledTimes(2));
    const { uuid, text } = send.mock.calls[1]![1];
    const sent = [{ uuid, text, attachments: 0, sentMs: 1, joinedTurn: false }];
    act(() => fake.live.emitState({ ...liveState(session), revision: 903, process: live, sent }));
    expect(reply().disabled).toBe(true);
    act(() => fake.live.emitState({ ...liveState(session), revision: 904, process: live }));
    await waitFor(() => expect(reply().disabled).toBe(false));
    expect(fake.calls).not.toContain("closeInbox m1 true");
  });

  test("Esc over a tile's menu closes the menu and leaves the pane", async () => {
    await atlas();
    fireEvent.click(button());
    fireEvent.contextMenu(await findTile("atlas"));
    expect(screen.getByRole("menu")).toBeDefined();
    fireEvent.keyDown(document.body, { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(pane()).not.toBeNull();
    // So does one that ends a painting, typed in its name box.
    fireEvent.click(screen.getByRole("button", { name: "New region" }));
    fireEvent.keyDown(screen.getByLabelText("Region name"), { key: "Escape" });
    expect(screen.queryByLabelText("Region name")).toBeNull();
    expect(pane()).not.toBeNull();
    fireEvent.keyDown(document.body, { key: "Escape" });
    expect(pane()).toBeNull();
  });

  test("a reply that does not go keeps the message and the words", async () => {
    const tile = await atlas();
    act(() => fake.leaveMessage(message(tile.key, tile.sessions[0]!.id)));
    fireEvent.click(button());
    fireEvent.change(screen.getByRole("textbox", { name: "Reply to Schema choice" }), { target: { value: "The second." } });
    const send = vi.spyOn(fake, "send").mockRejectedValue("claude would not start");
    fireEvent.click(within(pane()!).getByRole("button", { name: "Reply" }));
    await waitFor(() => expect(useHive.getState().error).toContain("claude would not start"));
    expect(fake.calls).not.toContain("closeInbox m1 true");
    await waitFor(() => expect(screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Reply to Schema choice" }).disabled).toBe(false));
    // At a usage limit it asks first, as the message box does.
    send.mockResolvedValue(undefined);
    vi.spyOn(fake, "pastLimit").mockResolvedValue("Claude is at 95% of its week.");
    fireEvent.click(within(pane()!).getByRole("button", { name: "Reply" }));
    fireEvent.click(await screen.findByRole("button", { name: "Send anyway" }));
    await waitFor(() => expect(send).toHaveBeenCalledTimes(2));
    act(() => fake.live.emitState({ ...liveState(tile.sessions[0]!.id), process: { kind: "live", pid: 1, sinceMs: 1 } }));
    await waitFor(() => expect(fake.calls).toContain("closeInbox m1 true"));
    expect(send.mock.calls.map((c) => c[2])).toEqual([false, true]);
  });

  test("Dismiss takes one away and Show in chat goes to where it was left", async () => {
    const tile = await atlas();
    const session = tile.sessions[0]!.id;
    act(() => {
      fake.leaveMessage(message(tile.key, session));
      fake.leaveMessage(message(tile.key, "gone", { id: "m2", title: "From a session deleted", atMs: 2_000 }));
    });
    fireEvent.click(button());
    const gone = screen.getByRole("listitem", { name: "From a session deleted" });
    expect(within(gone).getAllByRole("button").map((b) => b.textContent)).toEqual(["Dismiss"]);
    fireEvent.click(within(gone).getByRole("button", { name: "Dismiss" }));
    await waitFor(() => expect(screen.queryByText("From a session deleted")).toBeNull());
    expect(fake.calls).toContain("closeInbox m2 false");
    const jumpTo = vi.fn(async () => {});
    fake.timePlace = { item: "line:x", pos: 7 };
    act(() => useHive.setState({ jumpTo }));
    fireEvent.click(screen.getByRole("button", { name: "Show in chat" }));
    await waitFor(() => expect(jumpTo).toHaveBeenCalledWith(session, { item: "line:x", pos: 7 }));
    expect(fake.calls).toContain(`locateTime ${session} 1000`);
    expect(useHive.getState().view).toMatchObject({ kind: "session", session });
  });

  test("Esc in the pane closes it and nothing else, and the switch takes it all away", async () => {
    const tile = await atlas();
    const session = tile.sessions[0]!.id;
    act(() => {
      fake.leaveMessage(message(tile.key, session));
      useHive.getState().openSession(tile.key, session);
    });
    fireEvent.click(button());
    fireEvent.keyDown(screen.getByRole("textbox", { name: "Reply to Schema choice" }), { key: "Escape" });
    expect(pane()).toBeNull();
    expect(useHive.getState().view.kind).toBe("session");
    fireEvent.click(button());
    // From the header's button, where opening it leaves the focus: no turn stops, nothing leaves.
    const interrupt = vi.fn();
    act(() => useHive.setState({ interrupt, live: { [session]: { ...liveState(session), process: { kind: "live", pid: 1, sinceMs: 1 }, turn: { kind: "working" } as LiveState["turn"] } } }));
    fireEvent.keyDown(button(), { key: "Escape" });
    expect(pane()).toBeNull();
    expect(interrupt).not.toHaveBeenCalled();
    expect(useHive.getState().view.kind).toBe("session");
    fireEvent.click(button());
    const counted = () => within(screen.getByRole("navigation", { name: "Projects" })).queryAllByRole("button", { name: /1 message$/ });
    expect(counted()).toHaveLength(1);
    await act(async () => useHive.getState().setFeature("inbox", false));
    expect(counted()).toHaveLength(0);
    expect(pane()).toBeNull();
    expect(screen.queryByRole("button", { name: /^Messages from sessions/ })).toBeNull();
  });

  test("a message left while a call is under way is not lost to the call's older answer", async () => {
    const tile = await atlas();
    const session = tile.sessions[0]!.id;
    act(() => fake.leaveMessage(message(tile.key, session)));
    let answer: (open: InboxMessage[]) => void = () => {};
    vi.spyOn(fake, "readInbox").mockImplementationOnce(() => new Promise((r) => (answer = r)));
    act(() => useHive.getState().readInbox());
    await waitFor(() => expect(fake.readInbox).toHaveBeenCalled());
    act(() => fake.leaveMessage(message(tile.key, session, { id: "m2", title: "Later", atMs: 2_000 })));
    await act(async () => answer([message(tile.key, session, { read: true })]));
    await waitFor(() => expect(useHive.getState().inbox.map((m) => m.id)).toEqual(["m2", "m1"]));
  });

  test("a long message is quoted by its start", () => {
    const quoted = replyText({ title: "T", text: `${"x".repeat(700)}` }, " ok ");
    expect(quoted).toContain(`> ${"x".repeat(600)}…\n\nok`);
  });
});

describe("the right panel's divider", () => {
  const rect = (left: number, width: number) => ({ left, right: left + width, width, top: 0, bottom: 800, height: 800, x: left, y: 0, toJSON: () => ({}) });
  const kept = () => fake.calls.filter((c) => c.startsWith("setRightPanelWidth"));
  const drag = (grip: HTMLElement, to: number) => {
    fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientX: 1080 });
    fireEvent.pointerMove(grip, { buttons: 1, pointerId: 1, clientX: to });
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: to });
  };
  /** A 1400 px chat, its panel 320 px wide at the right. */
  async function open() {
    const tile = await atlas();
    act(() => useHive.getState().openSession(tile.key, tile.sessions[0]!.id));
    const panel = await screen.findByRole("complementary", { name: "This session" });
    vi.spyOn(panel, "getBoundingClientRect").mockReturnValue(rect(1080, 320));
    vi.spyOn(panel.parentElement!, "getBoundingClientRect").mockReturnValue(rect(0, 1400));
    return { panel, grip: within(panel).getByRole("separator", { name: "Right panel width" }) };
  }

  test("a drag keeps the width, which Messages opens at too, and a double click the default", async () => {
    const { panel, grip } = await open();
    expect(panel.style.getPropertyValue("--panel-width")).toBe("320px");
    drag(grip, 900);
    expect(kept()).toEqual(["setRightPanelWidth 500"]);
    await waitFor(() => expect(panel.style.getPropertyValue("--panel-width")).toBe("500px"));
    fireEvent.click(button());
    expect(pane()!.style.getPropertyValue("--panel-width")).toBe("500px");
    fireEvent.doubleClick(within(pane()!).getByRole("separator", { name: "Right panel width" }));
    await waitFor(() => expect(panel.style.getPropertyValue("--panel-width")).toBe("320px"));
  });

  test("the limits hold, a side pane keeps its room, and the arrow keys move it", async () => {
    const { grip } = await open();
    drag(grip, 1390);
    drag(grip, 100);
    fireEvent.keyDown(grip, { key: "ArrowLeft" });
    fireEvent.keyDown(grip, { key: "ArrowRight" });
    expect(kept()).toEqual(["setRightPanelWidth 260", "setRightPanelWidth 900", "setRightPanelWidth 340", "setRightPanelWidth 300"]);
    fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    drag(grip, 100);
    expect(kept().at(-1)).toBe("setRightPanelWidth 720");
  });
});
