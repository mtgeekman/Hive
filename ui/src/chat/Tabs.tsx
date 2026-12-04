// The project's sessions as tabs, as the design canvas draws them: a "+" for a new session at the
// far left (Phase 7b.8, item 49), the pinned tabs in their order (item 46), then the newest, up to
// `TAB_COUNT` tabs, the one showing always among them, and the rest behind "+N older". A tab's
// right-click menu pins, unpins and hides it (item 47); the hidden ones are listed at the foot of
// the "+N older" menu, whose right-click menu shows them again. Pinned tabs drag to reorder among
// themselves only, by pointer events as the rail's hexes: HTML5 drag and drop does not reach a page
// in Tauri's webview on Windows. A hidden session that needs the user is shown again by Hive.

import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { compactMark, compactSuggested } from "./compact";
import { useNow } from "../clock";
import { Tip } from "../chrome/Tip";
import type { LiveState, SessionSummary } from "../generated/core";
import { ago } from "../hive/fade";
import { useHive } from "../store";
import { DRAG_THRESHOLD } from "../hive/geometry";
import { needsYou } from "./live";
import { movedPins, pinDrop } from "./railRules";

export const TAB_COUNT = 6;

type Strip = {
  /** The tabs shown, pinned first. */
  shown: SessionSummary[];
  /** How many of `shown` are pinned. */
  pins: number;
  /** The sessions behind "+N older". */
  older: SessionSummary[];
  /** The hidden sessions, at the foot of its menu. */
  hidden: SessionSummary[];
};

/**
 * The strip for the session showing: the pinned sessions that still exist, in their order, take
 * the first places, the newest of the rest fill up to `TAB_COUNT`, and the session showing is
 * always among them (after every pin when the pins fill the strip). A hidden session is left out
 * unless it is the one showing.
 */
export function tabsFor(sessions: SessionSummary[], current: string, pinned: string[] = [], hiddenIds: string[] = []): Strip {
  const gone = new Set(hiddenIds.filter((id) => id !== current));
  const visible = sessions.filter((s) => !gone.has(s.id));
  const byId = new Map(visible.map((s) => [s.id, s]));
  const pins = pinned.flatMap((id) => byId.get(id) ?? []);
  const pinIds = new Set(pins.map((s) => s.id));
  const rest = visible.filter((s) => !pinIds.has(s.id));
  const shown = [...pins, ...rest.slice(0, Math.max(0, TAB_COUNT - pins.length))];
  if (!shown.some((s) => s.id === current)) {
    const showing = byId.get(current);
    if (showing) {
      if (shown.length > pins.length && shown.length >= TAB_COUNT) shown.splice(shown.length - 1, 1, showing);
      else shown.push(showing);
    }
  }
  const ids = new Set(shown.map((s) => s.id));
  return {
    shown,
    pins: pins.length,
    older: visible.filter((s) => !ids.has(s.id)),
    hidden: sessions.filter((s) => gone.has(s.id)),
  };
}

export function sessionName(s: SessionSummary): string {
  return s.title ?? s.lastPrompt ?? s.id;
}

/** A tab's dot: waiting on the user, working, live, or idle, from Hive's own process if it runs
 * one, else from the live listing. */
export function tabState(s: SessionSummary, live: LiveState | undefined): "waiting" | "running" | "live" | "idle" {
  if (needsYou(live)) return "waiting";
  if (live?.turn.kind === "working") return "running";
  if (live?.process.kind === "live") return "live";
  return s.live === "busy" ? "running" : s.live === "idle" ? "live" : "idle";
}

/** A pinned tab being dragged, and where it would land: before that tab, or last (`null`). */
type PinDrag = { session: string; pointerId: number; startX: number; moved: boolean; before: string | null | undefined };

/** A right-click menu on a tab or a hidden session, where the pointer was. */
type Menu = { session: string; x: number; y: number; hidden: boolean };

