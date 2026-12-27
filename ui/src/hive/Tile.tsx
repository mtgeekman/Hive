import { memo, type KeyboardEvent, type MouseEvent, type PointerEvent } from "react";
import type { Tile as TileData } from "../generated/core";
import { ago, freshness, tint, unsavedWords } from "./fade";
import { center, TILE_H, TILE_W } from "./geometry";

export type TileHandlers = {
  onPointerDown(tile: TileData, e: PointerEvent<HTMLButtonElement>): void;
  onPointerMove(e: PointerEvent<HTMLButtonElement>): void;
  onPointerUp(e: PointerEvent<HTMLButtonElement>): void;
  onPointerCancel(e: PointerEvent<HTMLButtonElement>): void;
  onClick(tile: TileData, e: MouseEvent<HTMLButtonElement>): void;
  onKeyDown(tile: TileData, e: KeyboardEvent<HTMLButtonElement>): void;
  onContextMenu(tile: TileData, e: MouseEvent<HTMLButtonElement>): void;
  onHover(key: string | null): void;
};

type Props = {
  tile: TileData;
  /** The projects shown inside this one (item 178). */
  subs?: TileData[];
  /** The projects waiting on the user, so a sub-project's chip can say it. */
  subsWaiting?: Set<string>;
  now: number;
  lifted: boolean;
  waiting: boolean;
  /** How many messages its sessions, its sub-projects' included, left the user (7b.52). */
  messages: number;
  /** Pinned to the top of the chat's rail. */
  pinned: boolean;
  flash: boolean;
  dragging: boolean;
  handlers: TileHandlers;
};

/**
 * A live project's glow, drawn in the tile's place under every tile (the tile is clipped to its
 * hex, so it cannot draw one itself); a drag moves it with its tile.
 */
export function TileGlow({ tile, waiting }: { tile: TileData; waiting: boolean }) {
  const c = center(tile.cell);
  return (
    <span
      className={`glow${waiting ? " waiting" : ""}`}
      data-glow={tile.key}
      aria-hidden="true"
      style={{ left: c.x - TILE_W / 2, top: c.y - TILE_H / 2, width: TILE_W, height: TILE_H }}
    />
  );
}

function plural(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** One project's hex, drawn as a rim hex with an inset fill hex, as on the canvas. */
export const Tile = memo(function Tile({ tile, subs, subsWaiting, now, lifted, waiting, messages, pinned, flash, dragging, handlers }: Props) {
  const f = freshness(tile.lastActiveMs, now);
  const colors = tint(tile.hue, f, lifted);
  const meta = f > 0.3 ? "#b4becb" : "var(--text-faint)";
  const c = center(tile.cell);
  const when = ago(tile.lastActiveMs, now);
  const subWaits = !waiting && (subs ?? []).some((s) => subsWaiting?.has(s.key));
  const label =
    `${tile.name}, active ${when}` +
    (tile.live > 0 ? `, ${plural(tile.live, "live session", "live sessions")}` : "") +
    (waiting ? ", needs your input" : subWaits ? ", a sub-project needs your input" : "") +
    (messages > 0 ? `, ${plural(messages, "message", "messages")} for you` : "") +
    (pinned ? ", pinned" : "") +
    (subs && subs.length > 0 ? `, holding ${subs.map((s) => s.name).join(", ")}` : "") +
    ". Enter opens the latest session; Shift and the arrow keys move the tile.";
  return (
    <button
      type="button"
      className={`tile${tile.live > 0 ? " live" : ""}${waiting || subWaits ? " waiting" : ""}${flash ? " flash" : ""}${dragging ? " dragging" : ""}`}
      data-key={tile.key}
      aria-label={label}
      draggable={false}
      style={{ left: c.x - TILE_W / 2, top: c.y - TILE_H / 2, background: colors.rim }}
      onPointerDown={(e) => handlers.onPointerDown(tile, e)}
      onPointerMove={handlers.onPointerMove}
      onPointerUp={handlers.onPointerUp}
      onPointerCancel={handlers.onPointerCancel}
      onClick={(e) => handlers.onClick(tile, e)}
      onKeyDown={(e) => handlers.onKeyDown(tile, e)}
      onContextMenu={(e) => handlers.onContextMenu(tile, e)}
      onPointerEnter={() => handlers.onHover(tile.key)}
      onPointerLeave={() => handlers.onHover(null)}
      onFocus={() => handlers.onHover(tile.key)}
      onBlur={() => handlers.onHover(null)}
    >
      <span className="tile-fill" style={{ background: colors.fill }}>
        {pinned && (
          <svg className="tile-pin" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d="M9 3h6l-1 6 3 3v2H7v-2l3-3z" />
            <path d="M12 14v7" />
          </svg>
        )}
        <span className="tile-name">{tile.name}</span>
        {subs && subs.length > 0 && (
          // Its sub-projects (item 178), each a chip with a hex of its own colour: each opens from
          // the rail, or Ctrl+K, and the tile's menu takes it out.
          <span className="tile-subs">
            {subs.slice(0, 2).map((s) => (
              <span key={s.key} className={`tile-sub${subsWaiting?.has(s.key) ? " waiting" : s.live > 0 ? " live" : ""}`}>
                <span className="tile-sub-hex hex" style={{ background: tint(s.hue, freshness(s.lastActiveMs, now), false).rim }} aria-hidden="true" />
                <span className="tile-sub-name">{s.name}</span>
              </span>
            ))}
            {subs.length > 2 && <span className="tile-sub more">+{subs.length - 2}</span>}
          </span>
        )}
        {messages > 0 ? (
          <span className="tile-ago tile-messages">{plural(messages, "message", "messages")}</span>
        ) : (
          <span className="tile-ago" style={{ color: meta }}>
            {when}
          </span>
        )}
        {tile.live > 0 && (
          <span className="tile-state live" title={tile.unsaved > 0 ? unsavedWords(tile.unsaved) : undefined}>
            <span className={`live-dot${tile.busy > 0 ? " pulse" : ""}`} />
            {tile.live} live
          </span>
        )}
        {waiting && (
          <span className="tile-state waiting">
            <span className="dot" />
            needs you
          </span>
        )}
        {subWaits && (
          <span className="tile-state waiting">
            <span className="dot" />
            sub-project needs you
          </span>
        )}
        {tile.live === 0 && !waiting && !subWaits && (
          <span className="tile-state" style={{ color: meta }}>
            {plural(tile.sessions.length, "session", "sessions")}
          </span>
        )}
      </span>
    </button>
  );
});
