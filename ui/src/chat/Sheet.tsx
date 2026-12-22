// The sheet over a session's conversation (Phase 7b.1): a changed file's edits from the session,
// as the chat's own rows show them, or a side job: a subagent's own transcript, shown as a
// conversation, or a background shell's output. A job that runs is followed. Since Phase 7b.2 it
// also shows one tool call in the inspector, and the session's calls as a table or a timeline;
// since Phase 7b.3, what a skill did. A subagent's or a fork's head says the model it ran on
// (Phase 7b.11). Close, or Esc, takes the sheet away; the conversation is under it.

import { useEffect, useMemo, useRef, useState } from "react";
import type { Item, Preview, SideJob, ToolCall } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { processRuns, type Sheet as Shown, type SkillShown, sourceKey, useHive } from "../store";
import { CopyButton } from "../chrome/CopyButton";
import { relativePath, samePath } from "./format";
import { SourceFile } from "./FilePane";
import { callName, Inspector } from "./Inspector";
import { jobKind, sideJobs } from "./RightPanel";
import { Markdown } from "./Markdown";
import { FOLLOW_MS, ShellOutput } from "./ShellOutput";
import { Calls } from "./ToolCalls";
import { EditsOfFile, RowsOfJob, ToolRow } from "./ToolRow";
import { useWhole, utf8Bytes } from "./whole";
import { Transcript } from "./Transcript";


/** The model of the newest reply among a subagent's rows, as the session's facts read theirs. */
export function modelOf(items: Item[] | undefined): string | null {
  // Backward by index: a store selector calls this on every change, and it is usually the last row.
  for (let i = (items?.length ?? 0) - 1; i >= 0; i--) {
    const body = items![i]!.body;
    if (body.kind === "reply" && body.apiError === null && body.model !== null && body.model !== "<synthetic>") return body.model;
  }
  return null;
}

/**
 * The context in use: the newest reply's (7b.32), as the session's facts read theirs. `null` while
 * no reply has said one (a Codex agent's never do).
 */
export function contextOf(items: Item[] | undefined): number | null {
  for (let i = (items?.length ?? 0) - 1; i >= 0; i--) {
    const body = items![i]!.body;
    if (body.kind === "reply" && body.apiError === null && body.context != null) return body.context;
  }
  return null;
}

/** What heads a subagent's rows: the job, not "this session" (item 66). */
function startOf(job: SideJob): string {
  return job.detail ? `${job.name}: ${job.detail}` : `The start of ${job.name}`;
}

