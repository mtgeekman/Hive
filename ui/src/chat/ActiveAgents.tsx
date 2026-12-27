// The active agents pane (Phase 7b.23, item 238, decided 2026-11-06): beside the session's chat, a
// tab for each of its subagents that runs or ended within the last minutes the settings page sets
// (10 to 30, 15 by default), so the user can watch several and switch between them. Subagents
// only: Agent runs and forked skills; background shells and Monitors stay in the Focus view. A tab
// draws what the side job's sheet draws, following its newest row as the chat does. It shares the
// preview pane's place and width: one side pane at a time. Since item 263 (the user's request,
// 2026-11-11) a bar over the tab's history says when the agent started, how long it has run or
// ran, and the model it runs on. Since item 264 the agents the session started on another model
// through Hive's agent tools have tabs here too, each showing the agent's own session.

import { type CSSProperties, useCallback, useEffect, useMemo, useState } from "react";
import { useNow } from "../clock";
import { AGENTS_RECENT_DEFAULT, type AgentMode, type AgentRun, type LiveState, PREVIEW_WIDTH_DEFAULT, type SideJob, type Unasked } from "../generated/core";
import { holders } from "../chats";
import { type HiveStore, processRuns, sessionEngine, useHive } from "../store";
import { AgentsGrip } from "./PreviewGrip";
import { sideJobs } from "./RightPanel";
import { clockTime, span, tokens, wholeTime } from "./format";
import { AgentTranscript, contextOf, modelOf, SkillSheet } from "./Sheet";
import { Transcript } from "./Transcript";

/**
 * The jobs that get a tab: subagents and the skills that forked, or may have (a skill whose result
 * is not read yet), running, or ended no more than `minutes` before `nowMs`. A job with no end
 * time read and not running (stopped with its process) gets none.
 */
export function recentAgents(jobs: SideJob[], nowMs: number, minutes: number): SideJob[] {
  return jobs.filter((job) => {
    if (!isAgent(job)) return false;
    if (job.state === "started") return true;
    return job.ended !== null && nowMs - Date.parse(job.ended) <= minutes * 60_000;
  });
}

/** A job the pane gives a tab to: a subagent, or a skill that forked or may have. */
function isAgent(job: SideJob): boolean {
  return job.kind === "agent" || (job.kind === "skill" && job.forked !== false);
}

/** An agent of Hive's tools that has not ended: running, or waiting on the user. */
function runGoing(run: AgentRun): boolean {
  return run.state === "running" || run.state === "waiting";
}

/**
 * How many of `session`'s agents run now (7b.36, the user's request of 2026-11-24): the pane's
 * running tabs, its subagents and the agents of Hive's tools alike, which the header's Active
 * agents button shows. A tab the user closed still counts while its agent runs.
 */
export function runningAgents(s: Pick<HiveStore, "facts" | "live" | "overview">, session: string): number {
  return countRunning(s.facts[session]?.jobs, s.live[session], processRuns(s, session));
}

/** [`runningAgents`] from what it reads: the session's side jobs, its live state, whether its process runs. */
export function countRunning(jobs: SideJob[] | undefined, live: LiveState | undefined, up: boolean): number {
  const subagents = sideJobs(jobs ?? [], live, up).filter((job) => isAgent(job) && job.state === "started").length;
  return subagents + (live?.agents ?? NO_RUNS).filter(runGoing).length;
}

/**
 * The header's count for the session in view (7b.36): its inputs are selected, and the side jobs
 * merged only when one of them changed, not at every store update (review finding 9).
 */
export function useRunningAgents(session: string | null): number {
  const jobs = useHive((s) => (session === null ? undefined : s.facts[session]?.jobs));
  const live = useHive((s) => (session === null ? undefined : s.live[session]));
  const up = useHive((s) => session !== null && processRuns(s, session));
  return useMemo(() => (session === null ? 0 : countRunning(jobs, live, up)), [session, jobs, live, up]);
}

