// The project rail beside the chat (Phase 5a; sections, pins and opening in Phase 7b.4): every
// visible project as a small hex in its activity fade, the pinned ones first in the order pinned,
// then the live ones, then the rest by activity, the one showing ringed in honey. Closed, each hex
// carries a code unique among the projects shown; open (the toggle at the top, remembered across
// restarts), each row also has the project's name and what it is doing. The rail keeps its places
// while the pointer is on it or its menu is open, so nothing moves under a click (focus left on a
// clicked hex does not hold it: review RV14). A click opens the
// project's latest session, as a tile click does in the Hive view; the right-click menu pins it.
// Since Phase 7b.5 it also stands beside the Hive view (no project is current there), where the
// pointer on a hex lifts that project's tile.

import { type KeyboardEvent, type MouseEvent, useEffect, useMemo, useState } from "react";
import { useNow } from "../clock";
import type { Tile } from "../generated/core";
import { ago, freshness, tint } from "../hive/fade";
import { useHive } from "../store";
import { filterSections, keepPlaces, railCodes, railSections, type Sections } from "./railRules";
import "./chat.css";

/** The menu open on a project, where it opened, and the hex that opened it (focus goes back there). */
type Menu = { key: string; x: number; y: number; opener: HTMLElement };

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
  const openProject = useHive((s) => s.openProject);
  const now = useNow();
  const waiting = useMemo(() => new Set(waitingList.map((w) => w.project)), [waitingList]);
  const sections = useMemo(() => railSections(tiles ?? [], pinned ?? [], waiting), [tiles, pinned, waiting]);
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
  const shown = filterSections(keepPlaces(sections, holding ? held : null), filter);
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
  const pin = async (m: Menu, pin: boolean) => {
    closeMenu(m);
    await setPinned(m.key, pin);
    // A pin the user asked for moves now, held or not.
    const s = useHive.getState();
    setHeld((h) => h && railSections(s.overview?.tiles ?? [], s.overview?.pinned ?? [], new Set(s.waiting.map((w) => w.project))));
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

  const row = (tile: Tile) => {
    const colors = tint(tile.hue, freshness(tile.lastActiveMs, now));
    const here = tile.key === current;
    const needs = waiting.has(tile.key);
    const code = codes.get(tile.key) ?? "";
    const state = needs ? "needs you" : tile.live > 0 ? `${tile.live} live` : null;
    const label = `${tile.name}${here ? " (current project)" : ""}${state ? `, ${state}` : ""}`;
    return (
      <button
        key={tile.key}
        type="button"
        className={`rail-item${here ? " current" : ""}`}
        aria-label={label}
        aria-current={here ? "true" : undefined}
        title={open ? undefined : tile.name}
        onClick={() => openProject(tile.key)}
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
            <span className={`rail-meta${needs ? " waiting" : tile.live > 0 ? " live" : ""}`}>{state ?? ago(tile.lastActiveMs, now)}</span>
          </span>
        )}
      </button>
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
      <button
        type="button"
        className="rail-toggle"
        aria-expanded={open}
        aria-label={open ? "Hide project names" : "Show project names"}
        title={open ? "Hide project names" : "Show project names"}
        onClick={toggle}
      >
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          {open ? <path d="M15 6l-6 6 6 6" /> : <path d="M9 6l6 6-6 6" />}
        </svg>
      </button>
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
          {g.tiles.map(row)}
        </div>
      ))}
      {menu && (
        <RailMenu
          menu={menu}
          pinned={(pinned ?? []).includes(menu.key)}
          onPin={(p) => void pin(menu, p)}
          onClose={() => closeMenu(menu)}
        />
      )}
    </nav>
  );
}

/** The rail hex's menu: pin or unpin. Esc, a choice or a press elsewhere closes it. */
function RailMenu({ menu, pinned, onPin, onClose }: { menu: Menu; pinned: boolean; onPin: (pin: boolean) => void; onClose: () => void }) {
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
        <button type="button" role="menuitem" autoFocus onClick={() => onPin(!pinned)}>
          {pinned ? "Unpin from the rail" : "Pin to the top of the rail"}
        </button>
      </div>
    </>
  );
}
