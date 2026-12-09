// Phase 7b.47 t633 (the user's item of 2026-12-05, with a screenshot of a tab strip turned into a
// row of close buttons): Show all in the Active agents pane is a table of every agent, newest
// first, a row opening its agent and Back returning to the table (the user's choice, 2026-12-08).

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { ActiveAgents } from "./chat/ActiveAgents";
import { createFake } from "./fake";
import type { AgentRun, LiveState, SessionFacts, SideJob } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
const MIN = 60_000;
const HOUR = 60 * MIN;

beforeEach(async () => {
  useHive.setState(initial, true);
  const fake = createFake({ now: Date.now() });
  setIpc(fake);
  const settings = await fake.settings();
  act(() => useHive.setState({ settings: { ...settings, agentParents: { "old-agent": "s" } } }));
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const job = (id: string, name: string, startedAgo: number, ranMs: number | null, state: SideJob["state"] = "done", model?: string): SideJob => ({
  id,
  kind: "agent",
  name,
  detail: name,
  state,
  started: new Date(Date.now() - startedAgo).toISOString(),
  ended: ranMs === null ? null : new Date(Date.now() - startedAgo + ranMs).toISOString(),
  task: null,
  ...(model ? { model } : {}),
});

function withAgents(jobs: SideJob[], agents: AgentRun[] = [], process = "asleep") {
  act(() =>
    useHive.setState({
      facts: { s: { jobs } as unknown as SessionFacts },
      live: { s: { agents, jobs: [], process: { kind: process } } as unknown as LiveState },
    }),
  );
  render(<ActiveAgents session="s" root={null} />);
  fireEvent.click(screen.getByRole("button", { name: "Show all" }));
  return screen.getByRole("table", { name: "Every agent" });
}

const cells = (row: HTMLElement) => within(row).getAllByRole("cell").map((c) => c.textContent);

describe("7b.47 t633: Show all's table", () => {
  test("lists every agent newest first, with no tab strip, one row each with its kind, model, start and run", () => {
    const table = withAgents([
      job("older", "Older one", 3 * HOUR, 90_000, "failed", "haiku"),
      job("newest", "Newest one", 2 * MIN, 5_000, "done", "sonnet"),
      job("middle", "Middle one", HOUR, 30_000, "stopped"),
    ]);
    expect(screen.queryByRole("tablist")).toBeNull();
    expect(within(table).getByText("4 agents, newest first")).toBeDefined();
    const rows = within(table).getAllByRole("row").slice(1);
    expect(rows.map((r) => within(r).getByRole("button").textContent)).toEqual(["Newest one", "Middle one", "Older one", "old-agent"]);
    const [newest, middle, older, earlier] = rows.map(cells);
    expect(newest!.slice(2)).toEqual(["Subagent", "sonnet", expect.stringMatching(/\d/), "5s"]);
    expect(middle![3]).toBe("—");
    expect(older!.slice(3, 6)).toEqual(["haiku", expect.stringMatching(/\d/), "1m 30s"]);
    expect(within(rows[1]!).getByRole("img", { name: "Stopped" })).toBeDefined();
    expect(within(rows[2]!).getByRole("img", { name: "Failed" })).toBeDefined();
    // An earlier run of Hive's own agent tools: no start, model or run on record.
    expect(earlier!.slice(2)).toEqual(["Hive agent", "—", "—", "—"]);
  });

  test("a running agent's run ticks", () => {
    vi.useFakeTimers({ shouldAdvanceTime: false, now: Date.now() });
    // A process that is up: a started job of one that is not reads as stopped.
    const table = withAgents([job("live", "Running one", 10_000, null, "started")], [], "live");
    const row = within(table).getAllByRole("row")[1]!;
    expect(within(row).getByRole("img", { name: "Running" })).toBeDefined();
    expect(cells(row)[5]).toBe("10s");
    act(() => vi.advanceTimersByTime(3_000));
    expect(cells(within(table).getAllByRole("row")[1]!)[5]).toBe("13s");
  });

  test("a row opens its agent, Back returns to the table, and Show all off brings the tabs back", () => {
    const table = withAgents([job("a", "First", 2 * MIN, 1_000), job("b", "Second", HOUR, 1_000)]);
    fireEvent.click(within(table).getAllByRole("row")[2]!);
    expect(screen.queryByRole("table")).toBeNull();
    expect(screen.getByRole("status", { name: "Agent status" })).toBeDefined();
    expect(screen.queryByRole("tablist")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "‹ All agents" }));
    const again = screen.getByRole("table", { name: "Every agent" });
    // The title's button opens it from the keyboard too.
    fireEvent.click(within(again).getByRole("button", { name: "First" }));
    expect(screen.getByRole("button", { name: "‹ All agents" })).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "Show all" }));
    expect(screen.queryByRole("table")).toBeNull();
    expect(screen.queryByRole("button", { name: "‹ All agents" })).toBeNull();
    // The last minutes' tab: First, ended two minutes ago; Second, an hour ago, has none.
    expect(screen.getByRole("tab", { name: /First/ })).toBeDefined();
    expect(screen.queryByRole("tab", { name: /Second/ })).toBeNull();
    // On again, the table, not the agent opened before.
    fireEvent.click(screen.getByRole("button", { name: "Show all" }));
    expect(screen.getByRole("table", { name: "Every agent" })).toBeDefined();
  });

  test("a tab closed in the strip still has its row", () => {
    act(() =>
      useHive.setState({
        facts: { s: { jobs: [job("a", "Closed one", MIN, 1_000)] } as unknown as SessionFacts },
        live: { s: { agents: [], jobs: [], process: { kind: "asleep" } } as unknown as LiveState },
      }),
    );
    render(<ActiveAgents session="s" root={null} />);
    fireEvent.click(screen.getByRole("button", { name: "Close Closed one" }));
    expect(screen.queryByRole("tab", { name: /Closed one/ })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Show all" }));
    expect(within(screen.getByRole("table", { name: "Every agent" })).getByRole("button", { name: "Closed one" })).toBeDefined();
  });

  test("a session with no agents says so", () => {
    act(() => useHive.setState({ settings: { ...useHive.getState().settings!, agentParents: {} } }));
    act(() =>
      useHive.setState({
        facts: { s: { jobs: [] } as unknown as SessionFacts },
        live: { s: { agents: [], jobs: [], process: { kind: "asleep" } } as unknown as LiveState },
      }),
    );
    render(<ActiveAgents session="s" root={null} />);
    fireEvent.click(screen.getByRole("button", { name: "Show all" }));
    expect(screen.getByText("This session has run no agents.")).toBeDefined();
  });
});
