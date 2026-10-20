// The rows a live session shows before the transcript has them: a message on its way, the reply
// being written (its text as it streams), and a permission card (the canvas's Deny / Allow once /
// Always allow).

import { memo } from "react";
import { useNow } from "../clock";
import type { OverlayBlock, PermissionCard, SentPrompt } from "../generated/core";
import { useHive } from "../store";
import { cardSubject, cardTitle, waited } from "./live";
import { Markdown } from "./Markdown";

export function SentRow({ prompt }: { prompt: SentPrompt }) {
  return (
    <div className="prompt sent">
      <div className="prompt-bubble">
        {prompt.joinedTurn && <div className="prompt-note">Sent while Claude was working</div>}
        <div className="prompt-text">{prompt.text}</div>
        {prompt.attachments > 0 && (
          <div className="prompt-note">
            {prompt.attachments} {prompt.attachments === 1 ? "attachment" : "attachments"}
          </div>
        )}
        <div className="prompt-note sending">Sending…</div>
      </div>
    </div>
  );
}

/** One block of the reply being written; only its own text re-parses as it grows. */
const StreamingBlock = memo(function StreamingBlock({ block }: { block: OverlayBlock }) {
  switch (block.kind) {
    case "text":
      return <Markdown text={block.text} />;
    case "thinking":
      return <div className="note-row thinking-live">Thinking…</div>;
    default:
      return <div className="note-row">Calling {block.tool ?? "a tool"}…</div>;
  }
});

export function StreamingRow({ blocks }: { blocks: OverlayBlock[] }) {
  return (
    <div className="reply streaming" aria-live="polite" aria-busy="true">
      <span className="reply-hex hex" aria-hidden="true">
        <span className="hex" />
      </span>
      <div className="reply-body">
        {blocks.map((block) => (
          <StreamingBlock key={block.index} block={block} />
        ))}
      </div>
    </div>
  );
}

export function CardRow({ session, card }: { session: string; card: PermissionCard }) {
  const answer = useHive((s) => s.answer);
  const now = useNow();
  const subject = cardSubject(card.input);
  return (
    <section className="permission-card" aria-label={cardTitle(card.tool)}>
      <div className="card-head">
        <span className="card-title">{cardTitle(card.tool)}</span>
        <span className="card-waited mono">{waited(card.sinceMs, now)}</span>
      </div>
      <pre className="card-subject mono">{subject}</pre>
      {card.description && <div className="card-description">{card.description}</div>}
      <div className="card-why mono">
        {card.title ?? card.tool} · not covered by your allow rules
        {card.blockedPath ? ` · ${card.blockedPath}` : ""}
      </div>
      <div className="card-actions">
        <button type="button" className="button" onClick={() => answer(session, card.requestId, { kind: "deny", message: null })}>
          Deny
        </button>
        <button type="button" className="button" onClick={() => answer(session, card.requestId, { kind: "allow" })}>
          Allow once
        </button>
        {card.rule && (
          <button type="button" className="button accent" onClick={() => answer(session, card.requestId, { kind: "always" })}>
            Always allow <span className="mono">{card.rule}</span>
          </button>
        )}
      </div>
    </section>
  );
}
