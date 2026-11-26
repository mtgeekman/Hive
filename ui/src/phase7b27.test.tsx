// Phase 7b.27 in the UI. Item 263 (the user's request, 2026-11-11): a bar at the top of an Active
// agents tab, over its history, saying when the agent started, how long it has run or ran, and
// the model it runs on.

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { AgentStatus, elapsed } from "./chat/ActiveAgents";
import { Composer } from "./chat/Composer";
import { createFake, type Fake } from "./fake";
import type { SideJob } from "./generated/core";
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

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const job = (state: string, started: string | null, ended: string | null): SideJob => ({
  id: "j",
  kind: "agent",
  name: "Explore",
  detail: "map callers",
  state,
  started,
  ended,
  task: null,
});

describe("item 263: an agent tab's status bar", () => {
  test("a length of time reads in whole seconds under a minute, as the calls' totals above", () => {
    expect(elapsed(4.7)).toBe("4s");
    expect(elapsed(59.9)).toBe("59s");
    expect(elapsed(192)).toBe("3m 12s");
    expect(elapsed(7500)).toBe("2h 5m");
    expect(elapsed(-3)).toBe("0s");
  });

  test("a running agent's time ticks each second, and its model is said once its rows name one", () => {
    vi.useFakeTimers();
    const start = Date.parse("2026-11-11T12:00:00.000Z");
    vi.setSystemTime(start + 42_000);
    render(<AgentStatus job={job("started", new Date(start).toISOString(), null)} rows={null} />);
    const bar = screen.getByRole("status", { name: "Agent status" });
    expect(bar.textContent).toContain("Running 42s");
    expect(bar.textContent).toContain("Model not known yet");
    act(() => vi.advanceTimersByTime(3_000));
    expect(bar.textContent).toContain("Running 45s");
  });

  test("an ended agent says how it ended and how long it ran; a start not read says so", () => {
    render(<AgentStatus job={job("failed", "2026-11-11T12:00:00.000Z", "2026-11-11T12:03:12.000Z")} rows={null} />);
    expect(screen.getByRole("status", { name: "Agent status" }).textContent).toContain("Failed after 3m 12s");
    cleanup();
    render(<AgentStatus job={job("done", null, null)} rows={null} />);
    const bar = screen.getByRole("status", { name: "Agent status" });
    expect(bar.textContent).toContain("Started at a time not known");
    expect(bar.textContent).toContain("Done");
    expect(bar.textContent).not.toContain("after");
  });

  test("in the pane, the tab shown has the bar over its history, with its model", async () => {
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    fireEvent.click(screen.getByRole("button", { name: /^Active agents/ }));
    const pane = await screen.findByRole("region", { name: /^Active agents/ });
    fireEvent.click(within(pane).getByRole("tab", { name: /Found 23/ }));
    expect(await within(pane).findByText("The task given to cinder-s0-j2")).toBeTruthy();
    const bar = within(pane).getByRole("status", { name: "Agent status" });
    // The fake's Explore started six minutes ago and ended five minutes ago.
    expect(bar.textContent).toContain("Done after 1m 0s");
    expect(bar.textContent).toContain("claude-haiku-5-5");
  });
});

