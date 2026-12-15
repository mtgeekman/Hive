// A project's notes (Phase 7b.4, enhancement project-notes): Markdown the user types to keep
// track of where the project stands, and the link to its wiki page. The chat's project header and
// the Focus view's bar carry a Wiki button (when a link is kept), which opens the page in the
// user's browser, and a Notes button, which opens the panel: the notes rendered, or edited in
// place, and the link's field. Typing is saved a moment after it stops; the link when its field
// is left or Enter is pressed, since a link half typed is not one. Esc closes the panel, after
// anything over the window and before the sheet.
//
// The project's commands, beside Notes since Phase 7b.7, have their own button and dialog since
// Phase 7b.8 (item 48, `Commands.tsx`); the panel is the notes and the links. Since Phase 7b.21
// (item 204) it also holds the repository link, saved on its own, with a Repo button beside Wiki.

import { useEffect, useRef, useState } from "react";
import { Markdown } from "../chat/Markdown";
import { errorText, ipc } from "../ipc";
import { useHive, featureOn } from "../store";
import { InstructionsButton } from "./Instructions";
import { Spend } from "./Spend";
import { CommandsButton } from "./Commands";
import { useQuickMenu } from "./quickMenu";
import { kindByHost, repoPages } from "./repoPages";
import { Tip } from "./Tip";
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

/**
 * The Wiki and Repo buttons (when their links are kept), Notes, Commands and Agent Instructions,
 * for a project's header. A `compact` header (item 248) leaves Wiki, Repo and Agent Instructions to
 * its More menu.
 */
export function NotesButtons({ project, compact = false }: { project: string; compact?: boolean }) {
  const link = useHive((s) => s.notes?.[project]?.link ?? null);
  const repo = useHive((s) => s.notes?.[project]?.repo ?? null);
  const open = useHive((s) => s.notesOpen === project);
  const openNotes = useHive((s) => s.openNotes);
  const closeNotes = useHive((s) => s.closeNotes);
  const openLink = useHive((s) => s.openLink);
  // Each a switch of its own in Settings (7b.45, t552): the commands keep working with the notes off.
  const notes = useHive((s) => featureOn(s, "notes"));
  const commands = useHive((s) => featureOn(s, "commands"));
  return (
    <>
      <Spend key={project} projects={[project]} />
      {notes && link && !compact && (
        <Tip text={link}>
          <button type="button" className="button" onClick={() => openLink(link)}>
            Wiki
          </button>
        </Tip>
      )}
      {notes && repo && !compact && <RepoButton key={`repo ${project}`} project={project} repo={repo} />}
      {notes && (
        <Tip text="This project's notes, wiki link and repository link">
          <button type="button" className="button" aria-expanded={open} onClick={() => (open ? closeNotes() : openNotes(project))}>
            Notes
          </button>
        </Tip>
      )}
      {commands && <CommandsButton project={project} />}
      {!compact && <InstructionsButton project={project} />}
    </>
  );
}

/**
 * The Repo button (item 204), and on a GitLab or GitHub repository an arrow joined to it (7b.47,
 * t634, the user's item of 2026-12-05): a menu of the repository's Pipelines, Jobs and Artifacts on
 * GitLab, Actions and Releases on GitHub, each opened in the browser as the button's link is.
 */
function RepoButton({ project, repo }: { project: string; repo: string }) {
  const marked = useHive((s) => s.notes?.[project]?.repoGitlab ?? false);
  const openLink = useHive((s) => s.openLink);
  const pages = repoPages(repo, marked);
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLSpanElement>(null);
  const arrow = useRef<HTMLButtonElement>(null);
  const close = (focus: boolean) => {
    setOpen(false);
    if (focus) arrow.current?.focus();
  };
  useQuickMenu(open, box, close);
  const main = (
    <Tip text={repo}>
      <button type="button" className={`button${pages.length > 0 ? " split-main" : ""}`} onClick={() => openLink(repo)}>
        Repo
      </button>
    </Tip>
  );
  if (pages.length === 0) return main;
  const move = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const items = [...(box.current?.querySelectorAll<HTMLButtonElement>("[role=menuitem]") ?? [])];
    const i = items.indexOf(document.activeElement as HTMLButtonElement);
    items[(i + (e.key === "ArrowDown" ? 1 : items.length - 1)) % items.length]?.focus();
    e.preventDefault();
  };
  return (
    <span className="split-button">
      {main}
      <span className="quick-commands" ref={box}>
        <Tip text={pages.map((p) => p.label).join(", ")}>
          <button
            ref={arrow}
            type="button"
            className="button split-arrow"
            aria-label="Repository pages"
            aria-haspopup="menu"
            aria-expanded={open}
            onClick={() => (open ? close(false) : setOpen(true))}
            onKeyDown={(e) => {
              if (e.key === "ArrowDown" && !open) {
                e.preventDefault();
                setOpen(true);
              }
            }}
          >
            <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
              <path d="M2 3.5l3 3 3-3" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" />
            </svg>
          </button>
        </Tip>
        {open && (
          <div className="command-menu quick-menu" role="menu" aria-label="Repository pages" onKeyDown={move}>
            {pages.map((page, i) => (
              <button
                key={page.label}
                type="button"
                role="menuitem"
                autoFocus={i === 0}
                title={page.url}
                onClick={() => {
                  close(false);
                  openLink(page.url);
                }}
              >
                {page.label}
              </button>
            ))}
          </div>
        )}
      </span>
    </span>
  );
}

