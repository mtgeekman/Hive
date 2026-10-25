// A project's notes (Phase 7b.4, enhancement project-notes): Markdown the user types to keep
// track of where the project stands, and the link to its wiki page. The chat's project header and
// the Focus view's bar carry a Wiki button (when a link is kept), which opens the page in the
// user's browser, and a Notes button, which opens the panel: the notes rendered, or edited in
// place, and the link's field. Typing is saved a moment after it stops; the link when its field
// is left or Enter is pressed, since a link half typed is not one. Esc closes the panel, after
// anything over the window and before the sheet.

import { useEffect, useRef, useState } from "react";
import { Markdown } from "../chat/Markdown";
import { useHive } from "../store";
import "./notes.css";

/** How long after the last keystroke the notes are saved. */
export const SAVE_AFTER_MS = 600;
/** Lines of a project's notes its hover card shows. */
const CARD_LINES = 3;

/** The first lines of notes with something in them, without their Markdown marks: for a glance. */
export function noteLines(text: string | undefined): string[] {
  return (text ?? "")
    .split("\n")
    .map((line) =>
      line
        .trim()
        .replace(/^(#{1,6}\s+|[-*+]\s+(\[[ xX]\]\s+)?|>\s*|\d+[.)]\s+)/, "")
        .replace(/[*_`]/g, ""),
    )
    .filter((line) => line.length > 0)
    .slice(0, CARD_LINES);
}

/** The Wiki button (when a link is kept) and the Notes button, for a project's header. */
export function NotesButtons({ project }: { project: string }) {
  const link = useHive((s) => s.notes?.[project]?.link ?? null);
  const open = useHive((s) => s.notesOpen === project);
  const openNotes = useHive((s) => s.openNotes);
  const closeNotes = useHive((s) => s.closeNotes);
  const openLink = useHive((s) => s.openLink);
  return (
    <>
      {link && (
        <button type="button" className="button" title={link} onClick={() => openLink(link)}>
          Wiki
        </button>
      )}
      <button type="button" className="button" aria-expanded={open} onClick={() => (open ? closeNotes() : openNotes(project))}>
        Notes
      </button>
    </>
  );
}

/** The notes panel, while it is open on `project`. */
export function NotesPanel({ project, name }: { project: string; name: string }) {
  const open = useHive((s) => s.notesOpen === project);
  return open ? <Panel key={project} project={project} name={name} /> : null;
}

type Status = { kind: "saving" } | { kind: "saved" } | { kind: "problem"; text: string };

function Panel({ project, name }: { project: string; name: string }) {
  const kept = useHive((s) => s.notes?.[project]);
  const saveNotes = useHive((s) => s.saveNotes);
  const closeNotes = useHive((s) => s.closeNotes);
  const [text, setText] = useState(kept?.text ?? "");
  const [link, setLink] = useState(kept?.link ?? "");
  const [editing, setEditing] = useState(!kept?.text);
  const [status, setStatus] = useState<Status | null>(null);
  /** The save waiting for typing to stop, and the text it will save. */
  const pending = useRef<{ timer: ReturnType<typeof setTimeout>; text: string } | null>(null);
  const keptLink = () => useHive.getState().notes?.[project]?.link ?? "";

  const save = async (t: string, l: string) => {
    setStatus({ kind: "saving" });
    const problem = await saveNotes(project, t, l);
    setStatus(problem === null ? { kind: "saved" } : { kind: "problem", text: problem });
  };
  /** Saves the text now if a save is waiting; whether one was. */
  const flush = () => {
    const waiting = pending.current;
    if (waiting === null) return false;
    clearTimeout(waiting.timer);
    pending.current = null;
    void save(waiting.text, keptLink());
    return true;
  };
  const type = (value: string) => {
    setText(value);
    if (pending.current) clearTimeout(pending.current.timer);
    pending.current = {
      text: value,
      timer: setTimeout(() => {
        pending.current = null;
        // With the link as last kept: one half typed in its field is not saved with the text.
        void save(value, keptLink());
      }, SAVE_AFTER_MS),
    };
  };
  // Typing still waiting is left to its own save, with the link as kept then: a link refused
  // here refuses the whole save, which must not take the typing with it.
  const commitLink = () => {
    if (link.trim() === keptLink()) return;
    void save(text, link);
  };

  // Closed or moved away from with typing not yet saved: saved now.
  useEffect(
    () => () => {
      const waiting = pending.current;
      if (waiting === null) return;
      clearTimeout(waiting.timer);
      void useHive.getState().saveNotes(project, waiting.text, useHive.getState().notes?.[project]?.link ?? "");
    },
    [project],
  );

  return (
    <section className="notes-panel" aria-label={`Notes for ${name}`}>
      <div className="notes-head">
        <h2>Notes</h2>
        <span className="notes-status" role="status">
          {status?.kind === "saving" ? "Saving…" : status?.kind === "saved" ? "Saved" : ""}
        </span>
        <button
          type="button"
          className="button"
          onClick={() => {
            if (editing) flush();
            setEditing(!editing);
          }}
        >
          {editing ? "Done" : "Edit"}
        </button>
        <button type="button" className="button" onClick={closeNotes}>
          Close <kbd>Esc</kbd>
        </button>
      </div>
      <label className="notes-link">
        <span>Wiki page</span>
        <input
          type="url"
          value={link}
          placeholder="https://"
          spellCheck={false}
          onChange={(e) => setLink(e.target.value)}
          onBlur={commitLink}
          onKeyDown={(e) => {
            if (e.key === "Enter") commitLink();
          }}
        />
      </label>
      {status?.kind === "problem" && <p className="notes-problem">{status.text}</p>}
      {editing ? (
        <textarea
          className="notes-text"
          aria-label="Notes"
          autoFocus
          value={text}
          placeholder="Where things stand, what is next. Markdown works."
          onChange={(e) => type(e.target.value)}
        />
      ) : text.trim() ? (
        <div className="notes-body">
          <Markdown text={text} />
        </div>
      ) : (
        <p className="notes-empty">No notes yet.</p>
      )}
    </section>
  );
}
