// A project's commands (Phase 7b.7, item 44; their own dialog since Phase 7b.8, item 48, decided
// 2026-10-29): the commands that matter for the project, opened from the Commands button beside
// Notes in the chat's project header and the Focus bar. One row a command: its name as a chip,
// the line exactly as Run types it with Copy, Run and a "..." menu (Edit, Remove, Move up, Move
// down). The description is hidden: the chip's tooltip shows it, and a click on the chip unfolds
// it under the line. Run types the line into the project's terminal, pressing Enter or not as the
// dialog's "Run presses Enter" switch says for the project, and closes the dialog so the terminal shows. Esc closes
// the row's menu, then the dialog, after anything over the window. A session proposes the same
// changes through Hive's project tools.

import { type ReactNode, useEffect, useRef, useState } from "react";
import type { ProjectCommand } from "../generated/core";
import { useHive } from "../store";
import { Tip } from "./Tip";
import "./notes.css";

/** The Commands button, beside Notes. */
export function CommandsButton({ project }: { project: string }) {
  const open = useHive((s) => s.commandsOpen === project);
  const openCommands = useHive((s) => s.openCommands);
  const closeCommands = useHive((s) => s.closeCommands);
  return (
    <Tip text="This project's commands, to copy or run">
      <button type="button" className="button" aria-expanded={open} onClick={() => (open ? closeCommands() : openCommands(project))}>
        Commands
      </button>
    </Tip>
  );
}

type Draft = { was: string | null; name: string; command: string; description: string };

const NO_COMMANDS: ProjectCommand[] = [];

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
  const saveCommands = useHive((s) => s.saveCommands);
  const runCommand = useHive((s) => s.runCommand);
  const closeCommands = useHive((s) => s.closeCommands);
  const [unfolded, setUnfolded] = useState<ReadonlySet<string>>(new Set());
  const [draft, setDraft] = useState<Draft | null>(null);
  const [menu, setMenu] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  const save = async (next: ProjectCommand[], enter: boolean) => {
    const refused = await saveCommands(project, next, enter);
    setProblem(refused);
    return refused === null;
  };
  const commit = async (d: Draft) => {
    const made = { name: d.name.trim(), command: d.command.trim(), description: d.description.trim() };
    const at = d.was === null ? -1 : commands.findIndex((c) => c.name === d.was);
    const next = at < 0 ? [...commands, made] : commands.map((c, i) => (i === at ? made : c));
    if (await save(next, pressEnter)) setDraft(null);
  };
  const move = (at: number, by: number) => {
    const next = [...commands];
    const [moved] = next.splice(at, 1);
    next.splice(at + by, 0, moved!);
    void save(next, pressEnter);
  };
  const fold = (command: string) =>
    setUnfolded((was) => {
      const next = new Set(was);
      if (!next.delete(command)) next.add(command);
      return next;
    });

  return (
    <Frame
      name={name}
      head={
        <Tip text="Run types the command; with this on it also presses Enter">
          <label className="commands-enter">
            <input type="checkbox" checked={pressEnter} onChange={(e) => void save(commands, e.target.checked)} />
            Run presses Enter
          </label>
        </Tip>
      }
    >
      {problem !== null && <p className="notes-problem">{problem}</p>}
      {commands.length === 0 && draft?.was !== null && <p className="notes-empty">No commands yet.</p>}
      <ul className="commands-rows" aria-label="Commands">
        {commands.map((c, i) =>
          draft !== null && draft.was === c.name ? (
            <li key={c.name}>
              <CommandForm draft={draft} onChange={setDraft} onSave={() => void commit(draft)} onCancel={() => setDraft(null)} />
            </li>
          ) : (
            <li key={c.name} className="command-row" role="group" aria-label={`Command ${c.name}`}>
              <div className="command-main">
                {c.description ? (
                  <Tip text={c.description}>
                    <button
                      type="button"
                      className="command-chip mono"
                      aria-expanded={unfolded.has(c.name)}
                      onClick={() => fold(c.name)}
                    >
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
                      runCommand(project, c.command, pressEnter);
                    }}
                  >
                    Run
                  </button>
                </Tip>
                <RowMenu
                  name={c.name}
                  open={menu === c.name}
                  setOpen={(on) => setMenu(on ? c.name : null)}
                  first={i === 0}
                  last={i === commands.length - 1}
                  onEdit={() => setDraft({ was: c.name, ...c })}
                  onRemove={() => {
                    void save(
                      commands.filter((other) => other.name !== c.name),
                      pressEnter,
                    );
                  }}
                  onMove={(by) => move(i, by)}
                />
              </div>
              {c.description && unfolded.has(c.name) && <p className="command-description">{c.description}</p>}
            </li>
          ),
        )}
      </ul>
      {draft !== null && draft.was === null ? (
        <CommandForm draft={draft} onChange={setDraft} onSave={() => void commit(draft)} onCancel={() => setDraft(null)} />
      ) : (
        <button type="button" className="button commands-add" onClick={() => setDraft({ was: null, name: "", command: "", description: "" })}>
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
  onEdit: () => void;
  onRemove: () => void;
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
      <Tip text="Edit, remove or move">
        <button type="button" className="button bare" aria-label={`More for ${props.name}`} aria-expanded={open} onClick={() => setOpen(!open)}>
          ...
        </button>
      </Tip>
      {open && (
        <div className={`command-menu${props.last && !props.first ? " up" : ""}`} role="menu" aria-label={`Command ${props.name}`}>
          {item("Edit", props.onEdit)}
          {item("Remove", props.onRemove)}
          {item("Move up", () => props.onMove(-1), props.first)}
          {item("Move down", () => props.onMove(1), props.last)}
        </div>
      )}
    </div>
  );
}

/** Copies a command's line to the clipboard, saying so for a moment after. */
function CopyCommand({ command }: { command: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const t = setTimeout(() => setCopied(false), 1500);
    return () => clearTimeout(t);
  }, [copied]);
  return (
    <Tip text="Copy the command line">
      <button
        type="button"
        className="code-copy command-copy"
        aria-label="Copy the command line"
        onClick={() => void navigator.clipboard?.writeText(command).then(() => setCopied(true))}
      >
        {copied ? "Copied" : "Copy"}
      </button>
    </Tip>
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
