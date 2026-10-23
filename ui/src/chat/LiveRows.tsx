// The rows a live session shows before the transcript has them: a message on its way, the reply
// being written (its text as it streams), a permission card (the canvas's Deny / Allow once /
// Always allow), and AskUserQuestion's question card (Phase 7b.1).

import { memo, useState } from "react";
import { useNow } from "../clock";
import type { OverlayBlock, PermissionCard, SentPrompt } from "../generated/core";
import { useHive } from "../store";
import { answerText, cardSubject, cardTitle, NOTHING_PICKED, type Picked, pick, typeOther, waited } from "./live";
import { Markdown } from "./Markdown";

/** What Skip tells the model: a question card is skipped with a deny carrying this. */
export const SKIPPED = "The user chose not to answer these questions.";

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

/**
 * AskUserQuestion's card: each question with its options (one, or any for a multiSelect
 * question) and an answer of the user's own; Submit sends the answers, Skip declines.
 */
function QuestionCard({ session, card }: { session: string; card: PermissionCard }) {
  const answer = useHive((s) => s.answer);
  const now = useNow();
  const [picked, setPicked] = useState<Picked[]>(() => card.questions.map(() => NOTHING_PICKED));
  const answers = card.questions.map((q, i) => answerText(q, picked[i] ?? NOTHING_PICKED));
  const ready = answers.every((a) => a !== null);
  const update = (i: number, next: Picked) => setPicked((all) => all.map((p, j) => (j === i ? next : p)));
  const submit = () => {
    const sent: Record<string, string> = {};
    card.questions.forEach((q, i) => {
      sent[q.question] = answers[i]!;
    });
    answer(session, card.requestId, { kind: "answers", answers: sent });
  };
  const count = card.questions.length;
  return (
    <section className="permission-card question-card" aria-label="Claude asks you">
      <div className="card-head">
        <span className="card-title">{count === 1 ? "Claude asks you" : `Claude asks you ${count} questions`}</span>
        <span className="card-waited mono">{waited(card.sinceMs, now)}</span>
      </div>
      {card.questions.map((q, i) => {
        const p = picked[i] ?? NOTHING_PICKED;
        const type = q.multiSelect ? "checkbox" : "radio";
        const name = `${card.requestId}-${i}`;
        return (
          <fieldset key={name} className="question">
            <legend>
              {q.header && <span className="question-header mono">{q.header}</span>}
              <span className="question-text">{q.question}</span>
              {q.multiSelect && <span className="question-hint">choose any</span>}
            </legend>
            {q.options.map((o) => (
              <label key={o.label} className="question-option">
                <input type={type} name={name} checked={p.labels.includes(o.label)} onChange={() => update(i, pick(q, p, o.label))} />
                <span className="option-label">{o.label}</span>
                {o.description && <span className="option-description">{o.description}</span>}
              </label>
            ))}
            <div className="question-option other">
              <input type={type} name={name} aria-label="Other" checked={p.other !== null} onChange={() => update(i, pick(q, p, null))} />
              <input
                type="text"
                className="question-other"
                placeholder="Other: your own answer"
                aria-label={`Your own answer to ${q.question}`}
                value={p.other ?? ""}
                onChange={(e) => update(i, typeOther(q, p, e.target.value))}
              />
            </div>
          </fieldset>
        );
      })}
      <div className="card-actions">
        <button type="button" className="button" onClick={() => answer(session, card.requestId, { kind: "deny", message: SKIPPED })}>
          Skip
        </button>
        <button type="button" className="button accent" disabled={!ready} onClick={submit}>
          Submit
        </button>
      </div>
    </section>
  );
}

export function CardRow({ session, card }: { session: string; card: PermissionCard }) {
  if (card.questions.length > 0) return <QuestionCard session={session} card={card} />;
  return <PermissionRow session={session} card={card} />;
}

function PermissionRow({ session, card }: { session: string; card: PermissionCard }) {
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
