// One tool call in a reply, as the design canvas draws it: a one-line row (name, subject, what
// the result says, how long it took) that opens onto its output; an edit shows its diff; a call
// that started a subagent or a background shell shows as a side-job notice, which opens the job
// in the sheet and holds the subagent's report behind Expand (Phase 7b.2). A row keeps its quick
// look, and Open shows the call whole in the inspector (Phase 7b.2, decided 2026-10-23); on an
// agent's or a skill's row, Open shows the side job, whose page reaches the call (item 185).

import { createContext, memo, type ReactNode, useContext } from "react";
import { Tip } from "../chrome/Tip";
import type { Finding, SideJob, ToolCall, ToolDetail } from "../generated/core";
import { leftBehind } from "../focus/ring";
import { type HiveStore, processRuns, rowKey, skillKey, sourceKey, useHive } from "../store";
import { stillRunning } from "./calls";
import { duration, headLines, relativePath, toolMeta } from "./format";
import { Thumbnails } from "./Images";
import { CodeBlock, Markdown } from "./Markdown";
import { inputLine } from "./rows";
import { fileName, SentFiles } from "./SentFiles";
import { RowTime } from "./RowTime";
import { InWords, isCommand, useWords, WordsButton } from "./Words";
import { utf8Bytes } from "./whole";

/** Output lines a closed-up result shows when opened, before "Show all". */
const OUTPUT_LINES = 8;
/** The most of a whole payload shown in one row, in characters. */
const SHOWN_MAX = 100_000;

type Props = { session: string; call: ToolCall; root: string | null };

/**
 * A side job's state as core gives it; when the transcript has no end for it, the task lines'
 * state (`live`) is used, as the right panel does, so a job whose process ended reads stopped
 * (third round T5). With no process running the session and no line to say, it was stopped with
 * its process (item 126), and so was one begun before the process running now (7b.50), unless its
 * agent was resumed in this one: that task line names the resuming call, so it is found by agent.
 */
export function jobState(s: Pick<HiveStore, "live" | "facts" | "overview">, session: string, call: ToolCall): string {
  const told = call.jobState ?? "started";
  if (told !== "started") return told;
  const live = s.live[session];
  const agent = call.job === "agent" ? s.facts[session]?.jobs.find((j) => j.id === call.id)?.agent : undefined;
  const line = live?.jobs.find((j) => j.toolUseId === call.id) ?? (agent ? live?.jobs.find((j) => j.kind === "agent" && j.taskId === agent) : undefined);
  return line?.state ?? (processRuns(s, session) && !leftBehind(call.time, live) ? told : "stopped");
}

/**
 * A side job's state, with how long it took when its own result ended it: a subagent run in
 * place. A shell side job (in the background, or a Monitor) always runs past its result (review
 * RV3).
 */
export function stateLabel(call: ToolCall, state: string): string {
  const result = call.result;
  const took = state === "done" && ranHere(call) ? duration(call.time, result?.time ?? null) : null;
  return took ? `${state} · ${took}` : state;
}

/** A subagent run in place: its result is its final message, not a note that it began. */
function ranHere(call: ToolCall): boolean {
  return call.result !== null && call.job === "agent" && !call.background && !call.result.launched;
}

/**
 * The side job `call` started, for the sheet; the sheet takes the facts' copy when they have one.
 * A call that starts none is a Skill call's row: skills are side jobs in the facts only.
 */
function jobOf(call: ToolCall, state: string): SideJob {
  const agent = call.job === "agent";
  return {
    id: call.id,
    kind: call.job ?? "skill",
    name: agent ? (call.agent ?? call.name) : (call.subject ?? ""),
    detail: agent ? call.subject : null,
    state,
    started: call.time,
    ended: null,
    task: agent ? null : (call.result?.task ?? null),
  };
}

/** What a side job has to show behind Expand, under `label`. */
function Reports({ session, id, label, children }: { session: string; id: string; label: string; children: ReactNode }) {
  const [open, toggle] = useOpen(session, `${id}#report`, false);
  return (
    <div className="job-report">
      <span className="job-report-label">{label}</span>
      <button type="button" className="job-expand" aria-expanded={open} onClick={toggle}>
        {open ? "Collapse" : "Expand"}
      </button>
      {open && <div className="job-report-body">{children}</div>}
    </div>
  );
}

