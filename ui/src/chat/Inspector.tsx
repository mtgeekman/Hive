// The inspector (Phase 7b.2): one tool call whole, in the sheet over the conversation. Its head
// says what the call was, when it ran and how it ended; the request and the response follow, read
// whole from disk when the row's previews were cut, each laid out for its tool's family (decided
// 2026-10-23): a shell (stdout and stderr apart), a file tool, a search or a fetch, a subagent,
// rustwiki's own, any other MCP tool by its arguments, and indented JSON for the rest.

import { type ReactNode, useEffect, useState } from "react";
import { CopyButton } from "../chrome/CopyButton";
import type { Preview, Streams, ToolCall } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { sourceKey, useHive } from "../store";
import { frontMatter, type Layout, layoutOf, mcpName, shapeOf, stillRunning } from "./calls";
import { duration, relativePath, span } from "./format";
import { CodeBlock, Markdown } from "./Markdown";
import { ShellOutput } from "./ShellOutput";
import { PatchLines, utf8Bytes } from "./ToolRow";
import { Thumbnails } from "./Images";

/** The most of one text the inspector shows, in characters; Copy takes the whole. */
const SHOWN_MAX = 200_000;
/** A text argument longer than this, or of more than one line, shows as a block. */
const INLINE_MAX = 120;

/** A tool's name as the inspector heads it: an MCP tool's server, then its tool. */
export function callName(name: string): string {
  const mcp = mcpName(name);
  return mcp ? `${mcp.server} · ${mcp.tool}` : name;
}

/** The highlighter's language for a file, by its extension. */
const LANGUAGES: Record<string, string> = {
  rs: "rust",
  ts: "typescript",
  tsx: "typescript",
  js: "javascript",
  jsx: "javascript",
  py: "python",
  json: "json",
  md: "markdown",
  css: "css",
  html: "xml",
  xml: "xml",
  sh: "bash",
  ps1: "powershell",
  yml: "yaml",
  yaml: "yaml",
  toml: "ini",
  cs: "csharp",
  go: "go",
};

export function languageOfFile(path: string): string | null {
  const ext = /\.([^.\\/]+)$/.exec(path)?.[1]?.toLowerCase();
  return ext ? (LANGUAGES[ext] ?? null) : null;
}

/** A preview's whole text: the preview itself when it was not cut, else read from disk. */
export function useWhole(session: string, preview: Preview | null): { text: string | null; problem: string | null } {
  const key = preview ? sourceKey(session, preview.source) : "";
  const whole = useHive((s) => (preview ? s.payloads[key] : undefined));
  const load = useHive((s) => s.loadPayload);
  const cut = preview !== null && preview.fullLen > utf8Bytes(preview.text);
  useEffect(() => {
    if (preview && cut && whole === undefined) load(session, preview.source);
  }, [session, preview, cut, whole, load]);
  if (!preview) return { text: null, problem: null };
  if (!cut) return { text: preview.text, problem: null };
  if (whole?.state === "done") return { text: whole.value.kind === "text" ? whole.value.text : null, problem: null };
  if (whole?.state === "failed") return { text: null, problem: whole.error };
  return { text: null, problem: null };
}

/** Text as it is, cut past `SHOWN_MAX` characters with a note. */
function Plain({ text }: { text: string }) {
  if (text === "") return <p className="sheet-empty">Empty.</p>;
  return (
    <pre className="inspector-text">
      {text.length > SHOWN_MAX ? text.slice(0, SHOWN_MAX) : text}
      {text.length > SHOWN_MAX && `\n… ${text.length - SHOWN_MAX} more characters (Copy takes them all)`}
    </pre>
  );
}

/** Text shown as what it holds: indented JSON, Markdown, or as it is. */
function Text({ text }: { text: string }) {
  switch (shapeOf(text)) {
    case "json":
      return <CodeBlock code={JSON.stringify(JSON.parse(text.trim()), null, 2)} language="json" />;
    case "markdown":
      return <Markdown text={text.length > SHOWN_MAX ? text.slice(0, SHOWN_MAX) : text} />;
    case "text":
      return <Plain text={text} />;
  }
}

/** One argument's value: a short text or a number in line, a long text as a block, the rest as JSON. */
function Value({ value }: { value: unknown }) {
  if (typeof value === "string") {
    if (value.length <= INLINE_MAX && !value.includes("\n")) return <span className="mono">{value}</span>;
    return <Text text={value} />;
  }
  if (value === null || typeof value !== "object") return <span className="mono">{String(value)}</span>;
  return <CodeBlock code={JSON.stringify(value, null, 2)} language="json" />;
}

