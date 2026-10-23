// The side jobs the right panel lists (and the Focus view's ring draws): the history's, joined
// with the task lines' state and times for jobs started this run.

import { describe, expect, test } from "vitest";
import type { LiveJob, LiveState, SideJob } from "../generated/core";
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

  test("each kind has its word", () => {
    expect(["agent", "shell", "skill"].map(jobKind)).toEqual(["subagent", "background shell", "skill"]);
  });
});