/**
 * The notes panel, while it is open on `project`. Until the notes are read it only says so: an
 * editor opened on nothing would save over them (review RV3).
 */
export function NotesPanel({ project, name }: { project: string; name: string }) {
  const open = useHive((s) => s.notesOpen === project && featureOn(s, "notes"));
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
        <h2 className="notes-title">Notes</h2>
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
      <NotesTab
          project={project}
          link={link}
          setLink={setLink}
          commitLink={commitLink}
          linkProblem={linkProblem}
          problem={status?.kind === "problem" ? status.text : null}
          editing={editing}
          text={text}
          type={type}
        />
    </section>
  );
}

/**
 * The repository link's field (item 204), saved on its own path, apart from the notes' text and
 * wiki link: when the field is left or Enter is pressed, since an address half typed is not one.
 * Suggest reads the folder's `origin` remote on the click, and keeps the page it names. A link
 * kept elsewhere (a session's card the user accepted) replaces the field unless it is being
 * edited.
 */
function RepoField({ project }: { project: string }) {
  const kept = useHive((s) => s.notes?.[project]?.repo ?? "");
  const saveRepo = useHive((s) => s.saveRepo);
  const marked = useHive((s) => s.notes?.[project]?.repoGitlab ?? false);
  const saveRepoGitlab = useHive((s) => s.saveRepoGitlab);
  const [field, setField] = useState(kept);
  const [problem, setProblem] = useState<string | null>(null);
  const shown = useRef(kept);
  useEffect(() => {
    // The field follows a newly kept link unless the user has typed past the one shown before.
    const before = shown.current;
    shown.current = kept;
    setField((now) => (now.trim() === before ? kept : now));
  }, [kept]);
  const commit = async (value: string) => {
    if (value.trim() === useHive.getState().notes?.[project]?.repo?.trim()) {
      setProblem(null);
      return;
    }
    if (value.trim() === "" && !useHive.getState().notes?.[project]?.repo) {
      setProblem(null);
      return;
    }
    setProblem(await saveRepo(project, value));
  };
  const suggest = async () => {
    try {
      const page = await ipc().repoSuggestion(project);
      if (page === null) {
        setProblem("This folder's git repository names no origin Hive can open.");
        return;
      }
      setField(page);
      await commit(page);
    } catch (e) {
      setProblem(errorText(e));
    }
  };
  return (
    <>
      <div className="notes-link">
        <label htmlFor={`repo-${project}`}>Repository</label>
        <input
          id={`repo-${project}`}
          type="url"
          value={field}
          placeholder="https://"
          spellCheck={false}
          onChange={(e) => setField(e.target.value)}
          onBlur={() => void commit(field)}
          onKeyDown={(e) => {
            if (e.key === "Enter") void commit(field);
          }}
        />
        <Tip text="Fill it from this folder's git origin, read from its .git/config">
          <button type="button" className="button" onClick={() => void suggest()}>
            Suggest
          </button>
        </Tip>
      </div>
      {/* A host whose name does not say what it is may be a GitLab server (7b.47, t634): marked,
          the Repo button gets GitLab's pages. Shown once a link is kept, and kept marked or not. */}
      {kept !== "" && kindByHost(kept) === null && (
        <label className="notes-repo-gitlab">
          <input type="checkbox" checked={marked} onChange={(e) => void saveRepoGitlab(project, e.target.checked).then(setProblem)} />
          This is a GitLab server (the Repo button then offers its pipelines, jobs and artifacts)
        </label>
      )}
      {problem !== null && <p className="notes-problem">{problem}</p>}
    </>
  );
}

/** The panel's body: the wiki link's field, then the notes, rendered or in their editor. */
function NotesTab(props: {
  project: string;
  link: string;
  setLink: (link: string) => void;
  commitLink: () => Promise<void>;
  linkProblem: string | null;
  problem: string | null;
  editing: boolean;
  text: string;
  type: (text: string) => void;
}) {
  const { project, link, setLink, commitLink, linkProblem, problem, editing, text, type } = props;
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
      <RepoField project={project} />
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

