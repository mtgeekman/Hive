// Phase 7b.45, t555 (the user's report of 2026-12-04: agents seemed to run on the wrong model,
// which the pane's last minutes made hard to look into): Show all lists every agent the session
// ran, an agent of an earlier run of Hive's tools included, and an agent's bar says the model it
// asked for beside the one it ran on.

import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { ActiveAgents, AgentStatus } from "./chat/ActiveAgents";
import { createFake } from "./fake";
import type { LiveState, SessionFacts, SideJob } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
const HOUR = 3_600_000;

beforeEach(async () => {
  useHive.setState(initial, true);
  const fake = createFake({ now: Date.now() });
  setIpc(fake);
  const settings = await fake.settings();
  act(() => useHive.setState({ settings: { ...settings, agentParents: { "old-agent": "s", "other-agent": "elsewhere" } } }));
});

afterEach(cleanup);

const job = (id: string, name: string, endedAgo: number, model?: string): SideJob => ({
  id,
  kind: "agent",
  name,
  detail: name,
  state: "done",
  started: new Date(Date.now() - endedAgo - 1000).toISOString(),
  ended: new Date(Date.now() - endedAgo).toISOString(),
  task: null,
  ...(model ? { model } : {}),
});

describe("Show all in the Active agents pane", () => {
  test("lists every agent the session ran, an earlier run's included", () => {
    act(() =>
      useHive.setState({
        facts: { s: { jobs: [job("recent", "Recent one", 60_000), job("long-ago", "Long ago", 5 * HOUR)] } as unknown as SessionFacts },
        live: { s: { agents: [], jobs: [], process: { kind: "asleep" } } as unknown as LiveState },
      }),
    );
    render(<ActiveAgents session="s" root={null} />);
    expect(screen.getByRole("tab", { name: /Recent one/ })).toBeDefined();
    expect(screen.queryByRole("tab", { name: /Long ago/ })).toBeNull();
    expect(screen.queryByRole("tab", { name: /old-agent/ })).toBeNull();
    // Since 7b.47 (t633) Show all lists them in a table, not as tabs.
    fireEvent.click(screen.getByRole("button", { name: "Show all" }));
    const table = screen.getByRole("table", { name: "Every agent" });
    expect(within(table).getByRole("button", { name: /Long ago/ })).toBeDefined();
    expect(within(table).getByRole("button", { name: /old-agent/ })).toBeDefined();
    expect(within(table).queryByRole("button", { name: /other-agent/ })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Show all" }));
    expect(screen.queryByRole("table")).toBeNull();
    expect(screen.queryByRole("tab", { name: /Long ago/ })).toBeNull();
  });
});

describe("an agent's bar", () => {
  test("says the model asked for when the call named one", () => {
    const view = render(<AgentStatus job={job("a", "Explore", 1000, "haiku")} rows={null} />);
    expect(screen.getByText("Asked for haiku")).toBeDefined();
    view.rerender(<AgentStatus job={job("b", "Explore", 1000)} rows={null} />);
    expect(screen.queryByText(/Asked for/)).toBeNull();
  });
});
