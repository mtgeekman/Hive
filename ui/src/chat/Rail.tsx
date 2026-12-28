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

import { RailChat } from "./ChatHex";
import { type KeyboardEvent, type MouseEvent, type PointerEvent, useEffect, useMemo, useRef, useState } from "react";
import { byProject, messagesText } from "../chrome/inboxCounts";
import { Tip } from "../chrome/Tip";
import { useNow } from "../clock";
import { RAIL_RECENT_DAYS, type RailRecent, type Tile } from "../generated/core";
import { ago, freshness, tint, unsavedWords } from "../hive/fade";
import { DRAG_THRESHOLD } from "../hive/geometry";
import { inboxShown, useHive } from "../store";
import { daysWords, filterSections, keepPlaces, keepSections, recentKeeper, movedPins, pinDrop, type RailBlock, railCodes, railGroups, railSections, type Sections, subProjects } from "./railRules";
import "./chat.css";

/**
 * The menu open on a project or a group's heading (item 197), where it opened, and the hex that
 * opened it (focus goes back there).
 */
type Menu = { key: string; kind: "project" | "group" | "recent"; x: number; y: number; opener: HTMLElement };
/**
 * A hex being dragged: where the press started, whether it has moved past the threshold, where a
 * pin would land (before that pin, at the end with `null`, nowhere yet with undefined), and the
 * group whose heading it is over, which it would go into (item 197).
 */
type PinDrag = { key: string; pinned: boolean; pointerId: number; startY: number; moved: boolean; before: string | null | undefined; into: string | undefined };

const NO_KEYS: string[] = [];

/** The rail's recent filter as core starts it: all projects, 7 days when switched. */
const ALL_PROJECTS: RailRecent = { on: false, days: 7 };

/** The sections of the projects no group shows (item 197). */
function ungrouped(tiles: Tile[], grouped: Set<string>): Tile[] {
  return tiles.filter((t) => !grouped.has(t.key) && !grouped.has(t.parent ?? ""));
}


/**
 * `current` is the project showing (none in the Hive view); `home` marks the Hive view's rail.
 * One rail serves both views, kept across switches (7b.40); `hidden` hides it where neither shows.
 */
