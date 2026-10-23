// One row of the chat: a prompt bubble, a reply (markdown, thinking, tool rows), a slash command,
// a compaction, a notice, a subagent's report whose call is not read, or a line Hive could not
// read. Rows are memoized on their item, so
// scrolling and fetching more rows re-render only rows whose item changed.

import { memo } from "react";
import type { Item, ReplyBlock } from "../generated/core";
import { rowKey, sourceKey, useHive } from "../store";
import { Markdown } from "./Markdown";
import { HandbackRow, ToolRow } from "./ToolRow";

type Props = { session: string; item: Item; root: string | null };

function Thinking({ session, id, text }: { session: string; id: string; text: string }) {
  const key = rowKey(session, id);
  const open = useHive((s) => s.expanded[key] ?? false);
  const setExpanded = useHive((s) => s.setExpanded);
  return (
    <div className="thinking">
      <button type="button" className="thinking-head" aria-expanded={open} onClick={() => setExpanded(key, !open)}>
        Thinking
      </button>
      {open && <div className="thinking-text">{text || "The thinking was redacted."}</div>}
    </div>
  );
}

function Block({ session, itemId, index, block, root }: { session: string; itemId: string; index: number; block: ReplyBlock; root: string | null }) {
  switch (block.kind) {
    case "text":
      return <Markdown text={block.text} />;
    case "thinking":
      return <Thinking session={session} id={`${itemId}#${index}`} text={block.text} />;
    case "tool":
      return <ToolRow session={session} call={block} root={root} />;
    case "fallback":
      return (
        <div className="note-row">
          The reply went on with {block.to ?? "another model"}
          {block.from ? ` after ${block.from} could not continue` : ""}.
        </div>
      );
    case "unknown":
      return <div className="note-row">A {block.blockType ?? "content"} block Hive does not show yet.</div>;
  }
}

function Attachments({ session, item }: { session: string; item: Item }) {
  const loadPayload = useHive((s) => s.loadPayload);
  const payloads = useHive((s) => s.payloads);
  if (item.body.kind !== "prompt") return null;
  return (
    <div className="attachments">
      {item.body.attachments.map((a, i) => {
        const fetched = payloads[sourceKey(session, a.source)];
        const image = fetched?.state === "done" && fetched.value.kind === "data" ? fetched.value : null;
        const label = a.title ?? (a.kind === "image" ? `Image${a.mediaType ? ` (${a.mediaType.replace("image/", "")})` : ""}` : "Document");
        return image && a.kind === "image" ? (
          <img
            key={i}
            className="attachment-image"
            alt={label}
            src={`data:${image.mediaType ?? "image/png"};base64,${image.base64}`}
          />
        ) : (
          <button
            key={i}
            type="button"
            className="attachment"
            disabled={a.kind !== "image" || fetched?.state === "loading"}
            onClick={() => loadPayload(session, a.source)}
          >
            {label}
            {fetched?.state === "failed" ? ` · ${fetched.error}` : ""}
          </button>
        );
      })}
    </div>
  );
}

export const ItemRow = memo(function ItemRow({ session, item, root }: Props) {
  const body = item.body;
  switch (body.kind) {
    case "prompt":
      return (
        <div className="prompt">
          <div className="prompt-bubble">
            {body.queued && <div className="prompt-note">Sent while Claude was working</div>}
            <div className="prompt-text">{body.text}</div>
            {body.attachments.length > 0 && <Attachments session={session} item={item} />}
          </div>
        </div>
      );
    case "reply":
      return (
        <div className="reply">
          <span className="reply-hex hex" aria-hidden="true">
            <span className="hex" />
          </span>
          <div className="reply-body">
            {body.apiError !== null && <div className="note-row failed">API error: {body.apiError}</div>}
            {body.blocks.map((block, i) => (
              <Block key={i} session={session} itemId={item.id} index={i} block={block} root={root} />
            ))}
          </div>
        </div>
      );
    case "command":
      return (
        <div className="note-row command">
          <span className="mono">
            {body.name} {body.args}
          </span>
          {body.output && <pre className="command-output">{body.output.text}</pre>}
        </div>
      );
    case "compaction":
      return <Compaction session={session} item={item} />;
    case "notice":
      if (body.subtype === "interrupt") {
        return <div className="note-row">You stopped this turn{body.text.endsWith("tool use") ? " during a tool call" : ""}.</div>;
      }
      return (
        <div className={`note-row${body.level === "error" ? " failed" : ""}`}>
          {body.subtype === "task" ? "Background task: " : ""}
          {body.text}
          {body.count > 1 ? ` (${body.count} times)` : ""}
        </div>
      );
    case "handback":
      // One whose call is read has no row of its own (see `rows`); its call's row shows it.
      return <HandbackRow session={session} id={item.id} name={body.name} report={body.report} />;
    case "unreadable":
      return (
        <div className="note-row failed">
          A line Hive could not read ({body.len} bytes at offset {item.pos}): {body.reason}
        </div>
      );
  }
});

function Compaction({ session, item }: { session: string; item: Item }) {
  const key = rowKey(session, item.id);
  const open = useHive((s) => s.expanded[key] ?? false);
  const setExpanded = useHive((s) => s.setExpanded);
  if (item.body.kind !== "compaction") return null;
  const { trigger, summary } = item.body;
  return (
    <div className="compaction">
      <button type="button" className="compaction-head" aria-expanded={open} onClick={() => setExpanded(key, !open)}>
        Conversation compacted{trigger ? ` (${trigger})` : ""}
      </button>
      {open && summary && <Markdown text={summary} />}
    </div>
  );
}
