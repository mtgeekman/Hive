// The project's task list beside the chat (7b.33; the design settled with the user on 2026-11-15
// and 2026-11-16, its look direction B of the design canvas, "phase cards"): each phase a card
// with its progress, the active one marked, its items small cards tagged Now, Next or Later. The
// user changes anything here; a session's agent through its task tools, at once, with no card.
// Filters by status (each with its count) and phase, and from this project to its whole group.
// Every item says who added it and who changed it last, a session by its title, a link that opens
// it. Delete is the user's alone; deleting a phase that holds items asks first.

import { type CSSProperties, useEffect, useRef, useState } from "react";
import { useNow } from "../clock";
import { PREVIEW_WIDTH_DEFAULT, type Author, type Phase, type Status, type Task, type TaskList, type Tile, type UserChange } from "../generated/core";
import { useHive } from "../store";
import { NOTE_MAX_CHARS, PHASE_NAME_MAX_CHARS, TITLE_MAX_CHARS } from "../tasks/lists";
import { groupOf } from "./GroupTabs";
import { TasksGrip } from "./PreviewGrip";

const STATUSES: Status[] = ["active", "planned", "done", "dropped"];
const LABEL: Record<Status, string> = { planned: "Planned", active: "Active", done: "Done", dropped: "Dropped" };
const NO_TILES: Tile[] = [];

type Change = (change: UserChange) => Promise<boolean>;

/** Esc closes what is open here, not the turn behind it. */
function escape(e: React.KeyboardEvent, close: () => void) {
  if (e.key !== "Escape") return;
  e.preventDefault();
  e.stopPropagation();
  close();
}

/** A "⋯" menu: its items, each a button; it closes on a pick, Esc or a click outside it. */
function Menu({ label, items }: { label: string; items: { label: string; danger?: boolean; disabled?: boolean; act: () => void }[] }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", away);
    return () => document.removeEventListener("pointerdown", away);
  }, [open]);
  return (
    <span className="task-menu" ref={box} onKeyDown={(e) => open && escape(e, () => setOpen(false))}>
      <button type="button" className="task-icon-button" aria-label={label} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
        ⋯
      </button>
      {open && (
        <span className="task-menu-list" role="menu" aria-label={label}>
          {items.map((item, i) => (
            <button
              // A label can repeat (two phases of one name, review finding 10): the place cannot.
              key={`${i}:${item.label}`}
              type="button"
              role="menuitem"
              className={item.danger ? "danger" : undefined}
              disabled={item.disabled}
              onClick={() => {
                setOpen(false);
                item.act();
              }}
            >
              {item.label}
            </button>
          ))}
        </span>
      )}
    </span>
  );
}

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

/** A small hex in the author's colour: honey for you, blue for a session. */
function AuthorMark({ by }: { by: Author }) {
  return <span className={`task-author-mark ${by.kind}`} aria-hidden="true" />;
}

function same(a: Author, b: Author): boolean {
  return a.kind === b.kind && (a.kind === "user" || (b.kind === "session" && a.id === b.id));
}

/** How long ago, in a word or two. */
function ago(ms: number, now: number): string {
  const s = Math.max(0, Math.round((now - ms) / 1000));
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86_400) return `${Math.round(s / 3600)} h ago`;
  return `${Math.round(s / 86_400)} d ago`;
}

/** An item's tag: Now while active; the first planned one is Next, the rest Later. */
function tagOf(task: Task, phase: Phase): string {
  if (task.status === "active") return "Now";
  if (task.status === "done") return "Done";
  if (task.status === "dropped") return "Dropped";
  const first = phase.items.find((t) => t.status === "planned");
  return first?.id === task.id ? "Next" : "Later";
}

function TextEdit({ label, initial, max, onSave, onClose }: { label: string; initial: string; max: number; onSave: (text: string) => Promise<boolean>; onClose: () => void }) {
  const [text, setText] = useState(initial);
  return (
    <form
      className="task-edit"
      onSubmit={(e) => {
        e.preventDefault();
        void onSave(text).then((ok) => ok && onClose());
      }}
    >
      <input aria-label={label} value={text} maxLength={max} autoFocus onChange={(e) => setText(e.target.value)} onKeyDown={(e) => escape(e, onClose)} />
      <button type="submit" className="button">
        Save
      </button>
      <button type="button" className="button bare" onClick={onClose}>
        Cancel
      </button>
    </form>
  );
}