/** The prefix a Codex agent's model carries (`agent_runs::CODEX_PREFIX`). */
const CODEX_AGENT = "codex:";

/** The prefix an Antigravity agent's model carries (`agent_runs::AGY_PREFIX`, 7b.39). */
const AGY_AGENT = "agy:";

/**
 * An agent's model as its tab names it: a Codex agent's `codex:<model>` (7b.30) and an
 * Antigravity agent's `agy:<model>` (7b.39) by the model alone, agy's default model as
 * Antigravity; a local server's model as it is.
 */
export function agentName(model: string): string {
  if (model.startsWith(CODEX_AGENT)) return model.slice(CODEX_AGENT.length);
  if (model.startsWith(AGY_AGENT)) return model.slice(AGY_AGENT.length) || "Antigravity";
  return model;
}

/**
 * The tabs left to right, newest first (7b.31, the user's request of 2026-11-12): a new agent takes
 * the leftmost tab, the others moving right. A job whose start is not known goes last; jobs that
 * started together keep their order.
 */
export function newestFirst(jobs: SideJob[]): SideJob[] {
  const at = (job: SideJob) => {
    const ms = job.started === null ? Number.NaN : Date.parse(job.started);
    return Number.isNaN(ms) ? Number.NEGATIVE_INFINITY : ms;
  };
  return [...jobs].sort((a, b) => {
    const [x, y] = [at(a), at(b)];
    return x === y ? 0 : x < y ? 1 : -1;
  });
}

/**
 * A tab's title. An agent started through Hive's agent tools is titled by its model and start time
 * (7b.31, the user's request of 2026-11-13), since tasks that begin alike ("You are continuing work
 * on...") gave tabs that read the same; its task is in the tooltip. A subagent keeps the title its
 * task's description gives (the user's choice, 2026-11-13).
 */
export function tabTitle(job: SideJob): string {
  if (job.kind !== "run") return job.detail ?? job.name;
  const at = clockTime(job.started);
  return at === null ? job.name : `${job.name} · ${at}`;
}

/** How long an agent has run: whole seconds under a minute, as the calls' totals above that. */
export function elapsed(seconds: number): string {
  const whole = Math.max(0, Math.floor(seconds));
  return whole < 60 ? `${whole}s` : span(whole);
}

const ENDED: Record<string, string> = { done: "Done", failed: "Failed", stopped: "Stopped" };

/** An ended agent's tab's mark (7b.36): a check for one that finished, others as they ended. */
export const ENDED_MARK: Record<string, string> = { done: "✓", failed: "!", stopped: "■" };

/**
 * The bar over an agent's tab (item 263): its start, how long it has run (ticking while it runs)
 * or ran, and its model, read from the newest reply among its own rows as its sheet's head does.
 */
/** What the status bar says of a Codex agent's preset that asks nothing. */
const UNASKED_MODE: Record<string, string> = { sandboxed: "Runs without asking, sandboxed", "full-access": "Runs without asking, full access" };

/**
 * What the status bar says of the mode an agent of Hive's tools was started with (the user's
 * report of 2026-12-25: an agent started with edits asked on a card over a picker reading
 * "Started with everything: ... no asking", and nothing said which it was).
 */
const STARTED_WITH: Record<AgentMode, string> = { readOnly: "Started read only", edits: "Started with edits", everything: "Started with everything" };

