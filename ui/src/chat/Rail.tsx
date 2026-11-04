// The project rail beside the chat (Phase 5a; sections, pins and opening in Phase 7b.4; the filter
// box and dragging pins in Phase 7b.5): every visible project as a small hex in its activity fade,
// the pinned ones first in the order pinned or moved, then the live ones, then the rest by
// activity, the one showing ringed in honey. Closed, each hex carries a code unique among the
// projects shown; open (the toggle at the top, remembered across restarts), each row also has the
// project's name and what it is doing. The rail keeps its places while the pointer is on it or its
// menu is open, so nothing moves under a click (focus left on a clicked hex does not hold it:
// review RV14). A click opens the project's latest session, as a tile click does in the Hive
// view; the right-click menu pins it and moves a pin up or down.
// Since Phase 7b.5 it also stands beside the Hive view (no project is current there), where the
// pointer on a hex lifts that project's tile.

import { type KeyboardEvent, type MouseEvent, type PointerEvent, useEffect, useMemo, useRef, useState } from "react";
import { Tip } from "../chrome/Tip";
import { useNow } from "../clock";
import type { Tile } from "../generated/core";
import { ago, freshness, tint, unsavedWords } from "../hive/fade";
import { DRAG_THRESHOLD } from "../hive/geometry";
import { useHive } from "../store";
import { filterSections, keepPlaces, movedPins, pinDrop, railCodes, railSections, type Sections, subProjects } from "./railRules";
import "./chat.css";

/** The menu open on a project, where it opened, and the hex that opened it (focus goes back there). */
type Menu = { key: string; x: number; y: number; opener: HTMLElement };
/**
 * A pinned hex being dragged: where the press started, whether it has moved past the threshold,
 * and where it would land (before that pin, at the end with `null`, nowhere yet with undefined).
 */
type PinDrag = { key: string; pointerId: number; startY: number; moved: boolean; before: string | null | undefined };