/** The reports a subagent handed back, oldest first. */
function HandedBack({ session, call }: { session: string; call: ToolCall }) {
  const n = call.reports.length;
  return (
    <Reports session={session} id={call.id} label={n === 1 ? "Report" : `${n} reports`}>
      {call.reports.map((report, i) => (
        <div key={i} className="job-report-item">
          <Markdown text={report.text} />
        </div>
      ))}
    </Reports>
  );
}

/** A subagent's result, as Markdown: the whole of it once read, else its preview. */
function ResultReport({ session, call }: { session: string; call: ToolCall }) {
  const result = call.result!;
  const key = sourceKey(session, result.text.source);
  const whole = useHive((s) => s.payloads[key]);
  const loadPayload = useHive((s) => s.loadPayload);
  const text = whole?.state === "done" && whole.value.kind === "text" ? whole.value.text : null;
  const cut = result.text.fullLen > utf8Bytes(result.text.text);
  return (
    <>
      <Markdown text={text ?? result.text.text} />
      {text === null && cut && (
        <button
          type="button"
          className="tool-more"
          disabled={whole?.state === "loading"}
          onClick={() => loadPayload(session, result.text.source)}
        >
          {whole?.state === "loading" ? "Reading the report…" : "Show all of it"}
        </button>
      )}
      {whole?.state === "failed" && <div className="tool-error">{whole.error}</div>}
    </>
  );
}

/**
 * Opens a side job a row started. A row in a side job's own transcript is kept under that
 * transcript's id, not the session on screen, so its job opens over the session on screen, read
 * from that transcript, as a call there does (items 198, 221).
 */
function useOpenJob(session: string): (job: SideJob, callName: string) => void {
  const openSheet = useHive((s) => s.openSheet);
  const ofJob = useContext(RowsOfJob);
  return (job, callName) =>
    ofJob && session !== ofJob.session
      ? openSheet({ session: ofJob.session, kind: "job", job, callName, of: session })
      : openSheet({ session, kind: "job", job, callName });
}

function SideJobRow({ session, call }: { session: string; call: ToolCall }) {
  const agent = call.job === "agent";
  const state = useHive((s) => jobState(s, session, call));
  const openJob = useOpenJob(session);
  const failed = state === "failed";
  const [inWords, toggleWords] = useOpen(session, `${call.id}#words`, false);
  const words = useWords(session, call, inWords);
  return (
    <div className={`job-row${failed ? " failed" : ""}`}>
      <div className="tool-line">
        <button type="button" className="job-head" onClick={() => openJob(jobOf(call, state), call.name)}>
          <span className="job-hex hex" aria-hidden="true" />
          <span>
            Started <strong>{agent ? (call.agent ?? call.name) : "a background shell"}</strong> as a side job
          </span>{" "}
          {(words.line ?? call.subject) && <span className="job-detail">{words.line ?? call.subject} </span>}
          <span className="job-state mono">{stateLabel(call, state)}</span>
        </button>
        {/* An agent's Open goes to the job, which reaches its call (item 185); a shell's, to the
            call that started it (review RV6). */}
        <RowTime time={call.time} />
        {isCommand(call.name) && <WordsButton on={inWords} onClick={toggleWords} />}
        {agent ? <OpenJob session={session} call={call} job={jobOf(call, state)} tip="See this side job" label={`See what ${call.agent ?? call.name} did`} /> : <OpenCall session={session} call={call} />}
      </div>
      {inWords && isCommand(call.name) && <InWords words={words} />}
      {/* As a plain row shows them (7b.3 review RV8). */}
      {call.result && call.result.images.length > 0 && <Thumbnails session={session} images={call.result.images} />}
      {call.reports.length > 0 ? (
        <HandedBack session={session} call={call} />
      ) : call.result?.isError ? (
        <Reports session={session} id={call.id} label="Error">
          <Output session={session} call={call} />
        </Reports>
      ) : ranHere(call) && state === "done" ? (
        <Reports session={session} id={call.id} label="Report">
          <ResultReport session={session} call={call} />
        </Reports>
      ) : null}
    </div>
  );
}

