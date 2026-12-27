// The right panel: this session's status and process, its model, mode, spend and context, its
// side jobs and the files it changed. The process, mode and spend are the live session's (Phase
// 5b); the rest is what its history says, with side jobs started this run joined from the task
// lines before their rows are written.
//
// The pane folds away from the toggle on its edge, giving the conversation the width, and each
// section folds from its header (Phase 7b.7, items 39 and 40): kept per project across restarts.

import { type ReactNode, useState } from "react";
import { Tip } from "../chrome/Tip";
import { FilePane } from "./FilePane";
import { PanelGrip, usePanelWidth } from "./PanelGrip";
import { useNow } from "../clock";
import type { LiveJob, LiveState, PanelPart, SessionSummary, SideJob } from "../generated/core";
import { leftBehind } from "../focus/ring";
import { ago } from "../hive/fade";
import { processRuns, useHive } from "../store";
import { relativePath, samePath } from "./format";
import { dollars, MODES, needsYou } from "./live";
import { sessionName } from "./Tabs";
import { ContextFact } from "./Context";
import { RemoteFact } from "./Remote";
import { SitesFact } from "./SitesFact";

/**
 * Entries each list draws before "Show all": a long session can hold hundreds of side jobs and
 * changed files (the largest real one, 952 files), and drawing them all on every switch cost
 * about 150 ms.
 */
export const JOBS_SHOWN = 10;
export const FILES_SHOWN = 15;

function status(s: SessionSummary, live: LiveState | undefined, now: number): { label: string; tone: string } {
  if (needsYou(live)) return { label: "Needs you", tone: "waiting" };
  if (live?.turn.kind === "working") return { label: "Working", tone: "running" };
  if (live?.process.kind === "live") return { label: "Live", tone: "live" };
  if (s.live === "busy") return { label: "Busy elsewhere", tone: "running" };
  if (s.live === "idle") return { label: "Open elsewhere", tone: "live" };
  return { label: `Idle · ${ago(s.modifiedMs, now)}`, tone: "idle" };
}

function processText(s: SessionSummary | undefined, live: LiveState | undefined): string {
  if (live?.process.kind === "live") return `Live · pid ${live.process.pid}`;
  if (live?.process.kind === "starting") return "Starting";
  if (s && (s.live === "busy" || s.live === "idle")) return "Running outside Hive";
  return "Asleep · resumes on send";
}

/**
 * The side jobs to list: the history's, with a job's state from the task lines when they know
 * more, and jobs started this run whose rows are not written yet first. With `up` false no process
 * runs the session, so a job the history never saw end was stopped with it (item 126), as the
 * Focus view reads it through `jobState`; one an earlier process left was stopped too (7b.50).
 */
export function sideJobs(history: SideJob[], live: LiveState | undefined, up = true): SideJob[] {
  const jobs = withTaskLines(history, live);
  if (up) return jobs;
  return jobs.map((job) => (job.kind !== "skill" && job.state === "started" ? { ...job, state: "stopped" } : job));
}

function withTaskLines(history: SideJob[], live: LiveState | undefined): SideJob[] {
  if (!live) return history;
  const byCall = new Map(live.jobs.filter((j) => j.toolUseId).map((j) => [j.toolUseId!, j]));
  // A subagent's task lines are its own id's; a resume reports them under the SendMessage call,
  // which a process started after the launch never saw (the user's report, 2026-12-15).
  const byAgent = new Map(live.jobs.filter((j) => j.kind === "agent").map((j) => [j.taskId, j]));
  const matched = new Set<LiveJob>();
  const merged = history.map((job) => {
    const now = byCall.get(job.id) ?? (job.agent ? byAgent.get(job.agent) : undefined);
    if (now) matched.add(now);
    if (!now) return job.kind !== "skill" && job.state === "started" && leftBehind(job.started, live) ? { ...job, state: "stopped" } : job;
    const task = job.task ?? (job.kind === "shell" ? now.taskId : null);
    if (job.state === "started") return { ...job, state: now.state, ended: job.ended ?? at(now.endedMs), task };
    // A task started again after the history's end: a SendMessage resumed the agent, and the
    // transcript has not said so yet (item 245).
    const again = now.state === "started" && job.ended !== null && now.startedMs > Date.parse(job.ended);
    return again ? { ...job, state: "started", ended: null, task } : { ...job, task };
  });
  const fresh: SideJob[] = live.jobs
    .filter((job) => !matched.has(job))
    .map((job) => ({
      id: job.toolUseId ?? job.taskId,
      kind: job.kind,
      name: job.description ?? (job.kind === "agent" ? "subagent" : "shell"),
      detail: null,
      state: job.state,
      started: at(job.startedMs),
      ended: at(job.endedMs),
      task: job.kind === "shell" ? job.taskId : null,
    }));
  return [...fresh, ...merged];
}

