// Reply text as markdown (P2: react-markdown with remark-gfm, decided at the Phase 5 open). It
// renders React elements, never raw HTML: HTML inside a transcript shows as text. Links open in
// the user's browser through the shell, or in the preview pane when the settings page says so,
// and a right click offers both (Phase 7b.6); an image is shown as a link, never fetched (pillar 3).

import type { Element, ElementContent, Root } from "hast";
import { createContext, memo, type MouseEvent, type ReactElement, useContext, useEffect, useRef, useState } from "react";
import parseMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { CopyButton } from "../chrome/CopyButton";
import { Tip } from "../chrome/Tip";
import { isHiveLink, useHive } from "../store";
import { highlight, languageOf } from "./code";
import { HiveLinkText, remarkHiveLinks, urlTransform } from "./hiveLinks";
import { blockRuns, isPlainBlock, isShellBlock, lineRuns, linesOf, missesProgram, plainBlockRuns } from "./runLines";

/** The project whose terminal a block's Run types in; only a finished reply's text gives one. */
const RunIn = createContext<string | null>(null);

/** The text inside a hast element, in order. */
function textOf(nodes: ElementContent[]): string {
  let out = "";
  for (const node of nodes) {
    if (node.type === "text") out += node.value;
    else if (node.type === "element") out += textOf(node.children);
  }
  return out;
}

/**
 * A code block. `mark` (1-based) bands that line and brings it into view: a finding's line in the
 * source sheet (item 228). The band sits over the text by the block's line height, so the
 * highlighted HTML, whose spans may cross lines, is not split.
 */
export function CodeBlock({ code, language, mark }: { code: string; language: string | null; mark?: number }) {
  const project = useContext(RunIn);
  const html = highlight(code, language);
  const markRef = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (mark !== undefined) markRef.current?.scrollIntoView?.({ block: "center" });
  }, [mark]);
  const shown = (
    <pre className={mark === undefined ? undefined : "code-marked"}>
      {mark !== undefined && (
        <span ref={markRef} className="code-mark" aria-label={`Line ${mark}`} style={{ "--mark-line": String(mark - 1) } as React.CSSProperties} />
      )}
      {html === null ? <code>{code}</code> : <code className="hljs" dangerouslySetInnerHTML={{ __html: html }} />}
    </pre>
  );
  // A plain block runs only when its lines are commands (item 232), which needs PATH's programs.
  const plain = project !== null && isPlainBlock(language);
  const programs = useHive((s) => s.programs);
  const loadPrograms = useHive((s) => s.loadPrograms);
  const lines = plain ? linesOf(code) : null;
  const missed = lines !== null && programs !== null && missesProgram(lines, programs);
  useEffect(() => {
    if (plain && (programs === null || missed)) loadPrograms(missed);
  }, [plain, programs, missed, loadPrograms]);
  const runs = isShellBlock(language) || (lines !== null && programs !== null && plainBlockRuns(lines, programs));
  if (project === null || !runs) {
    return (
      <div className="code-block">
        <div className="code-head">
          <span className="mono">{language ?? "text"}</span>
          <CopyButton text={code} className="code-copy" />
        </div>
        {shown}
      </div>
    );
  }
  return <ShellBlock project={project} code={code} language={language} shown={shown} />;
}

/**
 * A reply's shell block (item 152): each line that holds a command has a Run, which types it and
 * leaves Enter to the user, since the text is the model's and has been through none of the CLI's
 * permission rules. The block's Run asks first, listing exactly the lines, and that answer is the
 * user's Enter for each of them: a line break in what is typed runs what comes before it.
 */
function ShellBlock({
  project,
  code,
  language,
  shown,
}: {
  project: string;
  code: string;
  language: string | null;
  shown: React.ReactNode;
}) {
  const runCommand = useHive((s) => s.runCommand);
  const [asking, setAsking] = useState(false);
  const lines = linesOf(code);
  const whole = blockRuns(lines);
  return (
    <div className="code-block">
      <div className="code-head">
        <span className="mono">{language ?? "text"}</span>
        <span className="code-actions">
          {whole && (
            <Tip text="Run every line in the project's terminal. It asks first">
              <button type="button" className="code-copy" aria-expanded={asking} onClick={() => setAsking(!asking)}>
                Run all
              </button>
            </Tip>
          )}
          <CopyButton text={code} className="code-copy" />
        </span>
      </div>
      {asking && (
        <div className="code-confirm" role="group" aria-label="Run every line">
          <p>
            These lines run in the project's terminal, one after another, as if you pressed Enter on each. They came
            from the reply, and none of the CLI's permission rules have checked them.
          </p>
          <pre className="mono">{lines.join("\n")}</pre>
          <div className="card-actions">
            <button type="button" className="button" onClick={() => setAsking(false)}>
              Cancel
            </button>
            <button
              type="button"
              className="button accent"
              onClick={() => {
                setAsking(false);
                runCommand(project, lines.join("\r"), true);
              }}
            >
              Run {lines.length} lines
            </button>
          </div>
        </div>
      )}
      <div className="code-body">
        <div className="code-runs">
          {lines.map((line, i) =>
            lineRuns(line) ? (
              <button
                key={i}
                type="button"
                className="code-run"
                aria-label={`Type in the terminal: ${line.trim()}`}
                onClick={() => runCommand(project, line.trim(), false)}
              >
                Run
              </button>
            ) : (
              <span key={i} className="code-run-none" />
            ),
          )}
        </div>
        {shown}
      </div>
    </div>
  );
}

