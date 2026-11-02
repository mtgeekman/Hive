// The CLAUDE.md viewer and editor (item 157): the project's file and the global one, each shown
// formatted or edited as text. Core does the reading and writing and names the two files itself:
// this asks for one by which it is. A Save is refused when the file changed since it was read, and
// the pane says so and keeps what was typed. Pillar 1's one exception (amendment 2026-11-02).
//
// Beside a session it is a pane, so the user can work on a file with the session (item 161): core
// is told what the editor holds, so the session's tools read what the user sees, the highlight
// included, and a change the user accepts on its card arrives here unsaved. Only Save writes. In
// the Focus view, which has no conversation to work with, it is a dialog over the window.

import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Markdown } from "../chat/Markdown";
import type { ClaudeMd, ClaudeMdKind, EditorState } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { projectFolder, useHive } from "../store";
import { Tip } from "./Tip";

/** How long typing rests before core is told what the editor holds. */
export const TELL_MS = 150;

/** About how many tokens a text costs, as core's `estimate` counts: characters over 4. */
export function aboutTokens(text: string): number {
  return Math.ceil([...text].length / 4);
}

export function ClaudeMdButton({ project }: { project: string }) {
  const open = useHive((s) => s.claudeMdOpen === project);
  const openClaudeMd = useHive((s) => s.openClaudeMd);
  const closeClaudeMd = useHive((s) => s.closeClaudeMd);
  return (
    <Tip text="View or edit this project's CLAUDE.md and the global one">
      <button type="button" className="button" aria-expanded={open} onClick={() => (open ? closeClaudeMd(false) : openClaudeMd(project))}>
        CLAUDE.md
      </button>
    </Tip>
  );
}

type File = { read: ClaudeMd | null; draft: string; problem: string | null; saved: boolean };
type Highlight = { file: ClaudeMdKind; start: number; end: number };

const NOTHING: File = { read: null, draft: "", problem: null, saved: false };

const dirty = (file: File) => file.read !== null && file.draft !== file.read.text;

const utf8Length = (text: string) => new TextEncoder().encode(text).length;

/** What the editor holds, as core keeps it: a draft only where it differs from the file. */
export function editorState(files: Record<ClaudeMdKind, File>, highlight: Highlight | null): EditorState {
  const shown = highlight && files[highlight.file].draft.slice(highlight.start, highlight.end);
  return {
    projectDraft: dirty(files.project) ? files.project.draft : null,
    globalDraft: dirty(files.global) ? files.global.draft : null,
    highlight: highlight && shown ? { file: highlight.file, start: utf8Length(files[highlight.file].draft.slice(0, highlight.start)), text: shown } : null,
  };
}

/** Where two texts differ: what to select and what to type, so an edit is one small step to undo. */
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
export function ClaudeMdPane({ project, name }: { project: string; name: string }) {
  const open = useHive((s) => s.claudeMdOpen === project);
  if (!open) return null;
  return <Editor key={project} project={project} name={name} className="claude-md claude-md-pane" modal={false} />;
}