export function AgentStatus({ job, rows, window = null, decides = false, agyFull = false, mode = null }: { job: SideJob; rows: string | null; window?: number | null; decides?: boolean; agyFull?: boolean; mode?: AgentMode | null }) {
  const running = job.state === "started";
  const now = useNow(running ? 1_000 : 60_000);
  const model = useHive((s) => (rows ? modelOf(s.sessions[rows]?.items) : null));
  // The context in use, live as each reply lands (7b.32, the user's choice of 2026-11-14): of the
  // server's window for an agent on one.
  const context = useHive((s) => (rows ? contextOf(s.sessions[rows]?.items) : null));
  // A Codex agent its project let run without asking (the user's request of 2026-12-15).
  const unasked = useHive((s) => (job.kind === "run" ? UNASKED_MODE[s.live[job.id]?.mode ?? ""] : undefined));
  // Still in Auto, as core's allowing everything asks (review finding 8).
  const auto = useHive((s) => s.live[job.id]?.mode === "auto");
  const started = job.started === null ? null : Date.parse(job.started);
  const until = running ? now : job.ended === null ? null : Date.parse(job.ended);
  const ran = started === null || until === null || Number.isNaN(started) || Number.isNaN(until) ? null : elapsed((until - started) / 1000);
  return (
    <div className="agent-status mono" role="status" aria-label="Agent status">
      <span title={job.started ? wholeTime(job.started) : undefined}>Started {clockTime(job.started) ?? "at a time not known"}</span>
      <span>{running ? `Running ${ran ?? ""}`.trim() : `${ENDED[job.state] ?? job.state}${ran ? ` after ${ran}` : ""}`}</span>
      {/* The model the call asked for beside the one it ran on (7b.45, t555). */}
      {job.model && <span>Asked for {job.model}</span>}
      <span>{model ?? "Model not known yet"}</span>
      {context !== null && <span>{window ? `${tokens(context).replace(/ tokens$/, "")} of ${tokens(window)}` : tokens(context)}</span>}
      {mode && <span>{STARTED_WITH[mode]}</span>}
      {unasked && <span>{unasked}</span>}
      {decides && <span>Its session answers its requests</span>}
      {/* An Antigravity agent Hive allows everything under the project's full access (review finding 8). */}
      {agyFull && auto && !unasked && <span>Runs without asking, full access</span>}
    </div>
  );
}

const NO_RUNS: AgentRun[] = [];

/**
 * An agent the session started through Hive's agent tools (item 264), as the bar and the tab take a
 * side job: running while it runs or waits on the user, else as it ended, and when (7b.37), so the
 * bar says how long it ran and Agents stay times its tab.
 */
export function runAsJob(run: AgentRun, serverName: string | null): SideJob {
  const going = runGoing(run);
  return {
    id: run.session,
    kind: "run",
    name: serverName ?? agentName(run.model),
    detail: run.task,
    state: going ? "started" : run.state,
    started: new Date(run.startedMs).toISOString(),
    ended: going || run.endedMs === null ? null : new Date(run.endedMs).toISOString(),
    task: null,
    model: serverName ?? agentName(run.model),
  };
}

/**
 * An agent `session` started through Hive's agent tools in an earlier run (7b.45, t555): Hive's
 * record names it (`agentParents`), its title the overview's; its model is its own transcript's.
 */
function earlierRun(id: string, title: string | null): SideJob {
  return { id, kind: "run", name: title ?? id, detail: null, state: "done", started: null, ended: null, task: null };
}

/**
 * Whether an agent of Hive's tools keeps its tab: while it runs or waits on the user, or ended no
 * more than `minutes` before `nowMs`, as a subagent's tab (7b.37, the user's report of 2026-11-26:
 * an ended qwen agent's tab never left). One whose end was not recorded has none.
 */
export function recentRun(run: AgentRun, nowMs: number, minutes: number): boolean {
  if (runGoing(run)) return true;
  return run.endedMs !== null && nowMs - run.endedMs <= minutes * 60_000;
}

/** An agent's own session in its tab (item 264): read once, then grown as the session grows. */
function RunTranscript({ session, root, onRows }: { session: string; root: string | null; onRows: (id: string | null) => void }) {
  const loadSession = useHive((s) => s.loadSession);
  const loaded = useHive((s) => s.sessions[session] !== undefined);
  useEffect(() => {
    loadSession(session);
    onRows(session);
    return () => onRows(null);
  }, [session, loadSession, onRows]);
  if (!loaded) {
    return (
      <div className="sheet-body">
        <p className="sheet-empty">Reading the agent's session…</p>
      </div>
    );
  }
  return (
    <div className="sheet-conversation">
      <Transcript session={session} root={root} start="The agent's task" />
    </div>
  );
}

