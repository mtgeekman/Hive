// Phase 7b.39 in the UI. Start in project, from a chat's reply, can make a new project: pick a
// folder, as Add project does, and the session opens there with the reply in its box, unsent
// (the user's request of 2026-12-03).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { Tabs } from "./chat/Tabs";
import { agentName } from "./chat/ActiveAgents";
import { AgyUsageBars } from "./chrome/Usage";
import { CHAT_DEFAULT, createFake, type Fake } from "./fake";
import type { Overview } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();

/** Every session the overview's first tile lists now. */
const holdersOf = () => useHive.getState().overview?.tiles[0]?.sessions ?? [];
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

  // 7b.39 review finding 4: Fork on an Antigravity session (t516) had no way in from the UI.
  test("an Antigravity tab's menu forks it on Antigravity; a Claude tab's offers no Fork", async () => {
    const overview = (await fake.overview()) as Overview;
    const tile = overview.tiles[0]!;
    tile.sessions = [summary("g1", "antigravity"), ...tile.sessions];
    act(() => useHive.setState({ overview }));
    render(<Tabs project={tile.key} sessions={[summary("g1", "antigravity"), summary("c1")]} current="g1" root={tile.path} />);
    fireEvent.contextMenu(screen.getByRole("tab", { name: /g1/ }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Fork" }));
    const forks = Object.values(useHive.getState().drafts).filter((d) => d.start.kind === "fork");
    expect(forks).toEqual([expect.objectContaining({ project: tile.key, start: { kind: "fork", from: "g1" }, engine: "antigravity" })]);
    cleanup();
    render(<Tabs project="E:/p" sessions={[summary("c1")]} current="c1" root="E:/p" />);
    fireEvent.contextMenu(screen.getByRole("tab", { name: /c1/ }));
    expect(screen.queryByRole("menuitem", { name: "Fork" })).toBeNull();
  });

  // 2026-12-04 (option A; the deferred row "copies never deleted"): Remove from Hive, with a
  // confirm, takes the session off Hive's list; agy keeps its own conversation.
  test("Remove from Hive asks first, then takes the session off the list", async () => {
    const overview = (await fake.overview()) as Overview;
    const tile = overview.tiles[0]!;
    tile.sessions = [summary("g1", "antigravity"), ...tile.sessions];
    act(() => useHive.setState({ overview }));
    render(<Tabs project={tile.key} sessions={[summary("g1", "antigravity")]} current="g1" root={tile.path} />);
    fireEvent.contextMenu(screen.getByRole("tab", { name: /g1/ }));
    fireEvent.click(screen.getByRole("menuitem", { name: /^Remove from Hive/ }));
    const dialog = screen.getByRole("alertdialog", { name: /Remove/ });
    expect(within(dialog).getByText(/Antigravity keeps its own record/)).toBeDefined();
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(fake.calls.some((c) => c.startsWith("agyRemove"))).toBe(false);
    fireEvent.contextMenu(screen.getByRole("tab", { name: /g1/ }));
    fireEvent.click(screen.getByRole("menuitem", { name: /^Remove from Hive/ }));
    fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(fake.calls).toContain("agyRemove g1"));
    await waitFor(() => expect(holdersOf().some((s) => s.id === "g1")).toBe(false));
    cleanup();
    render(<Tabs project={tile.key} sessions={[summary("c1")]} current="c1" root={tile.path} />);
    fireEvent.contextMenu(screen.getByRole("tab", { name: /c1/ }));
    expect(screen.queryByRole("menuitem", { name: /^Remove from Hive/ })).toBeNull();
  });

  // Review of 32e00f5, finding 4: Esc with the focus off the dialog (on the page) closes it, and
  // reaches nothing behind it, so it cannot stop a turn.
  test("Esc closes Remove from Hive's question first, wherever the focus is", () => {
    render(<Tabs project="E:/p" sessions={[summary("g1", "antigravity")]} current="g1" root="E:/p" />);
    fireEvent.contextMenu(screen.getByRole("tab", { name: /g1/ }));
    fireEvent.click(screen.getByRole("menuitem", { name: /^Remove from Hive/ }));
    expect(screen.getByRole("alertdialog")).toBeDefined();
    const esc = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
    act(() => {
      document.body.dispatchEvent(esc);
    });
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(esc.defaultPrevented).toBe(true);
    // With the focus in something over it, that takes the Esc (review of b91e3de, finding 3).
    fireEvent.contextMenu(screen.getByRole("tab", { name: /g1/ }));
    fireEvent.click(screen.getByRole("menuitem", { name: /^Remove from Hive/ }));
    const over = document.createElement("input");
    document.body.appendChild(over);
    const theirs = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
    act(() => {
      over.dispatchEvent(theirs);
    });
    expect(screen.getByRole("alertdialog")).toBeDefined();
    expect(theirs.defaultPrevented).toBe(false);
    over.remove();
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

describe("7b.39: Antigravity's limits in the top bar (the spec's amendment of 2026-12-03)", () => {
  const usage = {
    groups: [
      {
        name: "Gemini Models",
        windows: [
          { used: 0.2, minutes: 10080, resetsAt: Math.floor(Date.now() / 1000) + 86_400 },
          { used: 0.5, minutes: 300, resetsAt: Math.floor(Date.now() / 1000) + 3_600 },
        ],
      },
    ],
    seenMs: Date.now(),
  };

  test("each group in use shows its windows while agy is here", () => {
    act(() => useHive.setState({ agyInstalled: true, agyUsage: usage, agyUsageFresh: true }));
    render(<AgyUsageBars />);
    expect(screen.getByRole("meter", { name: "Gemini 7-day limit" }).getAttribute("aria-valuenow")).toBe("20");
    expect(screen.getByRole("meter", { name: "Gemini 5-hour limit" }).getAttribute("aria-valuenow")).toBe("50");
  });

  // 7b.39 review finding 9: a group of several words read by its first alone ("Claude").
  test("a group of several words is named whole", () => {
    const both = { ...usage, groups: [{ ...usage.groups[0]!, name: "Claude and GPT Models" }] };
    act(() => useHive.setState({ agyInstalled: true, agyUsage: both, agyUsageFresh: true }));
    render(<AgyUsageBars />);
    expect(screen.getByText("Claude and GPT 7d")).toBeDefined();
  });

  test("nothing shows while agy is not here, or before any read", () => {
    act(() => useHive.setState({ agyInstalled: false, agyUsage: usage }));
    render(<AgyUsageBars />);
    expect(screen.queryByRole("meter")).toBeNull();
    cleanup();
    act(() => useHive.setState({ agyInstalled: true, agyUsage: null }));
    render(<AgyUsageBars />);
    expect(screen.queryByRole("meter")).toBeNull();
  });

  test("read at start, and a new read from the shell replaces it", async () => {
    fake.agyKeptUsage = usage;
    act(() => {
      useHive.getState().start();
    });
    await waitFor(() => expect(useHive.getState().agyUsage).toEqual(usage));
    const newer = { ...usage, seenMs: usage.seenMs + 1 };
    act(() => fake.live.emitAgyUsage(newer));
    expect(useHive.getState().agyUsage).toEqual(newer);
    expect(useHive.getState().agyUsageFresh).toBe(true);
  });
});