export function Sheet({ sheet, root }: { sheet: Shown; root: string | null }) {
  const close = useHive((s) => s.closeSheet);
  // The rows a job's own transcript is kept under, which say the model it runs on (item 64).
  const [ownRows, setOwnRows] = useState<string | null>(null);
  const model = useHive((s) => (ownRows ? modelOf(s.sessions[ownRows]?.items) : null));
  const openSheet = useHive((s) => s.openSheet);
  const history = useHive((s) => s.facts[sheet.session]?.jobs);
  const live = useHive((s) => s.live[sheet.session]);
  const up = useHive((s) => processRuns(s, sheet.session));
  // A job's state as it is now, not as it was when the sheet opened.
  const job = useMemo(() => {
    if (sheet.kind !== "job") return null;
    return sideJobs(history ?? [], live, up).find((j) => j.id === sheet.job.id) ?? sheet.job;
  }, [sheet, history, live, up]);
  const what = job ? jobKind(job.kind) : sheet.kind === "call" ? "Tool call" : sheet.kind === "calls" ? "Tool calls" : sheet.kind === "source" ? "File" : "Edits to";
  const title =
    sheet.kind === "file"
      ? relativePath(sheet.path, root)
      : sheet.kind === "source"
        ? sheet.path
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
          {job && model && <span className="sheet-state mono">{model}</span>}
          {job && <span className="sheet-state mono">{job.state}</span>}
        </div>
        {sheet.kind === "call" && sheet.back && (
          <button type="button" className="button bare" onClick={() => openSheet({ session: sheet.session, kind: "calls", view: sheet.back! })}>
            Back to the calls
          </button>
        )}
        {sheet.kind === "job" && sheet.callName !== undefined && (
          <button type="button" className="button bare" onClick={() => openSheet({ session: sheet.session, kind: "call", call: sheet.job.id, name: sheet.callName!, back: null, fromJob: sheet.job })}>
            Open the call
          </button>
        )}
        {sheet.kind === "call" && sheet.fromJob !== undefined && (
          <button
            type="button"
            className="button bare"
            onClick={() => {
              // The job's own call, or one of its rows, whose job's call is kept apart (item 198).
              const callName = sheet.call === sheet.fromJob!.id ? sheet.name : sheet.jobCall;
              openSheet({ session: sheet.session, kind: "job", job: sheet.fromJob!, ...(callName === undefined ? {} : { callName }) });
            }}
          >
            Back to the side job
          </button>
        )}
        {sheet.kind === "call" && sheet.fromFile !== undefined && (
          <button type="button" className="button bare" onClick={() => openSheet({ session: sheet.session, kind: "file", path: sheet.fromFile! })}>
            Back to the edits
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
      {sheet.kind === "source" && (
        <div className="sheet-body">
          <SourceFile key={`${sheet.path}:${sheet.line ?? ""}`} root={sheet.root} path={sheet.path} {...(sheet.line === undefined ? {} : { line: sheet.line })} />
        </div>
      )}
      {sheet.kind === "call" && <Inspector key={sheet.call} session={sheet.of ?? sheet.session} id={sheet.call} root={root} />}
      {/* Its own state for each session, the subagents it expanded and their reads (7b.45 third round D). */}
      {sheet.kind === "calls" && <Calls key={sheet.session} session={sheet.session} view={sheet.view} />}
      {job && sheet.kind === "job" && (
        <RowsOfJob.Provider value={{ session: sheet.session, job: sheet.job, ...(sheet.callName === undefined ? {} : { callName: sheet.callName }) }}>
          {/* A job a subagent ran is read from the subagent's transcript (item 221). */}
          {job.kind === "agent" && <AgentTranscript key={job.id} session={sheet.of ?? sheet.session} job={job} root={root} onRows={setOwnRows} />}
          {job.kind === "skill" && <SkillSheet key={job.id} session={sheet.of ?? sheet.session} job={job} root={root} onRows={setOwnRows} />}
        </RowsOfJob.Provider>
      )}
      {job?.kind === "shell" && (
        <div className="sheet-body">
          <ShellCommand session={sheet.session} call={job.id} />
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
  // Not by the exact path: a later edit under another casing changes the entry's (item 56).
  const file = useHive((s) => s.facts[session]?.files.find((f) => samePath(f.path, path)));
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
      <EditsOfFile.Provider value={path}>
        {edits.map((call) => (
          <ToolRow key={call.id} session={session} call={call} root={root} />
        ))}
      </EditsOfFile.Provider>
    </>
  );
}

/**
 * A subagent's own transcript, as the chat shows a session's: opened under its own id, and read
 * again as it grows while the subagent runs. One the CLI has not written yet is looked for again.
 */
export function AgentTranscript({ session, job, root, onRows }: { session: string; job: SideJob; root: string | null; onRows: (id: string | null) => void }) {
  const openAgent = useHive((s) => s.openAgent);
  const followSession = useHive((s) => s.followSession);
  const [view, setView] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const running = job.state === "started";
  useEffect(() => {
    onRows(view);
    return () => onRows(null);
  }, [view, onRows]);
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
      <Transcript session={view} root={root} start={startOf(job)} />
    </div>
  );
}

/**
 * What a skill did (Phase 7b.3): one run in a fork shows the fork's transcript, as a subagent's;
 * one run in the session shows its turn's rows, its instructions collapsed above them. A turn not
 * yet ended is read on from its last row each time the session grows (a growth during a read is
 * read after it), and whole once more when a read finds its end, since rows before where that
 * read began may have changed meanwhile.
 */
export function SkillSheet({ session, job, root, onRows }: { session: string; job: SideJob; root: string | null; onRows: (id: string | null) => void }) {
  const openSkill = useHive((s) => s.openSkill);
  const grown = useHive((s) => s.sessions[session]?.items);
  const [shown, setShown] = useState<SkillShown | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const rows = useHive((s) => (shown ? (s.sessions[shown.id]?.items.length ?? 0) : 0));
  const follow = useRef<(() => void) | null>(null);
  useEffect(() => {
    let alive = true;
    let reading = false;
    let again = false;
    let last: SkillShown | null = null;
    const read = async (from: number | null) => {
      reading = true;
      try {
        let next = await openSkill(session, job.id, from);
        if (from !== null && next.kind === "turn" && next.ended) next = await openSkill(session, job.id, null);
        if (!alive) return;
        last = next;
        setShown(next);
        setProblem(null);
      } catch (e: unknown) {
        if (alive) setProblem(errorText(e));
      } finally {
        reading = false;
        if (again && alive) {
          again = false;
          grew();
        }
      }
    };
    const grew = () => {
      if (reading) again = true;
      // A first read that failed is tried again (review RV5).
      else if (last === null) void read(null);
      else if (last.kind === "turn" && !last.ended) void read(last.last);
    };
    follow.current = grew;
    void read(null);
    return () => {
      alive = false;
      follow.current = null;
    };
  }, [session, job.id, openSkill]);
  // A fork is a subagent, with a model of its own; a turn's rows are the session's.
  const fork = shown?.kind === "forked" ? shown.id : null;
  // A fork still running grows as a subagent's transcript does, so it is followed as
  // AgentTranscript follows one; the session's own growth reads none of it (item 254).
  const followSession = useHive((s) => s.followSession);
  const running = job.state === "started";
  useEffect(() => {
    if (!fork || !running) return;
    const timer = setInterval(() => void followSession(fork), FOLLOW_MS);
    return () => clearInterval(timer);
  }, [fork, running, followSession]);
  useEffect(() => {
    onRows(fork);
    return () => onRows(null);
  }, [fork, onRows]);
  // Only a change is a growth: not the rows the sheet opened over.
  const seen = useRef(grown);
  useEffect(() => {
    if (seen.current === grown) return;
    seen.current = grown;
    follow.current?.();
  }, [grown]);
  if (!shown) {
    return (
      <div className="sheet-body">
        <p className="sheet-empty">{problem ?? "Reading what the skill did…"}</p>
      </div>
    );
  }
  if (shown.kind === "forked") {
    return (
      <div className="sheet-conversation">
        <Transcript session={shown.id} root={root} start={startOf(job)} />
      </div>
    );
  }
  return (
    <div className="sheet-conversation">
      {shown.instructions && <Instructions key={shown.id} session={session} preview={shown.instructions} />}
      {problem && <p className="sheet-empty skill-note">Hive could not read more of the skill's turn: {problem}</p>}
      {rows === 0 && <p className="sheet-empty skill-note">The skill has written nothing in the session yet.</p>}
      <Transcript session={shown.id} rowsOf={session} root={root} start="The skill's turn starts here" />
    </div>
  );
}

/** A skill's instructions, collapsed; open, their preview, and the whole of them on request. */
function Instructions({ session, preview }: { session: string; preview: Preview }) {
  const [open, setOpen] = useState(false);
  const whole = useHive((s) => s.payloads[sourceKey(session, preview.source)]);
  const loadPayload = useHive((s) => s.loadPayload);
  const text = whole?.state === "done" && whole.value.kind === "text" ? whole.value.text : null;
  const cut = preview.fullLen > utf8Bytes(preview.text);
  return (
    <div className="skill-instructions">
      <button type="button" className="job-expand" aria-expanded={open} onClick={() => setOpen(!open)}>
        Instructions {open ? "(hide)" : "(show)"}
      </button>
      {open && (
        <div className="skill-instructions-body">
          <Markdown text={text ?? preview.text} />
          {text === null && cut && (
            <button type="button" className="tool-more" disabled={whole?.state === "loading"} onClick={() => loadPayload(session, preview.source)}>
              {whole?.state === "loading" ? "Reading them…" : "Show all of them"}
            </button>
          )}
          {whole?.state === "failed" && <div className="tool-error">{whole.error}</div>}
        </div>
      )}
    </div>
  );
}

/**
 * A shell's whole command above its output (item 155): the head's line is its first line, cut. It
 * is read through the call that started the job, so core's lists stay slim. Until that call is in
 * the transcript nothing shows here and the head's line has to do.
 */
export function ShellCommand({ session, call }: { session: string; call: string }) {
  const items = useHive((s) => s.sessions[session]?.items);
  const [input, setInput] = useState<Preview | null>(null);
  useEffect(() => {
    if (input !== null) return;
    let current = true;
    ipc()
      .toolCall(session, call)
      .then(
        (read) => {
          if (current) setInput(read.input);
        },
        // Not written yet: the next growth of the session asks again.
        () => undefined,
      );
    return () => {
      current = false;
    };
  }, [session, call, items, input]);
  const whole = useWhole(session, input);
  const command = commandOf(whole.text);
  if (command === null) return null;
  return (
    <div className="sheet-command" role="group" aria-label="Command">
      <pre className="mono">{command}</pre>
      <CopyButton label="Copy command" text={command} className="button bare" />
    </div>
  );
}

/** The command in a shell call's input; `null` when there is none to read. */
function commandOf(input: string | null): string | null {
  if (input === null) return null;
  try {
    const value: unknown = JSON.parse(input);
    if (value && typeof value === "object" && "command" in value && typeof value.command === "string") return value.command;
  } catch {
    // Not JSON: the head's line has to do.
  }
  return null;
}