/**
 * An Antigravity helper's tab (7b.39, task t518): its task. agy keeps no transcript of it Hive
 * reads, and its tool calls and cards show in the session's chat; agy reports no end of it, so it
 * runs until the turn ends.
 */
function HelperSheet({ prompt }: { prompt: string | null }) {
  return (
    <div className="sheet-body">
      <p className="sheet-empty">An Antigravity helper. Its tool calls and cards show in the session's chat, and it counts as running until the session's turn ends.</p>
      {prompt && <pre className="sheet-prompt">{prompt}</pre>}
    </div>
  );
}

export function ActiveAgents({ session, project, root }: { session: string; project?: string | null; root: string | null }) {
  const history = useHive((s) => s.facts[session]?.jobs);
  const live = useHive((s) => s.live[session]);
  // The session that started an agent answers its requests (the user's request of 2026-12-16).
  const decides = useHive((s) => !!project && s.settings?.agentsUnasked?.[project] === "parent");
  const full = useHive((s) => !!project && s.settings?.agentsUnasked?.[project] === "full");
  const up = useHive((s) => processRuns(s, session));
  const minutes = useHive((s) => s.settings?.agentsRecent ?? AGENTS_RECENT_DEFAULT);
  const now = useNow(15_000);
  // The tabs the user closed, for as long as the pane shows this session.
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set());
  const [chosen, setChosen] = useState<string | null>(null);
  const [dragged, setDragged] = useState<number | null>(null);
  const keptWidth = useHive((s) => s.settings?.previewWidth ?? null);
  const width = dragged ?? keptWidth ?? PREVIEW_WIDTH_DEFAULT;
  const runs = live?.agents ?? NO_RUNS;
  const servers = useHive((s) => s.settings?.localServers);
  const agy = useHive((s) => sessionEngine(s, session) === "antigravity");
  // Every agent the session ran, not only the last minutes' (7b.45, t555).
  const [all, setAll] = useState(false);
  const parents = useHive((s) => s.settings?.agentParents);
  const overview = useHive((s) => s.overview);
  const jobs = useMemo(() => {
    const named = (run: AgentRun) => runAsJob(run, servers?.find((k) => k.id === run.model)?.name ?? null);
    const titled = (id: string) => holders(overview).flatMap((t) => t.sessions).find((x) => x.id === id)?.title ?? null;
    const earlier = all
      ? Object.entries(parents ?? {})
          .filter(([agent, parent]) => parent === session && !runs.some((r) => r.session === agent))
          .map(([agent]) => earlierRun(agent, titled(agent)))
      : [];
    return newestFirst([
      ...(all ? sideJobs(history ?? [], live, up).filter(isAgent) : recentAgents(sideJobs(history ?? [], live, up), now, minutes)),
      ...(all ? runs : runs.filter((run) => recentRun(run, now, minutes))).map(named),
      ...earlier,
    ]);
  }, [history, live, up, now, minutes, runs, servers, all, parents, overview, session]);
  const tabs = useMemo(() => jobs.filter((job) => !closed.has(job.id)), [jobs, closed]);
  // Show all is a table of every agent (7b.47, t633, the user's item of 2026-12-05): a row opens
  // its agent in the pane, and Back returns to the table (the user's choice, 2026-12-08).
  const [picked, setPicked] = useState<string | null>(null);
  const opened = all ? (jobs.find((job) => job.id === picked) ?? null) : null;
  const shown = all ? opened : (tabs.find((job) => job.id === chosen) ?? tabs[0] ?? null);
  // The context window of the server an agent of Hive's tools runs on (7b.32); none for a subagent
  // or a Codex agent.
  const windowOf = (job: SideJob) => {
    if (job.kind !== "run") return null;
    const run = runs.find((r) => r.session === job.id);
    return servers?.find((k) => k.id === run?.model)?.context ?? null;
  };
  // A tab's body reports the rows its own transcript is kept under, which the bar reads its model
  // from (item 263).
  const [rows, setRows] = useState<string | null>(null);
  const onRows = useCallback((id: string | null) => setRows(id), []);
  return (
    <section className="side-pane active-agents" aria-label="Active agents" style={{ "--preview-width": `${width / 10}%` } as CSSProperties}>
      <AgentsGrip width={width} onDrag={setDragged} />
      <div className="agents-show-all">
        <button
          type="button"
          className="button bare"
          aria-pressed={all}
          onClick={() => {
            setAll(!all);
            setPicked(null);
          }}
        >
          Show all
        </button>
      </div>
      {all && opened === null ? (
        <AgentsTable jobs={jobs} onOpen={setPicked} />
      ) : all ? (
        <div className="agents-back">
          <button type="button" className="button bare" onClick={() => setPicked(null)}>
            ‹ All agents
          </button>
        </div>
      ) : (
        <div className="preview-tabs" role="tablist" aria-label="Agents">
          {tabs.map((job) => {
            const name = tabTitle(job);
            const about = job.kind === "run" && job.detail ? `${name}: ${job.detail}` : name;
            const running = job.state === "started";
            return (
              <span key={job.id} className={`preview-tab${job === shown ? " on" : ""}${running ? "" : " ended"}`}>
                <button type="button" role="tab" className="preview-tab-name" aria-selected={job === shown} title={`${about} (${running ? "running" : job.state})`} onClick={() => setChosen(job.id)}>
                  {running ? (
                    <span className="agent-dot running" aria-hidden="true" />
                  ) : (
                    <span className={`agent-mark ${job.state}`} aria-hidden="true">
                      {ENDED_MARK[job.state] ?? ENDED_MARK.stopped}
                    </span>
                  )}
                  {name}
                </button>
                <button type="button" className="preview-tab-close" aria-label={`Close ${name}`} onClick={() => setClosed(new Set([...closed, job.id]))}>
                  ×
                </button>
              </span>
            );
          })}
        </div>
      )}
      {all ? null : shown === null ? (
        <p className="preview-empty">
          No subagent of this session is running or ended in the last {minutes} minutes. One that starts gets a tab here.
        </p>
      ) : null}
      {shown !== null && (
        <>
          <AgentStatus job={shown} rows={rows} window={windowOf(shown)} decides={decides && live?.agents.some((a) => a.session === shown.id) === true}
            agyFull={full && live?.agents.some((a) => a.session === shown.id && a.mode === "everything" && a.model.startsWith("agy:")) === true}
            mode={runs.find((a) => a.session === shown.id)?.mode ?? null}
          />
          {shown.kind === "run" ? (
            <RunTranscript key={shown.id} session={shown.id} root={root} onRows={onRows} />
          ) : shown.kind === "agent" && agy ? (
            <HelperSheet key={shown.id} prompt={live?.jobs.find((j) => j.toolUseId === shown.id)?.prompt ?? null} />
          ) : shown.kind === "agent" ? (
            <AgentTranscript key={shown.id} session={session} job={shown} root={root} onRows={onRows} />
          ) : (
            <SkillSheet key={shown.id} session={session} job={shown} root={root} onRows={onRows} />
          )}
        </>
      )}
      {project && <UnaskedChoice project={project} />}
    </section>
  );
}

