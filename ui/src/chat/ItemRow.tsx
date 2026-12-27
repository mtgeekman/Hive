// One row of the chat: a prompt bubble, a reply (markdown, thinking, tool rows), a slash command,
// a compaction, a notice, a subagent's report whose call is not read, or a line Hive could not
// read. Rows are memoized on their item, so
// scrolling and fetching more rows re-render only rows whose item changed.

import type { Part } from "./folds";
import { copyText, openRowMenu } from "./RowMenu";
import { AgyImages } from "./AgyImages";
import { memo, useState } from "react";
import type { AttachmentRef, Item, Preview, ReplyBlock, ToolCall } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { isChat } from "../chats";
import { type HiveStore, rowKey, sourceKey, useHive } from "../store";
import { imageLabel, Thumbnail } from "./Images";
import { Markdown } from "./Markdown";
import { RowTime } from "./RowTime";
import { ReplyMenu } from "./ChatHandoff";
import { HandbackRow, ToolRow } from "./ToolRow";
import { utf8Bytes } from "./whole";

/** `from` and `to`: the blocks of a reply split by folding (7b.51); all of them without. */
type Props = { session: string; item: Item; root: string | null } & Partial<Part>;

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

/**
 * The project whose terminal a reply's shell blocks run in: the session view's, and none for a
 * chat, which has no terminal dock, so its Run buttons ran nothing (7b.42).
 */
export function runsIn(s: Pick<HiveStore, "view" | "overview">): string | null {
  return s.view.kind === "session" && !isChat(s.overview, s.view.project) ? s.view.project : null;
}

