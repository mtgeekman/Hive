// The file browser (item 154): the project's folders and files in a pane of its own at the foot of
// the right panel. A folder's entries are read as it opens, by core, which leaves out what
// `.gitignore` names and follows no link out of the project. A click on a file opens it read-only
// in the sheet. The divider above it drags, and its place is one for all projects; the pane folds
// to its header at the panel's foot, kept per project.

import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Tip } from "../chrome/Tip";
import type { FileShown, FolderEntry } from "../generated/core";
import { FILE_PANE_HEIGHT_DEFAULT, FILE_PANE_HEIGHT_MAX, FILE_PANE_HEIGHT_MIN } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { useHive } from "../store";
import { languageOfFile } from "./code";
import { CodeBlock, Markdown } from "./Markdown";
import { useGrip } from "./useGrip";

/** What a key on the divider moves it by. */
const STEP = 24;
/** What the panel's other sections keep when the divider is dragged up. */
const INFO_MIN = 120;

const child = (folder: string, name: string) => (folder === "" ? name : `${folder}/${name}`);

/** A file's or folder's whole path, as Windows writes it. */
export function wholePath(root: string, relative: string): string {
  if (relative === "") return root;
  return `${root.replace(/[\\/]+$/, "")}\\${relative.replace(/\//g, "\\")}`;
}

/** `ask`: what the menu asks at once, as the header's New folder does (the user's check, item 220). */
type Menu = { path: string; x: number; y: number; folder: boolean; ask?: "folder" };

/** What the menu is asking for, once one of its writing actions is picked (item 220). */
type Asking = "folder" | "rename" | "move" | "delete";

/**
 * What a file's or folder's right click offers (item 182): Explorer, and its path to copy; and since
 * item 220 (pillar 1 amendment 2026-11-05), on the user's own act, a new folder in a folder, and
 * renaming, moving and deleting (to the Recycle Bin), each asked in the menu first. Core writes only
 * inside the project's folder and never in the Claude data directory. `changed` reads the open
 * folders again, with the entry's new path, or `null` when it is gone.
 */
