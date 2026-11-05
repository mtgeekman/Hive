// The Focus view (Phase 6): one project's sessions on a coarse honeycomb, each with a ring of
// its side jobs, a details panel for the selected one, and the glossary. Core decides which
// sessions show and where each sits; the view draws them, follows their live state, and moves
// them by drag or by Shift and the arrow keys.

import { type KeyboardEvent, type MouseEvent, type PointerEvent, useEffect, useMemo, useRef, useState } from "react";
import { sideJobs } from "../chat/RightPanel";
import { sessionName } from "../chat/Tabs";
import { useNow } from "../clock";
import type { Cell, FocusFacts, SessionSummary, SideJob } from "../generated/core";
import { ago, freshness, tint, unsavedWords } from "../hive/fade";
import { type Direction, DRAG_THRESHOLD, nearestInDirection, step } from "../hive/geometry";
import { useHive } from "../store";
import { Cluster, type ClusterHandlers } from "./Cluster";
import { Details } from "./Details";
import { center, CLUSTER, CORE_H, CORE_W, FIELD_W, fieldCells, fieldHeight, onField, shownIds, toCell } from "./field";
import { Glossary } from "./Glossary";
import { jobState, processUp, ring, sessionState, turnRuns } from "./ring";
import { ClaudeMdDialog } from "../chrome/ClaudeMd";
import { CommandsDialog } from "../chrome/Commands";
import { NotesButtons, NotesPanel } from "../chrome/Notes";
import "./focus.css";

const ARROWS: Record<string, Direction> = {
  ArrowLeft: "left",
  ArrowRight: "right",
  ArrowUp: "up",
  ArrowDown: "down",
};

/** How often a session busy in another window is read for growth while the view shows. */
export const FOLLOW_EVERY_MS = 5_000;
type Drag = { session: string; ox: number; oy: number; sx: number; sy: number; moved: boolean };

