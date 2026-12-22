// The side jobs the right panel lists (and the Focus view's ring draws): the history's, joined
// with the task lines' state and times for jobs started this run.

import { describe, expect, test } from "vitest";
import { processUp } from "../focus/ring";
import type { LiveJob, LiveState, SessionLive, SessionSummary, SideJob } from "../generated/core";
import { processRuns } from "../store";
import { jobKind, sideJobs } from "./RightPanel";

const history = (id: string, state: string): SideJob => ({
  id,
  kind: "agent",
  name: "Explore",
  detail: null,
  state,
  started: "2026-10-21T10:00:00.000Z",
  ended: null,
  task: null,
});

const live = (jobs: LiveJob[]): LiveState => ({ jobs }) as unknown as LiveState;

const task = (taskId: string, toolUseId: string | null, state: string, endedMs: number | null): LiveJob => ({
  taskId,
  toolUseId,
  kind: "shell",
  description: "cargo test",
  state,
  startedMs: Date.UTC(2026, 9, 21, 10, 5),
  endedMs,
});

describe("side jobs", () => {
  test("a job the history left started takes the task lines' state and end", () => {
    const ended = Date.UTC(2026, 9, 21, 10, 7);
    const [job] = sideJobs([history("t1", "started")], live([task("a", "t1", "done", ended)]));
    expect(job).toMatchObject({ id: "t1", state: "done", started: "2026-10-21T10:00:00.000Z", ended: "2026-10-21T10:07:00.000Z" });
  });

  test("a job whose row is not written yet comes first, with the times Hive read", () => {
    const jobs = sideJobs([history("t1", "done")], live([task("b", "t9", "started", null)]));
    expect(jobs.map((j) => j.id)).toEqual(["t9", "t1"]);
    expect(jobs[0]).toMatchObject({ kind: "shell", name: "cargo test", started: "2026-10-21T10:05:00.000Z", ended: null });
  });

  describe("item 126: no process runs the session", () => {
    test("a job the history never saw end reads stopped", () => {
      const [job] = sideJobs([history("t1", "started")], undefined, false);
      expect(job?.state).toBe("stopped");
    });

    test("while one runs it still reads started, and a job with an end keeps it", () => {
      expect(sideJobs([history("t1", "started")], undefined, true)[0]?.state).toBe("started");
      expect(sideJobs([history("t1", "done")], undefined, false)[0]?.state).toBe("done");
      expect(sideJobs([history("t1", "failed")], undefined, false)[0]?.state).toBe("failed");
    });

    test("a skill's end is its turn's, so it is left as it is", () => {
      const skill = { ...history("t1", "started"), kind: "skill" };
      expect(sideJobs([skill], undefined, false)[0]?.state).toBe("started");
    });

    test("the task lines still say first", () => {
      const [job] = sideJobs([history("t1", "started")], live([task("a", "t1", "done", 1)]), false);
      expect(job?.state).toBe("done");
    });
  });

  // 7b.50: the CLI writes no end for some shells, so once the session had a new process they read
  // as running for good (56 of 518 background shells in the user's transcripts, 2026-12-22).
  describe("a job begun before the process that runs the session", () => {
    const began = Date.parse("2026-10-21T10:00:00.000Z");
    const since = (sinceMs: number, jobs: LiveJob[] = []) => ({ ...live(jobs), process: { kind: "live", pid: 1, sinceMs } }) as LiveState;
    const shell = { ...history("t1", "started"), kind: "shell" };

    test("reads stopped, a shell or an agent", () => {
      expect(sideJobs([shell, history("t2", "started")], since(began + 1)).map((j) => j.state)).toEqual(["stopped", "stopped"]);
      expect(sideJobs([shell], since(began + 1, [task("b", "t9", "started", null)]))[1]?.state).toBe("stopped");
    });

    test("and one begun since runs, as does any whose start or process's start is unknown", () => {
      expect(sideJobs([shell], since(began))[0]?.state).toBe("started");
      expect(sideJobs([{ ...shell, started: null }], since(began + 1))[0]?.state).toBe("started");
      expect(sideJobs([shell], live([]))[0]?.state).toBe("started");
    });

    test("while a process starts, none has begun in it", () => {
      expect(sideJobs([shell], { ...live([]), process: { kind: "starting" } })[0]?.state).toBe("stopped");
    });

    test("an agent resumed in this process runs, by its task line", () => {
      const jobs = sideJobs([{ ...history("t1", "started"), agent: "a1" }], since(began + 1, [{ ...task("a1", "t9", "started", null), kind: "agent" }]));
      expect(jobs.map((j) => j.state)).toEqual(["started"]);
    });

    test("a skill's end is its turn's, and an end read is kept", () => {
      expect(sideJobs([{ ...shell, kind: "skill" }, history("t2", "done")], since(began + 1)).map((j) => j.state)).toEqual(["started", "done"]);
    });
  });

  describe("processRuns", () => {
    const tile = (id: string, state: SessionLive) => ({ sessions: [{ id, live: state }] });
    const store = (tiles: unknown[], kind?: string) =>
      ({ live: kind ? { s1: { process: { kind } } } : {}, overview: { chat: { folder: "", folders: [] }, tiles } }) as unknown as Parameters<typeof processRuns>[0];

    test("a process of Hive's, starting or live, runs it", () => {
      expect(processRuns(store([], "live"), "s1")).toBe(true);
      expect(processRuns(store([], "starting"), "s1")).toBe(true);
      expect(processRuns(store([], "asleep"), "s1")).toBe(false);
    });

    test("so does one elsewhere; unknown is not live, as core has it", () => {
      expect(processRuns(store([tile("s1", "busy")]), "s1")).toBe(true);
      expect(processRuns(store([tile("s1", "idle")]), "s1")).toBe(true);
      expect(processRuns(store([tile("s1", "unknown")]), "s1")).toBe(false);
    });

    test("review 10: the Focus view reads it alike", () => {
      const summary = (state: SessionLive) => ({ id: "s1", live: state }) as SessionSummary;
      for (const state of ["busy", "idle"] as const) expect(processUp(summary(state), undefined)).toBe(true);
      for (const state of ["notLive", "unknown"] as const) expect(processUp(summary(state), undefined)).toBe(false);
    });

    test("a session listed as not live, or not listed, has none", () => {
      expect(processRuns(store([tile("s1", "notLive")]), "s1")).toBe(false);
      expect(processRuns(store([tile("s2", "busy")]), "s1")).toBe(false);
    });
  });

  test("each kind has its word", () => {
    expect(["agent", "shell", "skill"].map(jobKind)).toEqual(["subagent", "background shell", "skill"]);
  });
});
