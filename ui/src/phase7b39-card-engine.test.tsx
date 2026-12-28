// Phase 7b.39, task t517 (the user's screenshot, 2026-12-03): an Antigravity session's card read
// "Claude wants to use run_command" and "not covered by your allow rules", Claude Code's wording;
// agy and Codex keep no allow rules.

import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, test } from "vitest";
import { CardRow } from "./chat/LiveRows";
import type { PermissionCard } from "./generated/core";
import { type HiveStore, useHive } from "./store";

type LiveStates = HiveStore["live"];

afterEach(() => {
  cleanup();
  useHive.setState({ drafts: {}, live: {} });
});

const card = (tool: string, title: string | null): PermissionCard => ({
  requestId: "r1",
  toolUseId: "t1",
  tool,
  title,
  description: null,
  input: '{"CommandLine":"ls"}',
  rule: null,
  blockedPath: null,
  sinceMs: 0,
  agentId: null,
  questions: [],
});

function on(engine: "codex" | "antigravity" | null) {
  const draft = { project: "E:/p", cwd: "E:/p", start: { kind: "new" as const } };
  useHive.setState({ drafts: { s: engine ? { ...draft, engine } : draft } });
}

describe("a permission card names the session's engine", () => {
  test("an Antigravity session's card", () => {
    on("antigravity");
    render(<CardRow session="s" card={card("run_command", "Antigravity asks to run ls")} />);
    expect(screen.getByText("Antigravity wants to use run_command")).toBeDefined();
    expect(screen.queryByText(/Claude wants/)).toBeNull();
    expect(screen.queryByText(/allow rules/)).toBeNull();
    expect(screen.getByText("Antigravity asks to run ls")).toBeDefined();
  });

  test("a Codex session's card", () => {
    on("codex");
    render(<CardRow session="s" card={card("commandExecution", null)} />);
    expect(screen.getByText("Codex wants to use commandExecution")).toBeDefined();
    expect(screen.queryByText(/allow rules/)).toBeNull();
  });

  // The user's screenshot, 2026-12-27: a Codex agent's card said Claude asked.
  test.each([
    ["codex:gpt-6", "Codex wants to run a command"],
    ["agy:gemini", "Antigravity wants to run a command"],
    ["qwen", "Claude wants to run a command"],
  ])("an agent's card, by the model it runs on: %s", (model, title) => {
    const run = { session: "s", model, mode: "edits", task: "t", startedMs: 0, state: "waiting", endedMs: null };
    useHive.setState({ drafts: {}, live: { parent: { agents: [run] } } as unknown as LiveStates });
    render(<CardRow session="s" card={card("Bash", null)} />);
    expect(screen.getByText(title)).toBeDefined();
  });

  test("a Codex session's question", () => {
    on("codex");
    const question = { id: "q", question: "Which?", header: "H", multiSelect: false, options: [] };
    render(<CardRow session="s" card={{ ...card("AskUserQuestion", null), questions: [question] as unknown as PermissionCard["questions"] }} />);
    expect(screen.getByText("Codex asks you")).toBeDefined();
  });

  test("a Claude session's card is as it was", () => {
    on(null);
    render(<CardRow session="s" card={card("Bash", null)} />);
    expect(screen.getByText("Claude wants to run a command")).toBeDefined();
    expect(screen.getByText(/Bash · not covered by your allow rules/)).toBeDefined();
  });
});
