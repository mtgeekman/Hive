// The CLAUDE.md viewer and editor (item 157): the project's file and the global one, each shown
// formatted or edited as text. Core does the reading and writing and names the two files itself:
// this asks for one by which it is. A Save is refused when the file changed since it was read, and
// the pane says so and keeps what was typed. Pillar 1's one exception (amendment 2026-11-02).
//
// Beside a session it is a pane, so the user can work on a file with the session (item 161): core
// is told what the editor holds, so the session's tools read what the user sees, the highlight
// included, and a change the user accepts on its card arrives here unsaved. Only Save writes. In
// the Focus view, which has no conversation to work with, it is a dialog over the window.

import { type CSSProperties, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Markdown } from "../chat/Markdown";
import { DraftDiff } from "./DraftDiff";
import { InstructionsHead, useSaved } from "./Instructions";
import { InstructionsGrip } from "../chat/PreviewGrip";
import { type ClaudeMd, type ClaudeMdKind, DEFAULT_OPTIMIZE_PROMPT, type EditorState, PREVIEW_WIDTH_DEFAULT } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { projectFolder, useHive } from "../store";
import { type History, historyKey, NO_HISTORY, recorded, redone, undone } from "./editHistory";
import { Tip } from "./Tip";

/** How long typing rests before core is told what the editor holds. */
export const TELL_MS = 150;

/** About how many tokens a text costs, as core's `estimate` counts: characters over 4. */
export function aboutTokens(text: string): number {
  return Math.ceil([...text].length / 4);
}

type File = History & { read: ClaudeMd | null; draft: string; problem: string | null; saved: boolean };
type Highlight = { file: ClaudeMdKind; start: number; end: number };

const NOTHING: File = { ...NO_HISTORY, read: null, draft: "", problem: null, saved: false };

type Held = Pick<File, "read" | "draft">;

const dirty = (file: Held) => file.read !== null && file.draft !== file.read.text;

/**
 * What an editor held with unsaved text as it went from view: going to another project takes it
 * off the page, and asks nothing, so what was typed waits here for this run, undo history and all.
 * Core keeps the drafts too, for a session's tools and for the check as Hive closes.
 */
const away = new Map<string, { files: Record<ClaudeMdKind, File>; kind: ClaudeMdKind; editing: boolean }>();

/** Forgets what was held from view; for a test's clean start. */
export function forgetAway(): void {
  away.clear();
}

const utf8Length = (text: string) => new TextEncoder().encode(text).length;

/** What the editor holds, as core keeps it: a draft only where it differs from the file. */
export function editorState(files: Record<ClaudeMdKind, Held>, highlight: Highlight | null): EditorState {
  const shown = highlight && files[highlight.file].draft.slice(highlight.start, highlight.end);
  return {
    projectDraft: dirty(files.project) ? files.project.draft : null,
    globalDraft: dirty(files.global) ? files.global.draft : null,
    highlight: highlight && shown ? { file: highlight.file, start: utf8Length(files[highlight.file].draft.slice(0, highlight.start)), text: shown } : null,
  };
}

/** Where two texts differ, so the cursor can stand at the end of what an undo or a redo changed. */
export function difference(was: string, now: string): { from: number; to: number; words: string } {
  let from = 0;
  const most = Math.min(was.length, now.length);
  while (from < most && was[from] === now[from]) from += 1;
  let tail = 0;
  while (tail < most - from && was[was.length - 1 - tail] === now[now.length - 1 - tail]) tail += 1;
  return { from, to: was.length - tail, words: now.slice(from, now.length - tail) };
}

export function ClaudeMdDialog({ project, name }: { project: string; name: string }) {
  const open = useHive((s) => s.claudeMdOpen === project);
  if (!open) return null;
  return (
    <div className="dialog-backdrop">
      <Editor key={project} project={project} name={name} className="dialog commands-dialog claude-md" modal />
    </div>
  );
}

/** Beside a session: the conversation stays in reach. */
export function ClaudeMdPane({ project, name, session }: { project: string; name: string; session?: string }) {
  const open = useHive((s) => s.claudeMdOpen === project);
  if (!open) return null;
  return <Editor key={project} project={project} name={name} className="side-pane claude-md claude-md-pane" modal={false} session={session} />;
}

