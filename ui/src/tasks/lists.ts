// The task lists as core keeps them (7b.33, `hive_core::tasks`): what the pane counts, and the
// fake backend the plain browser preview and the UI tests run on, with the same caps, refusals
// and order rules. Ids count up from one counter, as core's do.

import type { Author, OpenCount, Phase, Stamp, Task, TaskList, UserChange } from "../generated/core";

export const TITLE_MAX_CHARS = 80;
export const NOTE_MAX_CHARS = 200;
export const PHASE_NAME_MAX_CHARS = 80;

function checked(what: string, text: string, max: number, mayBeEmpty: boolean): string {
  const trimmed = text.trim();
  if (trimmed === "" && !mayBeEmpty) throw `a ${what} is not empty`;
  if (what !== "note" && /[\r\n]/.test(trimmed)) throw `a ${what} is one line`;
  if ([...trimmed].length > max) throw `a ${what} is at most ${max} characters`;
  return trimmed;
}

export type FakeTasks = {
  lists: Record<string, TaskList>;
  next: number;
};

export function fakeTasks(): FakeTasks {
  return { lists: {}, next: 0 };
}

function stamp(by: Author, now: number): Stamp {
  return { by, atMs: now };
}

/** Runs `change` on `project`'s list as `by`, as core's `apply_user` and `run` do: the list after it. */
export function applyChange(store: FakeTasks, project: string, change: UserChange, by: Author, now: number): TaskList {
  const list: TaskList = structuredClone(store.lists[project] ?? { phases: [], sessionsActivate: false });
  const at = stamp(by, now);
  const phaseOf = (id: string): Phase => {
    const phase = list.phases.find((p) => p.id === id);
    if (!phase) throw `no phase ${JSON.stringify(id)} in this project's task list`;
    return phase;
  };
  const place = (length: number, position: number | undefined) => Math.min(position ?? length, length);
  switch (change.kind) {
    case "addPhase": {
      const name = checked("phase's name", change.name, PHASE_NAME_MAX_CHARS, false);
      const phase: Phase = { id: `p${++store.next}`, name, status: change.status, items: [], added: at, changed: at };
      list.phases.splice(place(list.phases.length, change.position), 0, phase);
      break;
    }
    case "updatePhase": {
      const name = change.name === undefined ? undefined : checked("phase's name", change.name, PHASE_NAME_MAX_CHARS, false);
      const phase = phaseOf(change.phase);
      if (name !== undefined) phase.name = name;
      if (change.status !== undefined) phase.status = change.status;
      phase.changed = at;
      if (change.position !== undefined) {
        list.phases.splice(list.phases.indexOf(phase), 1);
        list.phases.splice(Math.min(change.position, list.phases.length), 0, phase);
      }
      break;
    }
    case "addTask": {
      const title = checked("title", change.title, TITLE_MAX_CHARS, false);
      const note = change.note === undefined ? "" : checked("note", change.note, NOTE_MAX_CHARS, true);
      const phase = phaseOf(change.phase);
      const task: Task = { id: `t${++store.next}`, title, status: change.status, note: note ? { text: note, changed: at } : null, added: at, changed: at };
      phase.items.splice(place(phase.items.length, change.position), 0, task);
      break;
    }
    case "updateTask": {
      const title = change.title === undefined ? undefined : checked("title", change.title, TITLE_MAX_CHARS, false);
      const note = change.note === undefined ? undefined : checked("note", change.note, NOTE_MAX_CHARS, true);
      const from = list.phases.find((p) => p.items.some((t) => t.id === change.task));
      if (!from) throw `no item ${JSON.stringify(change.task)} in this project's task list`;
      const to = change.phase === undefined ? from : phaseOf(change.phase);
      const index = from.items.findIndex((t) => t.id === change.task);
      const [task] = from.items.splice(index, 1);
      if (title !== undefined) task!.title = title;
      if (change.status !== undefined) task!.status = change.status;
      if (note !== undefined) task!.note = note ? { text: note, changed: at } : null;
      task!.changed = at;
      const position = change.position ?? (to !== from ? to.items.length : index);
      to.items.splice(Math.min(position, to.items.length), 0, task!);
      break;
    }
    case "deleteTask": {
      const from = list.phases.find((p) => p.items.some((t) => t.id === change.task));
      if (!from) throw `no item ${JSON.stringify(change.task)} in this project's task list`;
      from.items = from.items.filter((t) => t.id !== change.task);
      break;
    }
    case "deletePhase": {
      const phase = phaseOf(change.phase);
      list.phases.splice(list.phases.indexOf(phase), 1);
      break;
    }
    case "sessionsActivate":
      list.sessionsActivate = change.on;
      break;
  }
  // As core: a list with no phases is kept while its switch is on (7b.46).
  if (list.phases.length === 0 && !list.sessionsActivate) delete store.lists[project];
  else store.lists[project] = list;
  return structuredClone(list);
}

/** The items still to do: planned or active. */
export function openItems(list: TaskList | undefined): number {
  return openCount(list).tasks;
}

/**
 * What the Tasks button counts (7b.45, the user's choice B of 2026-12-04), as core's
 * `TaskList::open_count`: the phases holding an open item, active or not, and those items.
 */
export function openCount(list: TaskList | undefined): OpenCount {
  let phases = 0;
  let tasks = 0;
  for (const phase of list?.phases ?? []) {
    const open = phase.items.filter((t) => t.status === "planned" || t.status === "active").length;
    if (open > 0) {
      phases += 1;
      tasks += open;
    }
  }
  return { phases, tasks };
}

/** The Tasks button's count, as "p2 t3", and as words for a screen reader. */
export function countText(count: OpenCount): { short: string; long: string } {
  const p = count.phases === 1 ? "1 phase" : `${count.phases} phases`;
  const t = count.tasks === 1 ? "1 task" : `${count.tasks} tasks`;
  return { short: `p${count.phases} t${count.tasks}`, long: `${p} and ${t} open` };
}
