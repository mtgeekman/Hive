// Phase 7b.39, task t518 (option A, the user's choice of 2026-12-03): a helper an Antigravity
// session starts with invoke_subagent gets a tab in the active agents pane, named by its role.
// agy keeps no transcript of it Hive reads, so the tab shows its task, not a subagent's transcript.

import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, test } from "vitest";
import { ActiveAgents } from "./chat/ActiveAgents";
import type { LiveState } from "./generated/core";
import { useHive } from "./store";

const initial = useHive.getState();

afterEach(() => {
  cleanup();
  useHive.setState(initial, true);
});

function helperOn(engine: "antigravity" | null) {
  const draft = { project: "E:/p", cwd: "E:/p", start: { kind: "new" as const } };
  const live = {
    agents: [],
    process: { kind: "live" },
    jobs: [
      {
        taskId: "call_1",
        toolUseId: "call_1",
        kind: "agent",
        description: "Folder File Lister",
        state: "started",
        startedMs: Date.now(),
        endedMs: null,
        prompt: "List the files in the current folder.",
      },
    ],
  } as unknown as LiveState;
  useHive.setState({ drafts: { s: engine ? { ...draft, engine } : draft }, live: { s: live } });
}

describe("an Antigravity helper's tab", () => {
  test("is named by its role and shows its task", () => {
    helperOn("antigravity");
    render(<ActiveAgents session="s" root={null} />);
    expect(screen.getByRole("tab", { name: /Folder File Lister/ })).toBeDefined();
    expect(screen.getByText("List the files in the current folder.")).toBeDefined();
    expect(screen.queryByText(/Reading the subagent's transcript/)).toBeNull();
  });

  test("a Claude session's subagent still reads its transcript", () => {
    helperOn(null);
    render(<ActiveAgents session="s" root={null} />);
    expect(screen.queryByText("List the files in the current folder.")).toBeNull();
    expect(screen.getByText(/Reading the subagent's transcript/)).toBeDefined();
  });
});
