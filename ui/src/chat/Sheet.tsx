// The sheet over a session's conversation (Phase 7b.1): a changed file's edits from the session,
// as the chat's own rows show them, or a side job: a subagent's own transcript, shown as a
// conversation, or a background shell's output. A job that runs is followed. Since Phase 7b.2 it
// also shows one tool call in the inspector, and the session's calls as a table or a timeline.
// Close, or Esc, takes the sheet away; the conversation is under it.

import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { SideJob, ToolCall } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { type Sheet as Shown, useHive } from "../store";
import { relativePath } from "./format";
import { callName, Inspector } from "./Inspector";
import { jobKind, sideJobs } from "./RightPanel";
import { Calls } from "./ToolCalls";
import { ToolRow } from "./ToolRow";
import { Transcript } from "./Transcript";

/** How often a running job is read again. */
export const FOLLOW_MS = 1000;
/** The most of a shell's output the sheet keeps, in characters: its end. */
export const OUTPUT_KEPT = 200_000;

export function Sheet({ sheet, root }: { sheet: Shown; root: string | null }) {
  const close = useHive((s) => s.closeSheet);
  const openSheet = useHive((s) => s.openSheet);
  const history = useHive((s) => s.facts[sheet.session]?.jobs);
  const live = useHive((s) => s.live[sheet.session]);
  // A job's state as it is now, not as it was when the sheet opened.
  const job = useMemo(() => {
    if (sheet.kind !== "job") return null;
    return sideJobs(history ?? [], live).find((j) => j.id === sheet.job.id) ?? sheet.job;
  }, [sheet, history, live]);
  const what = job ? jobKind(job.kind) : sheet.kind === "call" ? "Tool call" : sheet.kind === "calls" ? "Tool calls" : "Edits to";
  const title =
    sheet.kind === "file"
      ? relativePath(sheet.path, root)
      : sheet.kind === "job"
        ? sheet.job.name
        : sheet.kind === "call"
          ? callName(sheet.name)
          : "in this session";
  return (
    <section className="sheet" aria-label={`${what} ${title}`}>
      <div className="sheet-head">
        <div className="sheet-titles">
          <span className="sheet-what">{job ? what.charAt(0).toUpperCase() + what.slice(1) : what}</span>
          <span className="sheet-title mono" title={sheet.kind === "file" ? sheet.path : (job?.detail ?? undefined)}>
            {title}
          </span>
          {job && <span className="sheet-state mono">{job.state}</span>}
        </div>
        {sheet.kind === "call" && sheet.back && (
          <button type="button" className="button bare" onClick={() => openSheet({ session: sheet.session, kind: "calls", view: sheet.back! })}>
            Back to the calls
          </button>
        )}
        <button type="button" className="button" onClick={close}>
          Close <kbd>Esc</kbd>
        </button>
      </div>
      {sheet.kind === "file" && (
        <div className="sheet-body">
          <FileEdits session={sheet.session} path={sheet.path} root={root} />
        </div>
      )}
      {sheet.kind === "call" && <Inspector key={sheet.call} session={sheet.session} id={sheet.call} root={root} />}
      {sheet.kind === "calls" && <Calls session={sheet.session} view={sheet.view} />}
      {job?.kind === "agent" && <AgentTranscript key={job.id} session={sheet.session} job={job} root={root} />}
      {job?.kind === "shell" && (
        <div className="sheet-body">
          {job.task ? (
            <ShellOutput key={job.task} session={sheet.session} task={job.task} running={job.state === "started"} />
          ) : (
            <p className="sheet-empty">Hive does not know this shell's task yet, so it cannot find its output.</p>
          )}
        </div>
      )}
    </section>
  );
}

/** A changed file's edits, oldest first; read again when the session changes the file again. */
function FileEdits({ session, path, root }: { session: string; path: string; root: string | null }) {
  const file = useHive((s) => s.facts[session]?.files.find((f) => f.path === path));
  const changed = file ? `${file.added}:${file.removed}` : "";
  const [edits, setEdits] = useState<ToolCall[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    ipc()
      .fileEdits(session, path)
      .then(
        (read) => {
          if (!current) return;
          setEdits(read);
          setProblem(null);
        },
        (e: unknown) => {
          if (current) setProblem(errorText(e));
        },
      );
    return () => {
      current = false;
    };
  }, [session, path, changed]);
  if (problem) return <p className="sheet-empty">Hive could not read the edits: {problem}</p>;
  if (edits === null) return <p className="sheet-empty">Reading the edits…</p>;
  if (edits.length === 0) return <p className="sheet-empty">No edits to this file in what has been read of the session.</p>;
  return (
    <>
      <p className="sheet-note">
        {edits.length} {edits.length === 1 ? "edit" : "edits"}, oldest first
      </p>
      {edits.map((call) => (
        <ToolRow key={call.id} session={session} call={call} root={root} />
      ))}
    </>
  );
}

