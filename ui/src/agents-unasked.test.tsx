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

const picker = () => screen.getByRole("combobox", { name: /Agents started with everything/ });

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

  test("the Codex mode picker offers the sandbox with nothing asked, and a rollout's reads back", () => {
    expect(CODEX_MODES.map((m) => m.label)).toEqual(["Read only", "Default", "Sandboxed, no asking", "Full access"]);
    expect(recordedPreset("sandboxed")).toBe("sandboxed");
  });
});
