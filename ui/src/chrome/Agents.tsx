// The agents editor (item 206): the third tab of the Agent Instructions room, beside a session.
// Each agent is one `.md` file, this project's, global or a plugin's (read-only). Core does the
// reading and writing; a caller names an agent by its scope and name, never by a whole path.
// Pillar 1's amendment of 2026-11-05: only Save writes, an existing agent's file or a new agent's,
// never a plugin's. As with a skill (`Skills.tsx`), core is told what the editor holds, so a
// session's tools read what the user sees, and a change or a new agent the user accepts on a card
// arrives here unsaved.

import { type CSSProperties, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Markdown } from "../chat/Markdown";
import { InstructionsGrip } from "../chat/PreviewGrip";
import { type AgentEntry, type AgentFile, type AgentsHeld, type ClaudeMd, PREVIEW_WIDTH_DEFAULT, type SkillScope } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { projectFolder, useHive } from "../store";
import { aboutTokens, CHANGED_SINCE, difference, TELL_MS } from "./ClaudeMd";
import { DraftDiff } from "./DraftDiff";
import { type History, historyKey, NO_HISTORY, recorded, redone, undone } from "./editHistory";
import { InstructionsHead, useSaved } from "./Instructions";
import { SCOPE_WORDS } from "./Skills";
import { Tip } from "./Tip";

type Open = History & { file: AgentFile; read: ClaudeMd | null; draft: string; problem: string | null; saved: boolean };

const keyOf = (file: AgentFile) => `${file.scope}\u0000${file.name}`;
const dirty = (open: Open) => open.read !== null && open.draft !== open.read.text;

/** A name a new agent may take, as core checks it: lowercase letters, digits and hyphens. */
export const NEW_NAME = /^[a-z0-9][a-z0-9-]{0,63}$/;

/** What a new agent's file starts as: the front matter the CLI reads an agent by. */
export const newAgentText = (name: string) => `---\nname: ${name}\ndescription: \n---\n\n`;

/** What was held with unsaved text as the pane went from view, for this run (as the skills pane's). */
const away = new Map<string, { files: Record<string, Open>; shown: string | null; editing: boolean }>();

/** Forgets what was held from view; for a test's clean start. */
export function forgetAgentsAway(): void {
  away.clear();
}

/** What the editor holds, as core keeps it: a draft only where it differs from the file. */
export function agentsHeld(files: Record<string, Open>): AgentsHeld {
  return { drafts: Object.values(files).filter(dirty).map((open) => ({ file: open.file, text: open.draft })) };
}

export function AgentsPane({ project, name }: { project: string; name: string }) {
  const open = useHive((s) => s.agentsOpen === project);
  if (!open) return null;
  return <Editor key={project} project={project} name={name} />;
}