/** A subagent's report whose call is not read (or not in this session): never the user's message. */
export function HandbackRow({ session, id, name, report }: { session: string; id: string; name: string | null; report: string }) {
  return (
    <div className="job-row">
      <Reports session={session} id={id} label={`Report from ${name ?? "a subagent"}`}>
        <Markdown text={report} />
      </Reports>
    </div>
  );
}

/**
 * Opens the side job a row's call started, in the sheet: a subagent's transcript, or what a skill
 * did (Phase 7b.3). The page reaches the call itself (item 185).
 */
function OpenJob({ session, call, job, tip, label, callName }: { session: string; call: ToolCall; job: SideJob; tip: string; label: string; callName?: string }) {
  const openJob = useOpenJob(session);
  const open = () => openJob(job, callName ?? call.name);
  return (
    <Tip text={tip}>
      <button type="button" className="tool-open" aria-label={label} onClick={open}>
        Open
      </button>
    </Tip>
  );
}

/** The file whose edits these rows are, in the edits sheet: Open's Back returns there (item 59). */
export const EditsOfFile = createContext<string | null>(null);

/**
 * The side job whose rows these are, in its sheet over `session`'s conversation: Open keeps the
 * call in that sheet, and its Back returns to the job (item 198). The rows themselves are kept
 * under the job's own transcript, which is not the session on screen.
 */
export const RowsOfJob = createContext<{ session: string; job: SideJob; callName?: string } | null>(null);

/**
 * Shows the call whole in the inspector, in the sheet over the conversation; a SendMessage that
 * resumed a subagent shows that subagent's job instead, its whole transcript (item 245).
 */
function OpenCall({ session, call }: { session: string; call: ToolCall }) {
  return call.resumedCall ? <OpenResumed session={session} call={call} id={call.resumedCall} /> : <OpenInspector session={session} call={call} />;
}

/** The job of the Agent call `id`, which the SendMessage `call` resumed. */
function OpenResumed({ session, call, id }: { session: string; call: ToolCall; id: string }) {
  const known = useHive((s) => s.facts[session]?.jobs.find((j) => j.id === id));
  const job: SideJob = known ?? { id, kind: "agent", name: "subagent", detail: null, state: "started", started: null, ended: null, task: null };
  return <OpenJob session={session} call={call} job={job} callName="Agent" tip="See the subagent this resumed" label={`See what ${job.detail ?? job.name} did`} />;
}

function OpenInspector({ session, call }: { session: string; call: ToolCall }) {
  const openSheet = useHive((s) => s.openSheet);
  const fromFile = useContext(EditsOfFile);
  const ofJob = useContext(RowsOfJob);
  const open = () => {
    if (ofJob) {
      const of = session === ofJob.session ? {} : { of: session };
      const jobCall = ofJob.callName === undefined ? {} : { jobCall: ofJob.callName };
      openSheet({ session: ofJob.session, kind: "call", call: call.id, name: call.name, back: null, fromJob: ofJob.job, ...of, ...jobCall });
    } else {
      openSheet({ session, kind: "call", call: call.id, name: call.name, back: null, ...(fromFile === null ? {} : { fromFile }) });
    }
  };
  return (
    <Tip text="Open this call in the inspector">
      <button
        type="button"
        className="tool-open"
        aria-label={`Open ${call.name} in the inspector`}
        onClick={open}
      >
        Open
      </button>
    </Tip>
  );
}

function useOpen(session: string, id: string, initial: boolean): [boolean, () => void] {
  const key = rowKey(session, id);
  const stored = useHive((s) => s.expanded[key]);
  const setExpanded = useHive((s) => s.setExpanded);
  const open = stored ?? initial;
  return [open, () => setExpanded(key, !open)];
}

export function PatchLines({ lines }: { lines: string[] }) {
  return (
    <div className="diff">
      {lines.map((line, i) => {
        const kind =
          line.startsWith("@@") ? "hunk" : line.startsWith("+") ? "add" : line.startsWith("-") ? "del" : "ctx";
        return (
          <div key={i} className={`diff-line ${kind}`}>
            {line || " "}
          </div>
        );
      })}
    </div>
  );
}