export function Rail({ current = null, home = false, hidden = false }: { current?: string | null; home?: boolean; hidden?: boolean }) {
  const setRailHover = useHive((s) => s.setRailHover);
  // A tile lifted from the rail never outlives the rail.
  useEffect(() => (home ? () => setRailHover(null) : undefined), [home, setRailHover]);
  const tiles = useHive((s) => s.overview?.tiles);
  const pinned = useHive((s) => s.overview?.pinned);
  const userGroups = useHive((s) => s.overview?.groups);
  const regions = useHive((s) => s.overview?.regions);
  const folded = useHive((s) => s.overview?.folded);
  const setGroup = useHive((s) => s.setGroup);
  const foldGroup = useHive((s) => s.foldGroup);
  const createGroup = useHive((s) => s.createGroup);
  const renameGroup = useHive((s) => s.renameGroup);
  const deleteGroup = useHive((s) => s.deleteGroup);
  const openFocusSet = useHive((s) => s.openFocusSet);
  const waitingList = useHive((s) => s.waiting);
  const open = useHive((s) => s.settings?.railOpen ?? false);
  const hiddenSubs = useHive((s) => s.settings?.hiddenSubprojects ?? NO_KEYS);
  const setSubprojectsHidden = useHive((s) => s.setSubprojectsHidden);
  const setRailOpen = useHive((s) => s.setRailOpen);
  const recent = useHive((s) => s.settings?.railRecent ?? ALL_PROJECTS);
  const setRailRecent = useHive((s) => s.setRailRecent);
  const setPinned = useHive((s) => s.setPinned);
  const movePin = useHive((s) => s.movePin);
  const openProject = useHive((s) => s.openProject);
  const now = useNow();
  const waiting = useMemo(() => new Set(waitingList.map((w) => w.project)), [waitingList]);
  const inbox = useHive(inboxShown);
  const messages = useMemo(() => byProject(inbox), [inbox]);
  const { blocks, grouped } = useMemo(() => railGroups(tiles ?? [], userGroups ?? [], regions ?? [], pinned ?? [], folded ?? []), [tiles, userGroups, regions, pinned, folded]);
  const sections = useMemo(() => railSections(ungrouped(tiles ?? [], grouped), pinned ?? [], waiting), [tiles, grouped, pinned, waiting]);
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
  // One rail serves both views since 7b.40; a filter typed in one is not the other's.
  const [filterView, setFilterView] = useState(`${home} ${hidden}`);
  if (filterView !== `${home} ${hidden}`) {
    setFilterView(`${home} ${hidden}`);
    setFilter("");
  }
  // The recent filter (7b.47): the pinned, the waiting and the current project always show.
  const always = useMemo(() => new Set([...(pinned ?? []), ...waiting, ...(current !== null ? [current] : [])]), [pinned, waiting, current]);
  const keeps = recentKeeper(recent, now, always, subs);
  const shown = filterSections(keepSections(keepPlaces(sections, holding ? held : null), keeps), filter, subs);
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
    const o = s.overview;
    const now = railGroups(o?.tiles ?? [], o?.groups ?? [], o?.regions ?? [], o?.pinned ?? [], o?.folded ?? []);
    setHeld((h) => h && railSections(ungrouped(o?.tiles ?? [], now.grouped), o?.pinned ?? [], new Set(s.waiting.map((w) => w.project))));
  };
  const pin = async (m: Menu, pin: boolean) => {
    closeMenu(m);
    await setPinned(m.key, pin);
    settleHeld();
  };
  const move = async (key: string, before: string | null) => {
    const order = pinnedOrder;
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
  // A project's hex can also be dragged onto a group's heading, which takes it in (item 197); a
  // pinned group's heading moves among the pins as a pinned project does.
  const startDrag = (key: string, isGroup: boolean, e: PointerEvent<HTMLButtonElement>) => {
    suppressClick.current = false;
    const isPinned = pinnedOrder.includes(key);
    if (e.button !== 0 || (isGroup && !isPinned)) return;
    try {
      e.currentTarget.setPointerCapture?.(e.pointerId);
    } catch {
      // A synthetic pointer cannot be captured; the drag still follows its events.
    }
    setDrag({ key, pinned: isPinned, pointerId: e.pointerId, startY: e.clientY, moved: false, before: undefined, into: undefined });
  };
  const onItemPointerDown = (tile: Tile, e: PointerEvent<HTMLButtonElement>) => {
    if (tile.parent) return;
    startDrag(tile.key, false, e);
  };
  /** The group whose heading is under `y`, which a project dropped there goes into. */
  const headAt = (nav: HTMLElement | null, y: number, key: string) => {
    if (blockIds.has(key)) return undefined;
    const heads = [...(nav?.querySelectorAll<HTMLElement>(".rail-group-head") ?? [])];
    const over = heads.find((h) => {
      const r = h.getBoundingClientRect();
      return y >= r.top && y <= r.bottom;
    });
    return over?.dataset.key;
  };
  const onItemPointerMove = (e: PointerEvent<HTMLButtonElement>) => {
    if (!drag || drag.pointerId !== e.pointerId) return;
    if (!drag.moved && Math.abs(e.clientY - drag.startY) < DRAG_THRESHOLD) return;
    const nav = e.currentTarget.closest("nav");
    // A pinned project moves among the pins; a drop on a heading puts only an unpinned one into a
    // group (7b.21 review finding 5), since a pinned project shows in Pinned alone.
    const into = drag.pinned ? undefined : headAt(nav, e.clientY, drag.key);
    const before = drag.pinned && into === undefined ? pinDrop(pinnedItems(nav), e.clientY) : undefined;
    if (!drag.moved || before !== drag.before || into !== drag.into) setDrag({ ...drag, moved: true, before, into });
  };
  const onItemPointerUp = (e: PointerEvent<HTMLButtonElement>, dropped: boolean) => {
    if (!drag || drag.pointerId !== e.pointerId) return;
    setDrag(null);
    if (!drag.moved) return;
    suppressClick.current = true;
    if (!dropped) return;
    if (drag.into !== undefined) void putInGroup(drag.key, drag.into);
    else if (drag.before !== undefined) void move(drag.key, drag.before);
  };
  const putInGroup = async (key: string, group: string | null) => {
    await setGroup(key, group);
    settleHeld();
  };

  const onContextMenu = (key: string, kind: Menu["kind"], e: MouseEvent<HTMLButtonElement>) => {
    e.preventDefault();
    hold();
    setMenu({ key, kind, x: e.clientX, y: e.clientY, opener: e.currentTarget });
  };
  const onKeyDown = (key: string, kind: Menu["kind"], e: KeyboardEvent<HTMLButtonElement>) => {
    if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
      e.preventDefault();
      const rect = e.currentTarget.getBoundingClientRect();
      hold();
      setMenu({ key, kind, x: rect.right, y: rect.top, opener: e.currentTarget });
    }
  };

  /**
   * A project's row and, under it, its sub-projects' (item 178); `inBlock` under a group's heading.
   * Sub-projects the user hid (7b.34) are left out, bar the one showing, so the rail keeps its place.
   */
  const rows = (tile: Tile, inBlock = false) => {
    const hide = hiddenSubs.includes(tile.key);
    const under = (subs.get(tile.key) ?? []).filter((s) => !hide || s.key === current);
    return [row(tile, false, inBlock), ...under.map((s) => row(s, true, inBlock))];
  };

  const row = (tile: Tile, sub: boolean, inBlock = false) => {
    const colors = tint(tile.hue, freshness(tile.lastActiveMs, now));
    const here = tile.key === current;
    // A project whose sub-projects are hidden carries their marks, so a hidden one that needs you
    // still shows (review finding 4).
    const hidden = !sub && hiddenSubs.includes(tile.key) ? (subs.get(tile.key) ?? []).filter((s) => s.key !== current) : [];
    const needs = waiting.has(tile.key) || hidden.some((s) => waiting.has(s.key));
    const live = tile.live + hidden.reduce((n, s) => n + s.live, 0);
    const busy = tile.busy + hidden.reduce((n, s) => n + s.busy, 0);
    const code = codes.get(tile.key) ?? "";
    const left = [tile, ...hidden].reduce((n, t) => n + (messages.get(t.key) ?? 0), 0);
    const state = needs ? "needs you" : left > 0 ? messagesText(left) : live > 0 ? `${live} live` : null;
    const label = `${tile.name}${sub ? ", a sub-project" : ""}${here ? " (current project)" : ""}${state ? `, ${state}` : ""}`;
    return (
      <Tip key={tile.key} text={open ? "" : tile.name}>
        <button
          type="button"
          className={`rail-item${sub ? " sub" : ""}${inBlock ? " in-block" : ""}${here ? " current" : ""}${drag?.moved && drag.key === tile.key ? " dragging" : ""}${drag?.moved && drag.before === tile.key ? " drop-before" : ""}`}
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
          onContextMenu={(e) => onContextMenu(tile.key, "project", e)}
          onKeyDown={(e) => onKeyDown(tile.key, "project", e)}
        >
          <span className="rail-hex hex" style={{ background: here ? "var(--honey)" : colors.rim }} aria-hidden="true">
            <span className={`rail-fill hex${code.length > 2 ? " long" : ""}`} style={{ background: colors.fill }}>
              {code}
            </span>
          </span>
          {(needs || left > 0 || live > 0) && <span className={`rail-mark${needs || left > 0 ? " waiting" : ""}${busy > 0 && !needs && left === 0 ? " pulse" : ""}`} aria-hidden="true" />}
          {open && (
            <span className="rail-text" aria-hidden="true">
              <span className="rail-name">{tile.name}</span>
              <span className={`rail-meta${needs ? " waiting" : left > 0 ? " messages" : tile.live > 0 ? " live" : ""}`} title={tile.unsaved > 0 ? unsavedWords(tile.unsaved) : undefined}>{state ?? ago(tile.lastActiveMs, now)}</span>
            </span>
          )}
        </button>
      </Tip>
    );
  };

  // A group's heading (item 197): a click folds it; its menu renames, pins or deletes it.
  const matches = (t: Tile) => filterSections({ pinned: [t], live: [], rest: [] }, filter, subs).pinned.length > 0;
  const block = (b: RailBlock) => {
    // A pinned group shows whole, as a pinned project does (7b.47).
    const pinnedGroup = (pinned ?? []).includes(b.id);
    const tiles = b.tiles.filter((t) => matches(t) && (pinnedGroup || keeps(t)));
    if ((filter.trim() !== "" || recent.on) && tiles.length === 0) return null;
    const count = `${b.tiles.length} project${b.tiles.length === 1 ? "" : "s"}`;
    // What its projects are doing shows on its heading, so a folded group hides no project that
    // needs the user or runs (7b.21 review finding 1).
    const alive = (t: Tile) => t.live > 0 || (subs.get(t.key) ?? []).some((s) => s.live > 0);
    const needs = b.tiles.filter((t) => waiting.has(t.key) || (subs.get(t.key) ?? []).some((s) => waiting.has(s.key))).length;
    const running = b.tiles.filter(alive).length;
    const busy = b.tiles.some((t) => t.busy > 0 || (subs.get(t.key) ?? []).some((s) => s.busy > 0));
    const state = needs > 0 ? `${needs} needs you` : running > 0 ? `${running} live` : null;
    return (
      <div key={b.id} className="rail-block" role="group" aria-label={b.name}>
        <Tip text={open ? "" : `${b.name}, ${count}`}>
          <button
            type="button"
            className={`rail-item rail-group-head${drag?.into === b.id ? " drop-into" : ""}${drag?.moved && drag.key === b.id ? " dragging" : ""}${drag?.moved && drag.before === b.id ? " drop-before" : ""}`}
            data-key={b.id}
            aria-expanded={!b.folded}
            aria-label={`${b.name}, ${count}${state ? `, ${state}` : ""}`}
            onClick={(e) => {
              if (suppressClick.current) {
                suppressClick.current = false;
                e.preventDefault();
                return;
              }
              void foldGroup(b.id, !b.folded);
            }}
            onPointerDown={(e) => startDrag(b.id, true, e)}
            onPointerMove={onItemPointerMove}
            onPointerUp={(e) => onItemPointerUp(e, true)}
            onPointerCancel={(e) => onItemPointerUp(e, false)}
            onContextMenu={(e) => onContextMenu(b.id, "group", e)}
            onKeyDown={(e) => onKeyDown(b.id, "group", e)}
          >
            <span className="rail-hex rail-group-icon" aria-hidden="true">
              <FrameIcon />
            </span>
            {state && <span className={`rail-mark${needs > 0 ? " waiting" : ""}${busy && needs === 0 ? " pulse" : ""}`} aria-hidden="true" />}
            {open && (
              <span className="rail-text" aria-hidden="true">
                <span className="rail-name">{b.name}</span>
                <span className={`rail-meta${needs > 0 ? " waiting" : running > 0 ? " live" : ""}`}>{[count, b.folded ? "folded" : null, state].filter(Boolean).join(", ")}</span>
              </span>
            )}
          </button>
        </Tip>
        {!b.folded && tiles.flatMap((t) => rows(t, true))}
      </div>
    );
  };
  const blockOf = new Map(blocks.map((b) => [b.id, b]));
  const blockIds = new Set(blocks.map((b) => b.id));
  // The pins in their order: projects and groups (item 197).
  const pinnedOrder = (pinned ?? []).filter((id) => shown.pinned.some((t) => t.key === id) || blockOf.has(id));
  const pinnedTiles = new Map(shown.pinned.map((t) => [t.key, t]));
  const pinnedShown = pinnedOrder.flatMap((id) => {
    const t = pinnedTiles.get(id);
    if (t) return rows(t);
    const b = blockOf.get(id);
    return b ? [block(b)] : [];
  });
  const groupsShown = blocks.filter((b) => !pinnedOrder.includes(b.id)).map(block).filter((b) => b !== null);
  const groups = [
    { name: "Pinned", items: pinnedShown },
    { name: "Groups", items: groupsShown },
    { name: "Live", items: shown.live.flatMap((t) => rows(t)) },
    { name: open ? "Recent" : "Other projects", items: shown.rest.flatMap((t) => rows(t)) },
  ].filter((g) => g.items.length > 0);
  const menuGroup = menu ? blockOf.get(menu.key) : undefined;
  const userGroupOf = (key: string) => (userGroups ?? []).find((g) => g.members.includes(key));

  return (
    <nav
      className={`rail${open ? " open" : ""}`}
      aria-label="Projects"
      hidden={hidden}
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
      <Tip text={recent.on ? `Projects active in the last ${daysWords(recent.days)}: click for all. Right-click to change the days.` : `All projects: click for those active in the last ${daysWords(recent.days)}. Right-click to change the days.`}>
        <button
          type="button"
          className={`rail-toggle rail-recent${recent.on ? " on" : ""}`}
          aria-pressed={recent.on}
          aria-label={`Only projects active in the last ${daysWords(recent.days)}`}
          onClick={() => void setRailRecent({ ...recent, on: !recent.on })}
          onContextMenu={(e) => onContextMenu("recent", "recent", e)}
          onKeyDown={(e) => onKeyDown("recent", "recent", e)}
        >
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <circle cx="12" cy="12" r="8" />
            <path d="M12 8v4l3 2" />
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
      {open && filter.trim() === "" && recent.on && groups.length === 0 && <p className="rail-none">{`No project active in the last ${daysWords(recent.days)}`}</p>}
      {/* Chat (7b.40) is no project, so a filter of the projects hides it. */}
      {filter.trim() === "" && <RailChat current={current} open={open} />}
      {groups.map((g, i) => (
        <div key={g.name} className="rail-group" role="group" aria-label={g.name}>
          {i > 0 && !open && <span className="rail-divider" aria-hidden="true" />}
          {open && g.name !== "Groups" && <span className="rail-heading" aria-hidden="true">{g.name}</span>}
          {g.items}
          {g.name === "Pinned" && drag?.moved && drag.before === null && <span className="rail-drop-end" aria-hidden="true" />}
        </div>
      ))}
      {menu && menu.kind === "recent" && (
        <RecentMenu
          menu={menu}
          days={recent.days}
          onPick={(days) => {
            closeMenu(menu);
            // Picking the days shows them (7b.47).
            void setRailRecent({ on: true, days });
          }}
          onAll={() => {
            closeMenu(menu);
            void setRailRecent({ ...recent, on: false });
          }}
          all={!recent.on}
          onClose={() => closeMenu(menu)}
        />
      )}
      {menu && menu.kind === "group" && menuGroup && (
        <GroupMenu
          menu={menu}
          group={menuGroup}
          pinned={pinnedOrder.includes(menu.key)}
          onPin={(p) => void pin(menu, p)}
          onRename={(name) => {
            closeMenu(menu);
            void renameGroup(menu.key, name);
          }}
          onDelete={() => {
            closeMenu(menu);
            void deleteGroup(menu.key).then(settleHeld);
          }}
          onFocus={() => {
            closeMenu(menu);
            openFocusSet({ projects: menuGroup.tiles.map((t) => t.key), group: menuGroup.id, name: menuGroup.name });
          }}
          onClose={() => closeMenu(menu)}
        />
      )}
      {menu && menu.kind === "project" && (
        <RailMenu
          menu={menu}
          sub={(tiles ?? []).some((t) => t.key === menu.key && t.parent !== null)}
          subs={(subs.get(menu.key) ?? []).length > 0 ? hiddenSubs.includes(menu.key) : null}
          onSubs={(hide) => {
            closeMenu(menu);
            setSubprojectsHidden(menu.key, hide);
          }}
          pinned={(pinned ?? []).includes(menu.key)}
          onPin={(p) => void pin(menu, p)}
          moves={pinMoves(pinnedOrder, menu.key)}
          onMove={(before) => {
            closeMenu(menu);
            void move(menu.key, before);
          }}
          groups={blocks.filter((b) => !b.tiles.some((t) => t.key === menu.key)).map((b) => ({ id: b.id, name: b.name }))}
          inGroup={userGroupOf(menu.key)?.name ?? null}
          onGroup={(group) => {
            closeMenu(menu);
            void putInGroup(menu.key, group);
          }}
          onNewGroup={(name) => {
            closeMenu(menu);
            void createGroup(name).then((id) => (id === null ? undefined : putInGroup(menu.key, id)));
          }}
          onClose={() => closeMenu(menu)}
        />
      )}
    </nav>
  );
}