/**
 * A plain click: the browser, or the preview pane when the settings page says so (Phase 7b.6); a
 * published artifact's link opens in the preview whatever the page says (Phase 7b.10).
 */
function open(href: string | undefined) {
  if (href) useHive.getState().followLink(href);
}

/** A right click: the link's menu, where the pointer is, in place of WebView2's own. */
function menu(href: string | undefined, e: MouseEvent) {
  if (!href) return;
  e.preventDefault();
  // Its own, not also the reply's around it (7b.45 review finding 1).
  e.stopPropagation();
  useHive.getState().openLinkMenu(href, e.clientX, e.clientY);
}

const components: Components = {
  pre({ node }) {
    const code = node?.children.find((c): c is Element => c.type === "element" && c.tagName === "code");
    if (!code) return null;
    const className = Array.isArray(code.properties.className)
      ? code.properties.className.join(" ")
      : String(code.properties.className ?? "");
    return <CodeBlock code={textOf(code.children).replace(/\n$/, "")} language={languageOf(className)} />;
  },
  a({ href, children }) {
    // Hive's own: a session in Hive, named, with no browser menu (item 244).
    if (href !== undefined && isHiveLink(href)) {
      return (
        <a
          href={href}
          className="hive-link"
          title="Open this session in Hive"
          onClick={(e) => {
            e.preventDefault();
            open(href);
          }}
        >
          <HiveLinkText href={href} />
        </a>
      );
    }
    return (
      <a
        href={href}
        title={href}
        onClick={(e) => {
          e.preventDefault();
          open(href);
        }}
        onContextMenu={(e) => menu(href, e)}
      >
        {children}
      </a>
    );
  },
  img({ src, alt }) {
    const href = typeof src === "string" ? src : undefined;
    return (
      <a
        href={href}
        title={href}
        onClick={(e) => {
          e.preventDefault();
          open(href);
        }}
        onContextMenu={(e) => menu(href, e)}
      >
        {alt || href || "image"}
      </a>
    );
  },
};

const plugins = [remarkGfm, remarkHiveLinks];

/** How many texts' parses are kept: about 300 replies, the rows of many visits' windows. */
export const PARSED_KEPT = 300;

/**
 * Each text's parse, the least recently drawn first. A switch draws a session's rows anew, and
 * `memo` keeps a parse only while its row stays drawn: parsing them again was most of entering a
 * session at the user's screen size, 6.5 ms at p50 and 12.7 ms at p90, over the switch's budget
 * (the 7b.20 close's launch bench). What a parse gives is React elements, which hold no state and
 * may be drawn again; `RunIn` is read as they are drawn, so one parse serves any `runIn`. Only a
 * finished reply's text is kept (`kept`): text still streaming, a draft's preview and a whole file
 * change or run long, and would push the replies out.
 */
const parsed = new Map<string, ReactElement>();

function parsedOf(text: string): ReactElement {
  const kept = parsed.get(text);
  if (kept) {
    parsed.delete(text);
    parsed.set(text, kept);
    return kept;
  }
  const made = parseMarkdown({ children: text, remarkPlugins: plugins, components, urlTransform });
  parsed.set(text, made);
  if (parsed.size > PARSED_KEPT) parsed.delete(parsed.keys().next().value!);
  return made;
}

/**
 * One text block; parsed again only when its text changes, and a `kept` one (a finished reply's)
 * once for each text (`parsedOf`). `runIn`, a finished reply's project, gives its shell blocks
 * Run; text still being written has none, since a line may not be whole yet.
 */
