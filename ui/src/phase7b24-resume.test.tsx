// Phase 7b.24, item 245: an agent a SendMessage resumed runs again. The history's row says done
// until the transcript holds the resume, and the task lines say so first; the right panel's row
// says how many times it was resumed.

import { describe, expect, test } from "vitest";
import { resumedText, sideJobs } from "./chat/RightPanel";
import type { LiveJob, LiveState, SideJob } from "./generated/core";

const ended = "2026-11-07T22:28:39.000Z";

const done: SideJob = {
  id: "t1",
  kind: "agent",
  name: "general-purpose",
  detail: "Reply with single word",
  state: "done",
  started: "2026-11-07T22:28:36.000Z",
  ended,
  task: null,
};

const live = (job: Partial<LiveJob>): LiveState =>
  ({
    jobs: [{ taskId: "a1", toolUseId: "t1", kind: "agent", description: "Reply", state: "started", startedMs: Date.parse(ended) + 2000, endedMs: null, ...job }],
  }) as unknown as LiveState;

describe("a resumed agent (item 245)", () => {
  test("a task started again after the history's end runs, with no end", () => {
    const [job] = sideJobs([done], live({}));
    expect(job).toMatchObject({ id: "t1", state: "started", ended: null });
  });

  test("the task lines' first run, ended as the history says, changes nothing", () => {
    const [job] = sideJobs([done], live({ state: "done", startedMs: Date.parse(ended) - 3000, endedMs: Date.parse(ended) }));
    expect(job).toMatchObject({ state: "done", ended });
  });

  test("a running task that started before the history's end is the old run", () => {
    const [job] = sideJobs([done], live({ startedMs: Date.parse(ended) - 3000 }));
    expect(job?.state).toBe("done");
  });

  test("a resume the task lines saw end before the history saw it stays ended", () => {
    const [job] = sideJobs([done], live({ state: "done", endedMs: Date.parse(ended) + 4000 }));
    expect(job?.state).toBe("done");
  });

  test("the row says how many times", () => {
    expect(resumedText(undefined)).toBe("");
    expect(resumedText(1)).toBe(" · resumed once");
    expect(resumedText(3)).toBe(" · resumed 3 times");
  });
});