/**
 * The Pinned section's own rows, where a pin can land: its projects and its groups' headings, not
 * the sub-project rows under them nor the projects inside a pinned group (item 197).
 */
export function pinRows(group: Element | null): HTMLElement[] {
  return [...(group?.querySelectorAll<HTMLElement>(".rail-item:not(.sub):not(.in-block)") ?? [])];
}

/** Rename and Place, in both the rail's and the Hive view's menus (items 179, 178). */
/** A pointy-topped hex `w` wide centred on (`cx`, `cy`), as an SVG path. */
function hexPath(cx: number, cy: number, w: number): string {
  const r = w / Math.sqrt(3);
  const h = w / 2;
  const p = (x: number, y: number) => `${+x.toFixed(2)} ${+y.toFixed(2)}`;
  return `M${p(cx, cy - r)}L${p(cx + h, cy - r / 2)}L${p(cx + h, cy + r / 2)}L${p(cx, cy + r)}L${p(cx - h, cy + r / 2)}L${p(cx - h, cy - r / 2)}Z`;
}

/** The comb in a group's frame: two rows of four, the second set half a hex to the right (item 234). */
const COMB_W = 4.4;
const COMB = [0, 1].flatMap((row) =>
  [0, 1, 2, 3].map((i) => hexPath(6.3 + i * COMB_W + row * (COMB_W / 2), 10.5 + row * (1.5 * (COMB_W / Math.sqrt(3))), COMB_W)),
).join("");

