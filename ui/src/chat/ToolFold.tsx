// A run of tool calls as one line, and the switch by the message box that folds them (7b.51, the
// user's request of 2026-12-26). The rules are `folds.ts`.

import { Tip } from "../chrome/Tip";
import { rowKey, useHive } from "../store";
import { foldLine, foldsIn } from "./folds";
import type { Row } from "./rows";
import { RowTime } from "./RowTime";

export function FoldRow({ session, line }: { session: string; line: Extract<Row, { kind: "fold" }> }) {
  const setExpanded = useHive((s) => s.setExpanded);
  const { names, failed, files } = foldLine(line.calls);
  return (
    <div className="tool-fold">
      <button type="button" className="tool-fold-head" aria-expanded={line.open} onClick={() => setExpanded(rowKey(session, line.id), !line.open)}>
        <span className="tool-fold-count">{line.calls.length} tool calls</span>
        <span className="tool-fold-names">{names}</span>
        {files > 0 && <span className="tool-meta">{files === 1 ? "1 file changed" : `${files} files changed`}</span>}
        {failed > 0 && <span className="tool-failed mono">{failed} failed</span>}
      </button>
      <RowTime time={line.calls[0]!.time} />
    </div>
  );
}

export function FoldSwitch({ session }: { session: string }) {
  const project = useHive((s) => (s.view.kind === "session" ? s.view.project : null));
  const on = useHive((s) => foldsIn(s.settings, project, session));
  const setToolFolds = useHive((s) => s.setToolFolds);
  if (project === null) return null;
  return (
    <Tip text={on ? "Runs of tool calls fold to one line in this session. Click to show every call" : "Fold runs of tool calls to one line in this session"}>
      <button type="button" className="button bare fold-switch" aria-pressed={on} onClick={() => setToolFolds(project, session, !on)}>
        Fold tools
      </button>
    </Tip>
  );
}