/** What each of a project's choices for its agents says (the user's request of 2026-12-15). */
const UNASKED: { value: "" | Unasked; label: string }[] = [
  { value: "", label: "Ask me" },
  { value: "sandboxed", label: "Started with everything: run sandboxed, no asking" },
  { value: "full", label: "Started with everything: run with full access, no asking" },
  { value: "parent", label: "The session that started it decides" },
];

/**
 * The foot of the pane (the user's request of 2026-12-15): how this project's agents started with
 * everything run, asking as before or not, sandboxed or with full access. Only the user sets it. A
 * Codex agent already running keeps what it started with; an Antigravity agent, which has no
 * sandbox, is allowed everything with no card under full access as the setting stands, and asks
 * under the others (2026-12-16). Under the last, the session that started an agent may answer its
 * cards, as the user may, whatever it was started with (read only too since 2026-12-27).
 */
function UnaskedChoice({ project }: { project: string }) {
  const unasked = useHive((s) => s.settings?.agentsUnasked?.[project] ?? null);
  const setAgentsUnasked = useHive((s) => s.setAgentsUnasked);
  return (
    <label className="agents-unasked" title="The session that started an agent can allow a request once or deny it, a read-only agent's too. You can still answer first. Antigravity agents have no sandbox: they still ask when set to run sandboxed.">
      When an agent asks permission
      <select value={unasked ?? ""} onChange={(e) => void setAgentsUnasked(project, e.target.value === "" ? null : (e.target.value as Unasked))}>
        {UNASKED.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    </label>
  );
}

const KIND: Record<string, string> = { agent: "Subagent", skill: "Skill", run: "Hive agent" };

/**
 * Show all's table (7b.47, t633): every agent the session ran, newest first, one row each with how
 * it stands, its title, its kind, the model it asked for, when it started and how long it ran
 * (ticking while it runs). An agent of an earlier run of Hive's has no start or model on record:
 * a dash. A row, or its title's button from the keyboard, opens that agent.
 */
function AgentsTable({ jobs, onOpen }: { jobs: SideJob[]; onOpen: (id: string) => void }) {
  const now = useNow(jobs.some((job) => job.state === "started") ? 1_000 : 60_000);
  if (jobs.length === 0) return <p className="preview-empty">This session has run no agents.</p>;
  const ran = (job: SideJob) => {
    const started = job.started === null ? Number.NaN : Date.parse(job.started);
    const until = job.state === "started" ? now : job.ended === null ? Number.NaN : Date.parse(job.ended);
    return Number.isNaN(started) || Number.isNaN(until) ? "\u2014" : elapsed((until - started) / 1000);
  };
  return (
    <div className="agents-table-wrap">
      <table className="agents-table" aria-label="Every agent">
        <caption>
          {jobs.length} {jobs.length === 1 ? "agent" : "agents"}, newest first
        </caption>
        <thead>
          <tr>
            <th scope="col">
              <span className="sr-only">State</span>
            </th>
            <th scope="col">Agent</th>
            <th scope="col">Kind</th>
            <th scope="col">Model</th>
            <th scope="col">Started</th>
            <th scope="col">Ran</th>
          </tr>
        </thead>
        <tbody>
          {jobs.map((job) => {
            const running = job.state === "started";
            const name = tabTitle(job);
            return (
              <tr key={job.id} className={running ? "running" : "ended"} onClick={() => onOpen(job.id)}>
                <td>
                  {running ? (
                    <span className="agent-dot running" role="img" aria-label="Running" />
                  ) : (
                    <span className={`agent-mark ${job.state}`} role="img" aria-label={ENDED[job.state] ?? job.state}>
                      {ENDED_MARK[job.state] ?? ENDED_MARK.stopped}
                    </span>
                  )}
                </td>
                <td>
                  <button
                    type="button"
                    className="agents-table-open"
                    title={job.kind === "run" && job.detail ? `${name}: ${job.detail}` : name}
                    onClick={(e) => {
                      e.stopPropagation();
                      onOpen(job.id);
                    }}
                  >
                    {name}
                  </button>
                </td>
                <td>{KIND[job.kind] ?? job.kind}</td>
                <td>{job.model ?? "\u2014"}</td>
                <td title={job.started ? wholeTime(job.started) : undefined}>{clockTime(job.started) ?? "\u2014"}</td>
                <td className="mono">{ran(job)}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