function FileMenu({ root, menu, close, changed }: { root: string; menu: Menu; close: () => void; changed: (from: string, to: string | null | undefined) => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [asking, setAsking] = useState<Asking | null>(menu.ask ?? null);
  // Where it sits: at the click, moved left and up as far as it must to stay inside the right
  // panel, which clips it, and the window; measured again as what it holds changes (the user's
  // check: the header's New folder ran past the panel's edge).
  const [at, setAt] = useState({ left: menu.x, top: menu.y });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const box = el.getBoundingClientRect();
    const bounds = el.closest(".right-panel")?.getBoundingClientRect();
    const right = Math.min(bounds?.right ?? window.innerWidth, window.innerWidth) - 4;
    const left = Math.max(bounds?.left ?? 0, 0) + 4;
    const bottom = window.innerHeight - 4;
    const next = {
      left: Math.max(left, Math.min(menu.x, right - box.width)),
      top: Math.max(4, Math.min(menu.y, bottom - box.height)),
    };
    if (next.left !== at.left || next.top !== at.top) setAt(next);
  }, [menu.x, menu.y, asking, problem, at.left, at.top]);
  const name = menu.path.slice(menu.path.lastIndexOf("/") + 1);
  const parent = menu.path.includes("/") ? menu.path.slice(0, menu.path.lastIndexOf("/")) : "";
  const [words, setWords] = useState("");
  // What a write answers: the entry's new path, `null` when it is gone, or `undefined` when nothing
  // moved (a new folder: review finding 2).
  const act = (work: Promise<string | null | undefined>) =>
    void work.then(
      (to) => {
        changed(menu.path, to);
        close();
      },
      (e: unknown) => setProblem(errorText(e)),
    );
  const submit = () => {
    if (asking === "folder") act(ipc().makeFolder(root, menu.path, words.trim()).then(() => undefined));
    else if (asking === "rename") act(ipc().renameEntry(root, menu.path, words.trim()));
    else if (asking === "move") act(ipc().moveEntry(root, menu.path, words.trim().replace(/\\/g, "/").replace(/^\/+|\/+$/g, "")));
    else if (asking === "delete") act(ipc().deleteEntries(root, [menu.path]).then(() => null));
  };
  const ask = (what: Asking, start: string) => {
    setProblem(null);
    setWords(start);
    setAsking(what);
  };
  useEffect(() => {
    // A question's box first, which autoFocus gave the cursor (review finding 5); else the first item.
    (ref.current?.querySelector("input") ?? ref.current?.querySelector("button"))?.focus();
    const away = (e: PointerEvent) => {
      if (!ref.current?.contains(e.target as Node)) close();
    };
    document.addEventListener("pointerdown", away);
    return () => document.removeEventListener("pointerdown", away);
  }, [close]);
  const copy = (text: string) => {
    void navigator.clipboard?.writeText(text).then(close, (e: unknown) => setProblem(errorText(e)));
  };
  return (
    <div
      ref={ref}
      className="tab-menu"
      role="menu"
      aria-label={`${menu.path || "The project's folder"}`}
      style={{ left: at.left, top: at.top }}
      onKeyDown={(e) => {
        // Esc closes the menu, and nothing behind it.
        if (e.key !== "Escape") return;
        e.preventDefault();
        e.stopPropagation();
        close();
      }}
    >
      {/* While it asks, the question alone. */}
      {asking === null && (
        <>
          <button
            type="button"
            role="menuitem"
            onClick={() =>
              void ipc()
                .revealInExplorer(root, menu.path)
                .then(close, (e: unknown) => setProblem(errorText(e)))
            }
          >
            Open in Explorer
          </button>
          <button type="button" role="menuitem" onClick={() => copy(wholePath(root, menu.path))}>
            Copy path
          </button>
          {menu.path !== "" && (
            <button type="button" role="menuitem" onClick={() => copy(menu.path)}>
              Copy relative path
            </button>
          )}
        </>
      )}
      {asking === null && menu.folder && (
        <button type="button" role="menuitem" onClick={() => ask("folder", "")}>
          New folder…
        </button>
      )}
      {asking === null && menu.path !== "" && (
        <>
          <button type="button" role="menuitem" onClick={() => ask("rename", name)}>
            Rename…
          </button>
          <button type="button" role="menuitem" onClick={() => ask("move", parent)}>
            Move to…
          </button>
          <button type="button" role="menuitem" onClick={() => ask("delete", "")}>
            Delete…
          </button>
        </>
      )}
      {asking !== null && (
        <form
          className="file-menu-ask"
          onSubmit={(e) => {
            e.preventDefault();
            submit();
          }}
        >
          {asking === "delete" ? (
            <p>Move {name} to the Recycle Bin?</p>
          ) : (
            <label>
              {asking === "folder" ? "New folder's name" : asking === "rename" ? "New name" : "Into the folder (empty for the project's)"}
              <input
                // A question asked on the user's click; its answer is typed at once.
                autoFocus
                value={words}
                onChange={(e) => setWords(e.target.value)}
              />
            </label>
          )}
          <div className="file-menu-buttons">
            <button type="submit" className="button accent">
              {asking === "delete" ? "Delete" : asking === "folder" ? "Make" : asking === "rename" ? "Rename" : "Move"}
            </button>
            {/* Closes the menu: one opened on the question has nothing to go back to (the user's check). */}
            <button type="button" className="button" onClick={close}>
              Cancel
            </button>
          </div>
        </form>
      )}
      {problem && <p className="panel-empty">{problem}</p>}
    </div>
  );
}

