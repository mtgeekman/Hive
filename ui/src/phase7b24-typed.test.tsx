// Phase 7b.24, item 249 (deferred from 7b.15, the rest of its third-round finding 3): a proposed
// command's Typed mark says its line sits unsent in a terminal tab, so the mark goes when that
// shell ends, when the line could not be typed, and when its card is gone.

import { act, cleanup } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { createFake } from "./fake";
import type { LiveState, TerminalInfo } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let liveTo: (state: LiveState) => void = () => {};
let terminalTo: (info: TerminalInfo) => void = () => {};
let stop: () => void = () => {};

beforeEach(() => {
  useHive.setState(initial, true);
  const fake = createFake({ now: Date.now() });
  fake.onLive = async (h) => {
    liveTo = h;
    return () => {};
  };
  fake.onTerminalState = async (h) => {
    terminalTo = h;
    return () => {};
  };
  setIpc(fake);
  stop = useHive.getState().start();
});

afterEach(() => {
  stop();
  cleanup();
});

const P = "E:\\p";
const typed = () => useHive.getState().typedCards;

/** Run on card `card`, typed into the tab shown. */
function typeCard(card: string) {
  act(() => useHive.getState().runCard(P, "cargo test", card));
  act(() => useHive.getState().runDone(useHive.getState().terminalRun!.serial));
}

const info = (tab: number, kind: "running" | "exited"): TerminalInfo =>
  ({ project: P, tab, state: kind === "running" ? { kind } : { kind, code: 0 } }) as unknown as TerminalInfo;

const liveWith = (session: string, cards: string[], revision = 1): LiveState =>
  ({
    session,
    revision,
    process: { kind: "live", pid: 1 },
    turn: { kind: "idle" },
    model: null,
    typedModel: null,
    mode: null,
    effort: null,
    cards: [],
    decisions: [],
    sent: [],
    spendUsd: 0,
    turns: 0,
    jobs: [],
    foreground: [],
    overlay: null,
    textSeq: 0,
    notice: null,
    refused: null,
    info: null,
    remote: null,
    sites: [],
    proposals: cards.map((requestId) => ({ requestId, project: P, change: { kind: "notes", before: "", after: "" }, summary: null, sinceMs: 0 })),
    elicitations: [],
    agentCards: [],
  }) as unknown as LiveState;

describe("the Typed mark goes with its line (item 249)", () => {
  test("when the shell it was typed into ends", async () => {
    await act(async () => {});
    typeCard("r1");
    expect(typed()).toEqual({ r1: true });
    act(() => terminalTo(info(0, "running")));
    expect(typed()).toEqual({ r1: true });
    act(() => terminalTo(info(0, "exited")));
    expect(typed()).toEqual({});
  });

  test("another tab's shell ending leaves it", async () => {
    await act(async () => {});
    typeCard("r1");
    act(() => terminalTo(info(1, "exited")));
    expect(typed()).toEqual({ r1: true });
  });

  test("when the line could not be typed", async () => {
    await act(async () => {});
    typeCard("r1");
    act(() => useHive.getState().untype("r1"));
    expect(typed()).toEqual({});
  });

  test("when its card is no longer waiting, and another session's card stays", async () => {
    await act(async () => {});
    act(() => liveTo(liveWith("s1", ["r1"])));
    act(() => liveTo(liveWith("s2", ["r2"])));
    typeCard("r1");
    typeCard("r2");
    expect(typed()).toEqual({ r1: true, r2: true });
    act(() => liveTo(liveWith("s1", [], 2)));
    expect(typed()).toEqual({ r2: true });
  });
});