/** A time the engine read, as the transcript writes times. */
function at(ms: number | null): string | null {
  return ms === null ? null : new Date(ms).toISOString();
}

/** How many times a SendMessage resumed a subagent, for its row; nothing when none did (item 245). */
export function resumedText(resumes: number | undefined): string {
  if (!resumes) return "";
  return resumes === 1 ? " · resumed once" : ` · resumed ${resumes} times`;
}

/** What kind of side job, in words. */
export function jobKind(kind: string): string {
  if (kind === "agent") return "subagent";
  if (kind === "skill") return "skill";
  return "background shell";
}

/** Nothing folded: the parts a project folds when its settings list none. */
const NOTHING_FOLDED: string[] = [];

/** A section of the panel, folded from its header (Phase 7b.7, item 40). */
function Part({ project, part, title, folded, children }: { project: string; part: PanelPart; title: string; folded: string[]; children: ReactNode }) {
  const setFolded = useHive((s) => s.setFolded);
  const open = !folded.includes(part);
  return (
    <section>
      <h2>
        <Tip text={open ? "Fold this section" : "Show this section"}>
          <button type="button" className={`part-head${open ? "" : " folded"}`} aria-expanded={open} onClick={() => void setFolded(project, part, open)}>
            <span className="part-chevron" aria-hidden="true" />
            {title}
          </button>
        </Tip>
      </h2>
      {open && children}
    </section>
  );
}

