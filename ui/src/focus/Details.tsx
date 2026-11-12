// The Focus view's details panel: the selected session's state, its actions (Review the request,
// Open chat, Resume in chat, Stop), its process, model and mode, spend and context, every side
// job, and its last message.

import { useState } from "react";
import { tokens } from "../chat/format";
import { dollars, MODES } from "../chat/live";
import { sessionName } from "../chat/Tabs";
import type { FocusFacts, LiveState, SessionSummary, SideJob } from "../generated/core";
import { ago } from "../hive/fade";
import { useHive } from "../store";
import { JobRow } from "./Cluster";
import { jobState, type SessionTone } from "./ring";

/** Side jobs listed before "Show all", as the chat's right panel lists them. */
const JOBS_SHOWN = 10;

type Props = {
  project: string;
  summary: SessionSummary;
  facts: FocusFacts | null;
  problem: string | null;
  jobs: SideJob[];
  live: LiveState | undefined;
  tone: SessionTone;
  label: string;
  up: boolean;
  working: boolean;
  now: number;
};

function processText(summary: SessionSummary, live: LiveState | undefined): string {
  if (live?.process.kind === "live") return `Live · pid ${live.process.pid}`;
  if (live?.process.kind === "starting") return "Starting";
  if (summary.live === "busy" || summary.live === "idle") return "Running outside Hive";
  if (summary.live === "unknown") return "Live status unknown";
  return "Asleep · resumes on send";
}

const PRIMARY: Record<SessionTone, string> = {
  waiting: "Review the request",
  running: "Open chat",
  idle: "Open chat",
  asleep: "Resume in chat",
};

export function Details({ project, summary, facts, problem, jobs, live, tone, label, up, working, now }: Props) {
  const openSession = useHive((s) => s.openSession);
  const openSheet = useHive((s) => s.openSheet);
  const select = useHive((s) => s.selectFocusSession);
  const interrupt = useHive((s) => s.interrupt);
  const [all, setAll] = useState(false);
  const shown = all ? jobs : jobs.slice(0, JOBS_SHOWN);
  const model = live?.model ?? facts?.model ?? null;
  const mode = live?.mode ? (MODES.find((m) => m.value === live.mode)?.label ?? live.mode) : null;
  const elsewhere = live?.process.kind !== "live" && (summary.live === "busy" || summary.live === "idle");
  // The CLI's running total, which a process reports at its first turn's end: until then the
  // live state holds 0, not the session's spend (review RV11, third round RR3).
  const spend = !live
    ? "Not run in Hive this run"
    : live.local != null
      ? "Not counted: a local model"
      : live.turns > 0
        ? dollars(live.spendUsd)
        : "Known once a turn ends";
  const context = facts?.context != null ? tokens(facts.context) : null;
  const when = ago(summary.modifiedMs, now);
  return (
    <aside className="focus-panel" aria-label="Selected session">
      <section className="focus-panel-head">
        <h2>Session</h2>
        <div className="focus-panel-title">{sessionName(summary)}</div>
        <span className={`pill ${tone}`}>
          <span className="pill-dot" aria-hidden="true" />
          {label}
        </span>
        <div className="focus-actions">
          <button
            type="button"
            className="button accent"
            onClick={() => {
              // Kept selected, so coming back shows it, whatever its state is then.
              select(project, summary.id);
              openSession(project, summary.id);
            }}
          >
            {PRIMARY[tone]}
          </button>
          {live?.turn.kind === "working" && (
            <button type="button" className="button" onClick={() => interrupt(summary.id)}>
              Stop
            </button>
          )}
        </div>
        {elsewhere && <p className="focus-note">Open in another window: its chat is read-only here, with Fork.</p>}
      </section>
      <dl className="facts">
        <dt>Last active</dt>
        <dd>{when === "now" ? "just now" : when}</dd>
        <dt>Process</dt>
        <dd>{processText(summary, live)}</dd>
        <dt>Model</dt>
        <dd>{[model ?? "Unknown", mode].filter(Boolean).join(" · ")}</dd>
        <dt>Spend</dt>
        <dd>{[spend, context].filter(Boolean).join(" · ")}</dd>
      </dl>
      <section>
        <h2>Side jobs · {jobs.length}</h2>
        {jobs.length > 0 ? (
          <ul className="focus-jobs">
            {shown.map((job) => (
              <JobRow
                key={job.id}
                job={job}
                state={jobState(job, up, working)}
                now={now}
                onOpen={() => {
                  // An agent on another model is a session of its own (item 264).
                  if (job.kind === "run") return openSession(project, job.id);
                  openSession(project, summary.id);
                  openSheet({ session: summary.id, kind: "job", job });
                }}
              />
            ))}
          </ul>
        ) : (
          <p className="panel-empty">No side jobs. Skills, subagents and background shells this session starts appear here, and its subagents in its ring.</p>
        )}
        {shown.length < jobs.length && (
          <button type="button" className="panel-more" onClick={() => setAll(true)}>
            Show all {jobs.length} side jobs
          </button>
        )}
      </section>
      <section>
        <h2>Last message</h2>
        {problem !== null ? (
          <p className="focus-last problem">{problem}</p>
        ) : (
          <p className="focus-last">{facts === null ? "Reading the session…" : (facts.lastReply ?? "No reply yet.")}</p>
        )}
      </section>
    </aside>
  );
}