/** `current` is the project showing (none in the Hive view); `home` marks the Hive view's rail. */
export function Rail({ current = null, home = false }: { current?: string | null; home?: boolean }) {
  const setRailHover = useHive((s) => s.setRailHover);
  // A tile lifted from the rail never outlives the rail.
  useEffect(() => (home ? () => setRailHover(null) : undefined), [home, setRailHover]);
  const tiles = useHive((s) => s.overview?.tiles);
  const pinned = useHive((s) => s.overview?.pinned);
  const waitingList = useHive((s) => s.waiting);
  const open = useHive((s) => s.settings?.railOpen ?? false);
  const setRailOpen = useHive((s) => s.setRailOpen);
  const setPinned = useHive((s) => s.setPinned);
  const movePin = useHive((s) => s.movePin);
  const openProject = useHive((s) => s.openProject);
  const now = useNow();
  const waiting = useMemo(() => new Set(waitingList.map((w) => w.project)), [waitingList]);
  const sections = useMemo(() => railSections(tiles ?? [], pinned ?? [], waiting), [tiles, pinned, waiting]);
  const subs = useMemo(() => subProjects(tiles ?? []), [tiles]);
  const codes = useMemo(() => {
    const shown = tiles ?? [];
    const made = railCodes(shown);
    return new Map(shown.map((t, i) => [t.key, made[i]!]));
  }, [tiles]);
  const [held, setHeld] = useState<Sections | null>(null);
  const [pointerIn, setPointerIn] = useState(false);
  const [menu, setMenu] = useState<Menu | null>(null);
  const holding = pointerIn || menu !== null;
  const hold = () => setHeld((h) => h ?? sections);
  const release = (still: boolean) => {
    if (!still) setHeld(null);
  };
  // The open rail's filter (Phase 7b.5): it narrows what shows, so it applies after the places
  // kept; the closed rail has none, and closing the rail clears it.
  const [filter, setFilter] = useState("");
  const shown = filterSections(keepPlaces(sections, holding ? held : null), filter, subs);
  const toggle = () => {
    if (open) setFilter("");
    setRailOpen(!open);
  };
  const onFilterKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Escape" && filter !== "") {
      // Before the window's Esc, which would leave the session.
      e.preventDefault();
      setFilter("");
    } else if (e.key === "Enter") {
      const first = [...shown.pinned, ...shown.live, ...shown.rest][0];
      if (first) {
        e.preventDefault();
        setFilter("");
        openProject(first.key);
      }
    }
  };

  const closeMenu = (m: Menu) => {
    setMenu(null);
    // Opened from the keyboard, nothing else holds the rail (re-review RR3).
    if (!pointerIn) setHeld(null);
    m.opener.focus();
  };
  // A pin the user asked for, or moved, goes to its place now, held or not.
  const settleHeld = () => {
    const s = useHive.getState();
    setHeld((h) => h && railSections(s.overview?.tiles ?? [], s.overview?.pinned ?? [], new Set(s.waiting.map((w) => w.project))));
  };
  const pin = async (m: Menu, pin: boolean) => {
    closeMenu(m);
    await setPinned(m.key, pin);
    settleHeld();
  };
  const move = async (key: string, before: string | null) => {
    const order = shown.pinned.map((t) => t.key);
    const next = movedPins(order, key, before);
    if (next.every((k, i) => k === order[i])) return;
    await movePin(key, before);
    settleHeld();
  };

  // Dragging a pinned hex within the Pinned section reorders it (Phase 7b.5, decision D4: a drag
  // only reorders; pinning stays in the menu). A press that does not move past the threshold is
  // still a click, which opens the project.
  const [drag, setDrag] = useState<PinDrag | null>(null);
  const suppressClick = useRef(false);
  const pinnedItems = (nav: HTMLElement | null) =>
    pinRows(nav?.querySelector('[role="group"][aria-label="Pinned"]') ?? null).map((el) => {
      const r = el.getBoundingClientRect();
      return { key: el.dataset.key!, mid: r.top + r.height / 2 };
    });
  const onItemPointerDown = (tile: Tile, e: PointerEvent<HTMLButtonElement>) => {
    suppressClick.current = false;
    if (e.button !== 0 || !shown.pinned.some((t) => t.key === tile.key)) return;
    try {
      e.currentTarget.setPointerCapture?.(e.pointerId);
    } catch {
      // A synthetic pointer cannot be captured; the drag still follows its events.
    }
    setDrag({ key: tile.key, pointerId: e.pointerId, startY: e.clientY, moved: false, before: undefined });
  };
  const onItemPointerMove = (e: PointerEvent<HTMLButtonElement>) => {
    if (!drag || drag.pointerId !== e.pointerId) return;
    if (!drag.moved && Math.abs(e.clientY - drag.startY) < DRAG_THRESHOLD) return;
    const before = pinDrop(pinnedItems(e.currentTarget.closest("nav")), e.clientY);
    if (!drag.moved || before !== drag.before) setDrag({ ...drag, moved: true, before });
  };
  const onItemPointerUp = (e: PointerEvent<HTMLButtonElement>, dropped: boolean) => {
    if (!drag || drag.pointerId !== e.pointerId) return;
    setDrag(null);
    if (!drag.moved) return;
    suppressClick.current = true;
    if (dropped && drag.before !== undefined) void move(drag.key, drag.before);
  };

  const onContextMenu = (tile: Tile, e: MouseEvent<HTMLButtonElement>) => {
    e.preventDefault();
    hold();
    setMenu({ key: tile.key, x: e.clientX, y: e.clientY, opener: e.currentTarget });
  };
  const onKeyDown = (tile: Tile, e: KeyboardEvent<HTMLButtonElement>) => {
    if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
      e.preventDefault();
      const rect = e.currentTarget.getBoundingClientRect();
      hold();
      setMenu({ key: tile.key, x: rect.right, y: rect.top, opener: e.currentTarget });
    }
  };

  /** A project's row and, under it, its sub-projects' (item 178). */
  const rows = (tile: Tile) => [row(tile, false), ...(subs.get(tile.key) ?? []).map((s) => row(s, true))];

  const row = (tile: Tile, sub: boolean) => {
    const colors = tint(tile.hue, freshness(tile.lastActiveMs, now));
    const here = tile.key === current;
    const needs = waiting.has(tile.key);
    const code = codes.get(tile.key) ?? "";
    const state = needs ? "needs you" : tile.live > 0 ? `${tile.live} live` : null;
    const label = `${tile.name}${sub ? ", a sub-project" : ""}${here ? " (current project)" : ""}${state ? `, ${state}` : ""}`;
    return (
      <Tip key={tile.key} text={open ? "" : tile.name}>
        <button
          type="button"
          className={`rail-item${sub ? " sub" : ""}${here ? " current" : ""}${drag?.moved && drag.key === tile.key ? " dragging" : ""}${drag?.moved && drag.before === tile.key ? " drop-before" : ""}`}
          aria-label={label}
          aria-current={here ? "true" : undefined}
          data-key={tile.key}
          onClick={(e) => {
            if (suppressClick.current) {
              // A drag's own click comes right after its release; it opens nothing.
              suppressClick.current = false;
              e.preventDefault();
              return;
            }
            openProject(tile.key);
          }}
          onPointerDown={(e) => onItemPointerDown(tile, e)}
          onPointerMove={onItemPointerMove}
          onPointerUp={(e) => onItemPointerUp(e, true)}
          onPointerCancel={(e) => onItemPointerUp(e, false)}
          onPointerEnter={home ? () => setRailHover(tile.key) : undefined}
          onPointerLeave={home ? () => setRailHover(null) : undefined}
          onContextMenu={(e) => onContextMenu(tile, e)}
          onKeyDown={(e) => onKeyDown(tile, e)}
        >
          <span className="rail-hex hex" style={{ background: here ? "var(--honey)" : colors.rim }} aria-hidden="true">
            <span className={`rail-fill hex${code.length > 2 ? " long" : ""}`} style={{ background: colors.fill }}>
              {code}
            </span>
          </span>
          {(needs || tile.live > 0) && (
            <span className={`rail-mark${needs ? " waiting" : ""}${tile.busy > 0 && !needs ? " pulse" : ""}`} aria-hidden="true" />
          )}
          {open && (
            <span className="rail-text" aria-hidden="true">
              <span className="rail-name">{tile.name}</span>
              <span className={`rail-meta${needs ? " waiting" : tile.live > 0 ? " live" : ""}`} title={tile.unsaved > 0 ? unsavedWords(tile.unsaved) : undefined}>{state ?? ago(tile.lastActiveMs, now)}</span>
            </span>
          )}
        </button>
      </Tip>
    );
  };

  const groups = [
    { name: "Pinned", tiles: shown.pinned },
    { name: "Live", tiles: shown.live },
    { name: open ? "Recent" : "Other projects", tiles: shown.rest },
  ].filter((g) => g.tiles.length > 0);

  return (
    <nav
      className={`rail${open ? " open" : ""}`}
      aria-label="Projects"
      onPointerEnter={() => {
        setPointerIn(true);
        hold();
      }}
      onPointerLeave={() => {
        setPointerIn(false);
        release(menu !== null);
      }}
    >
      <Tip text={open ? "Hide project names" : "Show project names"}>
        <button
          type="button"
          className="rail-toggle"
          aria-expanded={open}
          aria-label={open ? "Hide project names" : "Show project names"}
          onClick={toggle}
        >
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            {open ? <path d="M15 6l-6 6 6 6" /> : <path d="M9 6l6 6-6 6" />}
          </svg>
        </button>
      </Tip>
      {open && (
        <input
          className="rail-filter"
          type="search"
          aria-label="Filter projects"
          placeholder="Filter projects"
          spellCheck={false}
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
          onKeyDown={onFilterKey}
        />
      )}
      {open && filter.trim() !== "" && groups.length === 0 && <p className="rail-none">No project matches</p>}
      {groups.map((g, i) => (
        <div key={g.name} className="rail-group" role="group" aria-label={g.name}>
          {i > 0 && !open && <span className="rail-divider" aria-hidden="true" />}
          {open && <span className="rail-heading" aria-hidden="true">{g.name}</span>}
          {g.tiles.flatMap(rows)}
          {g.name === "Pinned" && drag?.moved && drag.before === null && <span className="rail-drop-end" aria-hidden="true" />}
        </div>
      ))}
      {menu && (
        <RailMenu
          menu={menu}
          sub={(tiles ?? []).some((t) => t.key === menu.key && t.parent !== null)}
          pinned={(pinned ?? []).includes(menu.key)}
          onPin={(p) => void pin(menu, p)}
          moves={pinMoves(shown.pinned.map((t) => t.key), menu.key)}
          onMove={(before) => {
            closeMenu(menu);
            void move(menu.key, before);
          }}
          onClose={() => closeMenu(menu)}
        />
      )}
    </nav>
  );
}