export const Markdown = memo(function Markdown({
  text,
  runIn = null,
  kept = false,
  marks,
  frontMatter = false,
}: {
  text: string;
  runIn?: string | null;
  kept?: boolean;
  /**
   * A file's text, a skill's or an agent's, which may open with front matter: shown as its text.
   * A chat reply never is, so one opening with a rule and a `Word:` line stays Markdown (7b.21
   * review finding 8).
   */
  frontMatter?: boolean;
  /** Runs of `text` to mark as changed (item 199), by offset; never with `kept`. */
  marks?: readonly Range[];
}) {
  // Front matter (a skill's or an agent's) shows as its text: Markdown would read its closing
  // `---` under the lines before it as a heading's underline (the user's check of item 200).
  const head = frontMatter ? frontMatterLength(text) : 0;
  const body = head > 0 ? text.slice(head) : text;
  const bodyMarks = marks?.flatMap(([s, e]) => (e <= head ? [] : [[Math.max(s, head) - head, e - head] as const]));
  let parsed: ReactElement;
  if (kept && head === 0) parsed = parsedOf(text);
  else if (bodyMarks && bodyMarks.length > 0) parsed = parseMarkdown({ children: body, remarkPlugins: plugins, rehypePlugins: [[markRuns, { text: body, marks: bodyMarks }]], components, urlTransform });
  else parsed = parseMarkdown({ children: body, remarkPlugins: plugins, components, urlTransform });
  return (
    <div className="markdown">
      {head > 0 && <FrontMatter text={text.slice(0, head).replace(/\n+$/, "")} marks={marks ?? []} />}
      <RunIn.Provider value={runIn}>{parsed}</RunIn.Provider>
    </div>
  );
});

/**
 * How many characters of `text` its front matter takes, the line break after it included: a first
 * line `---`, lines of `key: value` (or their continuations), and a closing `---`; 0 when none.
 */
export function frontMatterLength(text: string): number {
  if (!text.startsWith("---\n") && !text.startsWith("---\r\n")) return 0;
  const lines = text.split("\n");
  if (!/^[A-Za-z_][\w-]*\s*:/.test(lines[1] ?? "")) return 0;
  let at = lines[0]!.length + 1;
  for (let i = 1; i < lines.length; i++) {
    const line = lines[i]!;
    if (line.replace(/\r$/, "") === "---") return Math.min(text.length, at + line.length + 1);
    at += line.length + 1;
  }
  return 0;
}

/** Front matter as written, the changed runs in it marked. */
function FrontMatter({ text, marks }: { text: string; marks: readonly Range[] }) {
  const parts: ReactElement[] = [];
  let at = 0;
  for (const [s, e] of marks) {
    if (s >= text.length) break;
    const from = Math.max(s, at);
    const to = Math.min(e, text.length);
    if (to <= from) continue;
    if (from > at) parts.push(<span key={`t${at}`}>{text.slice(at, from)}</span>);
    parts.push(
      <mark key={`m${from}`} className="diff-word">
        {text.slice(from, to)}
      </mark>,
    );
    at = to;
  }
  if (at < text.length) parts.push(<span key={`t${at}`}>{text.slice(at)}</span>);
  return <pre className="front-matter mono">{parts}</pre>;
}

/** A run of a Markdown text, from its first character's offset to past its last. */
type Range = readonly [number, number];

const overlaps = (marks: readonly Range[], start: number, end: number) => marks.some(([s, e]) => s < end && e > start);

const mark = (children: ElementContent[]): Element => ({ type: "element", tagName: "mark", properties: { className: ["diff-word"] }, children });

/**
 * Marks the changed runs of a paragraph inside its rendered tree (item 199), by the source offsets
 * each text node keeps: a text node read as written is split at the runs' edges, so a mark never
 * crosses an emphasis or a link's edge; one that differs from its source (an escape, an entity) is
 * marked whole when a run touches it. A changed inline code span is marked whole; a fenced block's
 * text keeps no offsets and is left as it is, its row marked whole.
 */
function markRuns({ text, marks }: { text: string; marks: readonly Range[] }) {
  const inline = (node: Element) => node.tagName === "code";
  const walk = (parent: { children: (ElementContent | Root["children"][number])[] }, inPre: boolean) => {
    const out: typeof parent.children = [];
    for (const child of parent.children) {
      const start = child.position?.start.offset;
      const end = child.position?.end.offset;
      if (child.type === "element") {
        if (inline(child) && !inPre && start !== undefined && end !== undefined && overlaps(marks, start, end)) {
          out.push(mark([child]));
          continue;
        }
        walk(child, inPre || child.tagName === "pre");
        out.push(child);
      } else if (child.type === "text" && !inPre && start !== undefined && end !== undefined && overlaps(marks, start, end)) {
        if (text.slice(start, end) !== child.value) {
          out.push(mark([child]));
          continue;
        }
        let at = start;
        for (const [s, e] of marks) {
          if (e <= start || s >= end) continue;
          const from = Math.max(s, start);
          const to = Math.min(e, end);
          if (from > at) out.push({ type: "text", value: text.slice(at, from) });
          out.push(mark([{ type: "text", value: text.slice(from, to) }]));
          at = to;
        }
        if (at < end) out.push({ type: "text", value: text.slice(at, end) });
      } else {
        out.push(child);
      }
    }
    parent.children = out;
  };
  return (tree: Root) => walk(tree, false);
}
