// A project's commands (Phase 7b.7, item 44; their own dialog since Phase 7b.8, item 48, decided
// 2026-10-29): the commands that matter for the project, opened from the Commands button beside
// Notes in the chat's project header and the Focus bar. One row a command: its name as a chip,
// the line exactly as Run types it with Copy, Run and a "..." menu (Edit, Remove, Move up, Move
// down). The description is hidden: the chip's tooltip shows it, and a click on the chip unfolds
// it under the line. Run types the line into the project's terminal, pressing Enter or not as the
// dialog's "Run presses Enter" switch says for the project, and closes the dialog so the terminal shows. Esc closes
// the row's menu, then the dialog, after anything over the window. A session proposes the same
// changes through Hive's project tools. A handle on the row's left drags it to a new place (item
// 122); the keyboard moves a row through the menu, so the handle takes no Tab stop. Commands group
// under sections (item 145, `commandGroups.ts`): a header folds, kept per project in the settings,
// and drags and moves as a row does. A command changes section by a drag or by its form.

import { type KeyboardEvent as KeyEvent, type PointerEvent, type ReactNode, type RefObject, useEffect, useRef, useState } from "react";
import { pinDrop } from "../chat/railRules";
import { commandDropped, groupsOf, inOrder, inSection, rowKey, sectionKey, sectionMoved, sectionOf, sectionsOf } from "./commandGroups";
import { CopyButton } from "./CopyButton";
import type { ProjectCommand } from "../generated/core";
import { COMMANDS_FOLD } from "../generated/core";
import { DRAG_THRESHOLD } from "../hive/geometry";
import { useHive } from "../store";
import { Tip } from "./Tip";
import "./notes.css";

/** The Commands button, beside Notes. */
export function CommandsButton({ project }: { project: string }) {
  const open = useHive((s) => s.commandsOpen === project);
  const openCommands = useHive((s) => s.openCommands);
  const closeCommands = useHive((s) => s.closeCommands);
  return (
    <span className="split-button">
      <Tip text="This project's commands, to copy or run">
        <button type="button" className="button split-main" aria-expanded={open} onClick={() => (open ? closeCommands() : openCommands(project))}>
          Commands
        </button>
      </Tip>
      <QuickCommands project={project} />
    </span>
  );
}

/** How long the pointer rests on another item before it takes over from an open section. */
const HOVER_MS = 300;

/** The menu items of `menu` the arrow keys move among: its own, not a submenu's. */
const itemsOf = (menu: Element | null) => [...(menu?.querySelectorAll<HTMLButtonElement>(":scope > [role=menuitem], :scope > [role=none] > [role=menuitem]") ?? [])];

/**
 * The arrow joined to the Commands button (item 241, decided 2026-11-06): a menu of the project's
 * commands, those with no section first and then a submenu for each section, so a command runs in
 * two clicks. Picking one does what the dialog's Run does: types its line in the project's
 * terminal, pressing Enter as the project's "Run presses Enter" says, and shows the terminal. It
 * only runs; Copy stays in the dialog. Tab reaches the arrow, Down or Enter opens it, the arrow
 * keys move, Right opens a section and Left leaves it, and Esc closes a section, then the menu.
 */