const NO_IDS: string[] = [];
/** How near the menu comes to the window's edge or the preview's page. */
const MENU_GAP = 6;

/** Brings the tab showing into view of its strip. */
function inView(strip: HTMLElement | null) {
  strip?.querySelector(".tab.current")?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
}

export function Tabs({
  project,
  sessions,
  current,
  root,
}: {
  project: string;
  sessions: SessionSummary[];
  current: string;
  /** The project's folder, where a new session starts; none, and the "+" does not show. */
  root: string | null;
}) {
  const openSession = useHive((s) => s.openSession);
  const newSession = useHive((s) => s.newSession);
  const setSessionPins = useHive((s) => s.setSessionPins);
  const setSessionHidden = useHive((s) => s.setSessionHidden);
  const openCleanup = useHive((s) => s.openCleanup);
  const loadAgainAgy = useHive((s) => s.loadAgainAgy);
  const fork = useHive((s) => s.fork);
  const removeAgy = useHive((s) => s.removeAgy);
  // The Antigravity session Remove from Hive asks about (2026-12-04).
  const [removing, setRemoving] = useState<string | null>(null);
  const pinned = useHive((s) => s.settings?.pinnedSessions?.[project] ?? NO_IDS);
  const hiddenIds = useHive((s) => s.settings?.hiddenSessions?.[project] ?? NO_IDS);
  const live = useHive((s) => s.live);
  // Each session past the compact mark set in Settings is marked (item 192): those whose facts
  // this run has read, which every session opened has. Read as the marked ids alone, so another
  // session's facts changing draws nothing here (7b.20 review finding 10).
  const compactAt = useHive((s) => s.settings?.compactAt ?? null);
  const marked = useHive((s) =>
    sessions
      .filter((x) => compactSuggested(s.facts[x.id]?.context, compactAt))
      .map((x) => x.id)
      .join("\n"),
  );
  const compactIds = useMemo(() => new Set(marked.split("\n")), [marked]);
  const sends = useHive((s) => s.sends);
  const now = useNow();
  const [open, setOpen] = useState(false);
  const [menu, setMenu] = useState<Menu | null>(null);
  const olderRef = useRef<HTMLDivElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const strip = useRef<HTMLDivElement>(null);
  const wheeled = useRef(false);
  const [drag, setDrag] = useState<PinDrag | null>(null);
  const suppressClick = useRef(false);
  const { shown, pins, older, hidden } = tabsFor(sessions, current, pinned, hiddenIds);

  // The tab showing stays in view, the scrollbar being hidden: when it changes, when the pins move
  // it, when the user sends a message, and when the strip narrows, as the preview's divider makes
  // it (review finding 7). When the tabs reorder too, unless the user has wheeled the strip away,
  // which background activity would undo (re-review RR2, third round).
  const pinOrder = pinned.join();
  const order = shown.map((s) => s.id).join();
  useEffect(() => {
    wheeled.current = false;
    inView(strip.current);
  }, [current, pinOrder, sends]);
  useEffect(() => {
    if (!wheeled.current) inView(strip.current);
  }, [order]);
  useEffect(() => {
    const el = strip.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      wheeled.current = false;
      inView(el);
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  // A press anywhere outside the older menu closes it.
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => {
      if (!olderRef.current?.contains(e.target as Node) && !menuRef.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", close);
    return () => document.removeEventListener("mousedown", close);
  }, [open]);

  // A press outside the right-click menu, or Esc, closes it.
  useEffect(() => {
    if (!menu) return;
    const close = (e: MouseEvent) => {
      if (!menuRef.current?.contains(e.target as Node)) setMenu(null);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      // Before the window's Escape leaves the chat.
      e.stopPropagation();
      setMenu(null);
    };
    document.addEventListener("mousedown", close);
    window.addEventListener("keydown", key, true);
    return () => {
      document.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", key, true);
    };
  }, [menu]);

  // The right-click menu stays inside the window and off the preview's page, which nothing Hive
  // draws can cover (review F6, as 7b.6 finding 9 for a link's menu).
  useLayoutEffect(() => {
    if (!menu || !menuRef.current) return;
    const width = menuRef.current.getBoundingClientRect().width;
    const page = document.querySelector(".preview-surface")?.getBoundingClientRect();
    const right = page && menu.x < page.left ? page.left : window.innerWidth;
    const left = Math.max(MENU_GAP, Math.min(menu.x, right - width - MENU_GAP));
    if (left !== menu.x) setMenu({ ...menu, x: left });
  }, [menu]);

  // A hidden session that needs the user (a card) is shown again (decided 2026-10-29).
  useEffect(() => {
    for (const id of hiddenIds) if (needsYou(live[id])) void setSessionHidden(project, id, false);
  }, [hiddenIds, live, project, setSessionHidden]);

  const showMenu = (e: React.MouseEvent, session: string, isHidden: boolean) => {
    e.preventDefault();
    setMenu({ session, x: e.clientX, y: e.clientY, hidden: isHidden });
  };
  const allPins = pinned.filter((id) => sessions.some((s) => s.id === id));
  const isPinned = (id: string) => allPins.includes(id);

  const pinnedTabs = () =>
    [...(strip.current?.querySelectorAll<HTMLElement>(".tab.pinned") ?? [])].map((el) => {
      const r = el.getBoundingClientRect();
      return { key: el.dataset.session!, mid: r.left + r.width / 2 };
    });
  const onTabPointerDown = (session: string, pin: boolean, e: React.PointerEvent<HTMLButtonElement>) => {
    suppressClick.current = false;
    if (e.button !== 0 || !pin) return;
    try {
      e.currentTarget.setPointerCapture?.(e.pointerId);
    } catch {
      // A synthetic pointer cannot be captured; the drag still follows its events.
    }
    setDrag({ session, pointerId: e.pointerId, startX: e.clientX, moved: false, before: undefined });
  };
  const onTabPointerMove = (e: React.PointerEvent<HTMLButtonElement>) => {
    if (!drag || drag.pointerId !== e.pointerId) return;
    if (!drag.moved && Math.abs(e.clientX - drag.startX) < DRAG_THRESHOLD) return;
    const before = pinDrop(pinnedTabs(), e.clientX);
    if (!drag.moved || before !== drag.before) setDrag({ ...drag, moved: true, before });
  };
  const onTabPointerUp = (e: React.PointerEvent<HTMLButtonElement>, dropped: boolean) => {
    if (!drag || drag.pointerId !== e.pointerId) return;
    setDrag(null);
    if (!drag.moved) return;
    suppressClick.current = true;
    if (!dropped || drag.before === undefined) return;
    const order = movedPins(allPins, drag.session, drag.before);
    if (order.some((id, i) => id !== allPins[i])) void setSessionPins(project, order);
  };

  return (
    <div className="tabs-bar">
      <div
        ref={strip}
        className="tabs"
        role="tablist"
        aria-label="Sessions in this project"
        onWheel={(e) => {
          // A plain wheel turns up and down, which a strip with no height to scroll would ignore.
          wheeled.current = true;
          if (strip.current) strip.current.scrollLeft += e.deltaY;
        }}
      >
        {root && (
          <Tip text="New session">
            <button type="button" className="tab tab-new" aria-label="New session" onClick={() => newSession(project, root)}>
              +
            </button>
          </Tip>
        )}
        {shown.map((s, i) => {
          const dot = tabState(s, live[s.id]);
          const pin = i < pins;
          // In the strip only while it is the one showing: it looks it (the user's check 47.1).
          const isHidden = hiddenIds.includes(s.id);
          const compact = compactIds.has(s.id);
          return (
            <Tip
              key={s.id}
              text={`${sessionName(s)}\n${compact ? `Past ${compactMark(compactAt!)} tokens: compacting is suggested\n` : ""}${isHidden ? "Hidden. Right-click to unhide" : "Right-click to pin or hide"}`}
            >
              <button
                type="button"
                role="tab"
                aria-selected={s.id === current}
                className={`tab${s.id === current ? " current" : ""}${pin ? " pinned" : ""}${isHidden ? " hidden-session" : ""}${
                  drag?.moved && drag.session === s.id ? " dragging" : ""
                }${drag?.moved && drag.before === s.id ? " drop-before" : ""}${
                  drag?.moved && drag.before === null && i === pins - 1 ? " drop-after" : ""
                }`}
                data-session={s.id}
                onPointerDown={(e) => onTabPointerDown(s.id, pin, e)}
                onPointerMove={onTabPointerMove}
                onPointerUp={(e) => onTabPointerUp(e, true)}
                onPointerCancel={(e) => onTabPointerUp(e, false)}
                onClick={() => {
                  // The click a drag ends in is no click.
                  if (suppressClick.current) {
                    suppressClick.current = false;
                    return;
                  }
                  openSession(project, s.id);
                }}
                onContextMenu={(e) => showMenu(e, s.id, false)}
              >
                <span className={`tab-dot ${dot}${dot === "running" ? " pulse" : ""}`} aria-hidden="true" />
                {pin && <span className="tab-pin" aria-label="Pinned" />}
                <span className="tab-name">{sessionName(s)}</span>
                {compact && <span className="tab-compact" aria-label="Compacting suggested" />}
                <span className="tab-ago mono">{dot === "idle" ? ago(s.modifiedMs, now) : dot === "waiting" ? "needs you" : dot}</span>
              </button>
            </Tip>
          );
        })}
      </div>
      {(older.length > 0 || hidden.length > 0) && (
        <div
          className="older"
          ref={olderRef}
          onKeyDown={(e) => {
            // Escape closes the menu here, before the window's Escape leaves the chat.
            if (e.key === "Escape" && open) {
              e.stopPropagation();
              setOpen(false);
            }
          }}
          onBlur={(e) => {
            // Focus leaving the menu (Tab past its last item) closes it, as a press outside does.
            if (!olderRef.current?.contains(e.relatedTarget as Node | null)) setOpen(false);
          }}
        >
          <Tip text="Older and hidden sessions in this project">
            <button type="button" className="older-button" aria-expanded={open} onClick={() => setOpen(!open)}>
              {older.length > 0 ? `+${older.length} older` : `Hidden (${hidden.length})`}
            </button>
          </Tip>
          {open && (
            <div className="older-menu" role="menu" aria-label="Older sessions">
              {older.map((s) => (
                <button
                  key={s.id}
                  type="button"
                  role="menuitem"
                  className="older-item"
                  onClick={() => {
                    setOpen(false);
                    openSession(project, s.id);
                  }}
                  onContextMenu={(e) => showMenu(e, s.id, false)}
                >
                  <span className="tab-name">{sessionName(s)}</span>
                  <span className="tab-ago mono">{ago(s.modifiedMs, now)}</span>
                </button>
              ))}
              {hidden.length > 0 && (
                <div role="group" aria-label="Hidden sessions" className="older-hidden">
                  <div className="older-heading">Hidden ({hidden.length})</div>
                  {hidden.map((s) => (
                    <button
                      key={s.id}
                      type="button"
                      role="menuitem"
                      className="older-item"
                      onClick={() => {
                        setOpen(false);
                        openSession(project, s.id);
                      }}
                      onContextMenu={(e) => showMenu(e, s.id, true)}
                    >
                      <span className="tab-name">{sessionName(s)}</span>
                      <span className="tab-ago mono">{ago(s.modifiedMs, now)}</span>
                    </button>
                  ))}
                </div>
              )}
            </div>
          )}
        </div>
      )}
      {menu && (
        <div
          ref={menuRef}
          className="tab-menu"
          role="menu"
          aria-label="Session tab"
          style={{ left: menu.x, top: menu.y }}
        >
          {menu.hidden || hiddenIds.includes(menu.session) ? (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setMenu(null);
                void setSessionHidden(project, menu.session, false);
              }}
            >
              Unhide
            </button>
          ) : (
            <>
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setMenu(null);
                  void setSessionPins(
                    project,
                    isPinned(menu.session) ? allPins.filter((id) => id !== menu.session) : [...allPins, menu.session],
                  );
                }}
              >
                {isPinned(menu.session) ? "Unpin" : "Pin"}
              </button>
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setMenu(null);
                  void setSessionHidden(project, menu.session, true);
                }}
              >
                Hide
              </button>
            </>
          )}
          {/* Load again (7b.39): agy's own record replayed over Hive's copy of the rows. */}
          {sessions.find((s) => s.id === menu.session)?.engine === "antigravity" && (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setMenu(null);
                void loadAgainAgy(menu.session);
              }}
            >
              Load again from Antigravity
            </button>
          )}
          {/* Fork (7b.39, t516; review finding 4): a new session from this one through agy's
              session/fork, agy 1.5.23 or later. A Claude session forks from the banner. */}
          {sessions.find((s) => s.id === menu.session)?.engine === "antigravity" && (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setMenu(null);
                fork(menu.session);
              }}
            >
              Fork
            </button>
          )}
          {/* Remove from Hive (the user's choice of 2026-12-04, option A): off Hive's list, its
              copy of the rows to the Recycle Bin; agy's own conversation stays agy's. */}
          {sessions.find((s) => s.id === menu.session)?.engine === "antigravity" && (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setMenu(null);
                setRemoving(menu.session);
              }}
            >
              Remove from Hive{"\u2026"}
            </button>
          )}
          {/* A Codex session's rollout is Codex's file, which Hive never moves (7b.28 review), and
              an Antigravity conversation is agy's (7b.38). */}
          {(sessions.find((s) => s.id === menu.session)?.engine ?? "claude") === "claude" && (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setMenu(null);
                openCleanup(project, menu.session);
              }}
            >
              Move to the Recycle Bin{"\u2026"}
            </button>
          )}
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              setMenu(null);
              openCleanup(project, null);
            }}
          >
            Clean up sessions{"\u2026"}
          </button>
        </div>
      )}
      {removing !== null && (
        <RemoveAgy
          name={sessions.find((s) => s.id === removing)?.title ?? removing}
          onCancel={() => setRemoving(null)}
          onRemove={() => {
            const session = removing;
            setRemoving(null);
            void removeAgy(project, session);
          }}
        />
      )}
    </div>
  );
}

