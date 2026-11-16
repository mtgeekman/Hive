// The project's task list beside the chat (7b.33; the design settled with the user on 2026-11-15
// and 2026-11-16): phases and their items, which the user changes here and a session's agent
// through its task tools, at once, with no card. Filters by status and phase, and from this
// project to its whole group. Every item says who added it and who changed it last, a session by
// its title with a link that opens it. Nothing is deleted: Drop marks it dropped.

import { useEffect, useState } from "react";
import type { Author, Phase, Status, Task, TaskList, Tile } from "../generated/core";
import { useHive } from "../store";
import { NOTE_MAX_CHARS, PHASE_NAME_MAX_CHARS, TITLE_MAX_CHARS } from "../tasks/lists";
import { groupOf } from "./GroupTabs";

const STATUSES: Status[] = ["planned", "active", "done", "dropped"];
const LABEL: Record<Status, string> = { planned: "Planned", active: "Active", done: "Done", dropped: "Dropped" };
const NO_TILES: Tile[] = [];

/** Who made a change: you, or a session by its title, else its first prompt, else its id. */
function AuthorName({ by }: { by: Author }) {
  const tiles = useHive((s) => s.overview?.tiles ?? NO_TILES);
  const openSession = useHive((s) => s.openSession);
  if (by.kind === "user") return <>you</>;
  const tile = tiles.find((t) => t.sessions.some((x) => x.id === by.id));
  const session = tile?.sessions.find((x) => x.id === by.id);
  const name = session?.title ?? session?.lastPrompt ?? by.id;
  if (!tile) return <span className="mono">{name}</span>;
  return (
    <button type="button" className="link-button" title="Open this session" onClick={() => openSession(tile.key, by.id)}>
      {name}
    </button>
  );
}

function same(a: Author, b: Author): boolean {
  return a.kind === b.kind && (a.kind === "user" || (b.kind === "session" && a.id === b.id));
}

function TaskRow({ project, task, phases, index, count }: { project: string; task: Task; phases: Phase[]; index: number; count: number }) {
  const change = useHive((s) => s.changeTasks);
  const [editing, setEditing] = useState<"title" | "note" | null>(null);
  const [text, setText] = useState("");
  const phase = phases.find((p) => p.items.some((t) => t.id === task.id))!;
  const update = (fields: Omit<Extract<Parameters<typeof change>[1], { kind: "updateTask" }>, "kind" | "task">) => change(project, { kind: "updateTask", task: task.id, ...fields });
  const save = async () => {
    const ok = await update(editing === "title" ? { title: text } : { note: text });
    if (ok) setEditing(null);
  };
  return (
    <li className={`task-item ${task.status}`} aria-label={task.title}>
      <div className="task-line">
        <select aria-label={`Status of ${task.title}`} value={task.status} onChange={(e) => void update({ status: e.target.value as Status })}>
          {STATUSES.map((s) => (
            <option key={s} value={s}>
              {LABEL[s]}
            </option>
          ))}
        </select>
        {editing === "title" ? null : <span className="task-title">{task.title}</span>}
        <span className="task-actions">
          <button type="button" className="button bare" aria-label={`Move ${task.title} up`} disabled={index === 0} onClick={() => void update({ position: index - 1 })}>
            ↑
          </button>
          <button type="button" className="button bare" aria-label={`Move ${task.title} down`} disabled={index === count - 1} onClick={() => void update({ position: index + 1 })}>
            ↓
          </button>
          {phases.length > 1 && (
            <select aria-label={`Move ${task.title} to phase`} value="" onChange={(e) => e.target.value && void update({ phase: e.target.value })}>
              <option value="">Move to…</option>
              {phases
                .filter((p) => p.id !== phase.id)
                .map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
            </select>
          )}
          <button type="button" className="button bare" onClick={() => (setEditing("title"), setText(task.title))}>
            Edit
          </button>
          <button type="button" className="button bare" onClick={() => (setEditing("note"), setText(task.note?.text ?? ""))}>
            Note
          </button>
        </span>
      </div>
      {editing !== null && (
        <form
          className="task-edit"
          onSubmit={(e) => {
            e.preventDefault();
            void save();
          }}
        >
          <input
            aria-label={editing === "title" ? `Title of ${task.title}` : `Note on ${task.title}`}
            value={text}
            maxLength={editing === "title" ? TITLE_MAX_CHARS : NOTE_MAX_CHARS}
            autoFocus
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), setEditing(null))}
          />
          <button type="submit" className="button">
            Save
          </button>
          <button type="button" className="button bare" onClick={() => setEditing(null)}>
            Cancel
          </button>
        </form>
      )}
      {task.note && editing !== "note" && (
        <div className="task-note">
          {task.note.text}{" "}
          {!same(task.note.changed.by, task.added.by) && (
            <span className="task-by">
              (<AuthorName by={task.note.changed.by} />)
            </span>
          )}
        </div>
      )}
      <div className="task-by">
        Added by <AuthorName by={task.added.by} />
        {(task.changed.atMs !== task.added.atMs || !same(task.changed.by, task.added.by)) && (
          <>
            {" "}
            · changed by <AuthorName by={task.changed.by} />
          </>
        )}
      </div>
    </li>
  );
}

