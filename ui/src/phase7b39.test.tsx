// Phase 7b.39 in the UI. Start in project, from a chat's reply, can make a new project: pick a
// folder, as Add project does, and the session opens there with the reply in its box, unsent
// (the user's request of 2026-12-03).

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { Tabs } from "./chat/Tabs";
import { agentName } from "./chat/ActiveAgents";
import { CHAT_DEFAULT, createFake, type Fake } from "./fake";
import type { Overview } from "./generated/core";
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

afterEach(cleanup);

/** A chat on screen, Start in project's picker open on its newest reply. */
async function pickerOpen() {
  const now = Date.now();
  fake.state.chat = {
    folder: CHAT_DEFAULT,
    folders: [
      {
        key: CHAT_DEFAULT,
        path: CHAT_DEFAULT,
        lastActiveMs: now,
        sessions: [{ id: "chat-new", title: "Plan a recipe app", lastPrompt: null, modifiedMs: now, live: "notLive" }],
        live: 0,
        busy: 0,
        unsaved: 0,
      },
    ],
  };
  render(<App />);
  await findTile("cinder");
  act(() => useHive.getState().openSession(CHAT_DEFAULT, "chat-new"));
  await screen.findByRole("heading", { name: "Chat" });
  fireEvent.click((await screen.findAllByRole("button", { name: "Message actions" })).at(-1)!);
  fireEvent.click(screen.getByRole("menuitem", { name: "Start in project..." }));
  return screen.getByRole("dialog", { name: "Start in project" });
}

describe("7b.39: Load again on an Antigravity session (decided 2026-12-03)", () => {
  const DAY = 86_400_000;
  const summary = (id: string, engine?: "antigravity") => ({
    id,
    title: id,
    lastPrompt: null,
    modifiedMs: Date.now() - DAY,
    live: "notLive" as const,
    ...(engine ? { engine } : {}),
  });

  test("an Antigravity tab's menu offers it; a Claude tab's does not", () => {
    render(<Tabs project="E:/p" sessions={[summary("g1", "antigravity"), summary("c1")]} current="g1" root="E:/p" />);
    fireEvent.contextMenu(screen.getByRole("tab", { name: /g1/ }));
    expect(screen.getByRole("menuitem", { name: "Load again from Antigravity" })).toBeDefined();
    fireEvent.keyDown(document, { key: "Escape" });
    cleanup();
    render(<Tabs project="E:/p" sessions={[summary("c1")]} current="c1" root="E:/p" />);
    fireEvent.contextMenu(screen.getByRole("tab", { name: /c1/ }));
    expect(screen.queryByRole("menuitem", { name: "Load again from Antigravity" })).toBeNull();
  });

  test("it lets go of the session's rows, then starts its agy, which loads into a fresh log", async () => {
    const overview = (await fake.overview()) as Overview;
    const tile = overview.tiles[0]!;
    tile.sessions = [summary("agy-1", "antigravity"), ...tile.sessions];
    act(() =>
      useHive.setState({
        overview,
        sessions: { "agy-1": { items: [], more: false, complete: true, loading: false, waiting: false, error: null } },
      }),
    );
    await act(() => useHive.getState().loadAgainAgy("agy-1"));
    const order = fake.calls.filter((c) => c.startsWith("agyLoadAgain") || c.startsWith("warm") || c.startsWith("openSession agy-1"));
    expect(order[0]).toBe("agyLoadAgain agy-1");
    expect(order).toContain("warm agy-1 resume");
  });

  test("a refusal (its agy running) is shown, and nothing starts", async () => {
    const overview = (await fake.overview()) as Overview;
    overview.tiles[0]!.sessions = [summary("agy-1", "antigravity"), ...overview.tiles[0]!.sessions];
    act(() => useHive.setState({ overview }));
    fake.agyLoadAgain = async () => {
      throw "This Antigravity session is running: stop it first to load it again.";
    };
    await act(() => useHive.getState().loadAgainAgy("agy-1"));
    expect(useHive.getState().error).toContain("stop it first");
    expect(fake.calls.some((c) => c.startsWith("warm agy-1"))).toBe(false);
  });
});

describe("7b.39: Start in project makes a new project", () => {
  test("New project picks a folder and opens a session there with the reply in its box", async () => {
    const picker = await pickerOpen();
    fake.live.folder = "E:\\dev\\brand-new";
    await act(async () => {
      fireEvent.click(within(picker).getByRole("button", { name: "New project..." }));
    });
    expect(fake.calls).toContain("pickFolder");
    expect(screen.queryByRole("dialog", { name: "Start in project" })).toBeNull();
    const view = useHive.getState().view;
    expect(view).toMatchObject({ kind: "session", project: "E:\\dev\\brand-new" });
    if (view.kind !== "session") return;
    expect(useHive.getState().drafts[view.session]?.cwd).toBe("E:\\dev\\brand-new");
    expect(useHive.getState().fromChat[view.session]).toBe("chat-new");
    const box = await screen.findByRole<HTMLTextAreaElement>("textbox", { name: "Message" });
    expect(box.value.length).toBeGreaterThan(0);
    expect(fake.calls.some((c) => c.startsWith("send "))).toBe(false);
  });

  test("a folder that is already a project starts there, as picking it from the list does", async () => {
    const picker = await pickerOpen();
    // Windows's own spelling may differ in case from the tile's.
    fake.live.folder = "e:\\DEV\\Cinder";
    await act(async () => {
      fireEvent.click(within(picker).getByRole("button", { name: "New project..." }));
    });
    expect(useHive.getState().view).toMatchObject({ kind: "session", project: "E:\\dev\\cinder" });
  });

  test("the folder picker cancelled leaves the dialog open", async () => {
    const picker = await pickerOpen();
    fake.live.folder = null;
    await act(async () => {
      fireEvent.click(within(picker).getByRole("button", { name: "New project..." }));
    });
    expect(screen.getByRole("dialog", { name: "Start in project" })).toBeDefined();
    expect(useHive.getState().view).toMatchObject({ kind: "session", session: "chat-new" });
  });

  test("a chat's folder is refused, as a chat is no project", async () => {
    const picker = await pickerOpen();
    fake.live.folder = CHAT_DEFAULT;
    await act(async () => {
      fireEvent.click(within(picker).getByRole("button", { name: "New project..." }));
    });
    expect(useHive.getState().error).toContain("chat");
    expect(useHive.getState().view).toMatchObject({ kind: "session", session: "chat-new" });
  });

  test("Save to project notes offers no new project", async () => {
    await pickerOpen();
    act(() => useHive.getState().closeChatHandoff());
    fireEvent.click((await screen.findAllByRole("button", { name: "Message actions" })).at(-1)!);
    fireEvent.click(screen.getByRole("menuitem", { name: "Save to project notes..." }));
    const notes = screen.getByRole("dialog", { name: "Save to project notes" });
    expect(within(notes).queryByRole("button", { name: "New project..." })).toBeNull();
  });
});

describe("7b.39: an Antigravity agent's tab", () => {
  test("is named by its model, agy's default model as Antigravity; Codex's and a server's as before", () => {
    expect(agentName("agy:gemini-4-neon")).toBe("gemini-4-neon");
    expect(agentName("agy:")).toBe("Antigravity");
    expect(agentName("codex:gpt-5.6-luna")).toBe("gpt-5.6-luna");
    expect(agentName("qwen3-coder")).toBe("qwen3-coder");
  });
});