export function RightPanel({
  session,
  project,
  summary,
  root,
}: {
  session: string;
  project: string;
  summary: SessionSummary | undefined;
  root: string | null;
}) {
  const folded = useHive((s) => s.settings?.folded[project]) ?? NOTHING_FOLDED;
  const setFolded = useHive((s) => s.setFolded);
  const facts = useHive((s) => s.facts[session]);
  const live = useHive((s) => s.live[session]);
  const up = useHive((s) => processRuns(s, session));
  const sheet = useHive((s) => (s.sheet?.session === session ? s.sheet : null));
  const openSheet = useHive((s) => s.openSheet);
  const now = useNow();
  const { style, grip } = usePanelWidth();
  const [allJobs, setAllJobs] = useState(false);
  const [allFiles, setAllFiles] = useState(false);
  const shown = summary ? status(summary, live, now) : null;
  // No background shells: each is a tool call in the conversation already, whose row opens its
  // output (item 173). The sheet and the Focus view's ring still read them through `sideJobs`.
  const everyJob = sideJobs(facts?.jobs ?? [], live, up).filter((job) => job.kind !== "shell");
  const jobs = allJobs ? everyJob : everyJob.slice(0, JOBS_SHOWN);
  const mode = live?.mode ? (MODES.find((m) => m.value === live.mode)?.label ?? live.mode) : null;
  const files = facts ? (allFiles ? facts.files : facts.files.slice(0, FILES_SHOWN)) : [];
  if (folded.includes("panel")) {
    return (
      <aside className="right-panel folded" aria-label="This session">
        <Tip text="Show the right panel">
          <button type="button" className="panel-fold" aria-label="Show the right panel" aria-expanded={false} onClick={() => void setFolded(project, "panel", false)} />
        </Tip>
      </aside>
    );
  }
  return (
    <aside className="right-panel" aria-label="This session" style={style}>
      <PanelGrip {...grip} />
      <Tip text="Fold the right panel">
        <button type="button" className="panel-fold" aria-label="Fold the right panel" aria-expanded={true} onClick={() => void setFolded(project, "panel", true)} />
      </Tip>
      <div className="panel-info">
      <Part project={project} part="session" title="This session" folded={folded}>
        <div className="panel-title">{summary ? sessionName(summary) : session}</div>
        {shown && (
          <span className={`pill ${shown.tone}`}>
            <span className="pill-dot" aria-hidden="true" />
            {shown.label}
          </span>
        )}
        <dl className="facts">
          <dt>Process</dt>
          <dd>{processText(summary, live)}</dd>
          <dt>Model</dt>
          <dd>{live?.model ?? facts?.model ?? "Unknown"}</dd>
          {mode && (
            <>
              <dt>Mode</dt>
              <dd>{mode}</dd>
            </>
          )}
          {/* The CLI reports it at a turn's end; until then the live state holds 0 (RR3). */}
          {live && live.turns > 0 && (
            <>
              <dt>Spend</dt>
              {/* A local session's is not counted (item 261). */}
              <dd className="mono">{live.local == null ? dollars(live.spendUsd) : "Not counted: a local model"}</dd>
            </>
          )}
          <ContextFact session={session} total={facts?.context ?? null} live={live} />
          {facts?.branch && (
            <>
              <dt>Branch</dt>
              <dd className="mono">{facts.branch}</dd>
            </>
          )}
          <RemoteFact session={session} live={live} />
          <SitesFact session={session} />
        </dl>
      </Part>
      <Part project={project} part="jobs" title="Side jobs" folded={folded}>
        {everyJob.length > 0 ? (
          <ul className="jobs">
            {jobs.map((job) => {
              const row = (
                <>
                  <span className="job-hex hex" aria-hidden="true" />
                  <div className="job-text">
                    <div className="job-line">
                      <span className="mono job-name">{job.name}</span>
                      <span className="mono job-state">{job.state}</span>
                    </div>
                    <span className="job-detail">
                      {jobKind(job.kind)}
                      {job.detail ? ` · ${job.detail}` : ""}
                      {resumedText(job.resumes)}
                    </span>
                  </div>
                </>
              );
              const open = sheet?.kind === "job" && sheet.job.id === job.id;
              return (
                // Each opens in the sheet: a subagent's transcript, a shell's output, or what a
                // skill did (since Phase 7b.3).
                <li key={job.id} className={`job ${job.state}`}>
                  <button
                    type="button"
                    className={`job-open${open ? " open" : ""}`}
                    aria-label={`${job.name}: see what it is doing`}
                    onClick={() => openSheet({ session, kind: "job", job })}
                  >
                    {row}
                  </button>
                </li>
              );
            })}
          </ul>
        ) : (
          <p className="panel-empty">No side jobs in this session.</p>
        )}
        {jobs.length < everyJob.length && (
          <button type="button" className="panel-more" onClick={() => setAllJobs(true)}>
            Show all {everyJob.length} side jobs
          </button>
        )}
      </Part>
      <Part project={project} part="calls" title="Tool calls" folded={folded}>
        {/* The newest calls, each opening whole in the inspector (Phase 7b.7, item 41). */}
        {facts && facts.calls.length > 0 ? (
          <ul className="recent-calls" aria-label="Newest tool calls">
            {facts.calls.map((call) => (
              <li key={call.id}>
                <button
                  type="button"
                  className={`recent-call${sheet?.kind === "call" && sheet.call === call.id ? " open" : ""}${call.failed ? " failed" : ""}`}
                  title={call.error ?? call.subject ?? call.name}
                  aria-label={`Open ${call.name}${call.subject ? ` ${call.subject}` : ""} in the inspector`}
                  onClick={() => openSheet({ session, kind: "call", call: call.id, name: call.name, back: null })}
                >
                  <span className="mono recent-call-name">{call.name}</span>
                  <span className="recent-call-subject">{call.subject ?? ""}</span>
                  {call.failed ? <span className="recent-call-state">failed</span> : call.ended === null && <span className="recent-call-state">running</span>}
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <p className="panel-empty">{facts ? "No tool calls yet." : "Reading the session…"}</p>
        )}
        <div className="calls-links">
          <Tip text="Tool calls as a table">
            <button
              type="button"
              className={`panel-more${sheet?.kind === "calls" && sheet.view === "table" ? " open" : ""}`}
              aria-label="Tool calls as a table"
              onClick={() => openSheet({ session, kind: "calls", view: "table" })}
            >
              Table
            </button>
          </Tip>
          <Tip text="Tool calls on a timeline">
            <button
              type="button"
              className={`panel-more${sheet?.kind === "calls" && sheet.view === "timeline" ? " open" : ""}`}
              aria-label="Tool calls on a timeline"
              onClick={() => openSheet({ session, kind: "calls", view: "timeline" })}
            >
              Timeline
            </button>
          </Tip>
        </div>
      </Part>
      <Part project={project} part="files" title="Changed files" folded={folded}>
        {facts && facts.files.length > 0 ? (
          <ul className="files">
            {files.map((file) => (
              <li key={file.path}>
                <button
                  type="button"
                  className={`file${sheet?.kind === "file" && samePath(sheet.path, file.path) ? " open" : ""}`}
                  title={file.path}
                  aria-label={`${relativePath(file.path, root)}: see its edits`}
                  onClick={() => openSheet({ session, kind: "file", path: file.path })}
                >
                  <span className="file-path">{relativePath(file.path, root)}</span>
                  {file.created && <span className="file-new">new</span>}
                  <span className="diff-added">+{file.added}</span>
                  {file.removed > 0 && <span className="diff-removed">−{file.removed}</span>}
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <p className="panel-empty">{facts ? "No files changed." : "Reading the session…"}</p>
        )}
        {facts && files.length < facts.files.length && (
          <button type="button" className="panel-more" onClick={() => setAllFiles(true)}>
            Show all {facts.files.length} files
          </button>
        )}
      </Part>
      </div>
      {root !== null && <FilePane session={session} project={project} root={root} open={!folded.includes("browser")} />}
    </aside>
  );
}