/** Why Optimize cannot ask this session now, or `null` when it can: only a session at rest takes it. */
export function optimizeBlocked(live: { process: { kind: string }; turn: { kind: string } } | undefined): string | null {
  if (live?.process.kind !== "live") return "This session has no running process. Send it a message first.";
  if (live.turn.kind !== "idle") return "This session is busy.";
  return null;
}

/** The pane's Optimize button (item 165), and beside it the way to its prompt in Settings. */
function Optimize({ session, kind }: { session: string; kind: ClaudeMdKind }) {
  const blocked = useHive((s) => optimizeBlocked(s.live[session]));
  const prompt = useHive((s) => s.settings?.optimizePrompt ?? DEFAULT_OPTIMIZE_PROMPT);
  const send = useHive((s) => s.send);
  const openSettingsAt = useHive((s) => s.openSettingsAt);
  const [sending, setSending] = useState(false);
  const file = kind === "project" ? "this project's CLAUDE.md" : "the global CLAUDE.md";
  return (
    <>
      {blocked !== null && <span className="claude-md-ask">{blocked}</span>}
      <Tip text="Ask this session to optimize the file. Its changes come here as cards">
        <button
          type="button"
          className="button"
          disabled={blocked !== null || sending}
          onClick={() => {
            setSending(true);
            void send(session, `${prompt}\n\nThe file: ${file}.`, []).finally(() => setSending(false));
          }}
        >
          Optimize
        </button>
      </Tip>
      <Tip text="Change what Optimize asks, in Settings">
        <button type="button" className="button" aria-label="Change what Optimize asks" onClick={() => openSettingsAt("optimize")}>
          Prompt
        </button>
      </Tip>
    </>
  );
}

/** A waiting change met a file that changed after it was accepted (item 216). */
export const CHANGED_SINCE =
  "The file changed after this change was accepted, so Save is refused until you load the file again. The Diff shows what changed.";