/**
 * A subagent's own transcript, as the chat shows a session's: opened under its own id, and read
 * again as it grows while the subagent runs. One the CLI has not written yet is looked for again.
 */
function AgentTranscript({ session, job, root }: { session: string; job: SideJob; root: string | null }) {
  const openAgent = useHive((s) => s.openAgent);
  const followSession = useHive((s) => s.followSession);
  const [view, setView] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const running = job.state === "started";
  useEffect(() => {
    if (view) return;
    let current = true;
    const look = () =>
      openAgent(session, job.id).then(
        (id) => {
          if (current) setView(id);
        },
        (e: unknown) => {
          if (current) setProblem(errorText(e));
        },
      );
    void look();
    const timer = running ? setInterval(() => void look(), FOLLOW_MS) : null;
    return () => {
      current = false;
      if (timer) clearInterval(timer);
    };
  }, [session, job.id, running, view, openAgent]);
  useEffect(() => {
    if (!view || !running) return;
    const timer = setInterval(() => void followSession(view), FOLLOW_MS);
    return () => clearInterval(timer);
  }, [view, running, followSession]);
  if (!view) {
    return (
      <div className="sheet-body">
        <p className="sheet-empty">{problem ?? "Reading the subagent's transcript…"}</p>
      </div>
    );
  }
  return (
    <div className="sheet-conversation">
      <Transcript session={view} root={root} />
    </div>
  );
}

/** A background shell's output: its end, then what it adds while it runs. */
function ShellOutput({ session, task, running }: { session: string; task: string; running: boolean }) {
  const [shown, setShown] = useState<{ text: string; cut: boolean } | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const next = useRef<number | null>(null);
  const reading = useRef(false);
  const scroller = useRef<HTMLPreElement>(null);
  const atEnd = useRef(true);
  useEffect(() => {
    let current = true;
    const read = () => {
      if (reading.current) return;
      reading.current = true;
      const from = next.current;
      ipc()
        .taskOutput(session, task, from)
        .then(
          (out) => {
            if (!current) return;
            // A first read, or a file written again, starts the text afresh.
            const fresh = from === null || out.from !== from;
            setShown((was) => {
              const whole = fresh || !was ? out.text : was.text + out.text;
              const over = whole.length > OUTPUT_KEPT;
              // Trimmed as it grows, its start is gone as surely as one never read (review RV7).
              const cut = (fresh || !was ? out.cut : was.cut) || over;
              return { text: over ? whole.slice(whole.length - OUTPUT_KEPT) : whole, cut };
            });
            setProblem(null);
            // Nothing read to byte 0 is a file not written yet (or empty): once it is, it is read
            // from its end, not streamed from its start (review RV8).
            next.current = out.to === 0 ? null : out.to;
          },
          (e: unknown) => {
            if (current) setProblem(errorText(e));
          },
        )
        .finally(() => {
          reading.current = false;
        });
    };
    read();
    const timer = running ? setInterval(read, FOLLOW_MS) : null;
    return () => {
      current = false;
      if (timer) clearInterval(timer);
    };
  }, [session, task, running]);
  // New output keeps the end in view, unless the user scrolled up to read.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && atEnd.current) el.scrollTop = el.scrollHeight;
  }, [shown]);
  if (problem && shown === null) return <p className="sheet-empty">Hive could not read the output: {problem}</p>;
  if (shown === null) return <p className="sheet-empty">Reading the output…</p>;
  return (
    <>
      {shown.cut && <p className="sheet-note">The start of the output is not shown.</p>}
      {shown.text === "" ? (
        <p className="sheet-empty">{running ? "No output yet." : "No output."}</p>
      ) : (
        <pre
          ref={scroller}
          className="tool-output sheet-output"
          onScroll={(e) => {
            const el = e.currentTarget;
            atEnd.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
          }}
        >
          {shown.text}
        </pre>
      )}
      {problem && <p className="sheet-empty">Hive could not read more of the output: {problem}</p>}
    </>
  );
}