function TaskCard({ project, task, phase, phases, shown, change }: { project: string; task: Task; phase: Phase; phases: Phase[]; shown: Task[]; change: Change }) {
  const [editing, setEditing] = useState<"title" | "note" | null>(null);
  const [moving, setMoving] = useState(false);
  const now = useNow(60_000);
  // Up and down go past the item shown next to it, not a hidden one (review finding 5): to its
  // place in the phase.
  const at = shown.indexOf(task);
  const above = at > 0 ? phase.items.indexOf(shown[at - 1]!) : null;
  const below = at >= 0 && at < shown.length - 1 ? phase.items.indexOf(shown[at + 1]!) : null;
  const tag = tagOf(task, phase);
  const update = (fields: Omit<Extract<UserChange, { kind: "updateTask" }>, "kind" | "task">) => change({ kind: "updateTask", task: task.id, ...fields });
  const statusItems = STATUSES.filter((s) => s !== task.status).map((s) => ({ label: s === "active" ? "Start (active)" : s === "dropped" ? "Drop" : `Mark ${LABEL[s].toLowerCase()}`, act: () => void update({ status: s }) }));
  const others = phases.filter((p) => p.id !== phase.id);
  return (
    <li className={`task-card ${task.status}`} aria-label={task.title} data-project={project}>
      <span className={`task-tag ${tag.toLowerCase()}`}>{tag}</span>
      <div className="task-body">
        {editing === "title" ? (
          <TextEdit label={`Title of ${task.title}`} initial={task.title} max={TITLE_MAX_CHARS} onSave={(title) => update({ title })} onClose={() => setEditing(null)} />
        ) : (
          <div className="task-title">{task.title}</div>
        )}
        {editing === "note" ? (
          <TextEdit label={`Note on ${task.title}`} initial={task.note?.text ?? ""} max={NOTE_MAX_CHARS} onSave={(note) => update({ note })} onClose={() => setEditing(null)} />
        ) : (
          task.note && (
            <div className="task-note">
              {task.note.text}
              {!same(task.note.changed.by, task.added.by) && (
                <span className="task-by-inline">
                  {" "}
                  · <AuthorName by={task.note.changed.by} />
                </span>
              )}
            </div>
          )
        )}
        <div className="task-by">
          <AuthorMark by={task.added.by} />
          <span>
            <AuthorName by={task.added.by} />
            {(task.changed.atMs !== task.added.atMs || !same(task.changed.by, task.added.by)) && (
              <>
                {" "}
                · changed by <AuthorName by={task.changed.by} />
              </>
            )}{" "}
            · {ago(task.changed.atMs, now)}
          </span>
        </div>
      </div>
      <Menu
        label={`Actions for ${task.title}`}
        items={[
          ...statusItems,
          { label: "Edit title", act: () => setEditing("title") },
          { label: task.note ? "Edit note" : "Add a note", act: () => setEditing("note") },
          { label: "Move up", disabled: above === null, act: () => above !== null && void update({ position: above }) },
          { label: "Move down", disabled: below === null, act: () => below !== null && void update({ position: below }) },
          ...(others.length > 0 ? [{ label: "Move to…", act: () => setMoving(true) }] : []),
          { label: "Delete", danger: true, act: () => void change({ kind: "deleteTask", task: task.id }) },
        ]}
      />
      {moving && (
        <MoveTo
          task={task}
          phases={others}
          onCancel={() => setMoving(false)}
          onPick={(to) => {
            setMoving(false);
            void update({ phase: to });
          }}
        />
      )}
    </li>
  );
}

/** Where an item goes: every other phase, its name whole however long (the user's report of
 * 2026-11-16: the menu ran long names over each other). */
function MoveTo({ task, phases, onPick, onCancel }: { task: Task; phases: Phase[]; onPick: (phase: string) => void; onCancel: () => void }) {
  return (
    <div className="dialog-backdrop" onKeyDown={(e) => escape(e, onCancel)}>
      <section className="dialog task-move-dialog" role="dialog" aria-modal="true" aria-labelledby="task-move-title">
        <h2 id="task-move-title">Move “{task.title}” to</h2>
        <ul className="task-move-list">
          {phases.map((p, i) => (
            <li key={p.id}>
              <button type="button" className="task-move-choice" autoFocus={i === 0} onClick={() => onPick(p.id)}>
                <span className="task-move-name">{p.name}</span>
                <span className="task-move-status">{LABEL[p.status]}</span>
              </button>
            </li>
          ))}
        </ul>
        <div className="task-delete-actions">
          <button type="button" className="button" onClick={onCancel}>
            Cancel
          </button>
        </div>
      </section>
    </div>
  );
}