function Editor({ project, name, className, modal, session }: { project: string; name: string; className: string; modal: boolean; session?: string }) {
  const root = useHive((s) => projectFolder(s, project));
  const leaving = useHive((s) => s.claudeMdLeaving);
  const closeClaudeMd = useHive((s) => s.closeClaudeMd);
  const setDirty = useHive((s) => s.setClaudeMdDirty);
  // The oldest change waiting for this project, once its file's version is in (items 215, 216).
  const arrived = useHive((s) => s.claudeMdEdits.find((e) => e.project === project && e.version !== undefined) ?? null);
  const waitingHere = useCallback(() => useHive.getState().claudeMdEdits.some((e) => e.project === project), [project]);
  const editTaken = useHive((s) => s.claudeMdEditTaken);
  // The pane's width: as its divider is being dragged, else as kept, else its default. The side
  // panes' one width since 7b.36 (the user's choice, 2026-11-25), so switching panes never jumps.
  const keptWidth = useHive((s) => s.settings?.previewWidth ?? null);
  const [dragged, setDragged] = useState<number | null>(null);
  const width = dragged ?? keptWidth ?? PREVIEW_WIDTH_DEFAULT;
  const [before] = useState(() => away.get(project));
  const [kind, setKind] = useState<ClaudeMdKind>(before?.kind ?? (root === null ? "global" : "project"));
  const [editing, setEditing] = useState(before?.editing ?? false);
  // The diff of the unsaved text against the file, beside the editor (item 200).
  const [diffing, setDiffing] = useState(false);
  const [focused, setFocused] = useState(false);
  const [highlight, setHighlight] = useState<Highlight | null>(null);
  const [files, setFiles] = useState<Record<ClaudeMdKind, File>>(before?.files ?? { project: NOTHING, global: NOTHING });
  const box = useRef<HTMLTextAreaElement>(null);
  const backdrop = useRef<HTMLDivElement>(null);
  const file = files[kind];
  const change = useCallback((which: ClaudeMdKind, next: Partial<File>) => setFiles((was) => ({ ...was, [which]: { ...was[which], ...next } })), []);
  const anyDirty = dirty(files.project) || dirty(files.global);

  useEffect(() => setDirty(anyDirty), [anyDirty, setDirty]);
  useEffect(() => () => setDirty(false), [setDirty]);

  /** A change of the text, which the history keeps; `typing` joins the step before it. */
  const edit = useCallback((which: ClaudeMdKind, text: string, typing: boolean) => {
    setFiles((was) => {
      const of = was[which];
      if (of.draft === text) return was;
      return { ...was, [which]: { ...of, ...recorded(of, of.draft, typing ? Date.now() : null), draft: text, saved: false } };
    });
  }, []);
  // When each file was last read, against which a waiting change's arrival is set (item 216).
  const readAt = useRef<Record<ClaudeMdKind, number>>({ project: 0, global: 0 });
  const load = useCallback(
    (which: ClaudeMdKind) =>
      ipc()
        .claudeMdRead(which, root)
        .then(
          (read) => {
            readAt.current[which] = Date.now();
            change(which, { read, draft: read.text, problem: null, saved: false });
          },
          (e: unknown) => change(which, { problem: errorText(e) }),
        ),
    [root, change],
  );
  /** The user's Load the file again: what was typed is one Undo away. */
  const reload = (which: ClaudeMdKind) =>
    ipc()
      .claudeMdRead(which, root)
      .then(
        (read) => {
          readAt.current[which] = Date.now();
          edit(which, read.text, false);
          change(which, { read, problem: null, saved: false });
        },
        (e: unknown) => change(which, { problem: errorText(e) }),
      );
  const caret = useRef<number | null>(null);
  /** Undo or redo on the file showing. */
  const step = useCallback(
    (way: "undo" | "redo") => {
      setHighlight(null);
      setFiles((was) => {
        const of = was[kind];
        const next = way === "undo" ? undone(of, of.draft) : redone(of, of.draft);
        if (next === null) return was;
        const changed = difference(of.draft, next.text);
        caret.current = changed.from + changed.words.length;
        return { ...was, [kind]: { ...of, ...next.history, draft: next.text, saved: false } };
      });
    },
    [kind],
  );
  // The box's own history is not used, so a value set from outside cannot strand it: its menu's Undo
  // and Redo come here too.
  const whole = useRef<HTMLElement>(null);
  useEffect(() => {
    const el = whole.current;
    if (!el) return;
    const input = (e: InputEvent) => {
      if (e.inputType !== "historyUndo" && e.inputType !== "historyRedo") return;
      e.preventDefault();
      step(e.inputType === "historyUndo" ? "undo" : "redo");
    };
    el.addEventListener("beforeinput", input);
    return () => el.removeEventListener("beforeinput", input);
  }, [step]);
  // Where the cursor goes after one: a value set from outside would send it to the end.
  useLayoutEffect(() => {
    const at = caret.current;
    const el = box.current;
    if (at === null || !el) return;
    caret.current = null;
    el.setSelectionRange(at, at);
    if (document.activeElement === el) {
      // Only taking the focus again scrolls a cursor into view.
      el.blur();
      el.focus();
    }
  });
  // Both are read at once, so each tab can say what its file costs; never over what was typed.
  const now = useRef({ files, kind, editing });
  // `away` is kept as the text changes, not as the editor goes: the pane and the dialog swap in one
  // commit, and the new one reads it as it renders, before the old one's cleanup would run.
  const discarded = useRef(false);
  useLayoutEffect(() => {
    now.current = { files, kind, editing };
    if (!discarded.current && (dirty(files.project) || dirty(files.global))) away.set(project, now.current);
    else away.delete(project);
  });
  useEffect(() => {
    if (root !== null && now.current.files.project.read === null) void load("project");
    if (now.current.files.global.read === null) void load("global");
  }, [root, load]);
  // Accept & Save wrote a CLAUDE.md (7b.36): read again here while it holds nothing unsaved of it.
  useSaved(project, "claudeMd", (which) => {
    const of = now.current.files[which];
    if (of.read !== null && !dirty(of)) void load(which);
  });
  // Going from view with unsaved text keeps it, in `away` and in core; anything else is over.
  const setHeld = useHive((s) => s.setClaudeMdHeld);
  useEffect(() => {
    // A change still waiting keeps the star until it is in, and core keeps what it built on (item 217).
    if (!waitingHere()) setHeld(project, false);
    return () => {
      const held = now.current;
      if (waitingHere() || (!discarded.current && (dirty(held.files.project) || dirty(held.files.global)))) {
        setHeld(project, true);
      } else {
        void ipc().claudeMdEditor(project, null).catch(() => undefined);
      }
    };
  }, [project, setHeld, waitingHere]);

  // Core is told what the editor holds, a moment after it changes and at once as the box loses the
  // focus, which comes before any click on a card; and nothing, as the editor closes.
  const state = editorState(files, highlight);
  const told = useRef("");
  const tell = useCallback(
    (now: EditorState) => {
      // Not while a change waits: what the editor holds is not yet what core built on (item 217).
      if (waitingHere()) return;
      const words = JSON.stringify(now);
      if (words === told.current) return;
      told.current = words;
      void ipc().claudeMdEditor(project, now).catch(() => undefined);
    },
    [project, waitingHere],
  );
  const latest = useRef(state);
  useLayoutEffect(() => {
    latest.current = state;
  });
  const stateWords = JSON.stringify(state);
  useEffect(() => {
    const timer = setTimeout(() => tell(latest.current), TELL_MS);
    return () => clearTimeout(timer);
  }, [stateWords, tell]);

  // A change the user accepted on a card arrives unsaved, once its file is read, as one step to undo.
  const arrivedFile = arrived?.file ?? null;
  const arrivedRead = arrivedFile !== null && files[arrivedFile].read !== null;
  useEffect(() => {
    if (arrived === null || !arrivedRead) return;
    // What a change from outside asks of the view: it arrives once, through the store.
    // eslint-disable-next-line react-hooks/set-state-in-effect
    setKind(arrived.file);
    setEditing(true);
    setHighlight(null);
    // Read only after the change arrived, the file may have changed since core built it: the
    // editor keeps the version it was made for, so Save is refused until a reload (item 216).
    const read = now.current.files[arrived.file].read;
    const late =
      read !== null && arrived.version !== null && arrived.version !== undefined && readAt.current[arrived.file] >= arrived.arrivedMs && read.version !== arrived.version;
    edit(arrived.file, arrived.text, false);
    if (late) change(arrived.file, { read: { ...read, version: arrived.version! }, problem: CHANGED_SINCE });
    editTaken(arrived.serial);
    if (!waitingHere()) setHeld(project, false);
  }, [arrived, arrivedRead, editTaken, edit, change, project, setHeld, waitingHere]);

  const save = () => {
    if (file.read === null) return;
    const which = kind;
    const sent = file.draft;
    ipc()
      .claudeMdSave(which, root, sent, file.read.version)
      .then(
        // What was typed or accepted while it was on its way stays, and reads as unsaved.
        (read) =>
          setFiles((was) => {
            const same = was[which].draft === sent;
            return { ...was, [which]: { ...was[which], read, draft: same ? read.text : was[which].draft, problem: null, saved: same } };
          }),
        (e: unknown) => change(which, { problem: errorText(e), saved: false }),
      );
  };

  const select = (el: HTMLTextAreaElement) => {
    setHighlight(el.selectionStart === el.selectionEnd ? null : { file: kind, start: el.selectionStart, end: el.selectionEnd });
  };
  const tab = (which: ClaudeMdKind, label: string) => {
    const of = files[which];
    return (
      <button type="button" role="tab" className="button" aria-selected={kind === which} disabled={which === "project" && root === null} onClick={() => setKind(which)}>
        {label}
        {dirty(of) ? " *" : ""}
        {of.read !== null && <span className="claude-md-cost mono"> about {aboutTokens(of.draft).toLocaleString()} tokens</span>}
      </button>
    );
  };
  const kept = highlight !== null && highlight.file === kind && !focused ? highlight : null;

  return (
    <section
      ref={whole}
      className={className}
      role={modal ? "dialog" : "region"}
      aria-modal={modal || undefined}
      aria-label={`CLAUDE.md for ${name}`}
      style={modal ? undefined : ({ "--preview-width": `${width / 10}%` } as CSSProperties)}
      onKeyDown={(e) => {
        const way = historyKey(e);
        if (way === null) return;
        e.preventDefault();
        step(way);
      }}
    >
      {!modal && <InstructionsGrip width={width} onDrag={setDragged} />}
      {modal ? (
        <div className="commands-head">
          <h2>CLAUDE.md</h2>
          <button type="button" className="button commands-close" onClick={() => closeClaudeMd(false)}>
            Close <kbd>Esc</kbd>
          </button>
        </div>
      ) : (
        <InstructionsHead project={project} current="claudeMd" onClose={() => closeClaudeMd(false)} />
      )}
      <div className="claude-md-bar">
        <div role="tablist" aria-label="Which file" className="claude-md-tabs">
          {tab("project", "This project")}
          {tab("global", "Global")}
        </div>
        <div role="group" aria-label="How to show it" className="claude-md-tabs">
          <button type="button" className="button" aria-pressed={!editing} onClick={() => setEditing(false)}>
            Formatted
          </button>
          <button type="button" className="button" aria-pressed={editing} onClick={() => setEditing(true)}>
            Edit
          </button>
          <Tip text="The unsaved text against the file, beside the editor">
            <button type="button" className="button" aria-pressed={diffing} onClick={() => setDiffing(!diffing)}>
              Diff
            </button>
          </Tip>
        </div>
      </div>
      {file.read && <p className="claude-md-path mono">{file.read.path}</p>}
      {file.problem && (
        <p className="notes-problem" role="alert">
          {file.problem}
        </p>
      )}
      <div className={diffing && file.read !== null ? "draft-split" : "draft-one"}>
      {file.read === null ? (
        file.problem === null && <p className="notes-empty">Reading the file…</p>
      ) : editing ? (
        <div className="claude-md-edit">
          {/* A box draws no highlight without the focus, and the user goes to the chat with one. */}
          <div ref={backdrop} className="claude-md-backdrop mono" aria-hidden="true">
            {kept ? (
              <>
                {file.draft.slice(0, kept.start)}
                <mark>{file.draft.slice(kept.start, kept.end)}</mark>
                {file.draft.slice(kept.end)}
              </>
            ) : (
              file.draft
            )}
            {"\n"}
          </div>
          <textarea
            ref={box}
            className="claude-md-text mono"
            aria-label={`${kind === "project" ? "This project's" : "The global"} CLAUDE.md`}
            value={file.draft}
            spellCheck={false}
            onChange={(e) => {
              edit(kind, e.target.value, true);
              select(e.target);
            }}
            onSelect={(e) => select(e.currentTarget)}
            onScroll={(e) => {
              if (backdrop.current) backdrop.current.scrollTop = e.currentTarget.scrollTop;
            }}
            onFocus={() => setFocused(true)}
            onBlur={() => {
              setFocused(false);
              tell(latest.current);
            }}
          />
        </div>
      ) : file.draft.trim() === "" ? (
        <p className="notes-empty">{file.read.version === null ? "There is no file here yet. Edit, then Save, makes one." : "This file is empty."}</p>
      ) : (
        <div className="claude-md-view">
          <Markdown text={file.draft} />
        </div>
      )}
      {diffing && file.read !== null && <DraftDiff saved={file.read.text} draft={file.draft} markdown />}
      </div>
      <p className="claude-md-note">
        A running session keeps what it read at its start; the next one reads what is saved here. {modal ? "" : "A session can read this, unsaved text and your highlight too, and propose changes on a card. Accepted, they arrive here unsaved."}
      </p>
      {leaving ? (
        <div className="card-actions" role="group" aria-label="Unsaved changes">
          <span className="claude-md-ask">Close without saving your changes?</span>
          <button type="button" className="button" onClick={() => useHive.setState({ claudeMdLeaving: false })}>
            Keep editing
          </button>
          <button
            type="button"
            className="button accent"
            onClick={() => {
              discarded.current = true;
              away.delete(project);
              closeClaudeMd(true);
            }}
          >
            Discard
          </button>
        </div>
      ) : (
        <div className="card-actions">
          {session !== undefined && <Optimize session={session} kind={kind} />}
          {file.saved && <span className="claude-md-ask">Saved</span>}
          {file.problem !== null && file.read !== null && (
            <Tip text="Read the file as it is on disk. Undo brings back what you typed">
              <button type="button" className="button" onClick={() => void reload(kind)}>
                Load the file again
              </button>
            </Tip>
          )}
          <Tip text="Undo, Ctrl+Z">
            <button type="button" className="button" disabled={file.past.length === 0} onClick={() => step("undo")}>
              Undo
            </button>
          </Tip>
          <Tip text="Redo, Ctrl+Y">
            <button type="button" className="button" disabled={file.future.length === 0} onClick={() => step("redo")}>
              Redo
            </button>
          </Tip>
          <button type="button" className="button accent" disabled={!dirty(file)} onClick={save}>
            Save
          </button>
        </div>
      )}
    </section>
  );
}
