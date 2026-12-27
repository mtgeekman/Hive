// 7b.52 (the user's request of 2026-12-26): the messages sessions leave the user stay in a pane over
// every project until answered or dismissed; a reply goes to the session, quoting the message.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { InboxMessage } from "./generated/core";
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
    await act(async () => useHive.getState().setFeature("inbox", false));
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
