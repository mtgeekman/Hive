// Phase 7b.47 t659 (the user's item of 2026-12-05): Restart session on a session tab's menu, so its
// process reads its MCP servers and environment again. Offered on every session, asleep or not (the
// user's choice, 2026-12-08), and greyed out while a turn runs or a card waits.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { Tabs } from "./chat/Tabs";
import { createFake, type Fake } from "./fake";
import type { LiveState } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(cleanup);

const summary = (id: string) => ({ id, title: id, lastPrompt: null, modifiedMs: Date.now() - 60_000, live: "notLive" as const });

function menuOn(id: string) {
  render(<Tabs project="E:/p" sessions={[summary(id)]} current={id} root="E:/p" />);
  fireEvent.contextMenu(screen.getByRole("tab", { name: new RegExp(id) }));
  return screen.getByRole("menuitem", { name: "Restart session" }) as HTMLButtonElement;
}

const live = (more: Partial<LiveState>) =>
  ({ session: "s1", process: { kind: "live", pid: 7 }, turn: { kind: "idle" }, cards: [], sites: [], proposals: [], elicitations: [], agentCards: [], ...more }) as unknown as LiveState;

describe("7b.47 t659: Restart session", () => {
  test("is on an asleep session's menu, and restarts it", () => {
    const restartSession = vi.fn();
    act(() => useHive.setState({ restartSession }));
    const item = menuOn("s1");
    expect(item.disabled).toBe(false);
    fireEvent.click(item);
    expect(restartSession).toHaveBeenCalledWith("s1");
    expect(screen.queryByRole("menu", { name: "Session tab" })).toBeNull();
  });

  test("is greyed out, saying why, while a turn runs or a card waits", () => {
    act(() => useHive.setState({ live: { s1: live({ turn: { kind: "working", sinceMs: 0 } }) } }));
    let item = menuOn("s1");
    expect(item.disabled).toBe(true);
    expect(item.title).toMatch(/A turn is running/);
    cleanup();
    act(() => useHive.setState({ live: { s1: live({ cards: [{} as never] }) } }));
    item = menuOn("s1");
    expect(item.disabled).toBe(true);
    expect(item.title).toMatch(/A card is waiting/);
    cleanup();
    act(() => useHive.setState({ live: { s1: live({}) } }));
    expect(menuOn("s1").disabled).toBe(false);
  });

  test("is not offered on a hidden session's menu", async () => {
    const settings = await fake.settings();
    act(() => useHive.setState({ settings: { ...settings, hiddenSessions: { "E:/p": ["s2"] } } }));
    render(<Tabs project="E:/p" sessions={[summary("s1"), summary("s2")]} current="s1" root="E:/p" />);
    fireEvent.click(screen.getByRole("button", { name: "Hidden (1)" }));
    fireEvent.contextMenu(within(screen.getByRole("group", { name: "Hidden sessions" })).getByRole("menuitem", { name: /s2/ }));
    expect(screen.getByRole("menuitem", { name: "Unhide" })).toBeDefined();
    expect(screen.queryByRole("menuitem", { name: "Restart session" })).toBeNull();
  });

  test("the store hands the engine the session's target", async () => {
    const tile = fake.state.tiles[0]!;
    const session = tile.sessions[0]!.id;
    const overview = await fake.overview();
    act(() => useHive.setState({ overview }));
    act(() => useHive.getState().restartSession(session));
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith(`restartSession ${session}`))).toBe(true));
  });
});
