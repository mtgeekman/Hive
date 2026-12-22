// The Focus view's pure rules: the field (core's, copied for the fake and the drag) and the ring.

import { describe, expect, test } from "vitest";
import type { LiveState, SessionSummary, SideJob } from "../generated/core";
import { fieldCells, fieldRows, moved, onField, place, toCell, center } from "./field";
import { jobState, ring, runTime, sessionState, stateLine } from "./ring";

const job = (id: string, state: string, kind = "agent", started: string | null = null, ended: string | null = null): SideJob => ({
  id,
  kind,
  name: id,
  detail: null,
  state,
  started,
  ended,
  task: null,
});

const summary = (live: SessionSummary["live"]): SessionSummary => ({ id: "s", title: null, lastPrompt: null, modifiedMs: 0, live });

const liveState = (patch: Partial<LiveState>): LiveState =>
  ({ cards: [], sites: [], proposals: [], elicitations: [], agentCards: [], turn: { kind: "idle" }, process: { kind: "asleep" }, ...patch }) as unknown as LiveState;

describe("the field", () => {
  test("rows of four and three, as core's", () => {
    expect(fieldCells(3)).toHaveLength(11);
    expect(fieldCells(3).slice(4, 7)).toEqual([
      { q: 0, r: 1 },
      { q: 1, r: 1 },
      { q: 2, r: 1 },
    ]);
    expect(onField({ q: -1, r: 2 }, 3)).toBe(true);
    expect(onField({ q: 3, r: 1 }, 3)).toBe(false);
    expect(fieldRows(10, 0)).toBe(3);
    expect(fieldRows(11, 0)).toBe(4);
  });

  test("a point maps back to its cell", () => {
    for (const cell of fieldCells(4)) {
      const c = center(cell);
      expect(toCell(c.x + 20, c.y - 30)).toEqual(cell);
    }
  });

  test("placement keeps free stored cells and fills the rest; a move swaps", () => {
    const placed = place(["new", "old"], { old: { q: 0, r: 0 } });
    expect(placed.cells).toEqual([
      { session: "new", cell: { q: 1, r: 0 } },
      { session: "old", cell: { q: 0, r: 0 } },
    ]);
    expect(moved(placed, "new", { q: 0, r: 0 })!.cells).toEqual([
      { session: "new", cell: { q: 0, r: 0 } },
      { session: "old", cell: { q: 1, r: 0 } },
    ]);
    expect(moved(placed, "new", { q: 5, r: 0 })).toBeNull();
  });
});

describe("a session's state", () => {
  test("needs you, running, idle or asleep, in Hive or elsewhere", () => {
    expect(sessionState(summary("notLive"), liveState({ cards: [{}] as LiveState["cards"] })).tone).toBe("waiting");
    // A preview site card waits on the user as a permission card does (Phase 7b.6).
    expect(sessionState(summary("notLive"), liveState({ sites: [{}] as LiveState["sites"] })).tone).toBe("waiting");
    // So does a proposal to change the project's notes (Phase 7b.7).
    expect(sessionState(summary("notLive"), liveState({ proposals: [{}] as LiveState["proposals"] })).tone).toBe("waiting");
    expect(sessionState(summary("notLive"), liveState({ turn: { kind: "working", sinceMs: 0 } })).tone).toBe("running");
    expect(sessionState(summary("busy"), undefined)).toEqual({ tone: "running", label: "Running elsewhere" });
    expect(sessionState(summary("notLive"), liveState({ process: { kind: "live", pid: 1, sinceMs: 0 } })).tone).toBe("idle");
    expect(sessionState(summary("idle"), undefined).label).toBe("Idle elsewhere");
    expect(sessionState(summary("notLive"), undefined).tone).toBe("asleep");
  });
});

describe("the ring", () => {
  test("a job with no end runs only while a process could run it; a skill only while its turn runs", () => {
    expect(jobState(job("a", "started"), true, false)).toBe("running");
    expect(jobState(job("a", "started"), false, false)).toBe("stopped");
    expect(jobState(job("k", "started", "skill"), true, true)).toBe("running");
    expect(jobState(job("k", "started", "skill"), true, false)).toBe("done");
    expect(jobState(job("f", "failed"), true, true)).toBe("failed");
  });

  test("running first, then failed, then the newest, with open slots after", () => {
    const slots = ring([job("d1", "done"), job("f1", "failed"), job("r1", "started")], true, false);
    expect(slots.map((s) => (s.kind === "job" ? s.job.id : s.kind))).toEqual(["r1", "f1", "d1", "open", "open", "open"]);
  });

  test("six fit; with seven or more, five show and the sixth counts the rest", () => {
    const six = ring(Array.from({ length: 6 }, (_, i) => job(`j${i}`, "done")), false, false);
    expect(six.every((s) => s.kind === "job")).toBe(true);
    const nine = ring(Array.from({ length: 9 }, (_, i) => job(`j${i}`, "done")), false, false);
    expect(nine.map((s) => s.kind)).toEqual(["job", "job", "job", "job", "job", "more"]);
    expect(nine[5]).toEqual({ kind: "more", count: 4 });
  });

  test("run times", () => {
    const at = (s: number) => new Date(Date.UTC(2026, 9, 21, 10, 0, s)).toISOString();
    const now = Date.UTC(2026, 9, 21, 10, 0, 0) + 160_000;
    expect(runTime(job("a", "done", "agent", at(0), at(41)), now)).toBe("41s");
    expect(runTime(job("a", "started", "agent", at(0)), now)).toBe("2m 40s");
    expect(stateLine(job("a", "started", "agent", at(0)), "running", now)).toBe("running · 2m 40s");
    expect(stateLine(job("a", "started", "agent", at(0)), "stopped", now)).toBe("stopped");
    expect(stateLine(job("k", "started", "skill", at(0)), "done", now)).toBe("done");
  });
});