function QuickCommands({ project }: { project: string }) {
  const commands = useHive((s) => s.notes?.[project]?.commands) ?? NO_COMMANDS;
  const pressEnter = useHive((s) => s.notes?.[project]?.pressEnter ?? true);
  const runCommand = useHive((s) => s.runCommand);
  const openCommands = useHive((s) => s.openCommands);
  const [open, setOpen] = useState(false);
  const [section, setSection] = useState<string | null>(null);
  // Where the keyboard goes once the menu or a section is drawn: its first item, or a section's header.
  const [focus, setFocus] = useState<{ to: "menu" | "section" | "header"; name?: string } | null>(null);
  const box = useRef<HTMLSpanElement>(null);
  const arrow = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  // The pointer goes from a section's name to its commands across the items beside them (the
  // user's check): with a section open, another item takes over only after HOVER_MS, and reaching
  // the open section or its commands (inside it, so its enter fires too) first cancels that.
  const pending = useRef<ReturnType<typeof setTimeout> | null>(null);
  const stay = () => {
    if (pending.current !== null) clearTimeout(pending.current);
    pending.current = null;
  };
  const hoverTo = (next: string | null) => {
    stay();
    if (section === null) {
      setSection(next);
      return;
    }
    pending.current = setTimeout(() => {
      pending.current = null;
      setSection(next);
    }, HOVER_MS);
  };
  useEffect(() => stay, []);
  const groups = groupsOf(commands);
  // The terminal's close question yields Esc to the menu while it is open (the user's word, 7b.23 close).
  const setQuickMenu = useHive((s) => s.setQuickMenu);
  useEffect(() => {
    setQuickMenu(open);
    return () => setQuickMenu(false);
  }, [open, setQuickMenu]);

  const close = (refocus: boolean) => {
    // A switch on its way would open a section after the menu closed (7b.23 review finding 6).
    stay();
    setOpen(false);
    setSection(null);
    if (refocus) arrow.current?.focus();
  };

  // A press outside closes it, and Esc closes a section, then the menu, before anything under it.
  useEffect(() => {
    if (!open) return;
    const press = (e: MouseEvent) => {
      if (box.current?.contains(e.target as Node)) return;
      if (pending.current !== null) clearTimeout(pending.current);
      pending.current = null;
      setOpen(false);
      setSection(null);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      // A switch on its way would undo the Esc (7b.23 re-review RR3).
      if (pending.current !== null) clearTimeout(pending.current);
      pending.current = null;
      const was = section;
      setSection(null);
      if (was !== null) setFocus({ to: "header", name: was });
      else {
        setOpen(false);
        arrow.current?.focus();
      }
    };
    document.addEventListener("mousedown", press);
    window.addEventListener("keydown", key, true);
    return () => {
      document.removeEventListener("mousedown", press);
      window.removeEventListener("keydown", key, true);
    };
  }, [open, section]);

  useEffect(() => {
    if (focus === null || !menu.current) return;
    if (focus.to === "menu") itemsOf(menu.current)[0]?.focus();
    else {
      const header = [...menu.current.querySelectorAll<HTMLButtonElement>("[aria-haspopup=menu]")].find((h) => h.dataset.section === focus.name);
      if (focus.to === "header") header?.focus();
      else itemsOf(header?.nextElementSibling ?? null)[0]?.focus();
    }
    setFocus(null);
  }, [focus, open, section]);

  const show = () => {
    setOpen(true);
    setFocus({ to: "menu" });
  };
  const run = (c: ProjectCommand) => {
    close(false);
    runCommand(project, c.command, pressEnter, c.shell);
  };
  const move = (e: KeyEvent<HTMLDivElement>) => {
    const at = e.target as HTMLElement;
    const items = itemsOf(at.closest("[role=menu]"));
    const i = items.indexOf(at as HTMLButtonElement);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      items[(i + (e.key === "ArrowDown" ? 1 : items.length - 1)) % items.length]?.focus();
    } else if (e.key === "ArrowRight" && at.dataset.section !== undefined) {
      setSection(at.dataset.section);
      setFocus({ to: "section", name: at.dataset.section });
    } else if (e.key === "ArrowLeft" && section !== null && at.closest("[role=menu]") !== menu.current) {
      setSection(null);
      setFocus({ to: "header", name: section });
    } else return;
    e.preventDefault();
    e.stopPropagation();
  };
  // A command outside every section closes an open one; one inside a section keeps it (the user's check).
  const item = (c: ProjectCommand, inSection: boolean) => (
    <button key={c.name} type="button" role="menuitem" className="quick-command" aria-label={`Run ${c.name}`} onClick={() => run(c)} onMouseEnter={inSection ? undefined : () => hoverTo(null)}>
      <span>{c.name}</span>
      <span className="quick-line mono" aria-hidden="true">
        {c.command}
      </span>
    </button>
  );
  return (
    <span className="quick-commands" ref={box}>
      <Tip text="Run one of this project's commands">
        <button
          ref={arrow}
          type="button"
          className="button split-arrow"
          aria-label="Run a command"
          aria-haspopup="menu"
          aria-expanded={open}
          onClick={() => (open ? close(false) : show())}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown" && !open) {
              e.preventDefault();
              show();
            }
          }}
        >
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
            <path d="M2 3.5l3 3 3-3" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </button>
      </Tip>
      {open && (
        <div ref={menu} className="command-menu quick-menu" role="menu" aria-label="Run a command" onKeyDown={move}>
          {commands.length === 0 ? (
            <>
              <div className="quick-none" role="none">
                No commands yet
              </div>
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  close(false);
                  openCommands(project);
                }}
              >
                Open Commands
              </button>
            </>
          ) : (
            groups.map((g) =>
              g.section === null ? (
                g.commands.map((c) => item(c, false))
              ) : (
                <div key={`section:${g.section}`} className="quick-section" role="none" onMouseEnter={() => hoverTo(g.section)}>
                  <button
                    type="button"
                    role="menuitem"
                    aria-label={g.section}
                    aria-haspopup="menu"
                    aria-expanded={section === g.section}
                    data-section={g.section}
                    onClick={() => setSection(section === g.section ? null : g.section)}
                  >
                    {g.section}
                    <span className="quick-more" aria-hidden="true">
                      ›
                    </span>
                  </button>
                  {section === g.section && (
                    <div className="command-menu quick-sub" role="menu" aria-label={g.section}>
                      {g.commands.map((c) => item(c, true))}
                    </div>
                  )}
                </div>
              )
            )
          )}
        </div>
      )}
    </span>
  );
}

