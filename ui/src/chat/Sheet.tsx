// The sheet over a session's conversation (Phase 7b.1): a changed file's edits from the session,
// as the chat's own rows show them. Close, or Esc, takes it away; the conversation is under it.

import { useEffect, useState } from "react";
import type { ToolCall } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { type Sheet as Shown, useHive } from "../store";
import { relativePath } from "./format";
import { ToolRow } from "./ToolRow";

export function Sheet({ sheet, root }: { sheet: Shown; root: string | null }) {
  const close = useHive((s) => s.closeSheet);
  const what = sheet.kind === "file" ? "Edits to" : "Side job";
  const title = sheet.kind === "file" ? relativePath(sheet.path, root) : sheet.job.name;
  return (
    <section className="sheet" aria-label={`${what} ${title}`}>
      <div className="sheet-head">
        <div className="sheet-titles">
          <span className="sheet-what">{what}</span>
          <span className="sheet-title mono" title={sheet.kind === "file" ? sheet.path : undefined}>
            {title}
          </span>
        </div>
        <button type="button" className="button" onClick={close}>
          Close <kbd>Esc</kbd>
        </button>
      </div>
      <div className="sheet-body">{sheet.kind === "file" && <FileEdits session={sheet.session} path={sheet.path} root={root} />}</div>
    </section>
  );
}

/** A changed file's edits, oldest first; read again when the session changes the file again. */
function FileEdits({ session, path, root }: { session: string; path: string; root: string | null }) {
  const file = useHive((s) => s.facts[session]?.files.find((f) => f.path === path));
  const changed = file ? `${file.added}:${file.removed}` : "";
  const [edits, setEdits] = useState<ToolCall[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    ipc()
      .fileEdits(session, path)
      .then(
        (read) => {
          if (!current) return;
          setEdits(read);
          setProblem(null);
        },
        (e: unknown) => {
          if (current) setProblem(errorText(e));
        },
      );
    return () => {
      current = false;
    };
  }, [session, path, changed]);
  if (problem) return <p className="sheet-empty">Hive could not read the edits: {problem}</p>;
  if (edits === null) return <p className="sheet-empty">Reading the edits…</p>;
  if (edits.length === 0) return <p className="sheet-empty">No edits to this file in what has been read of the session.</p>;
  return (
    <>
      <p className="sheet-note">
        {edits.length} {edits.length === 1 ? "edit" : "edits"}, oldest first
      </p>
      {edits.map((call) => (
        <ToolRow key={call.id} session={session} call={call} root={root} />
      ))}
    </>
  );
}