function Editor({ project, name, className, modal }: { project: string; name: string; className: string; modal: boolean }) {
  const root = useHive((s) => projectFolder(s, project));
  const leaving = useHive((s) => s.claudeMdLeaving);
  const closeClaudeMd = useHive((s) => s.closeClaudeMd);
  const setDirty = useHive((s) => s.setClaudeMdDirty);
  const edit = useHive((s) => (s.claudeMdEdit?.project === project ? s.claudeMdEdit : null));
  const editTaken = useHive((s) => s.claudeMdEditTaken);
  const [kind, setKind] = useState<ClaudeMdKind>(root === null ? "global" : "project");
  const [editing, setEditing] = useState(false);
  const [focused, setFocused] = useState(false);
  const [highlight, setHighlight] = useState<Highlight | null>(null);
  const [files, setFiles] = useState<Record<ClaudeMdKind, File>>({ project: NOTHING, global: NOTHING });
  const box = useRef<HTMLTextAreaElement>(null);
  const backdrop = useRef<HTMLDivElement>(null);
  const file = files[kind];
  const change = useCallback((which: ClaudeMdKind, next: Partial<File>) => setFiles((was) => ({ ...was, [which]: { ...was[which], ...next } })), []);
  const anyDirty = dirty(files.project) || dirty(files.global);

  useEffect(() => setDirty(anyDirty), [anyDirty, setDirty]);
  useEffect(() => () => setDirty(false), [setDirty]);

  const load = useCallback(
    (which: ClaudeMdKind) =>
      ipc()
        .claudeMdRead(which, root)
        .then(
          (read) => change(which, { read, draft: read.text, problem: null, saved: false }),
          (e: unknown) => change(which, { problem: errorText(e) }),
        ),
    [root, change],
  );
  // Both are read at once, so each tab can say what its file costs.
  useEffect(() => {
    if (root !== null) void load("project");
    void load("global");
  }, [root, load]);

  // Core is told what the editor holds, a moment after it changes and at once as the box loses the
  // focus, which comes before any click on a card; and nothing, as the editor closes.
  const state = editorState(files, highlight);
  const told = useRef("");
  const tell = useCallback(
    (now: EditorState) => {
      const words = JSON.stringify(now);
      if (words === told.current) return;
      told.current = words;
      void ipc().claudeMdEditor(project, now).catch(() => undefined);
    },
    [project],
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
  useEffect(() => () => void ipc().claudeMdEditor(project, null).catch(() => undefined), [project]);

  // A change the user accepted on a card arrives unsaved, once its file is read. Through the box's
  // own command where it can, so one Ctrl+Z takes it back.
  const pending = useRef<{ file: ClaudeMdKind; text: string } | null>(null);
  const editFile = edit?.file ?? null;
  const editRead = editFile !== null && files[editFile].read !== null;
  useEffect(() => {
    if (edit === null || !editRead) return;
    pending.current = { file: edit.file, text: edit.text };
    // What a change from outside asks of the view: it arrives once, through the store.
    // eslint-disable-next-line react-hooks/set-state-in-effect
    setKind(edit.file);
    setEditing(true);
    setHighlight(null);
    editTaken(edit.serial);
    change(edit.file, { saved: false });
  }, [edit, editRead, editTaken, change]);
  useLayoutEffect(() => {
    const next = pending.current;
    const el = box.current;
    if (next === null || !editing || kind !== next.file || el === null) return;
    pending.current = null;
    const step = difference(el.value, next.text);
    el.focus();
    el.setSelectionRange(step.from, step.to);
    const typed = document.execCommand?.(step.words ? "insertText" : "delete", false, step.words);
    if (!typed || el.value !== next.text) change(next.file, { draft: next.text });
    else change(next.file, { draft: el.value });
  });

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
    <section className={className} role={modal ? "dialog" : "region"} aria-modal={modal || undefined} aria-label={`CLAUDE.md for ${name}`}>
      <div className="commands-head">
        <h2>CLAUDE.md</h2>
        <button type="button" className="button commands-close" onClick={() => closeClaudeMd(false)}>
          Close <kbd>Esc</kbd>
        </button>
      </div>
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
        </div>
      </div>
      {file.read && <p className="claude-md-path mono">{file.read.path}</p>}
      {file.problem && (
        <p className="notes-problem" role="alert">
          {file.problem}
        </p>
      )}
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
              change(kind, { draft: e.target.value, saved: false });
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
      <p className="claude-md-note">
        A running session keeps what it read at its start; the next one reads what is saved here. {modal ? "" : "A session can read this, unsaved text and your highlight too, and propose changes on a card. Accepted, they arrive here unsaved."}
      </p>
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
              <button type="button" className="button" onClick={() => void load(kind)}>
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
  );
}
