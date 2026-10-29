// A project's notes (Phase 7b.4, enhancement project-notes): Markdown the user types to keep
// track of where the project stands, and the link to its wiki page. The chat's project header and
// the Focus view's bar carry a Wiki button (when a link is kept), which opens the page in the
// user's browser, and a Notes button, which opens the panel: the notes rendered, or edited in
// place, and the link's field. Typing is saved a moment after it stops; the link when its field
// is left or Enter is pressed, since a link half typed is not one. Esc closes the panel, after
// anything over the window and before the sheet.
//
// The panel has two tabs (Phase 7b.7, item 44): Notes, the default, and Commands, the commands
// that matter for the project, each a name that shows its command line and what it is for, with
// Run in terminal, which types the line into the project's terminal and presses Enter or not, as
// the tab's switch says for the project.

import { useEffect, useRef, useState } from "react";
import { Markdown } from "../chat/Markdown";
import type { ProjectCommand } from "../generated/core";
import { useHive } from "../store";
import "./notes.css";

/** How long after the last keystroke the notes are saved. */
export const SAVE_AFTER_MS = 600;
/** Lines of a project's notes its hover card shows. */
const CARD_LINES = 3;

/** Text with emphasis around words taken off: `**a**`, `__a__`, `*a*`, `_a_`, never inside a word. */
function unmarked(text: string): string {
  return text
    .replace(/(^|[^\w*])(\*\*|__)(\S(?:.*?\S)?)\2(?![\w*])/g, "$1$3")
    .replace(/(^|[^\w*])([*_])(\S(?:.*?\S)?)\2(?![\w*])/g, "$1$3")
    .replace(/`/g, "");
}

/** The first lines of notes with something in them, without their Markdown marks: for a glance. */
export function noteLines(text: string | undefined): string[] {
  return (text ?? "")
    .split("\n")
    .map((line) =>
      line
        .trim()
        .replace(/^(#{1,6}\s+|[-*+]\s+(\[[ xX]\]\s+)?|>\s*|\d+[.)]\s+)/, "")
        // Only Markdown's marks: a code span's backticks (its words as written), and emphasis
        // around words, never marks inside a name (review RV11, re-review RR4).
        .split(/(`[^`]*`)/)
        .map((part) => (/^`[^`]*`$/.test(part) ? part.slice(1, -1) : unmarked(part)))
        .join(""),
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

/**
 * The notes panel, while it is open on `project`. Until the notes are read it only says so: an
 * editor opened on nothing would save over them (review RV3).
 */
export function NotesPanel({ project, name }: { project: string; name: string }) {
  const open = useHive((s) => s.notesOpen === project);
  const read = useHive((s) => s.notes !== null);
  const failed = useHive((s) => s.notesFailed);
  if (!open) return null;
  if (!read) {
    // Read and refused, they stay closed to editing for this run (re-review RR6).
    return (
      <section className="notes-panel" aria-label={`Notes for ${name}`}>
        <p className={failed === null ? "notes-empty" : "notes-problem"}>
          {failed === null ? "Reading the notes\u2026" : `Hive could not read the notes: ${failed}`}
        </p>
      </section>
    );
  }
  return <Panel key={project} project={project} name={name} />;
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
  const [tab, setTab] = useState<"notes" | "commands">("notes");
  /** Why the link in the field was refused, until one is kept (review RV7). */
  const [linkProblem, setLinkProblem] = useState<string | null>(null);
  /** The save waiting for typing to stop, and the text it will save. */
  const pending = useRef<{ timer: ReturnType<typeof setTimeout>; text: string } | null>(null);
  const keptLink = () => useHive.getState().notes?.[project]?.link ?? "";

  /** The panel's own saves on their way: the answer to one is not newer than what is typed. */
  const saving = useRef(0);
  const saveText = async (t: string, l: string) => {
    saving.current++;
    try {
      return await saveNotes(project, t, l);
    } finally {
      saving.current--;
    }
  };
  const save = async (t: string, l: string) => {
    setStatus({ kind: "saving" });
    const problem = await saveText(t, l);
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
  const commitLink = async () => {
    if (link.trim() === keptLink()) {
      // Back to the link kept: nothing is refused any more (re-review RR5).
      setLinkProblem(null);
      return;
    }
    setStatus({ kind: "saving" });
    const problem = await saveText(text, link);
    setLinkProblem(problem);
    setStatus(problem === null ? { kind: "saved" } : null);
  };

  // A proposal the user accepted (Phase 7b.7) wins over what is typed here for the part it
  // changed (decided 2026-10-29): changed notes replace the text, and typing still waiting to be
  // saved is dropped; a changed link replaces the field. A part it did not change keeps what is
  // typed. Any other change of the kept notes, the answer to this panel's own save among them,
  // shows only while nothing is typed or on its way: an older save answering while a newer one is
  // on its way would put back older text (review F6), and a link being typed stays.
  const accepted = useHive((s) => s.notesAccepted[project] ?? 0);
  const shown = useRef(kept);
  const taken = useRef(accepted);
  useEffect(() => {
    const before = shown.current;
    shown.current = kept;
    const proposal = accepted !== taken.current;
    taken.current = accepted;
    if (kept === before) return;
    const newText = kept?.text ?? "";
    const newLink = kept?.link ?? "";
    if (proposal && newText !== (before?.text ?? "")) {
      if (pending.current) clearTimeout(pending.current.timer);
      pending.current = null;
      setText(newText);
    } else if (pending.current === null && saving.current === 0) {
      setText(newText);
    }
    if (proposal && newLink !== (before?.link ?? "")) {
      setLink(newLink);
      setLinkProblem(null);
    } else {
      setLink((field) => (field.trim() === (before?.link ?? "") ? newLink : field));
    }
  }, [kept, accepted]);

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
        <div className="notes-tabs" role="tablist" aria-label="Notes and commands">
          {(["notes", "commands"] as const).map((t) => (
            <button
              key={t}
              type="button"
              role="tab"
              aria-selected={tab === t}
              className={`notes-tab${tab === t ? " on" : ""}`}
              onClick={() => setTab(t)}
            >
              {t === "notes" ? "Notes" : "Commands"}
            </button>
          ))}
        </div>
        <span className="notes-status" role="status">
          {status?.kind === "saving" ? "Saving…" : status?.kind === "saved" ? "Saved" : ""}
        </span>
        {tab === "notes" && (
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
        )}
        <button type="button" className="button" onClick={closeNotes}>
          Close <kbd>Esc</kbd>
        </button>
      </div>
      {tab === "notes" ? (
        <NotesTab
          link={link}
          setLink={setLink}
          commitLink={commitLink}
          linkProblem={linkProblem}
          problem={status?.kind === "problem" ? status.text : null}
          editing={editing}
          text={text}
          type={type}
        />
      ) : (
        <Commands project={project} />
      )}
    </section>
  );
}

/** The Notes tab: the wiki link's field, then the notes, rendered or in their editor. */
function NotesTab(props: {
  link: string;
  setLink: (link: string) => void;
  commitLink: () => Promise<void>;
  linkProblem: string | null;
  problem: string | null;
  editing: boolean;
  text: string;
  type: (text: string) => void;
}) {
  const { link, setLink, commitLink, linkProblem, problem, editing, text, type } = props;
  return (
    <>
      <label className="notes-link">
        <span>Wiki page</span>
        <input
          type="url"
          value={link}
          placeholder="https://"
          spellCheck={false}
          onChange={(e) => setLink(e.target.value)}
          onBlur={() => void commitLink()}
          onKeyDown={(e) => {
            if (e.key === "Enter") void commitLink();
          }}
        />
      </label>
      {linkProblem !== null && <p className="notes-problem">{linkProblem}</p>}
      {problem !== null && <p className="notes-problem">{problem}</p>}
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
    </>
  );
}

type Draft = { was: string | null; name: string; command: string; description: string };

/**
 * The Commands tab (Phase 7b.7, item 44): the project's commands by name, one shown at a time
 * with its command line, exactly as Run in terminal types it, and what it is for. The user adds,
 * changes and removes them here; a session proposes the same through Hive's project tools.
 */
function Commands({ project }: { project: string }) {
  const commands = useHive((s) => s.notes?.[project]?.commands) ?? NO_COMMANDS;
  const pressEnter = useHive((s) => s.notes?.[project]?.pressEnter ?? true);
  const saveCommands = useHive((s) => s.saveCommands);
  const runCommand = useHive((s) => s.runCommand);
  const [chosen, setChosen] = useState<string | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const shown = commands.find((c) => c.name === chosen) ?? null;

  const save = async (next: ProjectCommand[], enter: boolean) => {
    const refused = await saveCommands(project, next, enter);
    setProblem(refused);
    return refused === null;
  };
  const commit = async (d: Draft) => {
    const made = { name: d.name.trim(), command: d.command.trim(), description: d.description.trim() };
    const at = d.was === null ? -1 : commands.findIndex((c) => c.name === d.was);
    const next = at < 0 ? [...commands, made] : commands.map((c, i) => (i === at ? made : c));
    if (await save(next, pressEnter)) {
      setDraft(null);
      setChosen(made.name);
    }
  };

  return (
    <div className="commands">
      <label className="commands-enter" title="Run in terminal types the command; with this on it also presses Enter">
        <input type="checkbox" checked={pressEnter} onChange={(e) => void save(commands, e.target.checked)} />
        Run presses Enter
      </label>
      {problem !== null && <p className="notes-problem">{problem}</p>}
      {draft !== null ? (
        <CommandForm draft={draft} onChange={setDraft} onSave={() => void commit(draft)} onCancel={() => setDraft(null)} />
      ) : (
        <>
          {commands.length === 0 ? (
            <p className="notes-empty">No commands yet.</p>
          ) : (
            <ul className="commands-list" aria-label="Commands">
              {commands.map((c) => (
                <li key={c.name}>
                  <button
                    type="button"
                    className={`commands-name mono${c.name === chosen ? " on" : ""}`}
                    aria-pressed={c.name === chosen}
                    onClick={() => setChosen(c.name === chosen ? null : c.name)}
                  >
                    {c.name}
                  </button>
                </li>
              ))}
            </ul>
          )}
          {shown !== null && (
            <div className="command-shown" aria-label={`Command ${shown.name}`} role="group">
              <div className="command-line">
                <pre className="card-subject mono" aria-label="Command line">
                  {shown.command}
                </pre>
                <CopyCommand key={shown.name} command={shown.command} />
              </div>
              {shown.description && <p className="command-description">{shown.description}</p>}
              <div className="card-actions">
                <button
                  type="button"
                  className="button"
                  onClick={() => {
                    setChosen(null);
                    void save(
                      commands.filter((c) => c.name !== shown.name),
                      pressEnter,
                    );
                  }}
                >
                  Remove
                </button>
                <button type="button" className="button" onClick={() => setDraft({ was: shown.name, ...shown })}>
                  Edit
                </button>
                <button type="button" className="button accent" onClick={() => runCommand(project, shown.command, pressEnter)}>
                  Run in terminal
                </button>
              </div>
            </div>
          )}
          <button type="button" className="button commands-add" onClick={() => setDraft({ was: null, name: "", command: "", description: "" })}>
            Add command
          </button>
        </>
      )}
    </div>
  );
}

const NO_COMMANDS: ProjectCommand[] = [];

/** Copies a command's line to the clipboard, saying so for a moment after. */
function CopyCommand({ command }: { command: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const t = setTimeout(() => setCopied(false), 1500);
    return () => clearTimeout(t);
  }, [copied]);
  return (
    <button
      type="button"
      className="code-copy command-copy"
      aria-label="Copy the command line"
      onClick={() => void navigator.clipboard?.writeText(command).then(() => setCopied(true))}
    >
      {copied ? "Copied" : "Copy"}
    </button>
  );
}

function CommandForm({
  draft,
  onChange,
  onSave,
  onCancel,
}: {
  draft: Draft;
  onChange: (draft: Draft) => void;
  onSave: () => void;
  onCancel: () => void;
}) {
  return (
    <form
      className="command-form"
      aria-label={draft.was === null ? "New command" : `Edit ${draft.was}`}
      onSubmit={(e) => {
        e.preventDefault();
        onSave();
      }}
    >
      <label>
        <span>Name</span>
        <input autoFocus value={draft.name} onChange={(e) => onChange({ ...draft, name: e.target.value })} />
      </label>
      <label>
        <span>Command line</span>
        <input
          className="mono"
          spellCheck={false}
          value={draft.command}
          onChange={(e) => onChange({ ...draft, command: e.target.value })}
        />
      </label>
      <label>
        <span>What it is for</span>
        <textarea value={draft.description} onChange={(e) => onChange({ ...draft, description: e.target.value })} />
      </label>
      <div className="card-actions">
        <button type="button" className="button" onClick={onCancel}>
          Cancel
        </button>
        <button type="submit" className="button accent">
          Save
        </button>
      </div>
    </form>
  );
}
