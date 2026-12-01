import { useEffect, useMemo, useState } from "react";
import { useNow } from "../clock";
import { ago } from "../hive/fade";
import { useHive } from "../store";
import { rank } from "./match";
import "./palette.css";

type Entry =
  | { kind: "project"; id: string; key: string; name: string; path: string | null; at: number }
  | {
      kind: "session";
      id: string;
      project: string;
      projectName: string;
      title: string | null;
      lastPrompt: string | null;
      at: number;
    };

const LIMIT = 12;

/** An option's element id; entry ids hold paths and spaces, which an id must not. */
function optionId(index: number): string {
  return `palette-option-${index}`;
}

/**
 * Ctrl K: jump to a project (its tile in the hive; with Shift, its Focus view) or to a session
 * (its chat).
 */
export function Palette() {
  const overview = useHive((s) => s.overview);
  const close = useHive((s) => s.setPaletteOpen);
  // Esc closes the palette wherever the focus is while it is open (7b.43): its input closed it,
  // and with the focus anywhere else in the dialog the key did nothing, since every other
  // handler stands back while the palette is open. The input's own handler runs first and
  // marks the key taken.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      e.preventDefault();
      close(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [close]);
  const revealProject = useHive((s) => s.revealProject);
  const openSession = useHive((s) => s.openSession);
  const openFocus = useHive((s) => s.openFocus);
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(0);
  const now = useNow();

  const entries = useMemo<Entry[]>(() => {
    const tiles = overview?.tiles ?? [];
    const projects: Entry[] = tiles.map((t) => ({
      kind: "project",
      id: `project ${t.key}`,
      key: t.key,
      name: t.name,
      path: t.path,
      at: t.lastActiveMs,
    }));
    const sessions: Entry[] = tiles.flatMap((t) =>
      t.sessions.map((s) => ({
        kind: "session" as const,
        id: `session ${s.id}`,
        project: t.key,
        projectName: t.name,
        title: s.title,
        lastPrompt: s.lastPrompt,
        at: s.modifiedMs,
      })),
    );
    return [...projects, ...sessions];
  }, [overview]);

  const results = useMemo(() => {
    if (query.trim() === "") return [...entries].sort((a, b) => b.at - a.at).slice(0, LIMIT);
    return rank(
      query,
      entries,
      (e) => (e.kind === "project" ? [e.name, e.path] : [e.title, e.lastPrompt, e.projectName]),
      LIMIT,
    );
  }, [entries, query]);

  function choose(entry: Entry | undefined, focus = false) {
    if (!entry) return;
    close(false);
    if (entry.kind === "project") {
      if (focus) openFocus(entry.key);
      else revealProject(entry.key);
    } else openSession(entry.project, entry.id.slice("session ".length));
  }

  const active = Math.min(selected, Math.max(0, results.length - 1));
  return (
    <div className="palette-backdrop" onPointerDown={(e) => e.target === e.currentTarget && close(false)}>
      <div className="palette" role="dialog" aria-label="Jump to a project or session">
        <input
          autoFocus
          className="palette-input"
          placeholder="Jump to a project or session"
          aria-label="Search projects and sessions"
          aria-controls="palette-results"
          aria-activedescendant={results.length > 0 ? optionId(active) : undefined}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setSelected(0);
          }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setSelected((active + 1) % Math.max(1, results.length));
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setSelected((active - 1 + results.length) % Math.max(1, results.length));
            } else if (e.key === "Enter") {
              e.preventDefault();
              choose(results[active], e.shiftKey);
            } else if (e.key === "Escape") {
              e.preventDefault();
              close(false);
            }
          }}
        />
        <ul id="palette-results" className="palette-results" role="listbox">
          {results.map((entry, i) => (
            <li
              key={entry.id}
              id={optionId(i)}
              role="option"
              aria-selected={i === active}
              className={i === active ? "active" : ""}
              onPointerEnter={() => setSelected(i)}
              onClick={(e) => choose(entry, e.shiftKey)}
            >
              <span className="kind">{entry.kind === "project" ? "Project" : "Session"}</span>
              <span className="label">
                {entry.kind === "project" ? entry.name : (entry.title ?? entry.lastPrompt ?? entry.id)}
              </span>
              <span className="detail mono">
                {entry.kind === "project" ? (entry.path ?? "") : entry.projectName} · {ago(entry.at, now)}
              </span>
              {entry.kind === "project" && i === active && <kbd className="palette-focus">Shift Enter: Focus</kbd>}
            </li>
          ))}
          {results.length === 0 && <li className="none">Nothing matches.</li>}
        </ul>
      </div>
    </div>
  );
}