/** A call's arguments, one labelled row each, but those `skip` names (a layout shows them itself). */
function Args({ input, skip = [] }: { input: Record<string, unknown>; skip?: string[] }) {
  const rows = Object.entries(input).filter(([key]) => !skip.includes(key));
  if (rows.length === 0) return null;
  return (
    <dl className="inspector-args">
      {rows.map(([key, value]) => (
        <div key={key} className="inspector-arg">
          <dt className="mono">{key}</dt>
          <dd>
            <Value value={value} />
          </dd>
        </div>
      ))}
    </dl>
  );
}

/** What was there and what replaced it, as a diff's lines. */
function Diff({ before, after }: { before: unknown; after: unknown }) {
  const lines = (text: unknown, mark: string) => (typeof text === "string" && text !== "" ? text.split("\n").map((l) => `${mark}${l}`) : []);
  return <PatchLines lines={[...lines(before, "-"), ...lines(after, "+")]} />;
}

const text = (value: unknown): string | null => (typeof value === "string" ? value : null);

/** One edit's two texts, by the names rustwiki's and the file tools' edits give them. */
function editPair(edit: Record<string, unknown>): [unknown, unknown] | null {
  const before = edit.old_string ?? edit.old_text ?? edit.old ?? edit.find;
  const after = edit.new_string ?? edit.new_text ?? edit.new ?? edit.replace;
  return before === undefined && after === undefined ? null : [before, after];
}

function Edits({ edits }: { edits: unknown }) {
  if (!Array.isArray(edits)) return null;
  return (
    <>
      {edits.map((edit, i) => {
        const pair = edit && typeof edit === "object" ? editPair(edit as Record<string, unknown>) : null;
        return pair ? <Diff key={i} before={pair[0]} after={pair[1]} /> : <Value key={i} value={edit} />;
      })}
    </>
  );
}

function Request({ layout, name, input, root }: { layout: Layout; name: string; input: Record<string, unknown>; root: string | null }) {
  switch (layout) {
    case "shell":
      return (
        <>
          {text(input.command) !== null && <CodeBlock code={text(input.command)!} language={name === "PowerShell" ? "powershell" : "bash"} />}
          <Args input={input} skip={["command"]} />
        </>
      );
    case "file": {
      const path = text(input.file_path) ?? text(input.notebook_path) ?? text(input.path);
      return (
        <>
          {path && <p className="inspector-path mono">{relativePath(path, root)}</p>}
          {("old_string" in input || "new_string" in input) && <Diff before={input.old_string} after={input.new_string} />}
          {"edits" in input && <Edits edits={input.edits} />}
          {name === "Write" && text(input.content) !== null && <CodeBlock code={text(input.content)!} language={path ? languageOfFile(path) : null} />}
          <Args input={input} skip={["file_path", "notebook_path", "path", "old_string", "new_string", "edits", ...(name === "Write" ? ["content"] : [])]} />
        </>
      );
    }
    case "agent":
      return (
        <>
          <Args input={input} skip={["prompt"]} />
          {text(input.prompt) !== null && (
            <div className="inspector-block">
              <Markdown text={text(input.prompt)!} />
            </div>
          )}
        </>
      );
    case "rustwiki":
      return (
        <>
          {text(input.path) !== null && <p className="inspector-path mono">{text(input.path)}</p>}
          {"edits" in input && <Edits edits={input.edits} />}
          {text(input.content) !== null && (
            <div className="inspector-block">
              <Markdown text={text(input.content)!} />
            </div>
          )}
          <Args input={input} skip={["path", "edits", "content"]} />
        </>
      );
    case "search":
    case "mcp":
      return <Args input={input} />;
    case "other":
      return <CodeBlock code={JSON.stringify(input, null, 2)} language="json" />;
  }
}

