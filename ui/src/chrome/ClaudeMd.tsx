// The CLAUDE.md viewer and editor (item 157): the project's file and the global one, each shown
// formatted or edited as text. Core does the reading and writing and names the two files itself:
// this asks for one by which it is. A Save is refused when the file changed since it was read, and
// the dialog says so and keeps what was typed. Pillar 1's one exception (amendment 2026-11-02).

import { useEffect, useState } from "react";
import { Markdown } from "../chat/Markdown";
import type { ClaudeMd, ClaudeMdKind } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { projectFolder, useHive } from "../store";
import { Tip } from "./Tip";

export function ClaudeMdButton({ project }: { project: string }) {
  const open = useHive((s) => s.claudeMdOpen === project);
  const openClaudeMd = useHive((s) => s.openClaudeMd);
  return (
    <Tip text="View or edit this project's CLAUDE.md and the global one">
      <button type="button" className="button" aria-expanded={open} onClick={() => openClaudeMd(project)}>
        CLAUDE.md
      </button>
    </Tip>
  );
}

type File = { read: ClaudeMd | null; draft: string; problem: string | null; saved: boolean };

const NOTHING: File = { read: null, draft: "", problem: null, saved: false };

const dirty = (file: File) => file.read !== null && file.draft !== file.read.text;

export function ClaudeMdDialog({ project, name }: { project: string; name: string }) {
  const open = useHive((s) => s.claudeMdOpen === project);
  if (!open) return null;
  return <Open key={project} project={project} name={name} />;
}

function Open({ project, name }: { project: string; name: string }) {
  const root = useHive((s) => projectFolder(s, project));
  const leaving = useHive((s) => s.claudeMdLeaving);
  const closeClaudeMd = useHive((s) => s.closeClaudeMd);
  const setDirty = useHive((s) => s.setClaudeMdDirty);
  const [kind, setKind] = useState<ClaudeMdKind>(root === null ? "global" : "project");
  const [editing, setEditing] = useState(false);
  const [files, setFiles] = useState<Record<ClaudeMdKind, File>>({ project: NOTHING, global: NOTHING });
  const file = files[kind];
  const change = (which: ClaudeMdKind, next: Partial<File>) => setFiles((was) => ({ ...was, [which]: { ...was[which], ...next } }));
  const anyDirty = dirty(files.project) || dirty(files.global);

  useEffect(() => setDirty(anyDirty), [anyDirty, setDirty]);
  useEffect(() => () => setDirty(false), [setDirty]);

  const load = (which: ClaudeMdKind) => {
    ipc()
      .claudeMdRead(which, root)
      .then(
        (read) => change(which, { read, draft: read.text, problem: null, saved: false }),
        (e: unknown) => change(which, { problem: errorText(e) }),
      );
  };
  // Each file is read when first shown, and keeps what was typed in it across a switch.
  useEffect(() => {
    if (files[kind].read === null && files[kind].problem === null) load(kind);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [kind]);

  const save = () => {
    if (file.read === null) return;
    const which = kind;
    ipc()
      .claudeMdSave(which, root, file.draft, file.read.version)
      .then(
        (read) => change(which, { read, draft: read.text, problem: null, saved: true }),
        (e: unknown) => change(which, { problem: errorText(e), saved: false }),
      );
  };

  return (
    <div className="dialog-backdrop">
      <section className="dialog commands-dialog claude-md" role="dialog" aria-modal="true" aria-label={`CLAUDE.md for ${name}`}>
        <div className="commands-head">
          <h2>CLAUDE.md</h2>
          <button type="button" className="button commands-close" onClick={() => closeClaudeMd(false)}>
            Close <kbd>Esc</kbd>
          </button>
        </div>
        <div className="claude-md-bar">
          <div role="tablist" aria-label="Which file" className="claude-md-tabs">
            <button type="button" role="tab" className="button" aria-selected={kind === "project"} disabled={root === null} onClick={() => setKind("project")}>
              This project{dirty(files.project) ? " *" : ""}
            </button>
            <button type="button" role="tab" className="button" aria-selected={kind === "global"} onClick={() => setKind("global")}>
              Global{dirty(files.global) ? " *" : ""}
            </button>
          </div>
          <div role="group" aria-label="How to show it" className="claude-md-tabs">
            <button type="button" className="button" aria-pressed={!editing} onClick={() => setEditing(false)}>
              Formatted
            </button>
            <button type="button" className="button" aria-pressed={editing} onClick={() => setEditing(true)}>
              Edit
            </button>
          </div>
        </div>
        {file.read && <p className="claude-md-path mono">{file.read.path}</p>}
        {file.problem && <p className="notes-problem" role="alert">{file.problem}</p>}
        {file.read === null ? (
          file.problem === null && <p className="notes-empty">Reading the file…</p>
        ) : editing ? (
          <textarea
            className="claude-md-text mono"
            aria-label={`${kind === "project" ? "This project's" : "The global"} CLAUDE.md`}
            value={file.draft}
            spellCheck={false}
            onChange={(e) => change(kind, { draft: e.target.value, saved: false })}
          />
        ) : file.draft.trim() === "" ? (
          <p className="notes-empty">{file.read.version === null ? "There is no file here yet. Edit, then Save, makes one." : "This file is empty."}</p>
        ) : (
          <div className="claude-md-view">
            <Markdown text={file.draft} />
          </div>
        )}
        <p className="claude-md-note">A running session keeps what it read at its start; the next one reads what is saved here.</p>
        {leaving ? (
          <div className="card-actions" role="group" aria-label="Unsaved changes">
            <span className="claude-md-ask">Close without saving your changes?</span>
            <button type="button" className="button" onClick={() => useHive.setState({ claudeMdLeaving: false })}>
              Keep editing
            </button>
            <button type="button" className="button accent" onClick={() => closeClaudeMd(true)}>
              Discard
            </button>
          </div>
        ) : (
          <div className="card-actions">
            {file.saved && <span className="claude-md-ask">Saved</span>}
            {file.problem !== null && file.read !== null && (
              <Tip text="Read the file as it is on disk. What you typed here is lost">
                <button type="button" className="button" onClick={() => load(kind)}>
                  Load the file again
                </button>
              </Tip>
            )}
            <button type="button" className="button accent" disabled={!dirty(file)} onClick={save}>
              Save
            </button>
          </div>
        )}
      </section>
    </div>
  );
}