function EditRow({ session, call, root }: Props) {
  const result = call.result!;
  const detail = result.detail;
  const [open, toggle] = useOpen(session, call.id, true);
  const key = sourceKey(session, result.text.source);
  const whole = useHive((s) => s.patches[key]);
  const loadPatch = useHive((s) => s.loadPatch);
  if (detail?.kind !== "patch") return null;
  const lines = whole?.state === "done" ? whole.value : detail.head;
  const took = duration(call.time, result.time);
  return (
    <div className="tool">
      <div className="tool-line">
        <button type="button" className="tool-head" aria-expanded={open} onClick={toggle}>
          <span className="tool-name">{call.name}</span>{" "}
          <span className="tool-subject">{call.subject ? relativePath(call.subject, root) : ""}</span>{" "}
          {detail.created && <span className="tool-meta">new file </span>}
          <span className="diff-added mono">+{detail.added}</span>{" "}
          <span className="diff-removed mono">−{detail.removed}</span>{" "}
          {took && <span className="tool-meta">{took}</span>}
        </button>
        <RowTime time={call.time} />
        <OpenCall session={session} call={call} />
      </div>
      {open && (
        <div className="tool-body">
          <PatchLines lines={lines} />
          {whole?.state !== "done" && detail.more > 0 && (
            <button
              type="button"
              className="tool-more"
              disabled={whole?.state === "loading"}
              onClick={() => loadPatch(session, result.text.source)}
            >
              {whole?.state === "loading" ? "Reading the patch…" : `… ${detail.more} more lines`}
            </button>
          )}
          {whole?.state === "failed" && <div className="tool-error">{whole.error}</div>}
        </div>
      )}
    </div>
  );
}

/** AskUserQuestion's row: its first question, then every question and the user's answer. */
function AnswersRow({ session, call }: { session: string; call: ToolCall }) {
  const [open, toggle] = useOpen(session, call.id, true);
  const detail = call.result?.detail;
  if (detail?.kind !== "answers") return null;
  return (
    <div className="tool">
      <div className="tool-line">
        <button type="button" className="tool-head" aria-expanded={open} onClick={toggle}>
          <span className="tool-name">Asked</span> <span className="tool-subject">{call.subject ?? ""}</span>
        </button>
        <RowTime time={call.time} />
        <OpenCall session={session} call={call} />
      </div>
      {open && (
        <dl className="tool-body answers">
          {detail.answers.map((a) => (
            <div key={a.question} className="answer">
              <dt>{a.question}</dt>
              <dd>{a.answer}</dd>
            </div>
          ))}
        </dl>
      )}
    </div>
  );
}

/** Files the session sent the user (7b.52): what it said of them, then each file. */
function SentRow({ session, call }: { session: string; call: ToolCall }) {
  const [open, toggle] = useOpen(session, call.id, true);
  const detail = call.result?.detail;
  if (detail?.kind !== "sent") return null;
  const count = detail.files.length + detail.leftOut;
  return (
    <div className="tool">
      <div className="tool-line">
        <button type="button" className="tool-head" aria-expanded={open} onClick={toggle}>
          <span className="tool-name">Sent you</span>{" "}
          <span className="tool-subject">{count === 1 && detail.files[0] ? fileName(detail.files[0].path) : `${count} files`}</span>
        </button>
        <RowTime time={call.time} />
        <OpenCall session={session} call={call} />
      </div>
      {open && (
        <div className="tool-body sent">
          {detail.caption !== null && <p className="sent-caption">{detail.caption}</p>}
          <SentFiles files={detail.files} />
          {detail.leftOut > 0 && <div className="tool-meta">{detail.leftOut} more could not be read. Open shows the call whole.</div>}
        </div>
      )}
    </div>
  );
}

/** How a later ReportFindings call says a finding went, in the row's words. */
function outcomeWords(outcome: string): string {
  if (outcome === "fixed") return "Fixed";
  if (outcome === "skipped") return "Skipped";
  if (outcome === "no_change_needed") return "Not needed";
  return outcome;
}

/** `file` as the source sheet takes it, when it is a file inside the project. */
function inProject(file: string, root: string | null): string | null {
  if (!root) return null;
  const path = relativePath(file, root).replaceAll("\\", "/");
  const outside = /^([A-Za-z]:|\/)/.test(path) || path.split("/").includes("..");
  return outside ? null : path;
}

