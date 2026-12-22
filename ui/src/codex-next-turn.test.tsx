// A Codex turn keeps the model, effort and preset it started with (`turn/start` carries them, and
// Codex has no request that changes a running turn's). A pick made while one runs reaches Codex
// with the next message, and the box says so until the turn ends (the user's report, 2026-12-14:
// a permission change mid-turn seemed not to apply). A Claude session's pick applies at once, so it
// says nothing.

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { Composer, forgetComposers } from "./chat/Composer";
import { SentRow } from "./chat/LiveRows";
import { codexChoice } from "./chat/live";
import { createFake, SAMPLE_CODEX } from "./fake";
import type { LiveState, Turn } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
const NOTE = /takes the change from your next message/;

beforeEach(() => {
  useHive.setState(initial, true);
  forgetComposers();
  setIpc(createFake({ now: Date.now() }));
});

afterEach(() => {
  cleanup();
});

function live(turn: Turn): LiveState {
  return {
    session: "t1",
    revision: 1,
    textSeq: 0,
    process: { kind: "live", pid: 1, sinceMs: 0 },
    turn,
    model: null,
    typedModel: null,
    mode: null,
    effort: null,
    cards: [],
    decisions: [],
    sent: [],
    spendUsd: 0,
    local: null,
    agentCards: [],
    agents: [],
    agentOf: null,
    turns: 0,
    jobs: [],
    foreground: [],
    overlay: null,
    notice: null,
    refused: null,
    info: null,
    sites: [],
    proposals: [],
    elicitations: [],
  };
}

const WORKING: Turn = { kind: "working", sinceMs: Date.now() };

/** Session t1 open in the composer, on Codex or Claude, its turn as given. */
function open(engine: "codex" | "claude", turn: Turn) {
  act(() =>
    useHive.setState({
      drafts: { t1: { project: "E:/p", cwd: "E:/p", start: { kind: "resume" }, ...(engine === "codex" ? { engine: "codex" as const } : {}) } },
      facts: {
        t1: { model: engine === "codex" ? "gpt-5.6-luna" : null, context: null, branch: null, mode: null, files: [], jobs: [], lastReply: null, calls: [], codeMode: false },
      },
      codexModels: SAMPLE_CODEX,
      live: { t1: live(turn) },
    }),
  );
  render(<Composer session="t1" />);
}

const pick = (name: string, value: string) => fireEvent.change(screen.getByRole("combobox", { name }), { target: { value } });

describe("a Codex pick made while a turn runs", () => {
  test("a preset says it applies from the next message, and the note goes as the turn ends", () => {
    open("codex", WORKING);
    expect(screen.queryByText(NOTE)).toBeNull();
    pick("Permission mode", "read-only");
    expect(useHive.getState().choices.t1?.mode).toBe("read-only");
    expect(screen.getByText(NOTE).getAttribute("role")).toBe("status");
    act(() => useHive.setState({ live: { t1: live({ kind: "idle" }) } }));
    expect(screen.queryByText(NOTE)).toBeNull();
    // The next turn starts afresh: no note until another pick.
    act(() => useHive.setState({ live: { t1: live({ kind: "working", sinceMs: WORKING.sinceMs + 5000 }) } }));
    expect(screen.queryByText(NOTE)).toBeNull();
  });

  test("Full access, once allowed, says the same", () => {
    open("codex", WORKING);
    pick("Permission mode", "full-access");
    expect(screen.queryByText(NOTE)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Use Full access" }));
    expect(screen.getByText(NOTE)).toBeTruthy();
  });

  test("an effort says the same", () => {
    open("codex", WORKING);
    pick("Effort", "high");
    expect(screen.getByText(NOTE)).toBeTruthy();
  });

  test("a model says the same", () => {
    open("codex", WORKING);
    pick("Model", codexChoice("gpt-5.6-terra"));
    expect(screen.getByText(NOTE)).toBeTruthy();
  });

  test("between turns a pick says nothing: the next message takes it anyway", () => {
    open("codex", { kind: "idle" });
    pick("Permission mode", "read-only");
    expect(useHive.getState().choices.t1?.mode).toBe("read-only");
    expect(screen.queryByText(NOTE)).toBeNull();
  });
});

describe("a Claude session", () => {
  test("a mode picked mid-turn says nothing: Claude Code takes it at once", () => {
    open("claude", WORKING);
    pick("Permission mode", "acceptEdits");
    expect(screen.queryByText(NOTE)).toBeNull();
  });
});

// A message sent while a Codex turn runs is slipped into it (turn/steer, probe c22): Codex has it,
// so its copy says Codex and offers no Edit, Cancel or Send now, which only withdraw a Claude
// message still waiting.
describe("a message that joined the running turn", () => {
  const prompt = { uuid: "u2", text: "change course", attachments: 0, sentMs: Date.now(), joinedTurn: true };

  test("on Codex says so and offers nothing to withdraw", () => {
    open("codex", WORKING);
    render(<SentRow session="t1" prompt={prompt} />);
    expect(screen.getByText("Sent while Codex was working")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Edit" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Cancel" })).toBeNull();
  });

  test("on Claude still offers Edit and Cancel", () => {
    open("claude", WORKING);
    render(<SentRow session="t1" prompt={prompt} />);
    expect(screen.getByText("Sent while Claude was working")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Edit" })).toBeTruthy();
  });
});