function Editor({ project, name }: { project: string; name: string }) {
  const root = useHive((s) => projectFolder(s, project));
  const leaving = useHive((s) => s.agentsLeaving);
  const closeAgents = useHive((s) => s.closeAgents);
  const setDirty = useHive((s) => s.setAgentsDirty);
  const setHeld = useHive((s) => s.setAgentsHeld);
  // The oldest change waiting for this project, once its file's version is in (items 215, 216).
  const arrived = useHive((s) => s.agentEdits.find((e) => e.project === project && e.version !== undefined) ?? null);
  const waitingHere = useCallback(() => useHive.getState().agentEdits.some((e) => e.project === project), [project]);
  const editTaken = useHive((s) => s.agentEditTaken);
  // It takes the room and the width of the CLAUDE.md pane, whose divider it shares (item 174).
  const keptWidth = useHive((s) => s.settings?.previewWidth ?? null);
  const [dragged, setDragged] = useState<number | null>(null);
  const width = dragged ?? keptWidth ?? PREVIEW_WIDTH_DEFAULT;
  const [before] = useState(() => away.get(project));
  const [agents, setAgents] = useState<AgentEntry[] | null>(null);
  const [listProblem, setListProblem] = useState<string | null>(null);
  const [files, setFiles] = useState<Record<string, Open>>(before?.files ?? {});
  const [shown, setShown] = useState<string | null>(before?.shown ?? null);
  const [editing, setEditing] = useState(before?.editing ?? false);
  const [diffing, setDiffing] = useState(false);
  const [making, setMaking] = useState<{ name: string; scope: "project" | "global"; problem: string | null } | null>(null);
  const box = useRef<HTMLTextAreaElement>(null);
  const caret = useRef<number | null>(null);
  const open = shown !== null ? (files[shown] ?? null) : null;
  const readOnly = open?.file.scope === "plugin";
  const anyDirty = Object.values(files).some(dirty);

  useEffect(() => setDirty(anyDirty), [anyDirty, setDirty]);
  useEffect(() => () => setDirty(false), [setDirty]);

  const list = useCallback(() => {
    let current = true;
    ipc()
      .agentsList(root)
      .then(
        (found) => current && setAgents(found),
        (e: unknown) => current && setListProblem(errorText(e)),
      );
    return () => {
      current = false;
    };
  }, [root]);
  useEffect(() => list(), [list]);

  const change = useCallback((key: string, next: Partial<Open>) => setFiles((was) => (was[key] ? { ...was, [key]: { ...was[key], ...next } } : was)), []);

  /** Opens an agent, reading it the first time; `then` follows the read. One that is not there yet opens new, empty. */
  const show = useCallback(
    (file: AgentFile, then?: (key: string, fresh: ClaudeMd | null) => void) => {
      const key = keyOf(file);
      setShown(key);
      if (files[key]?.read) {
        then?.(key, null);
        return;
      }
      setFiles((was) => (was[key] ? was : { ...was, [key]: { ...NO_HISTORY, file, read: null, draft: "", problem: null, saved: false } }));
      ipc()
        .agentRead(file, root)
        .then(
          (read) => {
            setFiles((was) => ({ ...was, [key]: { ...(was[key] ?? { ...NO_HISTORY, file }), read, draft: read.text, problem: null, saved: false } }));
            then?.(key, read);
          },
          (e: unknown) => {
            if (then === undefined) {
              change(key, { problem: errorText(e) });
              return;
            }
            // A new agent a session proposed: no file yet, so it opens as one to make.
            const read: ClaudeMd = { text: "", path: `${file.name}.md`, version: null };
            setFiles((was) => ({ ...was, [key]: { ...(was[key] ?? { ...NO_HISTORY, file }), read, draft: "", problem: null, saved: false } }));
            then(key, null);
          },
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

  const step = useCallback(
    (way: "undo" | "redo") => {
      if (shown === null) return;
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
  useLayoutEffect(() => {
    const at = caret.current;
    const el = box.current;
    if (at === null || !el) return;
    caret.current = null;
    el.setSelectionRange(at, at);
  });

  const now = useRef({ files, shown, editing });
  // Accept & Save wrote an agent (7b.36): a new one joins the list, and one open here unchanged
  // reads again.
  useSaved(project, "agent", (file) => {
    list();
    const key = keyOf(file);
    const of = now.current.files[key];
    if (!of || of.read === null || dirty(of)) return;
    ipc()
      .agentRead(file, root)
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
      else void ipc().agentsEditor(project, null).catch(() => undefined);
    };
  }, [project, setHeld, waitingHere]);

  // Core is told what the editor holds a moment after it changes.
  const state = agentsHeld(files);
  const told = useRef("");
  const latest = useRef(state);
  useLayoutEffect(() => {
    latest.current = state;
  });
  const stateWords = JSON.stringify(state);
  useEffect(() => {
    const timer = setTimeout(() => {
      // Not while a change waits: what the editor holds is not yet what core built on (item 217).
      if (waitingHere()) return;
      const words = JSON.stringify(latest.current);
      if (words === told.current) return;
      told.current = words;
      void ipc().agentsEditor(project, latest.current).catch(() => undefined);
    }, TELL_MS);
    return () => clearTimeout(timer);
  }, [stateWords, project, waitingHere]);

  // A change or a new agent the user accepted on a card arrives unsaved, as one step to undo.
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
    const made = open.read.version === null;
    ipc()
      .agentSave(open.file, root, sent, open.read.version)
      .then(
        (read) => {
          setFiles((was) => {
            const of = was[key];
            if (!of) return was;
            const same = of.draft === sent;
            return { ...was, [key]: { ...of, read, draft: same ? read.text : of.draft, problem: null, saved: same } };
          });
          // A new agent joins the list.
          if (made) list();
        },
        (e: unknown) => change(key, { problem: errorText(e), saved: false }),
      );
  };

  /** The New agent form's Make: an unsaved new agent, its front matter filled in; Save writes it. */
  const make = () => {
    if (making === null) return;
    const wanted = making.name.trim();
    if (!NEW_NAME.test(wanted)) {
      setMaking({ ...making, problem: "A name of lowercase letters, digits and hyphens, at most 64." });
      return;
    }
    // Saved, or made here and not saved yet: either holds the name (7b.21 review finding 6).
    const taken = (o: { scope: string; name: string }) => o.scope === making.scope && o.name === wanted;
    if (agents?.some(taken) || Object.values(files).some((o) => taken(o.file))) {
      setMaking({ ...making, problem: `There is already an agent ${wanted} there.` });
      return;
    }
    const file: AgentFile = { scope: making.scope, name: wanted };
    const key = keyOf(file);
    const read: ClaudeMd = { text: "", path: `${wanted}.md`, version: null };
    setFiles((was) => ({ ...was, [key]: { ...NO_HISTORY, file, read, draft: newAgentText(wanted), problem: null, saved: false } }));
    setShown(key);
    setEditing(true);
    setMaking(null);
  };

  const groups: SkillScope[] = ["project", "global", "plugin"];
  const formatted = open !== null && !editing;
  // A new agent not saved yet shows in the list too, under its scope.
  const unsavedNew = Object.values(files).filter((o) => o.read?.version === null && !agents?.some((a) => a.scope === o.file.scope && a.name === o.file.name));

  return (
    <section
      className="side-pane claude-md claude-md-pane skills-pane agents-pane"
      role="region"
      aria-label={`Agents for ${name}`}
      style={{ "--preview-width": `${width / 10}%` } as CSSProperties}
      onKeyDown={(e) => {
        // A one-line box in the pane (the New agent form's name) keeps its own undo: the keys
        // are the open agent's history only from the agent's text or the pane itself (7b.42).
        if (e.target instanceof HTMLInputElement) return;
        const way = historyKey(e);
        if (way === null) return;
        e.preventDefault();
        step(way);
      }}
    >
      <InstructionsGrip width={width} onDrag={setDragged} />
      <InstructionsHead project={project} current="agents" onClose={() => closeAgents(false)} />
      <div className="skills-body">
        <nav className="skills-list" aria-label="Agents">
          <button type="button" className="button" aria-expanded={making !== null} onClick={() => setMaking(making ? null : { name: "", scope: "project", problem: null })}>
            New agent
          </button>
          {making && (
            <form
              className="agents-new"
              aria-label="New agent"
              onSubmit={(e) => {
                e.preventDefault();
                make();
              }}
            >
              <input aria-label="Name" value={making.name} placeholder="test-writer" spellCheck={false} onChange={(e) => setMaking({ ...making, name: e.target.value, problem: null })} />
              <select aria-label="Where" value={making.scope} onChange={(e) => setMaking({ ...making, scope: e.target.value as "project" | "global" })}>
                <option value="project">This project</option>
                <option value="global">Global</option>
              </select>
              <button type="submit" className="button">
                Make
              </button>
              {making.problem && <p className="notes-problem">{making.problem}</p>}
            </form>
          )}
          {listProblem && <p className="notes-problem">{listProblem}</p>}
          {agents === null && listProblem === null && <p className="notes-empty">Reading the agents{"…"}</p>}
          {agents !== null && agents.length === 0 && unsavedNew.length === 0 && <p className="notes-empty">There are no agents yet.</p>}
          {agents !== null &&
            groups.map((scope) => {
              const here = [
                ...agents.filter((a) => a.scope === scope).map((a) => ({ file: { scope, name: a.name }, tip: a.description ?? a.path })),
                ...unsavedNew.filter((o) => o.file.scope === scope).map((o) => ({ file: o.file, tip: "New, not saved yet" })),
              ];
              if (here.length === 0) return null;
              return (
                <div key={scope} role="group" aria-label={SCOPE_WORDS[scope]}>
                  <h3 className="skills-group">{SCOPE_WORDS[scope]}</h3>
                  {here.map(({ file, tip }) => {
                    const of = files[keyOf(file)];
                    const unsaved = of !== undefined && dirty(of);
                    return (
                      <Tip key={file.name} text={tip}>
                        <button
                          type="button"
                          className={`skills-skill${shown === keyOf(file) ? " on" : ""}${unsaved ? " unsaved" : ""}`}
                          aria-label={unsaved ? `${file.name}, unsaved` : file.name}
                          onClick={() => show(file)}
                        >
                          {file.name}
                        </button>
                      </Tip>
                    );
                  })}
                </div>
              );
            })}
        </nav>
        <div className="skills-open">
          {open === null ? (
            <p className="notes-empty">Pick an agent to read or edit it, or make a new one.</p>
          ) : (
            <>
              <div className="claude-md-bar">
                <span className="skills-title">
                  <span className="skills-scope">{SCOPE_WORDS[open.file.scope]}</span> {open.file.name}
                  {open.read !== null && <span className="claude-md-cost mono"> about {aboutTokens(open.draft).toLocaleString()} tokens</span>}
                </span>
                <div role="group" aria-label="How to show it" className="claude-md-tabs">
                  <button type="button" className="button" aria-pressed={!editing} onClick={() => setEditing(false)}>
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
              {open.read && <p className="claude-md-path mono">{open.read.version === null ? `New: ${open.read.path}, written on Save` : open.read.path}</p>}
              {open.problem && (
                <p className="notes-problem" role="alert">
                  {open.problem}
                </p>
              )}
              <div className={diffing && !readOnly && open.read !== null ? "draft-split" : "draft-one"}>
                {open.read === null ? (
                  open.problem === null && <p className="notes-empty">Reading the agent{"…"}</p>
                ) : formatted ? (
                  <div className="claude-md-view">
                    <Markdown text={open.draft} frontMatter />
                  </div>
                ) : (
                  <div className="claude-md-edit">
                    <textarea
                      ref={box}
                      className="claude-md-text mono"
                      aria-label={`The agent ${open.file.name}`}
                      value={open.draft}
                      readOnly={readOnly}
                      spellCheck={false}
                      onChange={(e) => {
                        if (shown !== null) edit(shown, e.target.value, true);
                      }}
                    />
                  </div>
                )}
                {diffing && !readOnly && open.read !== null && <DraftDiff saved={open.read.text} draft={open.draft} markdown />}
              </div>
            </>
          )}
        </div>
      </div>
      <p className="claude-md-note">
        {readOnly
          ? "A plugin's agent is read-only, since an update would overwrite a change."
          : "A session can read these, unsaved text too, and propose a change or a new agent on a card. Accepted, it arrives here unsaved, and only Save writes the file."}
      </p>
      {leaving ? (
        <div className="card-actions" role="group" aria-label="Unsaved changes">
          <span className="claude-md-ask">Close without saving your changes?</span>
          <button type="button" className="button" onClick={() => useHive.setState({ agentsLeaving: false })}>
            Keep editing
          </button>
          <button
            type="button"
            className="button accent"
            onClick={() => {
              discarded.current = true;
              away.delete(project);
              closeAgents(true);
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
