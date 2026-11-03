// The file browser (item 154): the project's folders and files in a pane of its own at the foot of
// the right panel. A folder's entries are read as it opens, by core, which leaves out what
// `.gitignore` names and follows no link out of the project. A click on a file opens it read-only
// in the sheet. The divider above it drags, and its place is one for all projects; the pane folds
// to its header at the panel's foot, kept per project.

import { useEffect, useState } from "react";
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

function Folder({ session, project, root, folder, depth, read }: { session: string; project: string; root: string; folder: string; depth: number; read: number }) {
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
              <button type="button" className="file-row" style={indent} aria-expanded={isOpen} onClick={() => toggle(project, path)}>
                <span className={`part-chevron${isOpen ? "" : " shut"}`} aria-hidden="true" />
                <span className="file-row-name">{entry.name}</span>
              </button>
              {isOpen && <Folder session={session} project={project} root={root} folder={path} depth={depth + 1} read={read} />}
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
      </h2>
      {open && (
        <div className="file-pane-body">
          <Folder session={session} project={project} root={root} folder="" depth={0} read={read} />
        </div>
      )}
    </section>
  );
}

/** A project's file, read-only, in the sheet. */
export function SourceFile({ root, path }: { root: string; path: string }) {
  const [file, setFile] = useState<FileShown | null>(null);
  const [formatted, setFormatted] = useState(true);
  const [problem, setProblem] = useState<string | null>(null);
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
  return (
    <>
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
          <Markdown text={file.text} />
        </div>
      ) : (
        <CodeBlock code={file.text} language={language} />
      )}
    </>
  );
}