function Folder({ session, project, root, folder, depth, read, onMenu }: { session: string; project: string; root: string; folder: string; depth: number; read: number; onMenu: (menu: Menu) => void }) {
  const [entries, setEntries] = useState<FolderEntry[] | null>(null);
  const [cut, setCut] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const open = useHive((s) => s.filesOpen[project]);
  const toggle = useHive((s) => s.toggleFileFolder);
  const openSheet = useHive((s) => s.openSheet);
  const shown = useHive((s) => (s.sheet?.session === session && s.sheet.kind === "source" ? s.sheet.path : null));
  useEffect(() => {
    let current = true;
    ipc()
      .listFolder(root, folder)
      .then(
        (list) => {
          if (!current) return;
          setEntries(list.entries);
          setCut(list.cut);
          setProblem(null);
        },
        (e: unknown) => {
          if (current) setProblem(errorText(e));
        },
      );
    return () => {
      current = false;
    };
  }, [root, folder, read]);
  const indent = { paddingLeft: 4 + depth * 12 };
  // A folder's chevron and its gap come before its name, so a file's name starts where it does.
  const leaf = { paddingLeft: 4 + depth * 12 + 11 };
  if (problem) return <p className="panel-empty" style={indent}>Hive could not read this folder: {problem}</p>;
  if (entries === null) return <p className="panel-empty" style={indent}>Reading…</p>;
  if (entries.length === 0 && depth === 0) return <p className="panel-empty">No files to show.</p>;
  return (
    <ul className="file-tree">
      {entries.map((entry) => {
        const path = child(folder, entry.name);
        if (entry.kind === "folder") {
          const isOpen = open?.includes(path) ?? false;
          return (
            <li key={entry.name}>
              <button
                type="button"
                className="file-row"
                style={indent}
                aria-expanded={isOpen}
                onClick={() => toggle(project, path)}
                onContextMenu={(e) => {
                  e.preventDefault();
                  onMenu({ path, x: e.clientX, y: e.clientY, folder: true });
                }}
              >
                <span className={`part-chevron${isOpen ? "" : " shut"}`} aria-hidden="true" />
                <span className="file-row-name">{entry.name}</span>
              </button>
              {isOpen && <Folder session={session} project={project} root={root} folder={path} depth={depth + 1} read={read} onMenu={onMenu} />}
            </li>
          );
        }
        if (entry.kind === "link") {
          return (
            <li key={entry.name}>
              <Tip text="A link or junction, which Hive does not follow">
                <span className="file-row file-link" style={leaf} tabIndex={0}>
                  <span className="file-row-name">{entry.name}</span>
                </span>
              </Tip>
            </li>
          );
        }
        return (
          <li key={entry.name}>
            <button
              type="button"
              className={`file-row${shown === path ? " open" : ""}`}
              style={leaf}
              onClick={() => openSheet({ session, kind: "source", root, path })}
              onContextMenu={(e) => {
                e.preventDefault();
                onMenu({ path, x: e.clientX, y: e.clientY, folder: false });
              }}
            >
              <span className="file-row-name">{entry.name}</span>
            </button>
          </li>
        );
      })}
      {cut && <li className="panel-empty" style={indent}>This folder holds more than can be listed.</li>}
    </ul>
  );
}

export function FilePane({ session, project, root, open }: { session: string; project: string; root: string; open: boolean }) {
  const kept = useHive((s) => s.settings?.filePaneHeight ?? null);
  const setHeight = useHive((s) => s.setFilePaneHeight);
  const setFolded = useHive((s) => s.setFolded);
  const [dragged, setDragged] = useState<number | null>(null);
  const [read, setRead] = useState(0);
  const [menu, setMenu] = useState<Menu | null>(null);
  const closeMenu = useCallback(() => setMenu(null), []);
  const changed = useCallback(
    (from: string, to: string | null | undefined) => {
      setRead((n) => n + 1);
      if (to === undefined) return;
      const sheet = useHive.getState().sheet;
      if (sheet?.session !== session || sheet.kind !== "source") return;
      if (sheet.path !== from && !sheet.path.startsWith(`${from}/`)) return;
      if (to === null) useHive.getState().closeSheet();
      else useHive.getState().openSheet({ session, kind: "source", root, path: to + sheet.path.slice(from.length) });
    },
    [session, root],
  );
  const height = dragged ?? kept ?? FILE_PANE_HEIGHT_DEFAULT;
  const fit = (want: number, grip: HTMLElement) => {
    const panel = grip.closest(".right-panel")?.getBoundingClientRect().height ?? 0;
    // A window with no room still leaves the pane its least; a panel not laid out sets no limit.
    const most = panel > 0 ? Math.max(FILE_PANE_HEIGHT_MIN, panel - INFO_MIN) : FILE_PANE_HEIGHT_MAX;
    return Math.round(Math.min(Math.min(most, FILE_PANE_HEIGHT_MAX), Math.max(FILE_PANE_HEIGHT_MIN, want)));
  };
  const { handlers } = useGrip({
    begin: (e) => ({ y: e.clientY, from: height, grip: e.currentTarget }),
    value: (start, e) => fit(start.from + start.y - e.clientY, start.grip),
    from: (start) => start.from,
    onDrag: setDragged,
    keep: (value) => void setHeight(value),
  });
  return (
    <section className={`file-pane${open ? "" : " folded"}`} aria-label="Project files" style={open ? { flexBasis: height } : undefined}>
      {open && (
        <div
          className="file-pane-grip"
          role="separator"
          aria-orientation="horizontal"
          aria-label="Resize the file list"
          aria-valuenow={height}
          aria-valuemin={FILE_PANE_HEIGHT_MIN}
          aria-valuemax={FILE_PANE_HEIGHT_MAX}
          tabIndex={0}
          {...handlers}
          onDoubleClick={() => void setHeight(null)}
          onKeyDown={(e) => {
            if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
            e.preventDefault();
            void setHeight(fit(height + (e.key === "ArrowUp" ? STEP : -STEP), e.currentTarget));
          }}
        />
      )}
      <h2 className="file-pane-head">
        <Tip text={open ? "Fold the file list" : "Show the file list"}>
          <button type="button" className={`part-head${open ? "" : " folded"}`} aria-expanded={open} onClick={() => void setFolded(project, "browser", open)}>
            <span className="part-chevron" aria-hidden="true" />
            Project files
          </button>
        </Tip>
        {open && (
          <Tip text="Read the open folders again">
            <button type="button" className="panel-more" onClick={() => setRead(read + 1)}>
              Refresh
            </button>
          </Tip>
        )}
        {open && (
          <Tip text="Make a folder in the project's folder">
            <button
              type="button"
              className="panel-more"
              onClick={(e) => {
                const at = e.currentTarget.getBoundingClientRect();
                setMenu({ path: "", x: at.left, y: at.bottom, folder: true, ask: "folder" });
              }}
            >
              New folder
            </button>
          </Tip>
        )}
        {open && (
          <Tip text="Open the project's folder in Explorer">
            <button type="button" className="panel-more" aria-label="Open the project's folder in Explorer" onClick={() => void ipc().revealInExplorer(root, "").catch((e: unknown) => useHive.setState({ error: errorText(e) }))}>
              Explorer
            </button>
          </Tip>
        )}
      </h2>
      {open && (
        <div className="file-pane-body">
          <Folder session={session} project={project} root={root} folder="" depth={0} read={read} onMenu={setMenu} />
        </div>
      )}
      {menu && <FileMenu root={root} menu={menu} close={closeMenu} changed={changed} />}
    </section>
  );
}

