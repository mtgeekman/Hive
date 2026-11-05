// A proposed change to a CLAUDE.md or a skill's file on its card (item 188): Now and Proposed side
// by side, changes marked, formatted as Markdown or as the raw text. Long unchanged runs fold away,
// a click from showing.

import { useMemo, useState } from "react";
import { Markdown } from "./Markdown";
import { blocksOf, changedWords, diff, folded, linesOf, type Piece, type Row, rows } from "./diffRows";

/** Unchanged rows kept on each side of a change before the rest fold. */
export const CONTEXT_ROWS = 2;

function Pieces({ pieces }: { pieces: Piece[] }) {
  return (
    <>
      {pieces.map((p, i) =>
        p.changed ? (
          <mark key={i} className="diff-word">
            {p.text}
          </mark>
        ) : (
          <span key={i}>{p.text}</span>
        ),
      )}
    </>
  );
}

type Words = { before: Piece[]; after: Piece[] };

function Cell({ row, side, formatted, words }: { row: Row; side: "before" | "after"; formatted: boolean; words: Words | undefined }) {
  const text = row[side];
  if (text === null) return <div className={`diff-cell ${side} none`} />;
  let body;
  if (formatted) body = <Markdown text={text} />;
  else if (words) body = <Pieces pieces={words[side]} />;
  else body = text || " ";
  return <div className={`diff-cell ${side}${formatted ? " formatted" : " mono"}`}>{body}</div>;
}

function Grid({ before, after, formatted }: { before: string; after: string; formatted: boolean }) {
  const [open, setOpen] = useState<ReadonlySet<number>>(new Set());
  const all = useMemo(() => (formatted ? rows(diff(blocksOf(before), blocksOf(after))) : rows(diff(linesOf(before), linesOf(after)))), [before, after, formatted]);
  // Each changed line's words, worked out once for both sides and kept across renders (7b.20
  // review finding 7).
  const words = useMemo(() => {
    const out = new Map<number, Words>();
    if (formatted) return out;
    all.forEach((row, at) => {
      if (row.kind === "changed") out.set(at, changedWords(row.before!, row.after!));
    });
    return out;
  }, [all, formatted]);
  const unit = formatted ? "paragraph" : "line";
  return (
    <div className="proposal-diff" aria-label={formatted ? "The change, formatted" : "The change, raw"}>
      <div className="diff-row diff-head">
        <div className="diff-cell before">Now</div>
        <div className="diff-cell after">Proposed</div>
      </div>
      {folded(all, CONTEXT_ROWS, open).map((shown) =>
        shown.kind === "fold" ? (
          <button key={`fold:${shown.at}`} type="button" className="diff-fold" onClick={() => setOpen(new Set([...open, shown.at]))}>
            {`Show ${shown.count} unchanged ${unit}${shown.count === 1 ? "" : "s"}`}
          </button>
        ) : (
          <div key={shown.at} className={`diff-row ${shown.row.kind}`} data-kind={shown.row.kind}>
            <Cell row={shown.row} side="before" formatted={formatted} words={words.get(shown.at)} />
            <Cell row={shown.row} side="after" formatted={formatted} words={words.get(shown.at)} />
          </div>
        ),
      )}
    </div>
  );
}

/** The change, opening formatted when the file is Markdown; any other file shows only raw. */
export function ProposalDiff({ before, after, markdown }: { before: string; after: string; markdown: boolean }) {
  const [formatted, setFormatted] = useState(markdown);
  return (
    <>
      {markdown && (
        <div className="proposal-views" role="group" aria-label="Show the change">
          <button type="button" className="button" aria-pressed={formatted} onClick={() => setFormatted(true)}>
            Formatted
          </button>
          <button type="button" className="button" aria-pressed={!formatted} onClick={() => setFormatted(false)}>
            Raw
          </button>
        </div>
      )}
      {/* Keyed by the view, so the folds opened in one do not open rows of the other. */}
      <Grid key={formatted ? "formatted" : "raw"} before={before} after={after} formatted={formatted} />
    </>
  );
}