/** One finding: its short summary and file, with the rest a click away. */
function FindingRow({ session, id, found, root }: { session: string; id: string; found: Finding; root: string | null }) {
  const [open, toggle] = useOpen(session, id, false);
  const openSheet = useHive((s) => s.openSheet);
  const path = found.file === null ? null : inProject(found.file, root);
  const where = found.file === null ? null : `${path ?? found.file}${found.line === null ? "" : `:${found.line}`}`;
  const hasMore =
    (found.shortSummary !== null && found.summary !== null) || found.failureScenario !== null || found.category !== null || found.verdict !== null;
  return (
    <li className="finding">
      <div className="finding-line">
        {hasMore ? (
          <button type="button" className="finding-head" aria-expanded={open} onClick={toggle}>
            {found.shortSummary ?? found.summary}
          </button>
        ) : (
          <span className="finding-head">{found.shortSummary ?? found.summary}</span>
        )}
        {found.outcome !== null && <span className={`finding-outcome ${found.outcome}`}>{outcomeWords(found.outcome)}</span>}
      </div>
      {where !== null &&
        (path !== null && root !== null ? (
          <button
            type="button"
            className="finding-file mono"
            onClick={() => openSheet({ session, kind: "source", root, path, ...(found.line === null ? {} : { line: found.line }) })}
          >
            {where}
          </button>
        ) : (
          <span className="finding-file mono">{where}</span>
        ))}
      {open && (
        <div className="finding-body">
          {found.shortSummary !== null && found.summary !== null && <Markdown text={found.summary} />}
          {found.failureScenario !== null && <Markdown text={found.failureScenario} />}
          {(found.category !== null || found.verdict !== null) && (
            <div className="tool-meta">{[found.category, found.verdict].filter((word) => word !== null).join(" · ")}</div>
          )}
        </div>
      )}
    </li>
  );
}

/** A review's report (item 163): its findings as ranked, each with how it went once a call says. */
/** A review's findings, numbered as ranked, each a click from the rest of what it says. */
function FindingsList({ session, id, detail, root }: { session: string; id: string; detail: ToolDetail & { kind: "findings" }; root: string | null }) {
  return (
    <>
      {detail.findings.length > 0 && (
        <ol className="findings">
          {detail.findings.map((found, i) => (
            <FindingRow key={i} session={session} id={`${id}#finding${i}`} found={found} root={root} />
          ))}
        </ol>
      )}
      {detail.leftOut > 0 && <div className="tool-meta">{detail.leftOut} more could not be read. Open shows the call whole.</div>}
    </>
  );
}

/**
 * What a forked skill's fork reported (item 196): a review run in a fork reports out of the
 * conversation, which holds only its Skill call, so its findings show under that call's row. Read
 * on the user's click, never as the row is drawn: a view switch draws it, and reading the fork
 * then parsed a transcript on a switch (pillar 2; the launch bench, decided 2026-11-04).
 */
function SkillFindings({ session, call, root }: { session: string; call: ToolCall; root: string | null }) {
  const key = skillKey(session, call.id);
  const found = useHive((s) => s.skillFindings[key]);
  const read = useHive((s) => s.readSkillFindings);
  const [open, toggle] = useOpen(session, `${call.id}#findings`, true);
  // A subagent's or a fork's own rows are drawn under `agent:<id>`, a page core holds no skill's
  // fork for: only a session's own Skill rows offer it (7b.20 review finding 1).
  if (call.result === null || session.startsWith("agent:")) return null;
  if (found === undefined) {
    return (
      <div className="skill-findings">
        <Tip text="Read what the skill's fork reported, if it reported findings">
          <button type="button" className="panel-more skill-findings-ask" onClick={() => read(session, call.id)}>
            Findings
          </button>
        </Tip>
      </div>
    );
  }
  if (found === "reading") return <div className="tool-meta skill-findings">Reading the fork{"\u2026"}</div>;
  if (found === null) return <div className="tool-meta skill-findings">The skill's fork reported no findings.</div>;
  if ("failed" in found) return <div className="tool-meta skill-findings">{`Hive could not read what the skill's fork reported: ${found.failed}`}</div>;
  if (found.kind !== "findings") return null;
  const count = found.findings.length + found.leftOut;
  return (
    <div className="skill-findings">
      <button type="button" className="tool-head" aria-expanded={open} onClick={toggle}>
        <span className="tool-name">Review</span>{" "}
        <span className="tool-subject">
          {count} {count === 1 ? "finding" : "findings"}
          {found.level !== null && ` · ${found.level}`}
        </span>
      </button>
      {open && (
        <div className="tool-body">
          <FindingsList session={session} id={call.id} detail={found} root={root} />
        </div>
      )}
    </div>
  );
}