/** The question before an Antigravity session leaves Hive's list (2026-12-04). */
function RemoveAgy({ name, onCancel, onRemove }: { name: string; onCancel: () => void; onRemove: () => void }) {
  // Esc closes it first, with the focus in it or on the page: taken at the window before the
  // window's own handler, whose every step skips a key already handled (review of 32e00f5,
  // finding 4). With the focus in something over it (the palette, the close question), that
  // takes the Esc (review of b91e3de, finding 3).
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      const at = e.target;
      const here = at === document.body || at === document.documentElement || (at instanceof Node && box.current?.contains(at) === true);
      if (!here) return;
      e.preventDefault();
      onCancel();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onCancel]);
  return (
    <div className="dialog-backdrop" ref={box}>
      <section className="dialog task-delete-dialog" role="alertdialog" aria-modal="true" aria-labelledby="agy-remove-title">
        <h2 id="agy-remove-title">Remove “{name}” from Hive?</h2>
        <p>Hive stops listing this Antigravity session, and its copy of the session's rows goes to the Recycle Bin. Antigravity keeps its own record of the conversation, which Hive does not touch.</p>
        <div className="task-delete-actions">
          <button type="button" className="button" autoFocus onClick={onCancel}>
            Cancel
          </button>
          <button type="button" className="button task-danger" onClick={onRemove}>
            Remove
          </button>
        </div>
      </section>
    </div>
  );
}
