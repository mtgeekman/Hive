// The skills editor (item 176): beside a session, each skill's files, marked global, this project's
// or a plugin's. Core does the reading and writing, and a caller names a file by its skill and its
// path in it, never by a whole path. Pillar 1's amendment of 2026-11-02: only Save writes, a text
// file that already exists, and never a plugin's. As with a CLAUDE.md (`ClaudeMd.tsx`), core is told
// what the editor holds, so a session's tools read what the user sees, and a change the user accepts
// on a card arrives here unsaved.

import { type CSSProperties, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { highlightOnce, languageOfFile } from "../chat/code";
import { Markdown } from "../chat/Markdown";
import { DraftDiff } from "./DraftDiff";
import { InstructionsHead, useSaved } from "./Instructions";
import { InstructionsGrip } from "../chat/PreviewGrip";
import { type ClaudeMd, PREVIEW_WIDTH_DEFAULT, type Skill, type SkillFile, type SkillScope, type SkillsHeld } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { projectFolder, useHive } from "../store";
import { aboutTokens, CHANGED_SINCE, difference, TELL_MS } from "./ClaudeMd";
import { type History, historyKey, NO_HISTORY, recorded, redone, undone } from "./editHistory";
import { Tip } from "./Tip";

const SKILL_MD = "SKILL.md";

/** One word for where a skill is, which the list and the file's head both say. */
export const SCOPE_WORDS: Record<SkillScope, string> = { project: "This project", global: "Global", plugin: "Plugin, read-only" };

type Open = History & { file: SkillFile; read: ClaudeMd | null; draft: string; problem: string | null; saved: boolean };
type Highlight = { key: string; start: number; end: number };

const keyOf = (file: SkillFile) => `${file.scope}\u0000${file.skill}\u0000${file.path}`;
const dirty = (open: Open) => open.read !== null && open.draft !== open.read.text;
const isMarkdown = (path: string) => /\.(md|markdown)$/i.test(path);
const utf8Length = (text: string) => new TextEncoder().encode(text).length;

/** What was held with unsaved text as the pane went from view, for this run (as the CLAUDE.md pane's). */
const away = new Map<string, { files: Record<string, Open>; shown: string | null; editing: boolean }>();

/** Forgets what was held from view; for a test's clean start. */
export function forgetSkillsAway(): void {
  away.clear();
}

/** What the editor holds, as core keeps it: a draft only where it differs from the file. */
export function skillsHeld(files: Record<string, Open>, highlight: Highlight | null): SkillsHeld {
  const of = highlight && files[highlight.key];
  const shown = highlight && of ? of.draft.slice(highlight.start, highlight.end) : "";
  return {
    drafts: Object.values(files)
      .filter(dirty)
      .map((open) => ({ file: open.file, text: open.draft })),
    highlight: highlight && of && shown ? { file: of.file, start: utf8Length(of.draft.slice(0, highlight.start)), text: shown } : null,
  };
}

export function SkillsPane({ project, name }: { project: string; name: string }) {
  const open = useHive((s) => s.skillsOpen === project);
  if (!open) return null;
  return <Editor key={project} project={project} name={name} />;
}

function Editor({ project, name }: { project: string; name: string }) {
  const root = useHive((s) => projectFolder(s, project));
  const leaving = useHive((s) => s.skillsLeaving);
  const closeSkills = useHive((s) => s.closeSkills);
  const setDirty = useHive((s) => s.setSkillsDirty);
  const setHeld = useHive((s) => s.setSkillsHeld);
  // The oldest change waiting for this project, once its file's version is in (items 215, 216).
  const arrived = useHive((s) => s.skillEdits.find((e) => e.project === project && e.version !== undefined) ?? null);
  const waitingHere = useCallback(() => useHive.getState().skillEdits.some((e) => e.project === project), [project]);
  const editTaken = useHive((s) => s.skillEditTaken);
  // It takes the room and the width of the CLAUDE.md pane, whose divider it shares (item 174).
  const keptWidth = useHive((s) => s.settings?.previewWidth ?? null);
  const [dragged, setDragged] = useState<number | null>(null);
  const width = dragged ?? keptWidth ?? PREVIEW_WIDTH_DEFAULT;
  const [before] = useState(() => away.get(project));
  const [skills, setSkills] = useState<Skill[] | null>(null);
  const [listProblem, setListProblem] = useState<string | null>(null);
  const [files, setFiles] = useState<Record<string, Open>>(before?.files ?? {});
  const [shown, setShown] = useState<string | null>(before?.shown ?? null);
  const [editing, setEditing] = useState(before?.editing ?? false);
  // The diff of the unsaved text against the file, beside the editor (item 200).
  const [diffing, setDiffing] = useState(false);
  const [focused, setFocused] = useState(false);
  const [highlight, setHighlight] = useState<Highlight | null>(null);
  const box = useRef<HTMLTextAreaElement>(null);
  const backdrop = useRef<HTMLDivElement>(null);
  const colors = useRef<HTMLDivElement>(null);
  const caret = useRef<number | null>(null);
  const open = shown !== null ? (files[shown] ?? null) : null;
  const readOnly = open?.file.scope === "plugin";
  const anyDirty = Object.values(files).some(dirty);

  useEffect(() => setDirty(anyDirty), [anyDirty, setDirty]);
  useEffect(() => () => setDirty(false), [setDirty]);

  useEffect(() => {
    let current = true;
    ipc()
      .skillsList(root)
      .then(
        (list) => current && setSkills(list),
        (e: unknown) => current && setListProblem(errorText(e)),
      );
    return () => {
      current = false;
    };
  }, [root]);

  const change = useCallback((key: string, next: Partial<Open>) => setFiles((was) => (was[key] ? { ...was, [key]: { ...was[key], ...next } } : was)), []);

  /** Opens a file, reading it the first time; what comes with `then` follows the read. */
  const show = useCallback(
    (file: SkillFile, then?: (key: string, fresh: ClaudeMd | null) => void) => {
      const key = keyOf(file);
      setShown(key);
      setHighlight(null);
      if (files[key]?.read) {
        then?.(key, null);
        return;
      }
      setFiles((was) => (was[key] ? was : { ...was, [key]: { ...NO_HISTORY, file, read: null, draft: "", problem: null, saved: false } }));
      ipc()
        .skillRead(file, root)
        .then(
          (read) => {
            setFiles((was) => ({ ...was, [key]: { ...(was[key] ?? { ...NO_HISTORY, file }), read, draft: read.text, problem: null, saved: false } }));
            then?.(key, read);
          },
          (e: unknown) => change(key, { problem: errorText(e) }),
        );
    },
    [root, change, files],
  );

  /** A change of the text, which the history keeps; `typing` joins the step before it. */
  const edit = useCallback((key: string, text: string, typing: boolean) => {
    setFiles((was) => {
      const of = was[key];
      if (!of || of.draft === text) return was;
      return { ...was, [key]: { ...of, ...recorded(of, of.draft, typing ? Date.now() : null), draft: text, saved: false } };
    });
  }, []);

  /** The user's Load the file again: what was typed is one Undo away. */
  const reload = (key: string, file: SkillFile) =>
    ipc()
      .skillRead(file, root)
      .then(
        (read) => {
          edit(key, read.text, false);
          change(key, { read, problem: null, saved: false });
        },
        (e: unknown) => change(key, { problem: errorText(e) }),
      );

  const step = useCallback(
    (way: "undo" | "redo") => {
      if (shown === null) return;
      setHighlight(null);
      setFiles((was) => {
        const of = was[shown];
        if (!of) return was;
        const next = way === "undo" ? undone(of, of.draft) : redone(of, of.draft);
        if (next === null) return was;
        const changed = difference(of.draft, next.text);
        caret.current = changed.from + changed.words.length;
        return { ...was, [shown]: { ...of, ...next.history, draft: next.text, saved: false } };
      });
    },
    [shown],
  );
  // As in the CLAUDE.md pane: the box's own history is not used, and its menu's Undo comes here.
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
  useLayoutEffect(() => {
    const at = caret.current;
    const el = box.current;
    if (at === null || !el) return;
    caret.current = null;
    el.setSelectionRange(at, at);
    if (document.activeElement === el) {
      el.blur();
      el.focus();
    }
  });

  const now = useRef({ files, shown, editing });
  // Accept & Save wrote a skill's file (7b.36): one open here unchanged reads again.
  useSaved(project, "skill", (file) => {
    const key = keyOf(file);
    const of = now.current.files[key];
    if (!of || of.read === null || dirty(of)) return;
    ipc()
      .skillRead(file, root)
      .then(
        (read) => setFiles((was) => (was[key] && !dirty(was[key]) ? { ...was, [key]: { ...was[key], read, draft: read.text, problem: null, saved: false } } : was)),
        (e: unknown) => change(key, { problem: errorText(e) }),
      );
  });
  const discarded = useRef(false);
  useLayoutEffect(() => {
    now.current = { files, shown, editing };
    if (!discarded.current && Object.values(files).some(dirty)) away.set(project, now.current);
    else away.delete(project);
  });
  useEffect(() => {
    // A change still waiting keeps the star until it is in, and core keeps what it built on (item 217).
    if (!waitingHere()) setHeld(project, false);
    return () => {
      if (waitingHere() || (!discarded.current && Object.values(now.current.files).some(dirty))) setHeld(project, true);
      else void ipc().skillsEditor(project, null).catch(() => undefined);
    };
  }, [project, setHeld, waitingHere]);

  // Core is told what the editor holds a moment after it changes, and at once as the box loses the
  // focus, which comes before any click on a card.
  const state = skillsHeld(files, highlight);
  const told = useRef("");
  const tell = useCallback(
    (held: SkillsHeld) => {
      // Not while a change waits: what the editor holds is not yet what core built on (item 217).
      if (waitingHere()) return;
      const words = JSON.stringify(held);
      if (words === told.current) return;
      told.current = words;
      void ipc().skillsEditor(project, held).catch(() => undefined);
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
  useEffect(() => {
    if (arrived === null) return;
    const { file, text, serial, version, arrivedMs } = arrived;
    // What a change from outside asks of the view: it arrives once, through the store.
    // eslint-disable-next-line react-hooks/set-state-in-effect
    setEditing(true);
    show(file, (key, fresh) => {
      edit(key, text, false);
      // Read only now, after the change arrived, the file may have changed since core built it: the
      // editor keeps the version it was made for, so Save is refused until a reload (item 216).
      if (fresh && version !== null && version !== undefined && fresh.version !== version && Date.now() >= arrivedMs) {
        change(key, { read: { ...fresh, version }, problem: CHANGED_SINCE });
      }
    });
    editTaken(serial);
    if (!waitingHere()) setHeld(project, false);
  }, [arrived, editTaken, edit, show, change, project, setHeld, waitingHere]);

  const save = () => {
    if (open === null || open.read === null || shown === null) return;
    const key = shown;
    const sent = open.draft;
    ipc()
      .skillSave(open.file, root, sent, open.read.version)
      .then(
        // What was typed or accepted while it was on its way stays, and reads as unsaved.
        (read) =>
          setFiles((was) => {
            const of = was[key];
            if (!of) return was;
            const same = of.draft === sent;
            return { ...was, [key]: { ...of, read, draft: same ? read.text : of.draft, problem: null, saved: same } };
          }),
        (e: unknown) => change(key, { problem: errorText(e), saved: false }),
      );
  };

  const select = (el: HTMLTextAreaElement) => {
    if (shown === null) return;
    setHighlight(el.selectionStart === el.selectionEnd ? null : { key: shown, start: el.selectionStart, end: el.selectionEnd });
  };
  const kept = highlight !== null && highlight.key === shown && !focused ? highlight : null;
  const groups: SkillScope[] = ["project", "global", "plugin"];
  const formatted = open !== null && isMarkdown(open.file.path) && !editing;
  // The file in colour, drawn under the box, whose own text then goes clear; a file too long to
  // highlight, or of no language Hive bundles, keeps the box's own text. Each key colours the whole
  // file, under about 50 ms at the longest it is coloured, which the chat's code blocks measure.
  const paintedText = open === null || formatted ? null : open.draft;
  const paintedPath = open?.file.path ?? "";
  const painted = useMemo(() => (paintedText === null ? null : highlightOnce(paintedText, languageOfFile(paintedPath))), [paintedText, paintedPath]);
  // The layers under the box scroll with it, a file just shown or text just typed included.
  useLayoutEffect(() => {
    const top = box.current?.scrollTop ?? 0;
    if (backdrop.current) backdrop.current.scrollTop = top;
    if (colors.current) colors.current.scrollTop = top;
  });

  return (
    <section
      ref={whole}
      className="side-pane claude-md claude-md-pane skills-pane"
      role="region"
      aria-label={`Skills for ${name}`}
      style={{ "--preview-width": `${width / 10}%` } as CSSProperties}
      onKeyDown={(e) => {
        const way = historyKey(e);
        if (way === null) return;
        e.preventDefault();
        step(way);
      }}
    >
      <InstructionsGrip width={width} onDrag={setDragged} />
      <InstructionsHead project={project} current="skills" onClose={() => closeSkills(false)} />
      <div className="skills-body">
        <nav className="skills-list" aria-label="Skills">
          {listProblem && <p className="notes-problem">{listProblem}</p>}
          {skills === null && listProblem === null && <p className="notes-empty">Reading the skills{"…"}</p>}
          {skills !== null && skills.length === 0 && <p className="notes-empty">There are no skills yet.</p>}
          {skills !== null &&
            groups.map((scope) => {
              const here = skills.filter((s) => s.scope === scope);
              if (here.length === 0) return null;
              return (
                <div key={scope} role="group" aria-label={SCOPE_WORDS[scope]}>
                  <h3 className="skills-group">{SCOPE_WORDS[scope]}</h3>
                  {here.map((skill) => {
                    const inside = open?.file.scope === scope && open.file.skill === skill.name;
                    // A skill with a file holding unsaved text says so on its own row, so it shows
                    // while its files are folded away (7b.36, the user's report of 2026-11-25).
                    const unsaved = Object.values(files).some((of) => of.file.scope === scope && of.file.skill === skill.name && dirty(of));
                    return (
                      <div key={skill.name}>
                        <Tip text={skill.description ?? skill.folder}>
                          <button
                            type="button"
                            className={`skills-skill${inside ? " on" : ""}${unsaved ? " unsaved" : ""}`}
                            aria-label={unsaved ? `${skill.name}, unsaved` : undefined}
                            aria-expanded={inside}
                            onClick={() => show({ scope, skill: skill.name, path: SKILL_MD })}
                          >
                            {skill.name}
                          </button>
                        </Tip>
                        {inside && (
                          <ul className="skills-files" aria-label={`Files of ${skill.name}`}>
                            {skill.files.map((path) => {
                              const file = { scope, skill: skill.name, path };
                              const of = files[keyOf(file)];
                              // Unsaved shows in the name's colour, not a star a long name hides (item 195).
                              const unsaved = of !== undefined && dirty(of);
                              return (
                                <li key={path}>
                                  <button
                                    type="button"
                                    className={`skills-file mono${open?.file.path === path ? " on" : ""}${unsaved ? " unsaved" : ""}`}
                                    aria-label={unsaved ? `${path}, unsaved` : undefined}
                                    onClick={() => show(file)}
                                  >
                                    {path}
                                  </button>
                                </li>
                              );
                            })}
                            {skill.more && <li className="skills-more">This skill has more files than Hive lists.</li>}
                          </ul>
                        )}
                      </div>
                    );
                  })}
                </div>
              );
            })}
        </nav>
        <div className="skills-open">
          {open === null ? (
            <p className="notes-empty">Pick a skill to read or edit its files.</p>
          ) : (
            <>
              <div className="claude-md-bar">
                <span className="skills-title">
                  <span className="skills-scope">{SCOPE_WORDS[open.file.scope]}</span> {open.file.skill} <span className="mono">{open.file.path}</span>
                  {open.read !== null && <span className="claude-md-cost mono"> about {aboutTokens(open.draft).toLocaleString()} tokens</span>}
                </span>
                <div role="group" aria-label="How to show it" className="claude-md-tabs">
                  <button type="button" className="button" aria-pressed={!editing} disabled={!isMarkdown(open.file.path)} onClick={() => setEditing(false)}>
                    Formatted
                  </button>
                  <button type="button" className="button" aria-pressed={editing} onClick={() => setEditing(true)}>
                    {readOnly ? "Text" : "Edit"}
                  </button>
                  {!readOnly && (
                    <Tip text="The unsaved text against the file, beside the editor">
                      <button type="button" className="button" aria-pressed={diffing} onClick={() => setDiffing(!diffing)}>
                        Diff
                      </button>
                    </Tip>
                  )}
                </div>
              </div>
              {open.read && <p className="claude-md-path mono">{open.read.path}</p>}
              {open.problem && (
                <p className="notes-problem" role="alert">
                  {open.problem}
                </p>
              )}
              <div className={diffing && !readOnly && open.read !== null ? "draft-split" : "draft-one"}>
              {open.read === null ? (
                open.problem === null && <p className="notes-empty">Reading the file{"…"}</p>
              ) : formatted ? (
                <div className="claude-md-view">
                  <Markdown text={open.draft} frontMatter />
                </div>
              ) : (
                <div className="claude-md-edit">
                  <div ref={backdrop} className="claude-md-backdrop mono" aria-hidden="true">
                    {kept ? (
                      <>
                        {open.draft.slice(0, kept.start)}
                        <mark>{open.draft.slice(kept.start, kept.end)}</mark>
                        {open.draft.slice(kept.end)}
                      </>
                    ) : (
                      open.draft
                    )}
                    {"\n"}
                  </div>
                  {painted !== null && (
                    <div ref={colors} className="claude-md-colors mono" aria-hidden="true">
                      <span className="hljs" dangerouslySetInnerHTML={{ __html: painted }} />
                      {"\n"}
                    </div>
                  )}
                  <textarea
                    ref={box}
                    className={`claude-md-text mono${painted !== null ? " painted" : ""}`}
                    aria-label={`${open.file.path} of ${open.file.skill}`}
                    value={open.draft}
                    readOnly={readOnly}
                    spellCheck={false}
                    onChange={(e) => {
                      if (shown !== null) edit(shown, e.target.value, true);
                      select(e.target);
                    }}
                    onSelect={(e) => select(e.currentTarget)}
                    onScroll={(e) => {
                      if (backdrop.current) backdrop.current.scrollTop = e.currentTarget.scrollTop;
                      if (colors.current) colors.current.scrollTop = e.currentTarget.scrollTop;
                    }}
                    onFocus={() => setFocused(true)}
                    onBlur={() => {
                      setFocused(false);
                      tell(latest.current);
                    }}
                  />
                </div>
              )}
              {diffing && !readOnly && open.read !== null && <DraftDiff saved={open.read.text} draft={open.draft} markdown={isMarkdown(open.file.path)} />}
              </div>
            </>
          )}
        </div>
      </div>
      <p className="claude-md-note">
        {readOnly
          ? "A plugin's skill is read-only, since an update would overwrite a change."
          : "A session can read these, unsaved text and your highlight too, and propose changes on a card. Accepted, they arrive here unsaved, and only Save writes the file. A skill can run its scripts, so read a change to one closely."}
      </p>
      {leaving ? (
        <div className="card-actions" role="group" aria-label="Unsaved changes">
          <span className="claude-md-ask">Close without saving your changes?</span>
          <button type="button" className="button" onClick={() => useHive.setState({ skillsLeaving: false })}>
            Keep editing
          </button>
          <button
            type="button"
            className="button accent"
            onClick={() => {
              discarded.current = true;
              away.delete(project);
              closeSkills(true);
            }}
          >
            Discard
          </button>
        </div>
      ) : (
        open !== null &&
        !readOnly && (
          <div className="card-actions">
            {open.saved && <span className="claude-md-ask">Saved</span>}
            {open.problem !== null && open.read !== null && shown !== null && (
              <Tip text="Read the file as it is on disk. Undo brings back what you typed">
                <button type="button" className="button" onClick={() => void reload(shown, open.file)}>
                  Load the file again
                </button>
              </Tip>
            )}
            <Tip text="Undo, Ctrl+Z">
              <button type="button" className="button" disabled={open.past.length === 0} onClick={() => step("undo")}>
                Undo
              </button>
            </Tip>
            <Tip text="Redo, Ctrl+Y">
              <button type="button" className="button" disabled={open.future.length === 0} onClick={() => step("redo")}>
                Redo
              </button>
            </Tip>
            <button type="button" className="button accent" disabled={!dirty(open)} onClick={save}>
              Save
            </button>
          </div>
        )
      )}
    </section>
  );
}