/** The Pinned section's own rows, where a pin can land: not the sub-project rows under them. */
export function pinRows(group: Element | null): HTMLElement[] {
  return [...(group?.querySelectorAll<HTMLElement>(".rail-item:not(.sub)") ?? [])];
}

/** Rename and Place, in both the rail's and the Hive view's menus (items 179, 178). */
export function ProjectItems({ project, sub, first, onDone }: { project: string; sub: boolean; first: boolean; onDone: () => void }) {
  const openProjectDialog = useHive((s) => s.openProjectDialog);
  return (
    <>
      <button
        type="button"
        role="menuitem"
        autoFocus={first}
        onClick={() => {
          onDone();
          openProjectDialog("rename", project);
        }}
      >
        Rename{"\u2026"}
      </button>
      <button
        type="button"
        role="menuitem"
        onClick={() => {
          onDone();
          openProjectDialog("place", project);
        }}
      >
        {sub ? "Move or take out of its project\u2026" : "Make a sub-project of\u2026"}
      </button>
    </>
  );
}

/**
 * Where Move up and Move down would put a pinned project, as `move_pin`'s `before` (a pin, or
 * `null` for the end); `undefined` where it cannot go (the first cannot go up, the last down).
 */
function pinMoves(order: string[], key: string): { up: string | null | undefined; down: string | null | undefined } {
  const at = order.indexOf(key);
  if (at < 0) return { up: undefined, down: undefined };
  return {
    up: at > 0 ? order[at - 1] : undefined,
    down: at < order.length - 1 ? (order[at + 2] ?? null) : undefined,
  };
}