describe("item 264: agents a session starts on another model", () => {
  const QWEN = { id: "qwen", name: "Qwen on llama", url: "http://localhost:8080", model: "qwen3-coder", context: 262144, sessions: null };
  const SESSION = "cinder-s0";

  async function chat() {
    fake.settingsState = { ...fake.settingsState, localServers: [QWEN] };
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    await act(() => fake.live.warm({ session: SESSION, cwd: "E:/dev/cinder", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
  }

  test("a start asks on a card naming the server, and Always allow is kept for the session", async () => {
    await chat();
    act(() => fake.live.askAgent(SESSION, { requestId: "r1", model: "qwen", mode: "readOnly", task: "Count the files." }));
    const card = await screen.findByRole("region", { name: "Start an agent on Qwen on llama?" });
    expect(card.textContent).toContain("Count the files.");
    expect(card.textContent).toContain("read only");
    fireEvent.click(within(card).getByRole("button", { name: "Always allow" }));
    await vi.waitFor(() => expect(fake.calls).toContain(`answerAgent ${SESSION} r1 always`));
    await vi.waitFor(() => expect(fake.calls).toContain(`setAgentSession ${SESSION} true`));
    expect(useHive.getState().settings?.agentSessions).toEqual([SESSION]);
    expect(screen.queryByRole("region", { name: "Start an agent on Qwen on llama?" })).toBeNull();
  });

  test("Allow and Don't allow answer the card and keep nothing", async () => {
    await chat();
    act(() => fake.live.askAgent(SESSION, { requestId: "r1", model: "qwen", mode: "edits", task: "Fix it." }));
    let card = await screen.findByRole("region", { name: "Start an agent on Qwen on llama?" });
    expect(card.textContent).toContain("Edit and Write");
    fireEvent.click(within(card).getByRole("button", { name: "Start it" }));
    await vi.waitFor(() => expect(fake.calls).toContain(`answerAgent ${SESSION} r1 allow`));
    act(() => fake.live.askAgent(SESSION, { requestId: "r2", model: "qwen", mode: "readOnly", task: "Look." }));
    card = await screen.findByRole("region", { name: "Start an agent on Qwen on llama?" });
    fireEvent.click(within(card).getByRole("button", { name: "Don't allow" }));
    await vi.waitFor(() => expect(fake.calls).toContain(`answerAgent ${SESSION} r2 deny`));
    expect(fake.calls.some((c) => c.startsWith("setAgentSession"))).toBe(false);
  });

  test("an agent started gets a tab in the pane showing its own session, with the bar", async () => {
    await chat();
    const run = { session: "cinder-s1", model: "qwen", mode: "readOnly" as const, task: "Count the files.", startedMs: Date.now() - 5_000, state: "running" as const, endedMs: null as number | null };
    act(() => fake.live.emitState({ ...fake.live.liveState(SESSION)!, agents: [run], revision: 5000 }));
    fireEvent.click(screen.getByRole("button", { name: /^Active agents/ }));
    const pane = await screen.findByRole("region", { name: /^Active agents/ });
    // Titled by its server and start time since 7b.31, the task in its tooltip.
    fireEvent.click(within(pane).getByRole("tab", { name: /^Qwen on llama · / }));
    await vi.waitFor(() => expect(fake.calls).toContain("openSession cinder-s1"));
    expect(useHive.getState().view).toMatchObject({ session: SESSION }, );
    const bar = within(pane).getByRole("status", { name: "Agent status" });
    expect(bar.textContent).toContain("Running");
    act(() => fake.live.emitState({ ...fake.live.liveState(SESSION)!, agents: [{ ...run, state: "done" as const, endedMs: Date.now() }], revision: 5001 }));
    expect(within(pane).getByRole("status", { name: "Agent status" }).textContent).toContain("Done");
  });

  test("in Focus, an agent is in its session's ring and opens as a session of its own", async () => {
    fake.settingsState = { ...fake.settingsState, localServers: [QWEN] };
    render(<App />);
    const tile = await findTile("cinder");
    await act(() => fake.live.warm({ session: SESSION, cwd: "E:/dev/cinder", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
    const run = { session: "cinder-s1", model: "qwen", mode: "readOnly" as const, task: "Count the files.", startedMs: Date.now(), state: "running" as const, endedMs: null as number | null };
    act(() => fake.live.emitState({ ...fake.live.liveState(SESSION)!, agents: [run], revision: 5000 }));
    fireEvent.keyDown(tile, { key: "f" });
    await screen.findByRole("button", { name: /^cinder session 1,/ });
    fireEvent.click(screen.getByRole("button", { name: /^Open Qwen on llama, / }));
    await vi.waitFor(() => expect(useHive.getState().view).toMatchObject({ kind: "session", session: "cinder-s1" }));
    expect(useHive.getState().sheet).toBeNull();
  });
});

describe("the user's report, 2026-11-11: no Auto mode on a local server", () => {
  test("a session on a server is not offered Auto, and one kept in it shows the default", () => {
    const QWEN = { id: "qwen", name: "Qwen on llama", url: "http://localhost:8080", model: "qwen3-coder", context: 262144, sessions: null };
    act(() => useHive.setState({ settings: { ...fake.settingsState, localServers: [QWEN], localSessions: { onqwen: "qwen" } }, choices: { onqwen: { model: null, effort: null, mode: "auto" } } }));
    render(<Composer session="onqwen" />);
    const modes = screen.getByRole<HTMLSelectElement>("combobox", { name: "Permission mode" });
    expect([...modes.options].map((o) => o.value)).not.toContain("auto");
    expect(modes.value).toBe("default");
    cleanup();
    render(<Composer session="claude" />);
    expect([...screen.getByRole<HTMLSelectElement>("combobox", { name: "Permission mode" }).options].map((o) => o.value)).toContain("auto");
  });
});
