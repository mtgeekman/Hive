// The right panel: this session's status and what its history says (model, context, branch),
// its side jobs and the files it changed. Until Phase 5b runs sessions in Hive, the process is
// one Hive did not start, or none.

import { useNow } from "../clock";
import type { SessionSummary } from "../generated/core";
import { ago } from "../hive/fade";
import { useHive } from "../store";
import { relativePath, tokens } from "./format";
import { sessionName } from "./Tabs";

function status(s: SessionSummary, now: number): { label: string; tone: string } {
  if (s.live === "busy") return { label: "Busy elsewhere", tone: "running" };
  if (s.live === "idle") return { label: "Open elsewhere", tone: "live" };
  return { label: `Idle · ${ago(s.modifiedMs, now)}`, tone: "idle" };
}

export function RightPanel({ session, summary, root }: { session: string; summary: SessionSummary | undefined; root: string | null }) {
  const facts = useHive((s) => s.facts[session]);
  const now = useNow();
  const shown = summary ? status(summary, now) : null;
  return (
    <aside className="right-panel" aria-label="This session">
      <section>
        <h2>This session</h2>
        <div className="panel-title">{summary ? sessionName(summary) : session}</div>
        {shown && (
          <span className={`pill ${shown.tone}`}>
            <span className="pill-dot" aria-hidden="true" />
            {shown.label}
          </span>
        )}
        <dl className="facts">
          <dt>Process</dt>
          <dd>{summary && summary.live !== "notLive" ? "Running outside Hive" : "No live process"}</dd>
          <dt>Model</dt>
          <dd>{facts?.model ?? "Unknown"}</dd>
          <dt>Context</dt>
          <dd>{facts?.context != null ? tokens(facts.context) : "Unknown"}</dd>
          {facts?.branch && (
            <>
              <dt>Branch</dt>
              <dd className="mono">{facts.branch}</dd>
            </>
          )}
        </dl>
      </section>
      <section>
        <h2>Side jobs</h2>
        {facts && facts.jobs.length > 0 ? (
          <ul className="jobs">
            {facts.jobs.map((job) => (
              <li key={job.id} className={`job ${job.state}`}>
                <span className="job-hex hex" aria-hidden="true" />
                <div className="job-text">
                  <div className="job-line">
                    <span className="mono job-name">{job.name}</span>
                    <span className="mono job-state">{job.state}</span>
                  </div>
                  <span className="job-detail">
                    {job.kind === "agent" ? "subagent" : "background shell"}
                    {job.detail ? ` · ${job.detail}` : ""}
                  </span>
                </div>
              </li>
            ))}
          </ul>
        ) : (
          <p className="panel-empty">No side jobs in this session.</p>
        )}
      </section>
      <section>
        <h2>Changed files</h2>
        {facts && facts.files.length > 0 ? (
          <ul className="files">
            {facts.files.map((file) => (
              <li key={file.path} className="file" title={file.path}>
                <span className="file-path">{relativePath(file.path, root)}</span>
                {file.created && <span className="file-new">new</span>}
                <span className="diff-added">+{file.added}</span>
                {file.removed > 0 && <span className="diff-removed">−{file.removed}</span>}
              </li>
            ))}
          </ul>
        ) : (
          <p className="panel-empty">{facts ? "No files changed." : "Reading the session…"}</p>
        )}
      </section>
    </aside>
  );
}