type Moves = ReturnType<typeof pinMoves>;

/**
 * The rail hex's menu: pin or unpin, and a pinned one moves up or down. Esc, a choice or a press
 * elsewhere closes it.
 */
function RailMenu({
  menu,
  sub,
  pinned,
  onPin,
  moves,
  onMove,
  onClose,
}: {
  menu: Menu;
  /** It shows inside another project, so it is not pinned or moved on its own. */
  sub: boolean;
  pinned: boolean;
  onPin: (pin: boolean) => void;
  moves: Moves;
  onMove: (before: string | null) => void;
  onClose: () => void;
}) {
  return (
    <>
      <div className="rail-menu-catch" onPointerDown={onClose} onContextMenu={(e) => e.preventDefault()} />
      <div
        className="menu"
        role="menu"
        style={{ position: "fixed", left: menu.x, top: menu.y }}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            // Before the window's Esc, which would leave the session.
            e.preventDefault();
            onClose();
          }
        }}
      >
        {!sub && (
          <button type="button" role="menuitem" autoFocus onClick={() => onPin(!pinned)}>
            {pinned ? "Unpin from the rail" : "Pin to the top of the rail"}
          </button>
        )}
        <ProjectItems project={menu.key} sub={sub} first={sub} onDone={onClose} />
        {moves.up !== undefined && (
          <button type="button" role="menuitem" onClick={() => onMove(moves.up!)}>
            Move up
          </button>
        )}
        {moves.down !== undefined && (
          <button type="button" role="menuitem" onClick={() => onMove(moves.down!)}>
            Move down
          </button>
        )}
      </div>
    </>
  );
}
