// What a session's hex and its ring of side jobs show (Phase 6): the session's state, each
// side job's state as it stands now, which jobs take the six slots, and how long each ran.

import { needsYou } from "../chat/live";
import type { LiveState, SessionSummary, SideJob } from "../generated/core";

/** Slots around a session, clockwise from the top right (the canvas's angles). */
export const SLOTS = 6;
export const ANGLES = [300, 0, 60, 120, 180, 240];
/** How far a slot's centre sits from the cluster's. */
export const RING_RADIUS = 98;

export type SessionTone = "waiting" | "running" | "idle" | "asleep";

/** Where a session stands, from its live state in Hive or its listing elsewhere. */
export function sessionState(summary: SessionSummary, live: LiveState | undefined): { tone: SessionTone; label: string } {
  if (needsYou(live)) return { tone: "waiting", label: "Needs you" };
  if (live?.turn.kind === "working") return { tone: "running", label: "Running" };
  if (summary.live === "busy") return { tone: "running", label: "Running elsewhere" };
  if (live?.process.kind === "live" || live?.process.kind === "starting") return { tone: "idle", label: "Idle" };
  if (summary.live === "idle") return { tone: "idle", label: "Idle elsewhere" };
  return { tone: "asleep", label: "Asleep" };
}

/** Whether a process runs the session now, in Hive or elsewhere. Unknown is not live, as core has it. */
export function processUp(summary: SessionSummary, live: LiveState | undefined): boolean {
  const kind = live?.process.kind;
  return kind === "live" || kind === "starting" || summary.live === "busy" || summary.live === "idle";
}

/**
 * Whether a side job begun at `began` ended with an earlier process than the one running the
 * session now (7b.50): the CLI writes no end for every one, so the transcript may still have it
 * started. False when either time is unknown, as for a process outside Hive.
 */
export function leftBehind(began: string | null, live: LiveState | undefined): boolean {
  const process = live?.process;
  if (process?.kind === "starting") return true;
  return process?.kind === "live" && began !== null && Date.parse(began) < process.sinceMs;
}

/** Whether the session's turn runs now, in Hive or elsewhere. */
export function turnRuns(summary: SessionSummary, live: LiveState | undefined): boolean {
  return live?.turn.kind === "working" || summary.live === "busy";
}

export type JobState = "running" | "done" | "failed" | "stopped";

/**
 * A side job's state now. One the history has not seen end runs only while a process could be
 * running it: once the process is gone it was stopped with it, as the engine says of the jobs it
 * watched. A skill run in the session ends with its turn; a forked one's end is in the history.
 */
export function jobState(job: SideJob, up: boolean, working: boolean): JobState {
  if (job.state !== "started") return job.state === "done" || job.state === "failed" ? job.state : "stopped";
  // An agent the session started on another model runs in a process of its own (item 264).
  if (job.kind === "run") return "running";
  if (job.kind === "skill") return working ? "running" : "done";
  return up ? "running" : "stopped";
}

export type Slot =
  | { kind: "job"; job: SideJob; state: JobState }
  | { kind: "more"; count: number }
  | { kind: "open" };

const RANK: Record<JobState, number> = { running: 0, failed: 1, done: 2, stopped: 2 };

/**
 * The six slots: running jobs first, then failed ones, then the newest (decided at the Phase 6
 * open). With more than six, five show and the sixth says how many more ("+N").
 */
export function ring(jobs: SideJob[], up: boolean, working: boolean): Slot[] {
  const ranked = jobs
    .map((job, newest) => ({ job, state: jobState(job, up, working), newest }))
    .sort((a, b) => RANK[a.state] - RANK[b.state] || a.newest - b.newest);
  const slots: Slot[] =
    ranked.length > SLOTS
      ? [...ranked.slice(0, SLOTS - 1).map(({ job, state }) => ({ kind: "job" as const, job, state })), { kind: "more", count: ranked.length - (SLOTS - 1) }]
      : ranked.map(({ job, state }) => ({ kind: "job" as const, job, state }));
  while (slots.length < SLOTS) slots.push({ kind: "open" });
  return slots;
}

/** "41s", "2m 40s", "9m", "1h 5m": how long a job ran, or has been running. */
export function runTime(job: SideJob, nowMs: number): string | null {
  if (!job.started) return null;
  const start = Date.parse(job.started);
  const end = job.ended ? Date.parse(job.ended) : nowMs;
  if (Number.isNaN(start) || Number.isNaN(end)) return null;
  const seconds = Math.max(0, Math.round((end - start) / 1000));
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 10) return seconds % 60 ? `${minutes}m ${seconds % 60}s` : `${minutes}m`;
  if (minutes < 60) return `${minutes}m`;
  const hours = Math.floor(minutes / 60);
  return minutes % 60 ? `${hours}h ${minutes % 60}m` : `${hours}h`;
}

/**
 * The state and run time a job's hex and row show: "running · 2m 40s". A job that ended with no
 * end read (a skill run in the session, whose end is its turn's; one stopped with its process)
 * shows no time.
 */
export function stateLine(job: SideJob, state: JobState, nowMs: number): string {
  let time: string | null = null;
  if (state === "running") time = runTime({ ...job, ended: null }, nowMs);
  else if (job.ended) time = runTime(job, nowMs);
  return time ? `${state} · ${time}` : state;
}