function AddLine({ label, max, onAdd }: { label: string; max: number; onAdd: (text: string) => Promise<boolean> }) {
  const [text, setText] = useState("");
  return (
    <form
      className="task-add"
      onSubmit={(e) => {
        e.preventDefault();
        if (text.trim() === "") return;
        void onAdd(text).then((ok) => ok && setText(""));
      }}
    >
      <input aria-label={label} placeholder={label} value={text} maxLength={max} onChange={(e) => setText(e.target.value)} />
      <button type="submit" className="button" disabled={text.trim() === ""}>
        Add
      </button>
    </form>
  );
}

function PhaseBlock({ project, phase, list, index, shown }: { project: string; phase: Phase; list: TaskList; index: number; shown: Set<Status> }) {
  const change = useHive((s) => s.changeTasks);
  // A done phase folds to one line (decided 2026-11-15); a click opens it.
  // A fold is kept for the status it was set in: a phase marked done since folds again.
  const [fold, setFold] = useState<{ status: Status; open: boolean } | null>(null);
  const open = fold?.status === phase.status ? fold.open : phase.status !== "done";
  const setOpen = (to: boolean) => setFold({ status: phase.status, open: to });
  const items = phase.items.filter((t) => shown.has(t.status));
  const openCount = phase.items.filter((t) => t.status === "planned" || t.status === "active").length;
  const doneCount = phase.items.filter((t) => t.status === "done").length;
  const updatePhase = (fields: { name?: string; status?: Status; position?: number }) => change(project, { kind: "updatePhase", phase: phase.id, ...fields });
  const [renaming, setRenaming] = useState<string | null>(null);
  return (
    <section className={`task-phase ${phase.status}`} aria-label={phase.name}>
      <div className="task-phase-head">
        <button type="button" className="button bare" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? "▾" : "▸"}
        </button>
        {renaming === null ? (
          <h3>{phase.name}</h3>
        ) : (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void updatePhase({ name: renaming }).then((ok) => ok && setRenaming(null));
            }}
          >
            <input aria-label={`Name of ${phase.name}`} value={renaming} maxLength={PHASE_NAME_MAX_CHARS} autoFocus onChange={(e) => setRenaming(e.target.value)} onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), setRenaming(null))} />
          </form>
        )}
        <span className="tool-meta">
          {openCount} open, {doneCount} done
        </span>
        <select aria-label={`Status of phase ${phase.name}`} value={phase.status} onChange={(e) => void updatePhase({ status: e.target.value as Status })}>
          {STATUSES.map((s) => (
            <option key={s} value={s}>
              {LABEL[s]}
            </option>
          ))}
        </select>
        <button type="button" className="button bare" aria-label={`Move phase ${phase.name} up`} disabled={index === 0} onClick={() => void updatePhase({ position: index - 1 })}>
          ↑
        </button>
        <button type="button" className="button bare" aria-label={`Move phase ${phase.name} down`} disabled={index === list.phases.length - 1} onClick={() => void updatePhase({ position: index + 1 })}>
          ↓
        </button>
        <button type="button" className="button bare" onClick={() => setRenaming(phase.name)}>
          Rename
        </button>
      </div>
      {open && (
        <>
          <ol className="task-items">
            {items.map((task) => (
              <TaskRow key={task.id} project={project} task={task} phases={list.phases} index={phase.items.indexOf(task)} count={phase.items.length} />
            ))}
          </ol>
          {items.length === 0 && <p className="tool-meta">No items to show.</p>}
          <AddLine label={`New item in ${phase.name}`} max={TITLE_MAX_CHARS} onAdd={(title) => change(project, { kind: "addTask", phase: phase.id, title, status: "planned" })} />
        </>
      )}
    </section>
  );
}