/** A command as the form edits it; `shell` is empty for any shell (item 243). */
type Draft = { was: string | null; name: string; command: string; description: string; section: string; shell: string };

const NO_COMMANDS: ProjectCommand[] = [];
const NOTHING_FOLDED: string[] = [];

/** A row's drag: `before` is the row it would land before, `null` the end, unset until it moves. */
type RowDrag = { name: string; pointerId: number; startY: number; moved: boolean; before: string | null | undefined };

/** How near the dialog's top or bottom a drag scrolls it, and how far each step. */
const EDGE = 32;
const EDGE_STEP = 12;
const EDGE_EVERY_MS = 30;

/** What a drag at height `y` scrolls a box from `top` to `bottom` by, at each step. */
export function edgeStep(y: number, top: number, bottom: number): number {
  if (y < top + EDGE) return -EDGE_STEP;
  return y > bottom - EDGE ? EDGE_STEP : 0;
}

/**
 * A row's handle drags it among the rows. Pointer events, as the rail and the tabs: HTML5 drag
 * tests pass where the real window behaves otherwise. A row in the edit form is no place to land
 * but is passed over, and rows move by name, which core keeps unique, so a change that arrives
 * during the drag leaves the drop acting on the list as it then is. `places` picks what it may land
 * before, each by its `data-drop`: a row's drag takes rows and headers, a section's only headers.
 */
function useRowDrag(list: RefObject<HTMLUListElement | null>, places: string, onDrop: (name: string, before: string | null) => void, onPress: () => void) {
  const lastY = useRef(0);
  const [drag, setDrag] = useState<RowDrag | null>(null);
  const moved = drag?.moved === true;

  const place = (y: number) => {
    const rows = [...(list.current?.querySelectorAll<HTMLElement>(places) ?? [])].map((el) => {
      const r = el.getBoundingClientRect();
      return { key: el.dataset.drop!, mid: r.top + r.height / 2 };
    });
    const before = pinDrop(rows, y);
    setDrag((d) => (d && (!d.moved || d.before !== before) ? { ...d, moved: true, before } : d));
  };

  // The pointer may rest at the edge, where no event comes, so the scroll runs on a timer.
  useEffect(() => {
    if (!moved) return;
    const box = list.current?.closest<HTMLElement>(".commands-dialog");
    if (!box) return;
    const tick = window.setInterval(() => {
      const r = box.getBoundingClientRect();
      const step = edgeStep(lastY.current, r.top, r.bottom);
      if (step === 0) return;
      box.scrollTop += step;
      place(lastY.current);
    }, EDGE_EVERY_MS);
    return () => window.clearInterval(tick);
  }, [moved, list]);

  const handle = (name: string) => ({
    onPointerDown: (e: PointerEvent<HTMLButtonElement>) => {
      if (e.button !== 0) return;
      onPress();
      try {
        e.currentTarget.setPointerCapture?.(e.pointerId);
      } catch {
        // A synthetic pointer cannot be captured; the drag still follows its events.
      }
      setDrag({ name, pointerId: e.pointerId, startY: e.clientY, moved: false, before: undefined });
    },
    onPointerMove: (e: PointerEvent<HTMLButtonElement>) => {
      if (!drag || drag.pointerId !== e.pointerId) return;
      lastY.current = e.clientY;
      if (!drag.moved && Math.abs(e.clientY - drag.startY) < DRAG_THRESHOLD) return;
      place(e.clientY);
    },
    onPointerUp: (e: PointerEvent<HTMLButtonElement>) => {
      if (!drag || drag.pointerId !== e.pointerId) return;
      setDrag(null);
      if (drag.moved && drag.before !== undefined) onDrop(drag.name, drag.before);
    },
    onPointerCancel: (e: PointerEvent<HTMLButtonElement>) => {
      if (drag?.pointerId === e.pointerId) setDrag(null);
    },
  });
  return { drag: moved ? drag : null, handle };
}

