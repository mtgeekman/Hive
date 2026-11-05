// One session in the Focus view, as the design canvas draws it: a large hex, faded by age (amber
// while it needs you), with six side-job hexes around it and a halo when selected.

import { memo, type KeyboardEvent, type MouseEvent, type PointerEvent, type ReactNode } from "react";
import type { SessionSummary, SideJob } from "../generated/core";
import { ago, freshness, tint } from "../hive/fade";
import { sessionName } from "../chat/Tabs";
import { ANGLES, RING_RADIUS, type JobState, type SessionTone, type Slot, stateLine } from "./ring";
import { CLUSTER, CORE_H, CORE_W } from "./field";

/** Sessions fade with a 24-hour half-life (spec Defaults, Visual system). */
const SESSION_HALF_LIFE_DAYS = 1;
const RING_W = 38;
const RING_H = 44;

export type ClusterHandlers = {
  onPointerDown(session: string, e: PointerEvent<HTMLButtonElement>): void;
  onPointerMove(e: PointerEvent<HTMLButtonElement>): void;
  onPointerUp(e: PointerEvent<HTMLButtonElement>): void;
  onPointerCancel(): void;
  onClick(session: string, e: MouseEvent<HTMLButtonElement>): void;
  onDoubleClick(session: string): void;
  onKeyDown(session: string, e: KeyboardEvent<HTMLButtonElement>): void;
  /** A subagent's hex in the ring: opens the session with that job's sheet (item 208). */
  onJob(session: string, job: SideJob): void;
};

type Props = {
  summary: SessionSummary;
  hue: number;
  tone: SessionTone;
  label: string;
  slots: Slot[];
  /** How many subagents the session started: the ring's own count (item 209). */
  jobs: number;
  selected: boolean;
  dragging: boolean;
  /** The cluster's top left in the field. */
  left: number;
  top: number;
  now: number;
  handlers: ClusterHandlers;
};

const ICONS: Record<string, ReactNode> = {
  skill: (
    <>
      <path d="M5 4.5h10a3 3 0 0 1 3 3V20H8a3 3 0 0 1-3-3z" />
      <path d="M5 17a3 3 0 0 1 3-3h10" />
    </>
  ),
  agent: (
    <>
      <circle cx="11" cy="11" r="6" />
      <path d="M20 20l-4.5-4.5" />
    </>
  ),
  shell: (
    <>
      <path d="M5 7l5 5-5 5" />
      <path d="M12 18h7" />
    </>
  ),
};

/** A side job's type, drawn as the canvas draws it: book, magnifier or prompt. */
export function JobIcon({ kind, size = 14 }: { kind: string; size?: number }) {
  return (
    <svg
      className="job-icon"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2.2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {ICONS[kind] ?? ICONS.shell}
    </svg>
  );
}

/**
 * One slot of the ring. A job's hex opens that job and "+N" selects the session (item 208); they
 * are out of the Tab order, since the details panel lists the same jobs with an Open each.
 */
function RingHex({
  slot,
  index,
  now,
  onJob,
  onMore,
}: {
  slot: Slot;
  index: number;
  now: number;
  onJob(job: SideJob): void;
  onMore(e: MouseEvent<HTMLButtonElement>): void;
}) {
  const rad = (ANGLES[index]! * Math.PI) / 180;
  const style = {
    left: Math.round(CLUSTER / 2 + RING_RADIUS * Math.cos(rad) - RING_W / 2),
    top: Math.round(CLUSTER / 2 + RING_RADIUS * Math.sin(rad) - RING_H / 2),
  };
  if (slot.kind === "open") return <span className="ring-hex open hex" style={style} aria-hidden="true" title="Open slot" />;
  if (slot.kind === "more") {
    const title = `${slot.count} more subagents; the panel lists every side job`;
    return (
      <button type="button" tabIndex={-1} className="ring-hex more hex" style={style} title={title} aria-label={title} onClick={onMore}>
        <span className="ring-fill hex">+{slot.count}</span>
      </button>
    );
  }
  const state: JobState = slot.state;
  const line = `${slot.job.name}, ${stateLine(slot.job, state, now)}`;
  return (
    <button
      type="button"
      tabIndex={-1}
      className={`ring-hex ${state} hex`}
      style={style}
      title={`${slot.job.name} · ${stateLine(slot.job, state, now)}`}
      aria-label={`Open ${line}`}
      onClick={() => onJob(slot.job)}
    >
      <span className="ring-fill hex">
        <JobIcon kind={slot.job.kind} />
      </span>
    </button>
  );
}