function Block({ session, itemId, index, block, root }: { session: string; itemId: string; index: number; block: ReplyBlock; root: string | null }) {
  const project = useHive(runsIn);
  switch (block.kind) {
    case "text":
      // An Antigravity reply shows the images agy made for its session (7b.38).
      return itemId.startsWith("agy:") ? (
        <>
          <Markdown text={block.text} runIn={project} kept />
          <AgyImages session={session} text={block.text} />
        </>
      ) : (
        <Markdown text={block.text} runIn={project} kept />
      );
    case "thinking":
      return <Thinking session={session} id={`${itemId}#${index}`} text={block.text} />;
    case "tool":
      // Its own menu (7b.45, t550): Open as the row's Open does, and its input.
      return (
        <div
          className="row-menu-area"
          onContextMenu={(e) => {
            const open = e.currentTarget.querySelector<HTMLButtonElement>(".tool-open");
            openRowMenu(e, "Tool call", [
              ...(open ? [{ label: "Open", act: () => open.click() }] : []),
              { label: "Copy input", act: () => void copyInput(session, block) },
            ]);
          }}
        >
          <ToolRow session={session} call={block} root={root} />
        </div>
      );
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

/**
 * A text sent as an attachment, by its name; a click shows the text, read from the transcript then,
 * so a long paste can still be read back (item 172).
 */
function TextDocument({ session, document }: { session: string; document: AttachmentRef }) {
  const [text, setText] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  const toggle = () => {
    setOpen(!open);
    if (open || text !== null) return;
    ipc()
      .payload(session, document.source)
      .then(
        (read) => setText(read.kind === "text" ? read.text : "The transcript holds no text there."),
        (e: unknown) => setText(`Hive could not read it: ${errorText(e)}`),
      );
  };
  return (
    <>
      <button type="button" className="attachment" aria-expanded={open} onClick={toggle}>
        {document.title ?? "Document"}
      </button>
      {open && <pre className="attachment-whole mono">{text ?? "Reading it…"}</pre>}
    </>
  );
}

/** A prompt's attachments: each image as a thumbnail (Phase 7b.3), each document by its name. */
function Attachments({ session, item }: { session: string; item: Item }) {
  if (item.body.kind !== "prompt") return null;
  const images = item.body.attachments.filter((a) => a.kind === "image");
  return (
    <div className="attachments">
      {item.body.attachments.map((a, i) =>
        a.kind === "image" ? (
          <Thumbnail key={i} session={session} image={a} label={imageLabel(a, images.indexOf(a), images.length)} />
        ) : a.mediaType === "text/plain" ? (
          <TextDocument key={i} session={session} document={a} />
        ) : (
          <span key={i} className="attachment">
            {a.title ?? "Document"}
          </span>
        ),
      )}
    </div>
  );
}

/** The key a message of Hive's is opened under: the id it was sent with, so one on its way stays as it was. */
export const hiveKey = (session: string, id: string) => rowKey(session, `hive:${id}`);

/**
 * A message Hive sent the session, not the user (7b.51, the user's request of 2026-12-26): one line
 * saying what it tells, its text under it once opened.
 */
export function FromHive({ id, session, told, text }: { id: string; session: string; told: string; text: string }) {
  const key = hiveKey(session, id);
  const open = useHive((s) => s.expanded[key] ?? false);
  const setExpanded = useHive((s) => s.setExpanded);
  return (
    <>
      <button type="button" className="from-hive-head" aria-expanded={open} title={told} onClick={() => setExpanded(key, !open)}>
        <span className="jump-message-hive">Hive</span>
        <span className="from-hive-line">{told}</span>
      </button>
      {open && <div className="prompt-text">{text}</div>}
    </>
  );
}

export const ItemRow = memo(function ItemRow({ session, item, root, from = 0, to = Infinity }: Props) {
  const body = item.body;
  switch (body.kind) {
    case "prompt":
      return (
        <div className="prompt">
          <RowTime time={item.time} />
          <div className={`prompt-bubble${body.told ? " from-hive" : ""}`} onContextMenu={(e) => openRowMenu(e, "Message", [{ label: "Copy", act: () => copyText(body.text) }])}>
            {body.queued && !body.told && <div className="prompt-note">Sent while Claude was working</div>}
            {body.told ? (
              <FromHive session={session} id={body.source ?? item.id} told={body.told} text={body.text} />
            ) : (
              <div className="prompt-text">{body.text}</div>
            )}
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
          <div
            className="reply-body"
            onContextMenu={(e) => {
              // A reply's text, as shown or as its Markdown (7b.45, t550); a tool row has its own.
              const shown = [...e.currentTarget.querySelectorAll(".markdown")].map((m) => m.textContent ?? "").join("\n\n");
              const source = body.blocks.slice(from, to).flatMap((b) => (b.kind === "text" ? [b.text] : [])).join("\n\n");
              openRowMenu(e, "Reply", [
                { label: "Copy", act: () => copyText(shown) },
                { label: "Copy as Markdown", act: () => copyText(source) },
              ]);
            }}
          >
            {/* A chat's reply goes on to a project from here (7b.40). */}
            {(from === 0 || body.blocks[from]?.kind === "text") && <ReplyMenu session={session} item={item} />}
            {/* A tool call says its own, so a reply that opens with one needs no other. */}
            {body.blocks[from]?.kind !== "tool" && <RowTime time={item.time} />}
            {body.apiError !== null && <div className="note-row failed">API error: {body.apiError}</div>}
            {body.blocks.map((block, i) =>
              i < from || i >= to ? null : <Block key={i} session={session} itemId={item.id} index={i} block={block} root={root} />,
            )}
          </div>
        </div>
      );
    case "command":
      return (
        <div className="note-row command">
          <span className="mono">
            {body.name} {body.args}
          </span>
          {body.output && <CommandOutput session={session} preview={body.output} failed={false} />}
          {body.errors && <CommandOutput session={session} preview={body.errors} failed={true} />}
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
    case "background":
      // Only inside an earlier attempt: elsewhere a run of them is one row (see `rows`).
      return <BackgroundRow session={session} id={`background:${item.id}`} items={[item]} />;
    case "unreadable":
      return (
        <div className="note-row failed">
          A line Hive could not read ({body.len} bytes at offset {item.pos}): {body.reason}
        </div>
      );
  }
});

/** Messages of the parent session's the CLI copied into a subagent's transcript, closed until asked for. */
export function BackgroundRow({ session, id, items }: { session: string; id: string; items: Item[] }) {
  const key = rowKey(session, id);
  const open = useHive((s) => s.expanded[key] ?? false);
  const setExpanded = useHive((s) => s.setExpanded);
  return (
    <div className="background">
      <button type="button" className="background-head" aria-expanded={open} onClick={() => setExpanded(key, !open)}>
        Background from the parent session ({items.length} {items.length === 1 ? "message" : "messages"})
      </button>
      {open && (
        <div className="background-items">
          {items.map(
            (item) =>
              item.body.kind === "background" && (
                <div key={item.id} className="background-item">
                  <RowTime time={item.time} />
                  <div className="background-text">{item.body.text}</div>
                </div>
              ),
          )}
        </div>
      )}
    </div>
  );
}

/** A command's output, and the whole of it on request when the row holds only its start. */
function CommandOutput({ session, preview, failed }: { session: string; preview: Preview; failed: boolean }) {
  const whole = useHive((s) => s.payloads[sourceKey(session, preview.source)]);
  const loadPayload = useHive((s) => s.loadPayload);
  const text = whole?.state === "done" && whole.value.kind === "text" ? whole.value.text : null;
  const cut = text === null && preview.fullLen > utf8Bytes(preview.text);
  return (
    <>
      <pre className={`command-output${failed ? " failed" : ""}`}>{text ?? preview.text}</pre>
      {cut && (
        <button type="button" className="tool-more" disabled={whole?.state === "loading"} onClick={() => loadPayload(session, preview.source)}>
          {whole?.state === "loading" ? "Reading it\u2026" : `Show all of it (${preview.fullLen.toLocaleString()} bytes)`}
        </button>
      )}
      {whole?.state === "failed" && <div className="tool-error">{whole.error}</div>}
    </>
  );
}

function Compaction({ session, item }: { session: string; item: Item }) {
  const key = rowKey(session, item.id);
  const open = useHive((s) => s.expanded[key] ?? false);
  const setExpanded = useHive((s) => s.setExpanded);
  // One Hive made by itself (7b.47, t721): this run's from the live state, earlier ones as Settings
  // keeps them. Its tag stands for the CLI's "manual", which a /compact of Hive's also reads as.
  const idle = useHive((s) => s.live[session]?.autoCompacted?.[item.id] ?? s.settings?.autoCompactions[session]?.[item.id] ?? null);
  if (item.body.kind !== "compaction") return null;
  const { trigger, summary } = item.body;
  const tag = idle !== null ? `automatic, after ${idle} minutes idle` : trigger;
  return (
    <div className="compaction">
      <button type="button" className="compaction-head" aria-expanded={open} onClick={() => setExpanded(key, !open)}>
        Conversation compacted{tag ? ` (${tag})` : ""}
      </button>
      {open && summary && <Markdown text={summary} />}
    </div>
  );
}

/** A call's whole input, read from the transcript when the row holds only its start. */
async function copyInput(session: string, call: ToolCall): Promise<void> {
  const whole = new TextEncoder().encode(call.input.text).length >= call.input.fullLen;
  if (whole) return copyText(call.input.text);
  try {
    const read = await ipc().payload(session, call.input.source);
    copyText(read.kind === "text" ? read.text : call.input.text);
  } catch {
    copyText(call.input.text);
  }
}