function ProjectList({ project, name, shown, phase }: { project: string; name: string | null; shown: Set<Status>; phase: string }) {
  const list = useHive((s) => s.tasks[project]);
  const failed = useHive((s) => s.tasksFailed[project]);
  const loadTasks = useHive((s) => s.loadTasks);
  const change = useHive((s) => s.changeTasks);
  useEffect(() => {
    void loadTasks(project);
  }, [project, loadTasks]);
  if (failed) return <p className="tool-error">The task list could not be read: {failed}</p>;
  if (!list) return <p className="tool-meta">Reading the task list…</p>;
  const phases = list.phases.filter((p) => phase === "" || p.name === phase);
  return (
    <div className="task-project">
      {name !== null && <h2>{name}</h2>}
      {list.phases.length === 0 && <p className="tool-meta">No phases yet. Add one to start the list.</p>}
      {phases.map((p) => (
        <PhaseBlock key={p.id} project={project} phase={p} list={list} index={list.phases.indexOf(p)} shown={shown} />
      ))}
      <AddLine label="New phase" max={PHASE_NAME_MAX_CHARS} onAdd={(phaseName) => change(project, { kind: "addPhase", name: phaseName, status: "planned" })} />
    </div>
  );
}

export function TasksPane({ project }: { project: string }) {
  const tiles = useHive((s) => s.overview?.tiles ?? NO_TILES);
  const lists = useHive((s) => s.tasks);
  const [shown, setShown] = useState<Set<Status>>(() => new Set<Status>(["planned", "active"]));
  const [phase, setPhase] = useState("");
  const [wide, setWide] = useState(false);
  const group = groupOf(project, tiles);
  const members = wide && group ? group.members : tiles.filter((t) => t.key === project);
  const projects = members.length > 0 ? members.map((t) => t.key) : [project];
  // A phase is picked by name, so the group's projects' phases of one name filter together.
  const phaseNames = [...new Set(projects.flatMap((key) => (lists[key]?.phases ?? []).map((p) => p.name)))];
  const toggle = (status: Status) => {
    const next = new Set(shown);
    if (next.has(status)) next.delete(status);
    else next.add(status);
    setShown(next);
  };
  return (
    <aside className="tasks-pane" aria-label="Tasks">
      <div className="tasks-head">
        <h2>Tasks</h2>
        <div className="tasks-filters" role="group" aria-label="Show">
          {STATUSES.map((s) => (
            <button key={s} type="button" className="button bare" aria-pressed={shown.has(s)} onClick={() => toggle(s)}>
              {LABEL[s]}
            </button>
          ))}
          <select aria-label="Phase" value={phase} onChange={(e) => setPhase(e.target.value)}>
            <option value="">All phases</option>
            {phaseNames.map((n) => (
              <option key={n} value={n}>
                {n}
              </option>
            ))}
          </select>
          {group && (
            <button type="button" className="button bare" aria-pressed={wide} onClick={() => setWide(!wide)}>
              Whole group
            </button>
          )}
        </div>
      </div>
      <div className="tasks-body">
        {projects.map((key) => (
          <ProjectList key={key} project={key} name={projects.length > 1 ? (tiles.find((t) => t.key === key)?.name ?? key) : null} shown={shown} phase={phase} />
        ))}
      </div>
    </aside>
  );
}