function FindingsRow({ session, call, root }: Props) {
  const [open, toggle] = useOpen(session, call.id, true);
  const detail = call.result?.detail;
  if (detail?.kind !== "findings") return null;
  const count = detail.findings.length + detail.leftOut;
  const counted = new Map<string, number>();
  for (const { outcome } of detail.findings) {
    if (outcome !== null) counted.set(outcome, (counted.get(outcome) ?? 0) + 1);
  }
  const outcomes = [...counted].map(([outcome, n]) => `${n} ${outcomeWords(outcome).toLowerCase()}`).join(", ");
  return (
    <div className="tool">
      <div className="tool-line">
        <button type="button" className="tool-head" aria-expanded={open} onClick={toggle}>
          <span className="tool-name">Review</span>{" "}
          <span className="tool-subject">
            {count} {count === 1 ? "finding" : "findings"}
            {detail.level !== null && ` · ${detail.level}`}
          </span>{" "}
          {outcomes && <span className="tool-meta">{outcomes}</span>}
        </button>
        <RowTime time={call.time} />
        <OpenCall session={session} call={call} />
      </div>
      {open && (
        <div className="tool-body">
          <FindingsList session={session} id={call.id} detail={detail} root={root} />
        </div>
      )}
    </div>
  );
}

function Output({ session, call }: { session: string; call: ToolCall }) {
  const result = call.result!;
  const key = sourceKey(session, result.text.source);
  const whole = useHive((s) => s.payloads[key]);
  const loadPayload = useHive((s) => s.loadPayload);
  if (whole?.state === "done" && whole.value.kind === "text") {
    const text = whole.value.text;
    return (
      <pre className="tool-output">
        {text.length > SHOWN_MAX ? text.slice(0, SHOWN_MAX) : text}
        {text.length > SHOWN_MAX && `\n… ${text.length - SHOWN_MAX} more characters not shown`}
      </pre>
    );
  }
  const { lines, more } = headLines(result.text.text, OUTPUT_LINES);
  // `fullLen` counts the whole payload's UTF-8 bytes, not UTF-16 units.
  const cut = more > 0 || result.text.fullLen > utf8Bytes(result.text.text);
  return (
    <>
      {result.text.text.length > 0 ? (
        <pre className="tool-output">{lines.join("\n")}</pre>
      ) : (
        <div className="tool-meta">No output.</div>
      )}
      {cut && (
        <button
          type="button"
          className="tool-more"
          disabled={whole?.state === "loading"}
          onClick={() => loadPayload(session, result.text.source)}
        >
          {whole?.state === "loading" ? "Reading the output…" : "Show all output"}
        </button>
      )}
      {whole?.state === "failed" && <div className="tool-error">{whole.error}</div>}
    </>
  );
}

/** What the user answered on this call's permission card, this run. */
function DecisionNote({ session, id }: { session: string; id: string }) {
  const decision = useHive((s) => s.live[session]?.decisions.find((d) => d.toolUseId === id));
  // An answered question's row shows the answers themselves.
  if (!decision || decision.choice === "answered") return null;
  const text =
    decision.choice === "always"
      ? `Rule saved: ${decision.rule ?? decision.tool}`
      : decision.choice === "allowed"
        ? "Allowed once"
        : decision.choice === "elsewhere"
          ? "Answered on another device"
          : `You denied ${decision.tool}`;
  return <div className={`note-row decision ${decision.choice}`}>{text}</div>;
}