/**
 * The dialog, while it is open on `project`, over the window. Until the notes are read it only
 * says so (review F8, as the notes panel): opened, it hides the preview's page and takes Esc, so
 * it must show.
 */
export function CommandsDialog({ project, name }: { project: string; name: string }) {
  const open = useHive((s) => s.commandsOpen === project);
  const read = useHive((s) => s.notes !== null);
  const failed = useHive((s) => s.notesFailed);
  if (!open) return null;
  if (!read) {
    return (
      <Frame name={name}>
        <p className={failed === null ? "notes-empty" : "notes-problem"}>
          {failed === null ? "Reading the notes\u2026" : `Hive could not read the notes: ${failed}`}
        </p>
      </Frame>
    );
  }
  return <Dialog project={project} name={name} />;
}

/** The dialog's frame: its title, what else its head holds, Close, and what it shows. */
function Frame({ name, head, children }: { name: string; head?: ReactNode; children: ReactNode }) {
  const closeCommands = useHive((s) => s.closeCommands);
  return (
    <div className="dialog-backdrop">
      <section className="dialog commands-dialog" role="dialog" aria-modal="true" aria-label={`Commands for ${name}`}>
        <div className="commands-head">
          <h2>Commands</h2>
          {head}
          <button type="button" className="button commands-close" onClick={closeCommands}>
            Close <kbd>Esc</kbd>
          </button>
        </div>
        {children}
      </section>
    </div>
  );
}

