// The active agents pane (Phase 7b.23, item 238, decided 2026-11-06): beside the session's chat, a
// tab for each of its subagents that runs or ended within the last minutes the settings page sets
// (10 to 30, 15 by default), so the user can watch several and switch between them. Subagents
// only: Agent runs and forked skills; background shells and Monitors stay in the Focus view. A tab
// draws what the side job's sheet draws, following its newest row as the chat does. It shares the
// preview pane's place and width: one side pane at a time.

import { type CSSProperties, useCallback, useMemo, useState } from "react";
import { useNow } from "../clock";
import { AGENTS_RECENT_DEFAULT, PREVIEW_WIDTH_DEFAULT, type SideJob } from "../generated/core";
import { processRuns, useHive } from "../store";
import { PreviewGrip } from "./PreviewGrip";
import { sideJobs } from "./RightPanel";
import { AgentTranscript, SkillSheet } from "./Sheet";

/**
 * The jobs that get a tab: subagents and the skills that forked, or may have (a skill whose result
 * is not read yet), running, or ended no more than `minutes` before `nowMs`. A job with no end
 * time read and not running (stopped with its process) gets none.
 */
export function recentAgents(jobs: SideJob[], nowMs: number, minutes: number): SideJob[] {
  return jobs.filter((job) => {
    const agent = job.kind === "agent" || (job.kind === "skill" && job.forked !== false);
    if (!agent) return false;
    if (job.state === "started") return true;
    return job.ended !== null && nowMs - Date.parse(job.ended) <= minutes * 60_000;
  });
}

export function ActiveAgents({ session, root }: { session: string; root: string | null }) {
  const history = useHive((s) => s.facts[session]?.jobs);
  const live = useHive((s) => s.live[session]);
  const up = useHive((s) => processRuns(s, session));
  const minutes = useHive((s) => s.settings?.agentsRecent ?? AGENTS_RECENT_DEFAULT);
  const now = useNow(15_000);
  // The tabs the user closed, for as long as the pane shows this session.
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set());
  const [chosen, setChosen] = useState<string | null>(null);
  const [dragged, setDragged] = useState<number | null>(null);
  const keptWidth = useHive((s) => s.settings?.previewWidth ?? null);
  const width = dragged ?? keptWidth ?? PREVIEW_WIDTH_DEFAULT;
  const jobs = useMemo(
    () => recentAgents(sideJobs(history ?? [], live, up), now, minutes).filter((job) => !closed.has(job.id)),
    [history, live, up, now, minutes, closed],
  );
  const shown = jobs.find((job) => job.id === chosen) ?? jobs[0] ?? null;
  // A tab's body reports the rows its own transcript is kept under; the pane names no model.
  const noRows = useCallback(() => {}, []);
  return (
    <section className="active-agents" aria-label="Active agents" style={{ "--preview-width": `${width / 10}%` } as CSSProperties}>
      <PreviewGrip width={width} onDrag={setDragged} />
      <div className="preview-tabs" role="tablist" aria-label="Agents">
        {jobs.map((job) => {
          const name = job.detail ?? job.name;
          return (
            <span key={job.id} className={`preview-tab${job === shown ? " on" : ""}`}>
              <button type="button" role="tab" className="preview-tab-name" aria-selected={job === shown} title={`${name} (${job.state === "started" ? "running" : job.state})`} onClick={() => setChosen(job.id)}>
                <span className={`agent-dot ${job.state === "started" ? "running" : "ended"}`} aria-hidden="true" />
                {name}
              </button>
              <button type="button" className="preview-tab-close" aria-label={`Close ${name}`} onClick={() => setClosed(new Set([...closed, job.id]))}>
                ×
              </button>
            </span>
          );
        })}
      </div>
      {shown === null ? (
        <p className="preview-empty">
          No subagent of this session is running or ended in the last {minutes} minutes. One that starts gets a tab here.
        </p>
      ) : shown.kind === "agent" ? (
        <AgentTranscript key={shown.id} session={session} job={shown} root={root} onRows={noRows} />
      ) : (
        <SkillSheet key={shown.id} session={session} job={shown} root={root} onRows={noRows} />
      )}
    </section>
  );
}