/** The question before a phase that holds items goes, with them. */
function DeletePhase({ phase, onCancel, onDelete }: { phase: Phase; onCancel: () => void; onDelete: () => void }) {
  const count = phase.items.length;
  const byStatus = STATUSES.map((s) => [s, phase.items.filter((t) => t.status === s).length] as const).filter(([, n]) => n > 0);
  const shown = phase.items.slice(0, 3);
  return (
    <div className="dialog-backdrop" onKeyDown={(e) => escape(e, onCancel)}>
      <section className="dialog task-delete-dialog" role="alertdialog" aria-modal="true" aria-labelledby="task-delete-title">
        <h2 id="task-delete-title">Delete “{phase.name}”?</h2>
        <p>
          This phase still holds{" "}
          <strong className="task-danger-text">
            {count} {count === 1 ? "item" : "items"}
          </strong>
          : {byStatus.map(([s, n]) => `${n} ${LABEL[s].toLowerCase()}`).join(", ")}. Deleting it removes them too, for good, and no session can bring them back.
        </p>
        <ul className="task-delete-list">
          {shown.map((t) => (
            <li key={t.id}>{t.title}</li>
          ))}
          {count > shown.length && <li>and {count - shown.length} more</li>}
        </ul>
        <p className="task-delete-hint">To keep them, move them to another phase first, or drop the phase instead: dropped work stays findable.</p>
        <div className="task-delete-actions">
          <button type="button" className="button" autoFocus onClick={onCancel}>
            Cancel
          </button>
          <button type="button" className="button task-danger" onClick={onDelete}>
            Delete phase and {count} {count === 1 ? "item" : "items"}
          </button>
        </div>
      </section>
    </div>
  );
}

/** A phase's progress: a ring of its done items among those not dropped. */
function Ring({ done, total, status }: { done: number; total: number; status: Status }) {
  const r = 15;
  const length = 2 * Math.PI * r;
  const part = total === 0 ? 0 : done / total;
  return (
    <svg className={`task-ring ${status}`} width="34" height="34" viewBox="0 0 36 36" role="img" aria-label={`${done} of ${total} done`}>
      <circle cx="18" cy="18" r={r} className="task-ring-track" />
      {part > 0 && <circle cx="18" cy="18" r={r} className="task-ring-done" strokeDasharray={`${part * length} ${length}`} transform="rotate(-90 18 18)" />}
      {total > 0 && done === total && <path d="M11 18 l5 5 l9 -10" className="task-ring-tick" />}
    </svg>
  );
}

