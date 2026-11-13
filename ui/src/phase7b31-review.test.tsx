// Phase 7b.31's code review: the findings in the UI, each test naming the finding it pins.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { HandoffDialog } from "./chat/Handoff";
import { HANDOFF_PROMPT } from "./chat/live";
import { createFake, type Fake } from "./fake";
import type { Item } from "./generated/core";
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

afterEach(() => cleanup());

const prompt = (id: string, text: string) => ({ id, pos: 0, time: null, abandoned: false, body: { kind: "prompt", text, attachments: [], queued: false } }) as unknown as Item;
const reply = (id: string, text: string) => ({ id, pos: 1, time: null, abandoned: false, body: { kind: "reply", model: null, apiError: null, blocks: [{ kind: "text", text }] } }) as unknown as Item;

describe("finding 1: a Codex session asked for a handoff again", () => {
  test("waits for the new handoff, not the one an earlier asking left", async () => {
    const from = useHive.getState().newSession("E:/p", "E:/p");
    const old = [prompt("codex:msg_old", HANDOFF_PROMPT), reply("codex:msg_r", "The old handoff.")];
    act(() => useHive.setState({ sessions: { ...useHive.getState().sessions, [from]: { items: old, more: false, complete: true, loading: false, waiting: false, error: null } } }));
    render(<HandoffDialog />);
    await act(() => useHive.getState().askHandoff(from));
    expect(screen.queryByLabelText("Handoff")).toBeNull();
    expect(screen.getByRole("status").textContent).toContain("writing its handoff");
    // The new asking's row and its reply land: that is the handoff.
    act(() =>
      useHive.setState({
        sessions: { ...useHive.getState().sessions, [from]: { items: [...old, prompt("codex:msg_new", HANDOFF_PROMPT), reply("codex:msg_r2", "The new handoff.")], more: false, complete: true, loading: false, waiting: false, error: null } },
      }),
    );
    expect((await screen.findByLabelText<HTMLTextAreaElement>("Handoff")).value).toBe("The new handoff.");
  });
});

describe("re-review RR-A: the row asked at is no longer held", () => {
  test("an earlier asking's handoff is not taken for this one's", async () => {
    const from = useHive.getState().newSession("E:/p", "E:/p");
    const old = [prompt("codex:msg_old", HANDOFF_PROMPT), reply("codex:msg_r", "The old handoff."), reply("codex:msg_tail", "The tail.")];
    act(() => useHive.setState({ sessions: { ...useHive.getState().sessions, [from]: { items: old, more: false, complete: true, loading: false, waiting: false, error: null } } }));
    render(<HandoffDialog />);
    await act(() => useHive.getState().askHandoff(from));
    // The rows are read again without the one asked at.
    act(() => useHive.setState({ sessions: { ...useHive.getState().sessions, [from]: { items: old.slice(0, 2), more: true, complete: true, loading: false, waiting: false, error: null } } }));
    expect(screen.queryByLabelText("Handoff")).toBeNull();
  });

  // Third round: the history read whole drops the row that was newest when asked; the new
  // asking's row and reply then land, and are the handoff.
  test("the new handoff is found though the row asked at was dropped", async () => {
    const from = useHive.getState().newSession("E:/p", "E:/p");
    const old = [prompt("codex:msg_old", HANDOFF_PROMPT), reply("codex:msg_r", "The old handoff."), reply("codex:msg_tail", "The tail.")];
    act(() => useHive.setState({ sessions: { ...useHive.getState().sessions, [from]: { items: old, more: false, complete: true, loading: false, waiting: false, error: null } } }));
    render(<HandoffDialog />);
    await act(() => useHive.getState().askHandoff(from));
    const read = [...old.slice(0, 2), prompt("codex:msg_new", HANDOFF_PROMPT), reply("codex:msg_r2", "The new handoff.")];
    act(() => useHive.setState({ sessions: { ...useHive.getState().sessions, [from]: { items: read, more: false, complete: true, loading: false, waiting: false, error: null } } }));
    expect((await screen.findByLabelText<HTMLTextAreaElement>("Handoff")).value).toBe("The new handoff.");
  });
});

describe("the message list's search box", () => {
  async function openList() {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().messages["atlas-s0"]?.length ?? 0).toBeGreaterThan(2));
    const group = screen.getByRole("group", { name: "Your messages" });
    fireEvent.click(within(group).getByRole("button", { name: "List your messages" }));
    const list = screen.getByRole("dialog", { name: "Your messages in this session" });
    return { list, box: within(list).getByRole("searchbox", { name: "Search your messages" }), messages: useHive.getState().messages["atlas-s0"]! };
  }

  test("finding 5: a re-render while searching leaves the list where it was scrolled", async () => {
    const { list, box, messages } = await openList();
    fireEvent.change(box, { target: { value: messages.at(-1)!.line } });
    await waitFor(() => expect(within(list).getAllByRole("button")).toHaveLength(1));
    const ol = list.querySelector("ol")!;
    let writes = 0;
    Object.defineProperty(ol, "scrollTop", { configurable: true, get: () => 0, set: () => (writes += 1) });
    // Something else changes: the view's top row, which re-renders the jumps.
    act(() => useHive.getState().setTop("atlas-s0", messages[1]!.pos));
    act(() => useHive.getState().setTop("atlas-s0", messages[2]!.pos));
    expect(writes).toBe(0);
  });

  test("finding 6: a search's error goes once the box is cleared", async () => {
    const { list, box } = await openList();
    fake.userMessagesMatching = () => Promise.reject("session atlas-s0 is not open");
    fireEvent.change(box, { target: { value: "x" } });
    expect(await within(list).findByText(/could not run/)).toBeTruthy();
    fireEvent.change(box, { target: { value: "" } });
    expect(within(list).queryByText(/could not run/)).toBeNull();
  });

  test("re-review RR-B: cleared and typed again, an earlier search's error and matches are gone", async () => {
    const { list, box, messages } = await openList();
    fireEvent.change(box, { target: { value: messages.at(-1)!.line } });
    await waitFor(() => expect(within(list).getAllByRole("button")).toHaveLength(1));
    fake.userMessagesMatching = () => Promise.reject("session atlas-s0 is not open");
    fireEvent.change(box, { target: { value: "y" } });
    expect(await within(list).findByText(/could not run/)).toBeTruthy();
    fireEvent.change(box, { target: { value: "" } });
    fake.userMessagesMatching = () => new Promise<string[]>(() => undefined);
    fireEvent.change(box, { target: { value: "z" } });
    expect(within(list).queryByText(/could not run/)).toBeNull();
    // Until the new answer, the whole list shows, not the first search's one match.
    expect(within(list).getAllByRole("button")).toHaveLength(messages.length);
  });

  test("finding 9: typing fast asks core once, for what was typed last", async () => {
    const { box } = await openList();
    for (const value of ["a", "at", "atl", "atla"]) fireEvent.change(box, { target: { value } });
    await waitFor(() => expect(fake.calls).toContain("userMessagesMatching atlas-s0 atla"));
    expect(fake.calls.filter((c) => c.startsWith("userMessagesMatching"))).toEqual(["userMessagesMatching atlas-s0 atla"]);
  });
});