export function FocusView({ project }: { project: string }) {
  const focus = useHive((s) => s.focus[project]);
  const tile = useHive((s) => s.overview?.tiles.find((t) => t.key === project));
  const live = useHive((s) => s.live);
  const factsRead = useHive((s) => s.facts);
  const chosen = useHive((s) => s.focusSelected[project]);
  const select = useHive((s) => s.selectFocusSession);
  const refresh = useHive((s) => s.refreshFocus);
  const placeSession = useHive((s) => s.placeSession);
  const openSession = useHive((s) => s.openSession);
  const openSheet = useHive((s) => s.openSheet);
  const followSession = useHive((s) => s.followSession);
  const newSession = useHive((s) => s.newSession);
  const back = useHive((s) => s.back);
  const now = useNow(5_000);
  const fieldRef = useRef<HTMLDivElement>(null);
  const drag = useRef<Drag | null>(null);
  const suppressClick = useRef(false);
  const [dragging, setDragging] = useState<{ session: string; x: number; y: number } | null>(null);
  const [olderOpen, setOlderOpen] = useState(false);

  const summaries = useMemo(() => {
    const byId = new Map(tile?.sessions.map((s) => [s.id, s]));
    // The overview's listing is newer than the Focus view's read.
    return (focus?.sessions ?? []).map((s) => ({ ...s, summary: byId.get(s.summary.id) ?? s.summary }));
  }, [focus, tile]);

  // Read again when the sessions that should show change: a new session, one gone, one gone live.
  // Once per change: core can list what the overview the UI holds does not yet (review RV1).
  const wanted = tile ? shownIds(tile.sessions).join("|") : null;
  const have = focus ? focus.sessions.map((s) => s.summary.id).join("|") : null;
  const asked = useRef<string | null>(null);
  useEffect(() => {
    if (!focus || wanted === null || wanted === have || wanted === asked.current) return;
    asked.current = wanted;
    void refresh(project);
  }, [focus, wanted, have, project, refresh]);

  // A session busy in another window: its file is read every few seconds, as the chat follows
  // one, so its ring keeps up.
  const busyElsewhere = summaries
    .filter((s) => s.summary.live === "busy" && live[s.summary.id]?.process.kind !== "live")
    .map((s) => s.summary.id)
    .join("|");
  useEffect(() => {
    if (busyElsewhere === "") return;
    const ids = busyElsewhere.split("|");
    const timer = setInterval(() => {
      if (!document.hasFocus()) return;
      for (const id of ids) void followSession(id);
    }, FOLLOW_EVERY_MS);
    return () => clearInterval(timer);
  }, [busyElsewhere, followSession]);

  const rows = focus?.placement.rows ?? 3;
  const cellOf = useMemo(() => new Map(focus?.placement.cells.map((c) => [c.session, c.cell])), [focus]);

  const views = summaries.map((s) => {
    const id = s.summary.id;
    const state = live[id];
    const read = factsRead[id];
    const facts: FocusFacts | null = read ? { model: read.model, context: read.context, jobs: read.jobs, lastReply: read.lastReply } : s.facts;
    const jobs = sideJobs(facts?.jobs ?? [], state);
    const up = processUp(s.summary, state);
    const working = turnRuns(s.summary, state);
    return { ...s, facts, jobs, state, up, working, ...sessionState(s.summary, state) };
  });
  const selectedId =
    views.find((v) => v.summary.id === chosen)?.summary.id ?? views.find((v) => v.tone === "waiting")?.summary.id ?? views[0]?.summary.id;
  const selected = views.find((v) => v.summary.id === selectedId);

  function local(e: { clientX: number; clientY: number }) {
    const rect = fieldRef.current!.getBoundingClientRect();
    return { x: e.clientX - rect.left, y: e.clientY - rect.top };
  }

  function focusSession(id: string) {
    const cores = fieldRef.current?.querySelectorAll<HTMLButtonElement>("button[data-session]") ?? [];
    [...cores].find((button) => button.dataset.session === id)?.focus();
  }

  const handlers: ClusterHandlers = {
    onPointerDown(session: string, e: PointerEvent<HTMLButtonElement>) {
      if (e.button !== 0) return;
      const cell = cellOf.get(session);
      if (!cell || !fieldRef.current) return;
      const p = local(e);
      const c = center(cell);
      drag.current = { session, ox: p.x - c.x, oy: p.y - c.y, sx: e.clientX, sy: e.clientY, moved: false };
      e.currentTarget.setPointerCapture?.(e.pointerId);
    },
    onPointerMove(e: PointerEvent<HTMLButtonElement>) {
      const d = drag.current;
      if (!d) return;
      if (!d.moved && Math.hypot(e.clientX - d.sx, e.clientY - d.sy) < DRAG_THRESHOLD) return;
      d.moved = true;
      const p = local(e);
      setDragging({ session: d.session, x: p.x - d.ox, y: p.y - d.oy });
    },
    onPointerUp(e: PointerEvent<HTMLButtonElement>) {
      const d = drag.current;
      drag.current = null;
      if (!d?.moved) return;
      suppressClick.current = true;
      const p = local(e);
      const to = toCell(p.x - d.ox, p.y - d.oy);
      setDragging(null);
      select(project, d.session);
      const from = cellOf.get(d.session);
      if (onField(to, rows) && from && (from.q !== to.q || from.r !== to.r)) void placeSession(project, d.session, to);
    },
    onPointerCancel() {
      drag.current = null;
      setDragging(null);
    },
    onClick(session: string, e: MouseEvent<HTMLButtonElement>) {
      if (suppressClick.current) {
        suppressClick.current = false;
        e.preventDefault();
        return;
      }
      select(project, session);
    },
    onDoubleClick(session: string) {
      select(project, session);
      openSession(project, session);
    },
    onJob(session: string, job: SideJob) {
      // As Open on the job's row in the details panel does.
      select(project, session);
      openSession(project, session);
      openSheet({ session, kind: "job", job });
    },
    onKeyDown(session: string, e: KeyboardEvent<HTMLButtonElement>) {
      const direction = ARROWS[e.key];
      const cell = cellOf.get(session);
      if (!direction || !cell) return;
      e.preventDefault();
      if (e.shiftKey) {
        const to = step(cell, direction);
        if (onField(to, rows)) void placeSession(project, session, to);
        return;
      }
      const next = nearestInDirection(cell, [...cellOf.values()], direction);
      const target = next && [...cellOf.entries()].find(([, c]) => c.q === next.q && c.r === next.r)?.[0];
      if (target) focusSession(target);
    },
  };

  if (!tile) {
    return (
      <div className="focus-view">
        <p className="focus-empty">This project is not in the hive.</p>
      </div>
    );
  }

  const ghost = dragging ? toCell(dragging.x, dragging.y) : null;
  const running = views.reduce((n, v) => n + v.jobs.filter((j) => jobState(j, v.up, v.working) === "running").length, 0);
  const liveCount = views.filter((v) => v.up).length;
  const meta = [
    tile.path ?? project,
    `${tile.sessions.length} ${tile.sessions.length === 1 ? "session" : "sessions"}`,
    liveCount > 0 ? `${liveCount} live` : null,
    tile.unsaved > 0 ? unsavedWords(tile.unsaved) : null,
    running > 0 ? `${running} side ${running === 1 ? "job" : "jobs"} running` : null,
  ]
    .filter(Boolean)
    .join(" · ");
  const colors = tint(tile.hue, freshness(tile.lastActiveMs, now));
  const newest = tile.sessions[0];
  return (
    <div className="focus-view">
      <div className="focus-bar">
        <nav className="focus-crumbs" aria-label="Breadcrumb">
          <button type="button" className="crumb" onClick={back}>
            Hive
          </button>
          <span aria-hidden="true" className="crumb-sep">
            /
          </span>
          <span className="project-hex hex" style={{ background: colors.rim }} aria-hidden="true">
            <span className="hex" style={{ background: colors.fill }} />
          </span>
          <h1 aria-current="page">{tile.name}</h1>
        </nav>
        <span className="mono focus-meta">{meta}</span>
        <div className="focus-bar-actions">
          <NotesButtons project={project} />
          {newest && (
            <button type="button" className="button" onClick={() => openSession(project, newest.id)}>
              Open latest chat
            </button>
          )}
          {tile.path && (
            <button type="button" className="button accent" onClick={() => newSession(project, tile.path!)}>
              New session
            </button>
          )}
        </div>
      </div>
      <div className="focus-body">
        <NotesPanel project={project} name={tile.name} />
        <CommandsDialog project={project} name={tile.name} />
        <ClaudeMdDialog project={project} name={tile.name} />
        <section className="focus-main" aria-label="Sessions">
          <div className="focus-field-wrap">
            {!focus ? (
              <p className="focus-empty">Reading the sessions…</p>
            ) : (
              <div className="focus-field" ref={fieldRef} style={{ width: FIELD_W, height: fieldHeight(rows) }}>
                {fieldCells(rows).map((cell) => {
                  const c = center(cell);
                  return (
                    <span
                      key={`${cell.q},${cell.r}`}
                      className={`slot-hex hex${dragging ? " lit" : ""}`}
                      style={{ left: c.x - CORE_W / 2, top: c.y - CORE_H / 2 }}
                      aria-hidden="true"
                    />
                  );
                })}
                {ghost && onField(ghost, rows) && (
                  <span
                    className="ghost-hex hex"
                    style={{ left: center(ghost).x - CORE_W / 2, top: center(ghost).y - CORE_H / 2 }}
                    aria-hidden="true"
                  />
                )}
                {views.map((v) => {
                  const cell: Cell | undefined = cellOf.get(v.summary.id);
                  if (!cell) return null;
                  const moving = dragging?.session === v.summary.id;
                  const at = moving ? { x: dragging.x, y: dragging.y } : center(cell);
                  // The ring holds subagents only: skills, a forked one too, and background shells
                  // are listed in the details panel (item 209).
                  const agents = v.jobs.filter((j) => j.kind === "agent");
                  return (
                    <Cluster
                      key={v.summary.id}
                      summary={v.summary}
                      hue={tile.hue}
                      tone={v.tone}
                      label={v.label}
                      slots={ring(agents, v.up, v.working)}
                      jobs={agents.length}
                      selected={v.summary.id === selectedId}
                      dragging={moving}
                      left={Math.round(at.x - CLUSTER / 2)}
                      top={Math.round(at.y - CLUSTER / 2)}
                      now={now}
                      handlers={handlers}
                    />
                  );
                })}
              </div>
            )}
          </div>
          {focus && focus.older.length > 0 && (
            <Older project={project} sessions={focus.older} open={olderOpen} setOpen={setOlderOpen} now={now} />
          )}
          <Glossary />
        </section>
        {selected && (
          <Details
            key={selected.summary.id}
            project={project}
            summary={selected.summary}
            facts={selected.facts}
            problem={selected.problem}
            jobs={selected.jobs}
            live={selected.state}
            tone={selected.tone}
            label={selected.label}
            up={selected.up}
            working={selected.working}
            now={now}
          />
        )}
      </div>
    </div>
  );
}

/** The sessions the field leaves out, behind "+N older"; one opens in the chat. */
function Older({
  project,
  sessions,
  open,
  setOpen,
  now,
}: {
  project: string;
  sessions: SessionSummary[];
  open: boolean;
  setOpen: (open: boolean) => void;
  now: number;
}) {
  const openSession = useHive((s) => s.openSession);
  return (
    <div className="focus-older">
      <button type="button" className="button" aria-expanded={open} onClick={() => setOpen(!open)}>
        +{sessions.length} older {sessions.length === 1 ? "session" : "sessions"}
      </button>
      {open && (
        <ul className="focus-older-list">
          {sessions.map((s) => (
            <li key={s.id}>
              <button type="button" className="focus-older-item" onClick={() => openSession(project, s.id)}>
                <span className="focus-older-name">{sessionName(s)}</span>
                <span className="mono focus-older-ago">{ago(s.modifiedMs, now)}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