/**
 * A group's icon (item 234, the user's ask, 2026-11-06): a Langstroth hive's frame of comb. The
 * top bar runs past the frame's sides as the lugs a frame hangs by, which is what makes it read
 * as a frame and not a box. Wider than tall, so the comb stays clear at the rail's size.
 */
export function FrameIcon() {
  return (
    <svg width="28" height="22" viewBox="0 0 28 22" fill="none" stroke="currentColor" strokeLinejoin="round" strokeLinecap="round">
      <path d="M1 3H27" strokeWidth="1.8" />
      <path d="M3 3V19.5H25V3" strokeWidth="1.3" />
      <path d={COMB} strokeWidth="1" />
    </svg>
  );
}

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
  subs,
  onSubs,
  pinned,
  onPin,
  moves,
  onMove,
  groups,
  inGroup,
  onGroup,
  onNewGroup,
  onClose,
}: {
  menu: Menu;
  /** It shows inside another project, so it is not pinned or moved on its own. */
  sub: boolean;
  /** Whether its sub-projects are hidden in the rail (7b.34); null when it has none. */
  subs: boolean | null;
  onSubs: (hide: boolean) => void;
  pinned: boolean;
  onPin: (pin: boolean) => void;
  moves: Moves;
  onMove: (before: string | null) => void;
  /** The groups it can go into (item 197), and the one the user put it in, if any. */
  groups: { id: string; name: string }[];
  inGroup: string | null;
  onGroup: (group: string | null) => void;
  onNewGroup: (name: string) => void;
  onClose: () => void;
}) {
  const [name, setName] = useState("");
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
        {subs !== null && (
          <button type="button" role="menuitem" onClick={() => onSubs(!subs)}>
            {subs ? "Show sub-projects" : "Hide sub-projects"}
          </button>
        )}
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
        {!sub &&
          groups.map((g) => (
            <button key={g.id} type="button" role="menuitem" onClick={() => onGroup(g.id)}>
              Move to {g.name}
            </button>
          ))}
        {!sub && inGroup !== null && (
          <button type="button" role="menuitem" onClick={() => onGroup(null)}>
            Take out of {inGroup}
          </button>
        )}
        {!sub && (
          <form
            className="rail-menu-form"
            aria-label="New group"
            onSubmit={(e) => {
              e.preventDefault();
              if (name.trim() !== "") onNewGroup(name.trim());
            }}
          >
            <input aria-label="Group name" placeholder="New group" maxLength={40} value={name} onChange={(e) => setName(e.target.value)} />
            <button type="submit" className="button">
              Make
            </button>
          </form>
        )}
      </div>
    </>
  );
}