/** A shell's stdout and stderr apart, read from the result the CLI kept beside the text. */
function ShellResponse({ session, call, whole }: { session: string; call: ToolCall; whole: string }) {
  const { offset, len, block } = call.result!.text.source;
  const [streams, setStreams] = useState<Streams | null | undefined>(undefined);
  // Read once per result line: the call is read again as the session grows, each time as a new
  // object, and its line on disk does not change (review RV7).
  useEffect(() => {
    let current = true;
    ipc()
      .shellStreams(session, { offset, len, block })
      .then(
        (read) => current && setStreams(read),
        () => current && setStreams(null),
      );
    return () => {
      current = false;
    };
  }, [session, offset, len, block]);
  if (streams === undefined) return <p className="sheet-empty">Reading the output…</p>;
  if (streams === null) return <Plain text={whole} />;
  return (
    <>
      {(streams.exitNote || streams.interrupted) && (
        <p className="sheet-note">{[streams.exitNote, streams.interrupted ? "Interrupted" : null].filter(Boolean).join(" · ")}</p>
      )}
      <h4 className="inspector-stream">stdout</h4>
      <Plain text={streams.stdout} />
      {streams.stderr !== "" && (
        <>
          <h4 className="inspector-stream">stderr</h4>
          <Plain text={streams.stderr} />
        </>
      )}
    </>
  );
}

/** The whole patch an edit made, as its row shows the head of it. */
function WholePatch({ session, call }: { session: string; call: ToolCall }) {
  const result = call.result!;
  const detail = result.detail;
  const key = sourceKey(session, result.text.source);
  const whole = useHive((s) => s.patches[key]);
  const loadPatch = useHive((s) => s.loadPatch);
  const more = detail?.kind === "patch" ? detail.more : 0;
  useEffect(() => {
    if (more > 0 && whole === undefined) loadPatch(session, result.text.source);
  }, [more, whole, loadPatch, session, result.text.source]);
  if (detail?.kind !== "patch") return null;
  return <PatchLines lines={whole?.state === "done" ? whole.value : detail.head} />;
}

function Response({ session, layout, call, whole }: { session: string; layout: Layout; call: ToolCall; whole: string }) {
  const result = call.result!;
  if (result.isError) {
    return (
      <div className="tool-error">
        <Plain text={whole} />
      </div>
    );
  }
  switch (layout) {
    case "shell":
      return <ShellResponse session={session} call={call} whole={whole} />;
    case "file":
      return result.detail?.kind === "patch" ? <WholePatch session={session} call={call} /> : <Plain text={whole} />;
    case "agent":
      return (
        <>
          {call.reports.length > 0 ? (
            call.reports.map((report, i) => (
              <div key={i} className="inspector-block">
                <Markdown text={report.text} />
              </div>
            ))
          ) : (
            <div className="inspector-block">
              <Markdown text={whole} />
            </div>
          )}
        </>
      );
    case "rustwiki": {
      const page = frontMatter(whole);
      if (page.fields.length === 0) return <Text text={whole} />;
      return (
        <>
          <dl className="inspector-args">
            {page.fields.map(([key, value]) => (
              <div key={key} className="inspector-arg">
                <dt className="mono">{key}</dt>
                <dd className="mono">{value}</dd>
              </div>
            ))}
          </dl>
          <div className="inspector-block">
            <Markdown text={page.body} />
          </div>
        </>
      );
    }
    case "search":
      return call.name === "WebFetch" || call.name === "WebSearch" ? <Text text={whole} /> : <Plain text={whole} />;
    case "mcp":
    case "other":
      return <Text text={whole} />;
  }
}

function Section({ title, copy, children }: { title: string; copy: string | null; children: ReactNode }) {
  return (
    <section className="inspector-section" aria-label={title}>
      <div className="inspector-section-head">
        <h3>{title}</h3>
        <CopyButton label={`Copy ${title.toLowerCase()}`} text={copy} className="button bare" />
      </div>
      {children}
    </section>
  );
}

/** What the inspector's head says of a call's outcome. */
function status(call: ToolCall, running: boolean): string {
  if (call.result === null) return running ? "running" : "no result";
  return call.result.isError ? "failed" : "done";
}

/**
 * A call's time, net of how long its card waited on the user (item 124): the times in a transcript are
 * when its lines were written, so the wait is inside them. Known only for a card answered this run.
 */
export function tookNetOf(from: string | null, to: string | null, waitedMs: number): string | null {
  const whole = duration(from, to);
  if (whole === null || waitedMs <= 0) return whole;
  return span(Math.max(0, Date.parse(to!) - Date.parse(from!) - waitedMs) / 1000);
}