function Dialog({ project, name }: { project: string; name: string }) {
  const commands = useHive((s) => s.notes?.[project]?.commands) ?? NO_COMMANDS;
  const pressEnter = useHive((s) => s.notes?.[project]?.pressEnter ?? true);
  const folded = useHive((s) => s.settings?.folded[project]) ?? NOTHING_FOLDED;
  const saveCommands = useHive((s) => s.saveCommands);
  const runCommand = useHive((s) => s.runCommand);
  const closeCommands = useHive((s) => s.closeCommands);
  const setFolded = useHive((s) => s.setFolded);
  const [unfolded, setUnfolded] = useState<ReadonlySet<string>>(new Set());
  const [draft, setDraft] = useState<Draft | null>(null);
  const [menu, setMenu] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const list = useRef<HTMLUListElement>(null);
  const groups = groupsOf(commands);
  const ordered = inOrder(groups);
  const sections = sectionsOf(commands);

  const save = async (next: ProjectCommand[], enter: boolean) => {
    const refused = await saveCommands(project, next, enter);
    setProblem(refused);
    return refused === null;
  };
  /** Saves an order, unless it is the one the dialog already shows. */
  const reorder = (next: ProjectCommand[]) => {
    if (JSON.stringify(next) !== JSON.stringify(ordered)) void save(next, pressEnter);
  };
  const commit = async (d: Draft) => {
    const shell = d.shell === "" ? {} : { shell: d.shell };
    const made = inSection({ name: d.name.trim(), command: d.command.trim(), description: d.description.trim(), ...shell }, d.section.trim() || null);
    const at = d.was === null ? -1 : ordered.findIndex((c) => c.name === d.was);
    const next = at < 0 ? [...ordered, made] : ordered.map((c, i) => (i === at ? made : c));
    if (await save(next, pressEnter)) {
      setDraft(null);
      opened(made);
    }
  };
  /** What lands in a folded section opens it, or it would vanish as it lands. */
  const opened = (command: ProjectCommand | undefined) => {
    const section = command && sectionOf(command);
    if (section && folded.includes(`${COMMANDS_FOLD}${section}`)) void setFolded(project, `${COMMANDS_FOLD}${section}`, false);
  };
  const move = (command: string, by: number) => {
    const at = ordered.findIndex((c) => c.name === command);
    const next = [...ordered];
    const [moved] = next.splice(at, 1);
    next.splice(at + by, 0, moved!);
    void save(next, pressEnter);
  };
  const moveSection = (section: string, by: number) => {
    const at = sections.indexOf(section);
    const before = by < 0 ? sections[at - 1]! : (sections[at + 2] ?? null);
    reorder(sectionMoved(commands, section, before));
  };
  const closeMenu = () => setMenu(null);
  const rowDrag = useRowDrag(
    list,
    "[data-drop]",
    (dragged, before) => {
      const next = commandDropped(commands, dragged, before);
      if (JSON.stringify(next) === JSON.stringify(ordered)) return;
      void save(next, pressEnter).then((kept) => kept && opened(next.find((c) => c.name === dragged)));
    },
    closeMenu,
  );
  const sectionDrag = useRowDrag(
    list,
    ".command-section",
    (dragged, before) => reorder(sectionMoved(commands, dragged, before === null ? null : before.slice(sectionKey("").length))),
    closeMenu,
  );
  const landing = rowDrag.drag ? rowDrag.drag.before : sectionDrag.drag?.before;
  const fold = (command: string) =>
    setUnfolded((was) => {
      const next = new Set(was);
      if (!next.delete(command)) next.add(command);
      return next;
    });

  const row = (c: ProjectCommand, group: ProjectCommand[], at: number) => {
    const inset = sectionOf(c) === null ? "" : "in-section";
    return draft !== null && draft.was === c.name ? (
      <li key={rowKey(c.name)} className={inset}>
        <CommandForm draft={draft} sections={sections} onChange={setDraft} onSave={() => void commit(draft)} onCancel={() => setDraft(null)} />
      </li>
    ) : (
      <li
        key={rowKey(c.name)}
        className={`command-row ${inset}${rowDrag.drag?.name === c.name || sectionDrag.drag?.name === sectionOf(c) ? " dragging" : ""}${landing === rowKey(c.name) ? " drop-before" : ""}`}
        role="group"
        aria-label={`Command ${c.name}`}
        data-name={c.name}
        data-drop={rowKey(c.name)}
      >
        <div className="command-main">
          <button type="button" className="command-handle" tabIndex={-1} aria-label={`Drag ${c.name} to reorder`} {...rowDrag.handle(c.name)} />
          {c.description ? (
            <Tip text={c.description}>
              <button type="button" className="command-chip mono" aria-expanded={unfolded.has(c.name)} onClick={() => fold(c.name)}>
                {c.name}
              </button>
            </Tip>
          ) : (
            <span className="command-chip mono plain">{c.name}</span>
          )}
          <div className="command-line">
            <pre className="card-subject mono" aria-label="Command line">
              {c.command}
            </pre>
            <CopyCommand command={c.command} />
          </div>
          <Tip text="Run in the project's terminal">
            <button
              type="button"
              className="button accent"
              onClick={() => {
                closeCommands();
                runCommand(project, c.command, pressEnter, c.shell);
              }}
            >
              Run
            </button>
          </Tip>
          <RowMenu
            name={c.name}
            open={menu === rowKey(c.name)}
            setOpen={(on) => setMenu(on ? rowKey(c.name) : null)}
            first={at === 0}
            last={at === group.length - 1}
            onEdit={() => setDraft({ was: c.name, name: c.name, command: c.command, description: c.description, section: sectionOf(c) ?? "", shell: c.shell ?? "" })}
            onRemove={() => {
              void save(
                ordered.filter((other) => other.name !== c.name),
                pressEnter,
              );
            }}
            onMove={(by) => move(c.name, by)}
          />
        </div>
        {c.description && unfolded.has(c.name) && <p className="command-description">{c.description}</p>}
      </li>
    );
  };

  const header = (section: string, count: number, open: boolean) => {
    const at = sections.indexOf(section);
    return (
      <li
        key={sectionKey(section)}
        className={`command-section${sectionDrag.drag?.name === section ? " dragging" : ""}${landing === sectionKey(section) ? " drop-before" : ""}`}
        role="group"
        aria-label={`Section ${section}`}
        data-section={section}
        data-drop={sectionKey(section)}
      >
        <button type="button" className="command-handle" tabIndex={-1} aria-label={`Drag section ${section} to reorder`} {...sectionDrag.handle(section)} />
        <button type="button" className="command-section-fold" aria-expanded={open} onClick={() => void setFolded(project, `${COMMANDS_FOLD}${section}`, open)}>
          {section}
          <span className="command-section-count">{count}</span>
        </button>
        <RowMenu
          name={`section ${section}`}
          open={menu === sectionKey(section)}
          setOpen={(on) => setMenu(on ? sectionKey(section) : null)}
          first={at === 0}
          last={at === sections.length - 1}
          onMove={(by) => moveSection(section, by)}
        />
      </li>
    );
  };

  return (
    <Frame
      name={name}
      head={
        <Tip text="Run types the command; with this on it also presses Enter">
          <label className="commands-enter">
            <input type="checkbox" checked={pressEnter} onChange={(e) => void save(ordered, e.target.checked)} />
            Run presses Enter
          </label>
        </Tip>
      }
    >
      {problem !== null && <p className="notes-problem">{problem}</p>}
      {commands.length === 0 && draft?.was !== null && <p className="notes-empty">No commands yet.</p>}
      <ul ref={list} className={`commands-rows${landing === null ? " drop-end" : ""}`} aria-label="Commands">
        {groups.flatMap((g) => {
          const editing = draft !== null && g.commands.some((c) => c.name === draft.was);
          const open = g.section === null || editing || !folded.includes(`${COMMANDS_FOLD}${g.section}`);
          return [
            ...(g.section === null ? [] : [header(g.section, g.commands.length, open)]),
            ...(open ? g.commands.map((c, i) => row(c, g.commands, i)) : []),
          ];
        })}
      </ul>
      {draft !== null && draft.was === null ? (
        <CommandForm draft={draft} sections={sections} onChange={setDraft} onSave={() => void commit(draft)} onCancel={() => setDraft(null)} />
      ) : (
        <button type="button" className="button commands-add" onClick={() => setDraft({ was: null, name: "", command: "", description: "", section: "", shell: "" })}>
          Add command
        </button>
      )}
    </Frame>
  );
}