/** A group's heading menu (item 197): pin or unpin it, rename it, and delete one the user made. */
function GroupMenu({
  menu,
  group,
  pinned,
  onPin,
  onRename,
  onDelete,
  onFocus,
  onClose,
}: {
  menu: Menu;
  group: RailBlock;
  pinned: boolean;
  onPin: (pin: boolean) => void;
  onRename: (name: string) => void;
  onDelete: () => void;
  /** Its projects together in the Focus view (item 207). */
  onFocus: () => void;
  onClose: () => void;
}) {
  const [name, setName] = useState(group.name);
  return (
    <>
      <div className="rail-menu-catch" onPointerDown={onClose} onContextMenu={(e) => e.preventDefault()} />
      <div
        className="menu"
        role="menu"
        style={{ position: "fixed", left: menu.x, top: menu.y }}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            onClose();
          }
        }}
      >
        <button type="button" role="menuitem" autoFocus onClick={() => onPin(!pinned)}>
          {pinned ? "Unpin from the rail" : "Pin to the top of the rail"}
        </button>
        {group.tiles.length > 0 && (
          <button type="button" role="menuitem" onClick={onFocus}>
            Focus this group
          </button>
        )}
        {!group.region && (
          <>
            <form
              className="rail-menu-form"
              aria-label="Rename the group"
              onSubmit={(e) => {
                e.preventDefault();
                if (name.trim() !== "") onRename(name.trim());
              }}
            >
              <input aria-label="Group name" maxLength={40} value={name} onChange={(e) => setName(e.target.value)} />
              <button type="submit" className="button">
                Rename
              </button>
            </form>
            <button type="button" role="menuitem" onClick={onDelete}>
              Delete the group
            </button>
          </>
        )}
      </div>
    </>
  );
}

/** The recent filter's menu (7b.47): the days it may show, and all projects. */
function RecentMenu({ menu, days, all, onPick, onAll, onClose }: { menu: Menu; days: number; all: boolean; onPick: (days: number) => void; onAll: () => void; onClose: () => void }) {
  return (
    <>
      <div className="rail-menu-catch" onPointerDown={onClose} onContextMenu={(e) => e.preventDefault()} />
      <div
        className="menu"
        role="menu"
        aria-label="Show projects active in"
        style={{ position: "fixed", left: menu.x, top: menu.y }}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            // Before the window's Esc, which would leave the session.
            e.preventDefault();
            onClose();
          }
        }}
      >
        <button type="button" role="menuitemradio" aria-checked={all} autoFocus={all} onClick={onAll}>
          All projects
        </button>
        {RAIL_RECENT_DAYS.map((d) => (
          <button key={d} type="button" role="menuitemradio" aria-checked={!all && d === days} autoFocus={!all && d === days} onClick={() => onPick(d)}>
            {`Active in the last ${daysWords(d)}`}
          </button>
        ))}
      </div>
    </>
  );
}