function PhaseCard({ project, phase, list, shown, change }: { project: string; phase: Phase; list: TaskList; shown: Set<Status>; change: Change }) {
  const index = list.phases.indexOf(phase);
  // An active phase opens; the rest fold to one line until opened. A fold is kept for the status
  // it was set in, so a phase marked active since opens.
  const [fold, setFold] = useState<{ status: Status; open: boolean } | null>(null);
  const open = fold?.status === phase.status ? fold.open : phase.status === "active";
  const [renaming, setRenaming] = useState(false);
  const [asking, setAsking] = useState(false);
  const [adding, setAdding] = useState("");
  const items = phase.items.filter((t) => shown.has(t.status));
  const counted = phase.items.filter((t) => t.status !== "dropped");
  const done = counted.filter((t) => t.status === "done").length;
  const working = phase.items.filter((t) => t.status === "active").length;
  const updatePhase = (fields: { name?: string; status?: Status; position?: number }) => change({ kind: "updatePhase", phase: phase.id, ...fields });
  const remove = () => void change({ kind: "deletePhase", phase: phase.id });
  const summary = `${LABEL[phase.status]} · ${done} of ${counted.length} done${working > 0 ? ` · ${working} in progress` : ""}`;
  return (
    <section className={`task-phase-card ${phase.status}${open ? " open" : ""}`} aria-label={phase.name}>
      <div className="task-phase-head">
        <Ring done={done} total={counted.length} status={phase.status} />
        <button type="button" className="task-phase-title" aria-expanded={open} onClick={() => setFold({ status: phase.status, open: !open })}>
          <h3>{phase.name}</h3>
          <span className="task-phase-summary">{summary}</span>
        </button>
        {phase.status === "planned" && (
          <button type="button" className="button" onClick={() => void updatePhase({ status: "active" })}>
            Make active
          </button>
        )}
        <Menu
          label={`Actions for phase ${phase.name}`}
          items={[
            ...STATUSES.filter((s) => s !== phase.status).map((s) => ({ label: s === "dropped" ? "Drop" : `Mark ${LABEL[s].toLowerCase()}`, act: () => void updatePhase({ status: s }) })),
            { label: "Rename", act: () => setRenaming(true) },
            { label: "Move up", disabled: index === 0, act: () => void updatePhase({ position: index - 1 }) },
            { label: "Move down", disabled: index === list.phases.length - 1, act: () => void updatePhase({ position: index + 1 }) },
            { label: "Delete", danger: true, act: () => (phase.items.length > 0 ? setAsking(true) : remove()) },
          ]}
        />
      </div>
      {renaming && (
        <div className="task-phase-rename">
          <TextEdit label={`Name of ${phase.name}`} initial={phase.name} max={PHASE_NAME_MAX_CHARS} onSave={(name) => updatePhase({ name })} onClose={() => setRenaming(false)} />
        </div>
      )}
      {open && (
        <div className="task-phase-items">
          <ol className="task-cards">
            {items.map((task) => (
              <TaskCard key={task.id} project={project} task={task} phase={phase} phases={list.phases} shown={items} change={change} />
            ))}
          </ol>
          {items.length === 0 && <p className="task-empty">{phase.items.length === 0 ? "No items yet." : "No items to show with these filters."}</p>}
          <form
            className="task-add"
            onSubmit={(e) => {
              e.preventDefault();
              if (adding.trim() === "") return;
              void change({ kind: "addTask", phase: phase.id, title: adding, status: "planned" }).then((ok) => ok && setAdding(""));
            }}
          >
            <input aria-label={`New item in ${phase.name}`} placeholder="+ Add an item" value={adding} maxLength={TITLE_MAX_CHARS} onChange={(e) => setAdding(e.target.value)} />
          </form>
        </div>
      )}
      {asking && (
        <DeletePhase
          phase={phase}
          onCancel={() => setAsking(false)}
          onDelete={() => {
            setAsking(false);
            remove();
          }}
        />
      )}
    </section>
  );
}

function ProjectList({ project, name, shown, phase, finished }: { project: string; name: string | null; shown: Set<Status>; phase: string; finished: boolean }) {
  const list = useHive((s) => s.tasks[project]);
  const failed = useHive((s) => s.tasksFailed[project]);
  const loadTasks = useHive((s) => s.loadTasks);
  const changeTasks = useHive((s) => s.changeTasks);
  const change: Change = (c) => changeTasks(project, c);
  useEffect(() => {
    void loadTasks(project);
  }, [project, loadTasks]);
  if (failed) return <p className="tool-error">The task list could not be read: {failed}</p>;
  if (!list) return <p className="task-empty">Reading the task list…</p>;
  // A phase picked by name shows whatever its status; otherwise finished ones only when shown.
  const phases = list.phases.filter((p) => (phase === "" ? finished || (p.status !== "done" && p.status !== "dropped") : p.name === phase));
  return (
    <div className="task-project">
      {name !== null && <h2 className="task-project-name">{name}</h2>}
      {list.phases.length === 0 && <p className="task-empty">No phases yet. Add one with + to start the list.</p>}
      {list.phases.length > 0 && phases.length === 0 && phase === "" && <p className="task-empty">Every phase is finished: Finished phases shows them.</p>}
      {phases.map((p) => (
        <PhaseCard key={p.id} project={project} phase={p} list={list} shown={shown} change={change} />
      ))}
    </div>
  );
}