function Facts({ session, call }: { session: string; call: ToolCall }) {
  const running = useHive((s) => {
    const turn = s.live[session]?.turn;
    return call.result === null && turn?.kind === "working" && stillRunning(call.time, turn.sinceMs);
  });
  const decision = useHive((s) => s.live[session]?.decisions.find((d) => d.toolUseId === call.id));
  const took = call.result ? tookNetOf(call.time, call.result.time, decision?.waitedMs ?? 0) : null;
  const facts: [string, string][] = [
    ["Status", status(call, running)],
    ["Started", call.time ? new Date(call.time).toLocaleTimeString() : "unknown"],
  ];
  if (took) facts.push(["Took", took]);
  if (decision?.waitedMs) facts.push(["Waited", `${span(decision.waitedMs / 1000)} on your answer`]);
  facts.push(["Request", `${call.input.fullLen.toLocaleString()} bytes`]);
  if (call.result) facts.push(["Response", `${call.result.text.fullLen.toLocaleString()} bytes`]);
  if (call.job) facts.push(["Side job", `${call.job === "agent" ? "subagent" : "background shell"}, ${call.jobState ?? "started"}`]);
  // Known only for a card answered while Hive ran this session.
  if (decision && decision.choice !== "answered") {
    const said = decision.choice === "always" ? `rule saved: ${decision.rule ?? decision.tool}` : decision.choice === "allowed" ? "allowed once" : "denied";
    facts.push(["Permission", said]);
  }
  return (
    <dl className="inspector-facts">
      {facts.map(([key, value]) => (
        <div key={key}>
          <dt>{key}</dt>
          <dd className="mono">{value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** Pretty JSON of a request's text, for Copy; the text itself when it is not JSON. */
function pretty(raw: string | null): string | null {
  if (raw === null) return null;
  try {
    return JSON.stringify(JSON.parse(raw), null, 2);
  } catch {
    return raw;
  }
}

function Body({ session, call, root }: { session: string; call: ToolCall; root: string | null }) {
  const layout = layoutOf(call.name);
  // A running foreground shell's output as it grows (item 156). The CLI removes the file as the
  // call ends, and the result then takes over. The file is no documented interface: with no task
  // known, as for the first seconds of a call, this says what it always did.
  const task = useHive((s) => s.live[session]?.foreground.find((f) => f.toolUseId === call.id)?.taskId);
  const request = useWhole(session, call.input);
  const response = useWhole(session, call.result?.text ?? null);
  let input: Record<string, unknown> | null = null;
  if (request.text !== null) {
    try {
      const value: unknown = JSON.parse(request.text);
      if (value && typeof value === "object" && !Array.isArray(value)) input = value as Record<string, unknown>;
    } catch {
      input = null;
    }
  }
  return (
    <>
      {call.subject && <p className="inspector-subject mono">{relativePath(call.subject, root)}</p>}
      <Facts session={session} call={call} />
      <Section title="Request" copy={pretty(request.text)}>
        {request.problem ? (
          <p className="tool-error">Hive could not read the request: {request.problem}</p>
        ) : request.text === null ? (
          <p className="sheet-empty">Reading the request…</p>
        ) : input ? (
          <Request layout={layout} name={call.name} input={input} root={root} />
        ) : (
          <Plain text={request.text} />
        )}
      </Section>
      <Section title="Response" copy={response.text}>
        {call.result === null && task !== undefined ? (
          <ShellOutput key={task} session={session} task={task} running />
        ) : call.result === null ? (
          <p className="sheet-empty">No result has been written yet.</p>
        ) : response.problem ? (
          <p className="tool-error">Hive could not read the response: {response.problem}</p>
        ) : response.text === null ? (
          <p className="sheet-empty">Reading the response…</p>
        ) : (
          <Response session={session} layout={layout} call={call} whole={response.text} />
        )}
        {call.result !== null && call.result.images.length > 0 && <Thumbnails session={session} images={call.result.images} />}
      </Section>
    </>
  );
}

/** One tool call of the session, read whole by its id, and again as the session grows. */
export function Inspector({ session, id, root }: { session: string; id: string; root: string | null }) {
  const items = useHive((s) => s.sessions[session]?.items);
  const [call, setCall] = useState<ToolCall | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    ipc()
      .toolCall(session, id)
      .then(
        (read) => {
          if (!current) return;
          setCall(read);
          setProblem(null);
        },
        (e: unknown) => {
          if (current) setProblem(errorText(e));
        },
      );
    return () => {
      current = false;
    };
  }, [session, id, items]);
  return (
    <div className="sheet-body inspector">
      {problem && call === null ? (
        <p className="sheet-empty">Hive could not read this call: {problem}</p>
      ) : call === null ? (
        <p className="sheet-empty">Reading the call…</p>
      ) : (
        <Body session={session} call={call} root={root} />
      )}
    </div>
  );
}
