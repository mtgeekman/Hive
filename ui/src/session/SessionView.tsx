import { useLayoutEffect, useRef } from "react";
import { useNow } from "../clock";
import type { Item, ReplyBlock } from "../generated/core";
import { ago } from "../hive/fade";
import { useHive } from "../store";
import { inputLine, rows } from "./rows";
import "./session.css";

function Block({ block }: { block: ReplyBlock }) {
  switch (block.kind) {
    case "text":
      return <div className="text">{block.text}</div>;
    case "thinking":
      return (
        <details className="thinking">
          <summary>Thinking</summary>
          <div className="text">{block.text || "(redacted)"}</div>
        </details>
      );
    case "tool": {
      const result = block.result;
      const state = result === null ? "no result" : result.isError ? "error" : "done";
      return (
        <div className={`tool ${result?.isError ? "failed" : ""}`}>
          <span className="tool-name">{block.name}</span>
          <span className="tool-input">{inputLine(block.input.text)}</span>
          <span className="tool-state">{state}</span>
        </div>
      );
    }
    case "unknown":
      return <div className="muted">A {block.blockType ?? "content"} block Hive does not show yet.</div>;
  }
}

function ItemRow({ item }: { item: Item }) {
  const body = item.body;
  switch (body.kind) {
    case "prompt":
      return (
        <div className="row prompt">
          <div className="who">You{body.queued ? " (queued)" : ""}</div>
          <div className="text">{body.text}</div>
          {body.attachments.length > 0 && (
            <div className="muted">
              {body.attachments.length} {body.attachments.length === 1 ? "attachment" : "attachments"}
            </div>
          )}
        </div>
      );
    case "reply":
      return (
        <div className="row reply">
          <div className="who">Claude{body.model ? <span className="mono"> {body.model}</span> : null}</div>
          {body.apiError !== null && <div className="notice-text">API error: {body.apiError}</div>}
          {body.blocks.map((block, i) => (
            <Block key={i} block={block} />
          ))}
        </div>
      );
    case "command":
      return (
        <div className="row command">
          <span className="mono">
            {body.name} {body.args}
          </span>
          {body.output && <div className="text muted">{body.output.text}</div>}
        </div>
      );
    case "compaction":
      return (
        <details className="row compaction">
          <summary>Conversation compacted{body.trigger ? ` (${body.trigger})` : ""}</summary>
          {body.summary && <div className="text">{body.summary}</div>}
        </details>
      );
    case "notice":
      return (
        <div className={`row notice ${body.level === "error" ? "failed" : ""}`}>
          <span className="mono">{body.subtype}</span> {body.text}
        </div>
      );
    case "unreadable":
      return (
        <div className="row notice failed">
          A line Hive could not read ({body.len} bytes at offset {item.pos}): {body.reason}
        </div>
      );
  }
}

/** One session's conversation as plain rows, newest at the bottom; Phase 5 renders it properly. */
export function SessionView() {
  const view = useHive((s) => s.view);
  const overview = useHive((s) => s.overview);
  const sessions = useHive((s) => s.sessions);
  const openSession = useHive((s) => s.openSession);
  const earlier = useHive((s) => s.earlier);
  const back = useHive((s) => s.back);
  const now = useNow();
  const scroller = useRef<HTMLDivElement>(null);
  const anchor = useRef<{ session: string; first: string | null; height: number } | null>(null);

  const session = view.kind === "session" ? view.session : null;
  const project = view.kind === "session" ? overview?.tiles.find((t) => t.key === view.project) : undefined;
  const state = session ? sessions[session] : undefined;
  const first = state?.items[0]?.id ?? null;

  // Newest at the bottom on open; an earlier page keeps the rows in view where they were.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || !session) return;
    const before = anchor.current;
    if (before && before.session === session && before.first !== first && before.first !== null) {
      el.scrollTop += el.scrollHeight - before.height;
    } else if (!before || before.session !== session || before.first === null) {
      el.scrollTop = el.scrollHeight;
    }
    anchor.current = { session, first, height: el.scrollHeight };
  }, [session, first, state?.items.length]);

  if (view.kind !== "session" || !session) return null;
  const summary = project?.sessions.find((s) => s.id === session);

  return (
    <div className="session-view">
      <aside className="session-list" aria-label="Sessions in this project">
        <div className="project">
          <div className="project-name">{project?.name ?? view.project}</div>
          <div className="mono muted">{project?.path ?? view.project}</div>
        </div>
        {project?.sessions.map((s) => (
          <button
            type="button"
            key={s.id}
            className={`session-item${s.id === session ? " current" : ""}`}
            aria-current={s.id === session ? "true" : undefined}
            onClick={() => openSession(view.project, s.id)}
          >
            <span className="label">{s.title ?? s.lastPrompt ?? s.id}</span>
            <span className="when mono">
              {s.live === "busy" ? "running" : s.live === "idle" ? "live" : ago(s.modifiedMs, now)}
            </span>
          </button>
        ))}
      </aside>
      <section className="transcript" aria-label="Conversation">
        <div className="transcript-head">
          <button type="button" className="button" onClick={back}>
            Back to the hive <kbd>Esc</kbd>
          </button>
          <span className="title">{summary?.title ?? summary?.lastPrompt ?? session}</span>
          <span className="badge">Read only</span>
        </div>
        <div className="rows" ref={scroller}>
          {state?.error && <div className="row notice failed">{state.error}</div>}
          {state && state.more && (
            <button
              type="button"
              className="button earlier"
              disabled={state.loading}
              onClick={() => void earlier(session)}
            >
              {state.waiting ? "Reading earlier messages…" : "Show earlier messages"}
            </button>
          )}
          {state?.loading && state.items.length === 0 && <p className="muted">Opening…</p>}
          {state &&
            rows(state.items).map((row) =>
              row.kind === "item" ? (
                <ItemRow key={row.item.id} item={row.item} />
              ) : (
                <details key={row.id} className="row abandoned">
                  <summary>
                    Earlier attempt ({row.items.length} {row.items.length === 1 ? "item" : "items"})
                  </summary>
                  {row.items.map((item) => (
                    <ItemRow key={item.id} item={item} />
                  ))}
                </details>
              ),
            )}
        </div>
      </section>
    </div>
  );
}
