// The editors' unsaved text against the file as Hive last read or saved it (item 200), beside the
// CLAUDE.md editor and the skills editor: the proposal card's diff, Formatted and Raw with the
// changed words marked, kept up to date a moment after typing stops.

import { useEffect, useState } from "react";
import { ProposalDiff } from "../chat/ProposalDiff";

/** How long after the last change the diff catches up. */
export const DIFF_SETTLE_MS = 300;

const LABELS = { before: "On disk", after: "Unsaved" };

/** `value` once it has stood still for `ms`; the first value at once. */
export function useSettled<T>(value: T, ms: number): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), ms);
    return () => clearTimeout(timer);
  }, [value, ms]);
  return settled;
}

/**
 * The diff beside an editor: `saved`, the file as Hive last read or saved it (the text Save checks
 * the file against, so nothing reads the disk per keystroke), against `draft`. `markdown` opens it
 * formatted, as a card does.
 */
export function DraftDiff({ saved, draft, markdown }: { saved: string; draft: string; markdown: boolean }) {
  const shown = useSettled(draft, DIFF_SETTLE_MS);
  return (
    <div className="draft-diff" aria-label="Unsaved changes against the file">
      {shown === saved ? <p className="notes-empty">No unsaved changes.</p> : <ProposalDiff before={saved} after={shown} markdown={markdown} labels={LABELS} />}
    </div>
  );
}