function PlainRow({ session, call, root }: Props) {
  const result = call.result;
  // A call with no result begun in the turn now working is still running (re-review RR2).
  const running = useHive((s) => {
    const turn = s.live[session]?.turn;
    return result === null && turn?.kind === "working" && stillRunning(call.time, turn.sinceMs);
  });
  const [open, toggle] = useOpen(session, call.id, result?.isError ?? false);
  // A command's row can show what it does in words, in place of the command (7b.50).
  const command = isCommand(call.name);
  const [inWords, toggleWords] = useOpen(session, `${call.id}#words`, false);
  const words = useWords(session, call, command && inWords);
  const subject = call.subject ? relativePath(call.subject, root) : inputLine(call.input.text);
  const meta = toolMeta(call);
  const took = result ? duration(call.time, result.time) : null;
  return (
    <div className={`tool${result?.isError ? " failed" : ""}`}>
      <div className="tool-line">
        <button type="button" className="tool-head" aria-expanded={open} onClick={toggle}>
          <span className="tool-name">{call.name}</span>{" "}
          <span className={words.line === null ? "tool-subject" : "tool-subject in-words"}>{words.line ?? subject}</span>{" "}
          {meta && <span className="tool-meta">{meta} </span>}
          {result === null && <span className="tool-meta">{running ? "running…" : "no result"}</span>}
          {result?.isError && <span className="tool-failed mono">failed </span>}
          {took && <span className="tool-meta">{took}</span>}
        </button>
        <RowTime time={call.time} />
        {command && <WordsButton on={inWords} onClick={toggleWords} />}
        {call.name === "Skill" ? (
          <OpenJob session={session} call={call} job={jobOf(call, call.result?.isError ? "failed" : "started")} tip="See what this skill did" label={`See what ${call.subject ?? "the skill"} did`} />
        ) : (
          <OpenCall session={session} call={call} />
        )}
      </div>
      {command && inWords && <InWords words={words} />}
      {result && result.images.length > 0 && <Thumbnails session={session} images={result.images} />}
      {open && (
        <div className="tool-body">
          {call.subject === null && <pre className="tool-input">{call.input.text}</pre>}
          {result ? <Output session={session} call={call} /> : <div className="tool-meta">No result was written.</div>}
        </div>
      )}
      {call.reports.length > 0 && <HandedBack session={session} call={call} />}
      {call.name === "Skill" && <SkillFindings session={session} call={call} root={root} />}
    </div>
  );
}

/**
 * A Code Mode script's row (7b.33): its description, then, open, its code, its output and the
 * tool calls it made, each a row of its own.
 */
function ScriptRow({ session, call, root }: Props) {
  const script = call.script!;
  const result = call.result;
  const [open, toggle] = useOpen(session, call.id, result?.isError ?? false);
  const took = result ? duration(call.time, result.time) : null;
  const made = script.calls.length;
  return (
    <div className={`tool script${result?.isError ? " failed" : ""}`}>
      <div className="tool-line">
        <button type="button" className="tool-head" aria-expanded={open} onClick={toggle}>
          <span className="tool-name">Script</span>{" "}
          <span className="tool-subject">{call.subject ?? inputLine(script.code)}</span>{" "}
          {made > 0 && <span className="tool-meta">{made === 1 ? "1 tool call" : `${made} tool calls`} </span>}
          {result === null && <span className="tool-meta">no result</span>}
          {result?.isError && <span className="tool-failed mono">failed </span>}
          {took && <span className="tool-meta">{took}</span>}
        </button>
        <RowTime time={call.time} />
        <OpenCall session={session} call={call} />
      </div>
      {open && (
        <div className="tool-body">
          <CodeBlock code={script.codeCut ? `${script.code}\n…` : script.code} language="javascript" />
          {result ? <Output session={session} call={call} /> : <div className="tool-meta">No output was written.</div>}
          {made > 0 && (
            <div className="script-calls" role="group" aria-label="The script's tool calls">
              {script.calls.map((inner) => (
                <ToolRow key={inner.id} session={session} call={inner} root={root} />
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

export const ToolRow = memo(function ToolRow({ session, call, root }: Props) {
  const row =
    call.script ? (
      <ScriptRow session={session} call={call} root={root} />
    ) : call.job !== null ? (
      <SideJobRow session={session} call={call} />
    ) : call.result?.detail?.kind === "patch" ? (
      <EditRow session={session} call={call} root={root} />
    ) : call.result?.detail?.kind === "answers" ? (
      <AnswersRow session={session} call={call} />
    ) : call.result?.detail?.kind === "findings" ? (
      <FindingsRow session={session} call={call} root={root} />
    ) : call.result?.detail?.kind === "sent" ? (
      <SentRow session={session} call={call} />
    ) : (
      <PlainRow session={session} call={call} root={root} />
    );
  return (
    <>
      {row}
      <DecisionNote session={session} id={call.id} />
    </>
  );
});