/** A row's "..." button and its menu. */
function RowMenu(props: {
  name: string;
  open: boolean;
  setOpen: (open: boolean) => void;
  first: boolean;
  last: boolean;
  onEdit?: () => void;
  onRemove?: () => void;
  onMove: (by: number) => void;
}) {
  const { open, setOpen } = props;
  const box = useRef<HTMLDivElement>(null);

  // A press outside closes it, and Esc closes it before the dialog.
  useEffect(() => {
    if (!open) return;
    const press = (e: MouseEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      setOpen(false);
    };
    document.addEventListener("mousedown", press);
    window.addEventListener("keydown", key, true);
    return () => {
      document.removeEventListener("mousedown", press);
      window.removeEventListener("keydown", key, true);
    };
  }, [open, setOpen]);

  const item = (label: string, act: () => void, disabled = false) => (
    <button
      type="button"
      role="menuitem"
      disabled={disabled}
      onClick={() => {
        setOpen(false);
        act();
      }}
    >
      {label}
    </button>
  );
  return (
    <div className="command-more" ref={box}>
      <Tip text={props.onEdit ? "Edit, remove or move" : "Move"}>
        <button type="button" className="button bare" aria-label={`More for ${props.name}`} aria-expanded={open} onClick={() => setOpen(!open)}>
          ...
        </button>
      </Tip>
      {open && (
        <div className={`command-menu${props.last && !props.first ? " up" : ""}`} role="menu" aria-label={props.onEdit ? `Command ${props.name}` : props.name}>
          {props.onEdit && item("Edit", props.onEdit)}
          {props.onRemove && item("Remove", props.onRemove)}
          {item("Move up", () => props.onMove(-1), props.first)}
          {item("Move down", () => props.onMove(1), props.last)}
        </div>
      )}
    </div>
  );
}

/** Copies a command's line to the clipboard. */
function CopyCommand({ command }: { command: string }) {
  return (
    <Tip text="Copy the command line">
      <CopyButton text={command} className="code-copy command-copy" ariaLabel="Copy the command line" />
    </Tip>
  );
}

function CommandForm({
  draft,
  sections,
  onChange,
  onSave,
  onCancel,
}: {
  draft: Draft;
  sections: string[];
  onChange: (draft: Draft) => void;
  onSave: () => void;
  onCancel: () => void;
}) {
  const shells = useHive((s) => s.shells);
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
        <span>Section</span>
        <input list="command-sections" placeholder="None" value={draft.section} onChange={(e) => onChange({ ...draft, section: e.target.value })} />
        <datalist id="command-sections">
          {sections.map((s) => (
            <option key={s} value={s} />
          ))}
        </datalist>
      </label>
      <label>
        <span>Runs in</span>
        <select value={draft.shell} onChange={(e) => onChange({ ...draft, shell: e.target.value })}>
          <option value="">The terminal shown</option>
          {shells.map((s) => (
            <option key={s.id} value={s.id}>
              {s.label}
            </option>
          ))}
          {draft.shell !== "" && !shells.some((s) => s.id === draft.shell) && <option value={draft.shell}>{draft.shell} (not on this machine)</option>}
        </select>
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
