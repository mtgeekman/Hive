// The user's request (2026-12-15): a project's agents started with everything may run without
// asking, sandboxed or with full access, as the user picks at the foot of the Active agents pane;
// a Codex agent's bar says so, and the Codex mode picker offers the sandbox with nothing asked.

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { ActiveAgents, AgentStatus } from "./chat/ActiveAgents";
import { CODEX_MODES, recordedPreset } from "./chat/live";
import { createFake, type Fake } from "./fake";
import type { LiveState, SideJob } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(async () => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  const settings = await fake.settings();
  act(() => useHive.setState({ settings }));
});

afterEach(cleanup);

const picker = () => screen.getByRole("combobox", { name: /When an agent asks permission/ });

describe("how a project's agents run", () => {
  test("asks until the user picks otherwise, and each pick is kept for that project", async () => {
    render(<ActiveAgents session="s" project={"E:\\p"} root={null} />);
    expect((picker() as HTMLSelectElement).value).toBe("");
    await act(async () => {
      fireEvent.change(picker(), { target: { value: "sandboxed" } });
    });
    expect(fake.calls).toContain("setAgentsUnasked E:\\p sandboxed");
    expect(useHive.getState().settings?.agentsUnasked).toEqual({ "E:\\p": "sandboxed" });
    await act(async () => {
      fireEvent.change(picker(), { target: { value: "full" } });
    });
    expect(useHive.getState().settings?.agentsUnasked).toEqual({ "E:\\p": "full" });
    await act(async () => {
      fireEvent.change(picker(), { target: { value: "" } });
    });
    expect(fake.calls).toContain("setAgentsUnasked E:\\p null");
    expect(useHive.getState().settings?.agentsUnasked).toEqual({});
  });

  test("another project's pick is not this one's", () => {
    act(() => useHive.setState({ settings: { ...useHive.getState().settings!, agentsUnasked: { "E:\\other": "full" } } }));
    render(<ActiveAgents session="s" project={"E:\\p"} root={null} />);
    expect((picker() as HTMLSelectElement).value).toBe("");
  });

  test("a Codex agent that runs without asking says so on its bar; one that asks says nothing", () => {
    const run: SideJob = { id: "a1", kind: "run", name: "Codex", detail: null, state: "started", started: new Date().toISOString(), ended: null, task: null };
    act(() => useHive.setState({ live: { a1: { mode: "sandboxed" } as unknown as LiveState } }));
    const { unmount } = render(<AgentStatus job={run} rows={null} />);
    expect(screen.getByRole("status").textContent).toContain("Runs without asking, sandboxed");
    unmount();
    act(() => useHive.setState({ live: { a1: { mode: "workspace-write" } as unknown as LiveState } }));
    render(<AgentStatus job={run} rows={null} />);
    expect(screen.getByRole("status").textContent).not.toContain("without asking");
  });

  test("the session that started an agent may decide, a choice kept as the others (2026-12-16)", async () => {
    render(<ActiveAgents session="s" project={"E:\\p"} root={null} />);
    expect([...(picker() as HTMLSelectElement).options].map((o) => o.textContent)).toContain("The session that started it decides");
    await act(async () => {
      fireEvent.change(picker(), { target: { value: "parent" } });
    });
    expect(fake.calls).toContain("setAgentsUnasked E:\\p parent");
    expect(useHive.getState().settings?.agentsUnasked).toEqual({ "E:\\p": "parent" });
  });

  test("an agent that may write says on its bar that its session answers; a read-only one does not", () => {
    const parent = (mode: "everything" | "edits" | "readOnly") =>
      ({
        session: "s",
        agents: [{ session: "a1", model: "agy:", mode, task: "t", startedMs: Date.now(), state: "running", endedMs: null }],
        jobs: [],
        foreground: [],
        cards: [],
        process: { kind: "live" },
      }) as unknown as LiveState;
    const settings = { ...useHive.getState().settings!, agentsUnasked: { "E:\\p": "parent" as const } };
    act(() => useHive.setState({ settings, live: { s: parent("everything") } }));
    const { unmount } = render(<ActiveAgents session="s" project={"E:\\p"} root={null} />);
    expect(screen.getByRole("status", { name: "Agent status" }).textContent).toContain("Its session answers its requests");
    unmount();
    act(() => useHive.setState({ live: { s: parent("edits") } }));
    const edits = render(<ActiveAgents session="s" project={"E:\\p"} root={null} />);
    expect(screen.getByRole("status", { name: "Agent status" }).textContent).toContain("Its session answers its requests");
    edits.unmount();
    act(() => useHive.setState({ live: { s: parent("readOnly") } }));
    const again = render(<ActiveAgents session="s" project={"E:\\p"} root={null} />);
    // Since 2026-12-27, the user's choice.
    expect(screen.getByRole("status", { name: "Agent status" }).textContent).toContain("answers its requests");
    again.unmount();
    act(() => useHive.setState({ settings: { ...settings, agentsUnasked: { "E:\\p": "full" } }, live: { s: parent("everything") } }));
    render(<ActiveAgents session="s" project={"E:\\p"} root={null} />);
    expect(screen.getByRole("status", { name: "Agent status" }).textContent).not.toContain("answers its requests");
  });

  test("an agent's bar says the mode it was started with, whatever the project's choice; a subagent's says none", () => {
    const parent = (mode: "everything" | "edits" | "readOnly") =>
      ({
        session: "s",
        agents: [{ session: "a1", model: "codex:m", mode, task: "t", startedMs: Date.now(), state: "running", endedMs: null }],
        jobs: [],
        foreground: [],
        cards: [],
        process: { kind: "live" },
      }) as unknown as LiveState;
    const bar = () => screen.getByRole("status", { name: "Agent status" }).textContent;
    // The user's report of 2026-12-25: started with edits, under a project set to full access.
    const settings = { ...useHive.getState().settings!, agentsUnasked: { "E:\\p": "full" as const } };
    for (const [mode, says] of [
      ["edits", "Started with edits"],
      ["everything", "Started with everything"],
      ["readOnly", "Started read only"],
    ] as const) {
      act(() => useHive.setState({ settings, live: { s: parent(mode) } }));
      const { unmount } = render(<ActiveAgents session="s" project={"E:\\p"} root={null} />);
      expect(bar()).toContain(says);
      unmount();
    }
    const subagent: SideJob = { id: "j1", kind: "agent", name: "Explore", detail: "look", state: "started", started: new Date().toISOString(), ended: null, task: null };
    render(<AgentStatus job={subagent} rows={null} />);
    expect(bar()).not.toContain("Started with");
    expect(bar()).not.toContain("Started read only");
  });

  test("an Antigravity agent its project lets run with full access says so on its bar (review finding 8)", () => {
    const parent = (model: string) =>
      ({
        session: "s",
        agents: [{ session: "a1", model, mode: "everything", task: "t", startedMs: Date.now(), state: "running", endedMs: null }],
        jobs: [],
        foreground: [],
        cards: [],
        process: { kind: "live" },
      }) as unknown as LiveState;
    const settings = { ...useHive.getState().settings!, agentsUnasked: { "E:\\p": "full" as const } };
    act(() => useHive.setState({ settings, live: { s: parent("agy:"), a1: { mode: "auto", sent: [], cards: [], jobs: [], foreground: [], agents: [] } as unknown as LiveState } }));
    const { unmount } = render(<ActiveAgents session="s" project={"E:\\p"} root={null} />);
    expect(screen.getByRole("status", { name: "Agent status" }).textContent).toContain("Runs without asking, full access");
    unmount();
    act(() => useHive.setState({ settings: { ...settings, agentsUnasked: { "E:\\p": "sandboxed" } } }));
    render(<ActiveAgents session="s" project={"E:\\p"} root={null} />);
    expect(screen.getByRole("status", { name: "Agent status" }).textContent).not.toContain("without asking");
  });

  test("the Codex mode picker offers the sandbox with nothing asked, and a rollout's reads back", () => {
    expect(CODEX_MODES.map((m) => m.label)).toEqual(["Read only", "Default", "Sandboxed, no asking", "Full access"]);
    expect(recordedPreset("sandboxed")).toBe("sandboxed");
  });
});
