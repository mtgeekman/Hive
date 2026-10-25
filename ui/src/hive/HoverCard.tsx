import { noteLines } from "../chrome/Notes";
import type { SessionSummary, Tile } from "../generated/core";
import { ago, freshness, tint } from "./fade";

export const CARD_W = 252;

function sessionState(session: SessionSummary, waiting: boolean, now: number): { dot: string; label: string } {
  if (waiting) return { dot: "var(--honey)", label: "needs you" };
  switch (session.live) {
    case "busy":
      return { dot: "var(--blue)", label: "running" };
    case "idle":
      return { dot: "var(--idle)", label: "idle, live" };
    default:
      return { dot: "var(--idle)", label: ago(session.modifiedMs, now) };
  }
}

type Props = {
  tile: Tile;
  regionName: string | null;
  waitingSessions: Set<string>;
  /** The project's notes, if the user keeps any: their first lines show. */
  notes: string | undefined;
  now: number;
  left: number;
  top: number;
};

/**
 * The project's path and region, the first lines of the user's notes on it, and its three most
 * recent sessions with their state.
 */
export function HoverCard({ tile, regionName, waitingSessions, notes, now, left, top }: Props) {
  const rim = tint(tile.hue, freshness(tile.lastActiveMs, now)).rim;
  const lines = noteLines(notes);
  return (
    <div className="hover-card" style={{ left, top }} aria-hidden="true">
      <div className="title">
        <span className="swatch" style={{ background: rim }} />
        <span className="name">{tile.name}</span>
        <span className="ago">{ago(tile.lastActiveMs, now)}</span>
      </div>
      <div className="path">
        {tile.path ?? tile.key} · {regionName ?? "no region"}
      </div>
      {lines.length > 0 && (
        <div className="card-notes">
          {lines.map((line, i) => (
            <div className="card-note" key={i}>
              {line}
            </div>
          ))}
        </div>
      )}
      {tile.sessions.slice(0, 3).map((session) => {
        const state = sessionState(session, waitingSessions.has(session.id), now);
        return (
          <div className="session" key={session.id}>
            <span className="dot" style={{ background: state.dot }} />
            <span className="label">{session.title ?? session.lastPrompt ?? session.id}</span>
            <span className="state">{state.label}</span>
          </div>
        );
      })}
      <div className="hint">Click to open the latest session · drag to move</div>
    </div>
  );
}