export function TasksPane({ project }: { project: string }) {
  const tiles = useHive((s) => s.overview?.tiles ?? NO_TILES);
  const lists = useHive((s) => s.tasks);
  const failed = useHive((s) => s.tasksFailed);
  const changeTasks = useHive((s) => s.changeTasks);
  const [shown, setShown] = useState<Set<Status>>(() => new Set<Status>(["planned", "active"]));
  const [phase, setPhase] = useState("");
  const [wide, setWide] = useState(false);
  // Finished phases (done or dropped) are hidden until shown, kept in settings (7b.34).
  const finishedShown = useHive((s) => s.settings?.tasksFinishedShown ?? false);
  const setFinishedShown = useHive((s) => s.setTasksFinishedShown);
  const [naming, setNaming] = useState<string | null>(null);
  // The room's width, which the preview, the agents and the git pane keep too: they take turns there.
  const [dragged, setDragged] = useState<number | null>(null);
  const keptWidth = useHive((s) => s.settings?.previewWidth ?? null);
  const width = dragged ?? keptWidth ?? PREVIEW_WIDTH_DEFAULT;
  const group = groupOf(project, tiles);
  const members = wide && group ? group.members : tiles.filter((t) => t.key === project);
  const projects = members.length > 0 ? members.map((t) => t.key) : [project];
  const all = projects.flatMap((key) => lists[key]?.phases ?? []);
  // A phase is picked by name, so the group's projects' phases of one name filter together.
  const phaseNames = [...new Set(all.map((p) => p.name))];
  // A phase picked and since renamed or deleted picks none (review finding 6), and stays none
  // when a phase of that name comes later (re-review RR5): the filter is cleared, once the lists
  // are read, not hidden.
  // A list that failed to read is as read as it will be (third round T1).
  const read = projects.every((key) => key in lists || key in failed);
  if (phase !== "" && read && !phaseNames.includes(phase)) setPhase("");
  const picked = phaseNames.includes(phase) ? phase : "";
  // The pills count the items of the phases that show (review finding 6).
  const showing = all.filter((p) => (picked === "" ? finishedShown || (p.status !== "done" && p.status !== "dropped") : p.name === picked));
  const count = (s: Status) => showing.flatMap((p) => p.items).filter((t) => t.status === s).length;
  const finished = all.filter((p) => p.status === "done" || p.status === "dropped").length;
  const toggle = (status: Status) => {
    const next = new Set(shown);
    if (next.has(status)) next.delete(status);
    else next.add(status);
    setShown(next);
  };
  return (
    <aside className="side-pane tasks-pane" aria-label="Tasks" style={{ "--preview-width": `${width / 10}%` } as CSSProperties}>
      <TasksGrip width={width} onDrag={setDragged} />
      <div className="tasks-head">
        <h2>Tasks</h2>
        <div className="tasks-filters" role="group" aria-label="Show">
          {STATUSES.map((s) => (
            <button key={s} type="button" className={`task-pill ${s}`} aria-pressed={shown.has(s)} aria-label={LABEL[s]} onClick={() => toggle(s)}>
              {LABEL[s]} <span className="task-pill-count">{count(s)}</span>
            </button>
          ))}
          <button type="button" className="task-pill" aria-pressed={finishedShown} aria-label="Finished phases" onClick={() => setFinishedShown(!finishedShown)}>
            Finished phases <span className="task-pill-count">{finished}</span>
          </button>
        </div>
        <button type="button" className="task-add-phase" aria-label="Add a phase" title="Add a phase" onClick={() => setNaming("")}>
          +
        </button>
      </div>
      {(phaseNames.length > 1 || group) && (
        <div className="tasks-subhead">
          {phaseNames.length > 1 && (
            <select aria-label="Phase" value={picked} onChange={(e) => setPhase(e.target.value)}>
              <option value="">All phases</option>
              {phaseNames.map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
            </select>
          )}
          {group && (
            <button type="button" className="task-pill" aria-pressed={wide} onClick={() => setWide(!wide)}>
              Whole group
            </button>
          )}
        </div>
      )}
      {naming !== null && (
        <div className="tasks-new-phase">
          <TextEdit label="New phase" initial={naming} max={PHASE_NAME_MAX_CHARS} onSave={(name) => changeTasks(project, { kind: "addPhase", name, status: "planned" })} onClose={() => setNaming(null)} />
        </div>
      )}
      <div className="tasks-body">
        {projects.map((key) => (
          <ProjectList key={key} project={key} name={projects.length > 1 ? (tiles.find((t) => t.key === key)?.name ?? key) : null} shown={shown} phase={picked} finished={finishedShown} />
        ))}
      </div>
      {/* This project's switch (7b.46, the user, 2026-12-04): its sessions make a phase active with
          no card. The user's alone: no session tool changes it. */}
      <label className="tasks-switch">
        <input
          type="checkbox"
          checked={lists[project]?.sessionsActivate ?? false}
          disabled={!(project in lists)}
          onChange={(e) => void changeTasks(project, { kind: "sessionsActivate", on: e.target.checked })}
        />
        Sessions may make a phase active without asking
      </label>
    </aside>
  );
}