/** Whether every line end of `text` is \r\n, so a Save writes them back (re-review 5: a file of mixed ends keeps the box's). */
function crlf(text: string): boolean {
  return text.includes("\r\n") && !/(^|[^\r])\n/.test(text);
}

/**
 * Edits not saved, by project folder and path, kept for the run when their sheet closes (the user's
 * decision, 2026-11-06): the text, the version the edit began on, which its Save still hands back so
 * a file changed on disk since is refused, and whether that file's line ends were \r\n.
 */
const keptDrafts = new Map<string, { text: string; version: string; crlf: boolean; edit: number }>();
/** Each edit's own number, from Edit to its Save or Cancel: a save answers the edit it was of. */
let edits = 0;
const draftKey = (root: string, path: string) => `${root}\n${path}`;

/**
 * A project's file in the sheet; with `line` (a finding's, item 228), that line marked and in view. A
 * text file read whole is edited and saved here, on the user's own act (item 220).
 */
export function SourceFile({ root, path, line }: { root: string; path: string; line?: number }) {
  const [file, setFile] = useState<FileShown | null>(null);
  // A line is a line of the text, so a Markdown file asked for at one opens as text.
  const [formatted, setFormatted] = useState(line === undefined);
  const [problem, setProblem] = useState<string | null>(null);
  // Editing (item 220): what is typed, and why a Save was refused. Only a text file read whole has
  // a version, and only that is edited; Save hands the version back, so a file changed on disk
  // since is refused rather than written over.
  const kept = keptDrafts.get(draftKey(root, path)) ?? null;
  const [draft, setDraftOnly] = useState<string | null>(kept?.text ?? null);
  // An edit is kept as it is typed, and let go when saved or cancelled.
  const setDraft = (text: string | null, from?: FileShown) => {
    setDraftOnly(text);
    const key = draftKey(root, path);
    if (text === null) keptDrafts.delete(key);
    else {
      const was = keptDrafts.get(key);
      const base = from ?? file;
      if (was) keptDrafts.set(key, { ...was, text });
      else if (base?.version != null) keptDrafts.set(key, { text, version: base.version, crlf: crlf(base.text), edit: ++edits });
    }
  };
  const [saveProblem, setSaveProblem] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const save = () => {
    const held = keptDrafts.get(draftKey(root, path));
    if (draft === null || !held) return;
    const sent = draft;
    setSaving(true);
    ipc()
      // The box gives its text back with \n alone: a file written with \r\n keeps them (review
      // finding 3). The version is the one the edit began on.
      .saveFile(root, path, held.crlf ? draft.replace(/\r?\n/g, "\r\n") : draft, held.version)
      .then(
        (saved) => {
          setFile(saved);
          // The box stays open while the save runs: text typed since is still an edit, now of
          // the file as saved, so its own Save is not refused as made on an older one (7b.42).
          // Only the edit that was saved: one given up meanwhile is gone, and one begun since
          // began on the file as it was before, so it keeps that version and its Save is
          // refused as made on a file changed since (7b.42 review finding 8).
          const key = draftKey(root, path);
          const now = keptDrafts.get(key);
          if (now?.edit === held.edit) {
            if (now.text !== sent && saved.version != null) keptDrafts.set(key, { ...now, version: saved.version });
            else setDraft(null);
          }
          setSaveProblem(null);
        },
        (e: unknown) => setSaveProblem(errorText(e)),
      )
      .finally(() => setSaving(false));
  };
  useEffect(() => {
    let current = true;
    ipc()
      .readFile(root, path)
      .then(
        (read) => {
          if (current) setFile(read);
        },
        (e: unknown) => {
          if (current) setProblem(errorText(e));
        },
      );
    return () => {
      current = false;
    };
  }, [root, path]);
  if (problem) return <p className="sheet-empty">Hive could not read this file: {problem}</p>;
  if (file === null) return <p className="sheet-empty">Reading the file…</p>;
  if (file.binary) return <p className="sheet-empty">This file is not text, so it is not shown.</p>;
  const language = languageOfFile(path);
  const markdown = language === "markdown";
  if (draft !== null) {
    return (
      <>
        <div role="group" aria-label="Editing" className="claude-md-tabs source-views">
          <button type="button" className="button accent" disabled={saving || draft === file.text} onClick={save}>
            Save
          </button>
          <button
            type="button"
            className="button"
            onClick={() => {
              setDraft(null);
              setSaveProblem(null);
            }}
          >
            Cancel
          </button>
        </div>
        {kept && draft === kept.text && kept.version !== file.version && (
          <p className="sheet-note">Not saved: an edit kept from before. The file has changed on disk since, so Save will be refused; Cancel and Edit again to start from it.</p>
        )}
        {kept && kept.version === file.version && <p className="sheet-note">Not saved: an edit kept from before.</p>}
        {saveProblem && <p className="sheet-note">{saveProblem}</p>}
        <textarea className="source-edit mono" aria-label={`Edit ${path}`} spellCheck={false} value={draft} onChange={(e) => setDraft(e.target.value)} />
      </>
    );
  }
  return (
    <>
      {/* Read whole and not text Hive can hand back as it was (review finding 4): why not edited. */}
      {file.version === null && file.fullLen <= new TextEncoder().encode(file.text).length && (
        <p className="sheet-note">This file is not UTF-8 text, so it is not edited here.</p>
      )}
      {file.version !== null && (
        <div role="group" aria-label="Change it" className="claude-md-tabs source-views">
          <button type="button" className="button" onClick={() => setDraft(file.text, file)}>
            Edit
          </button>
        </div>
      )}
      {file.fullLen > new TextEncoder().encode(file.text).length && (
        <p className="sheet-note">Only the start of this file is shown, of {file.fullLen.toLocaleString()} bytes.</p>
      )}
      {/* A Markdown file opens formatted, with its text a click away (item 181). */}
      {markdown && (
        <div role="group" aria-label="How to show it" className="claude-md-tabs source-views">
          <button type="button" className="button" aria-pressed={formatted} onClick={() => setFormatted(true)}>
            Formatted
          </button>
          <button type="button" className="button" aria-pressed={!formatted} onClick={() => setFormatted(false)}>
            Text
          </button>
        </div>
      )}
      {markdown && formatted ? (
        <div className="source-formatted">
          {/* A file: a skill's or an agent's opens with front matter (7b.21 re-review). */}
          <Markdown text={file.text} frontMatter />
        </div>
      ) : (
        <CodeBlock code={file.text} language={language} {...(line === undefined ? {} : { mark: line })} />
      )}
    </>
  );
}