function plural(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** A session's cluster; a click on a ring hex opens its job, or selects the session for "+N". */
export const Cluster = memo(function Cluster({ summary, hue, tone, label, slots, jobs, selected, dragging, left, top, now, handlers }: Props) {
  const f = freshness(summary.modifiedMs, now, SESSION_HALF_LIFE_DAYS);
  const colors = tint(hue, f);
  const name = sessionName(summary);
  const when = ago(summary.modifiedMs, now);
  const aria =
    `${name}, ${label}, ${plural(jobs, "subagent", "subagents")}` +
    `. Enter selects it, a double click opens its chat; Shift and the arrow keys move it.`;
  return (
    <div className={`cluster${dragging ? " dragging" : ""}`} style={{ left, top }}>
      {selected && <span className="halo hex" aria-hidden="true" />}
      {tone !== "asleep" && (
        <span className={`glow core-glow${tone === "waiting" ? " waiting" : ""}`} aria-hidden="true" style={{ width: CORE_W, height: CORE_H }} />
      )}
      {slots.map((slot, i) => (
        <RingHex
          key={i}
          slot={slot}
          index={i}
          now={now}
          onJob={(job) => handlers.onJob(summary.id, job)}
          onMore={(e) => handlers.onClick(summary.id, e)}
        />
      ))}
      <button
        type="button"
        className={`core ${tone}`}
        data-session={summary.id}
        aria-label={aria}
        aria-pressed={selected}
        draggable={false}
        style={{ width: CORE_W, height: CORE_H, background: tone === "waiting" ? "var(--honey)" : colors.rim }}
        onPointerDown={(e) => handlers.onPointerDown(summary.id, e)}
        onPointerMove={handlers.onPointerMove}
        onPointerUp={handlers.onPointerUp}
        onPointerCancel={handlers.onPointerCancel}
        // The capture can go without a pointerup (the window loses focus mid-drag): the drag ends
        // where it was (review RV8).
        onLostPointerCapture={handlers.onPointerCancel}
        onClick={(e) => handlers.onClick(summary.id, e)}
        onDoubleClick={() => handlers.onDoubleClick(summary.id)}
        onKeyDown={(e) => handlers.onKeyDown(summary.id, e)}
      >
        <span className="core-fill hex" style={{ background: colors.fill }}>
          <span className="core-name">{name}</span>
          <span className={`core-status ${tone}`}>
            <span className={`status-dot${tone === "running" ? " pulse" : ""}`} />
            {label} · {when}
          </span>
          <span className="core-jobs mono">{jobs > 0 ? plural(jobs, "subagent", "subagents") : "no subagents"}</span>
        </span>
      </button>
    </div>
  );
});

/** A side job's row in the details panel: a button that opens the job in the session's sheet. */
export function JobRow({ job, state, now, onOpen }: { job: SideJob; state: JobState; now: number; onOpen: () => void }) {
  const row = (
    <>
      <span className="focus-job-hex hex" aria-hidden="true">
        <JobIcon kind={job.kind} size={11} />
      </span>
      <div className="focus-job-text">
        <div className="focus-job-line">
          <span className="mono focus-job-name">{job.name}</span>
          <span className="mono focus-job-state">{stateLine(job, state, now)}</span>
        </div>
        <span className="focus-job-kind">{kindLabel(job.kind)}</span>
        {job.detail && <span className="focus-job-detail">{job.detail}</span>}
      </div>
    </>
  );
  return (
    <li className={`focus-job ${state}`}>
      <button type="button" className="focus-job-open" aria-label={`${job.name}: see what it is doing`} onClick={onOpen}>
        {row}
      </button>
    </li>
  );
}

function kindLabel(kind: string): string {
  if (kind === "skill") return "Skill";
  if (kind === "agent") return "Subagent";
  return "Background shell";
}
