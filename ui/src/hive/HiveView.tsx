import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type MouseEvent,
  type PointerEvent,
} from "react";
import type { Cell, Region, Tile as TileData } from "../generated/core";
import { byProject } from "../chrome/inboxCounts";
import { useNow } from "../clock";
import { inboxShown, previewCovered, useHive } from "../store";
import { type Camera, fit, toScreen, toWorld, visible, zoomAt, ZOOM_STEP } from "./camera";
import {
  bounds,
  cellKey,
  cellsIn,
  center,
  type Direction,
  DRAG_THRESHOLD,
  FLOOR_H,
  FLOOR_W,
  nearestInDirection,
  type Point,
  sameCell,
  step,
  TILE_H,
  TILE_W,
  toCell,
} from "./geometry";
import { HiveFooter } from "./HiveFooter";
import { CARD_W, HoverCard } from "./HoverCard";
import { PaintBar } from "./PaintBar";
import { editPaint, newPaint, type Paint, stroke } from "./paint";
import { landsBlocked, movedCells, regionByCell, regionOffset, regionTint, tagPosition, tilesIn } from "./regions";
import { Tile, TileGlow, type TileHandlers } from "./Tile";
import { ProjectItems } from "../chat/Rail";
import { subProjects } from "../chat/railRules";
import "./hive.css";

/** Dragging within this many pixels of the field's edge pans towards it. */
const EDGE = 40;
const EDGE_SPEED = 14;

const ARROWS: Record<string, Direction> = {
  ArrowLeft: "left",
  ArrowRight: "right",
  ArrowUp: "up",
  ArrowDown: "down",
};

type Drag = {
  key: string;
  from: Cell;
  el: HTMLButtonElement;
  /** The tile's glow, if it is live: it moves with the tile. */
  glow: HTMLElement | undefined;
  pointerId: number;
  start: Point;
  /** The pointer's offset from the tile's centre, in world units. */
  offset: Point;
  pointer: Point;
  moved: boolean;
};
/** A region dragged by its tag: the tag, its floor and its tiles follow the pointer. */
type RegionDrag = {
  region: Region;
  pointerId: number;
  start: Point;
  els: HTMLElement[];
  moved: boolean;
  /** The cells it would move by if dropped now. */
  offset: Cell;
};
type Pan = { pointerId: number; start: Point; camera: Camera };
type Stroke = { pointerId: number; erase: boolean; last: string | null };
/** A tile's menu, or the field's (a right click on empty space: the footer's actions). */
type Menu = { key: string; x: number; y: number } | { key: null; x: number; y: number };
type Size = { width: number; height: number };

function plural(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** The honeycomb of every shown project, which pans, zooms and is rearranged in place. */
export function HiveView({ active }: { active: boolean }) {
  const overview = useHive((s) => s.overview);
  const loadError = useHive((s) => s.loadError);
  const waiting = useHive((s) => s.waiting);
  const reveal = useHive((s) => s.reveal);
  const paletteOpen = useHive((s) => s.paletteOpen);
  const place = useHive((s) => s.place);
  const setHidden = useHive((s) => s.setHidden);
  const openProject = useHive((s) => s.openProject);
  const openFocus = useHive((s) => s.openFocus);
  const createRegion = useHive((s) => s.createRegion);
  const updateRegion = useHive((s) => s.updateRegion);
  const deleteRegion = useHive((s) => s.deleteRegion);
  const moveRegion = useHive((s) => s.moveRegion);
  const tidy = useHive((s) => s.tidy);

  const fieldRef = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState<Size>({ width: 0, height: 0 });
  const [camera, setCameraState] = useState<Camera | null>(null);
  const now = useNow();
  const [hover, setHover] = useState<string | null>(null);
  const [dragging, setDragging] = useState<string | null>(null);
  // Dropped tiles until their places are saved: each stays on top of the tile it lands on.
  const [settling, setSettling] = useState<ReadonlySet<string>>(() => new Set());
  const [target, setTarget] = useState<Cell | null>(null);
  const [panning, setPanning] = useState(false);
  const [paint, setPaint] = useState<Paint | null>(null);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [space, setSpace] = useState(false);
  const [flash, setFlash] = useState<string | null>(null);
  const regionDrag = useRef<RegionDrag | null>(null);
  // A drag's own click comes right after its release; it does not open the region for editing.
  const tagDragged = useRef(false);
  // Where a dragged region would land, and whether core would refuse it there.
  const [landing, setLanding] = useState<{ cells: Cell[]; blocked: boolean } | null>(null);

  // A sub-project has no tile of its own: its project's shows it (item 178).
  const tiles = useMemo(() => (overview?.tiles ?? []).filter((t) => !t.parent), [overview]);
  const setParent = useHive((s) => s.setParent);
  const subs = useMemo(() => subProjects(overview?.tiles ?? []), [overview]);
  const regions = useMemo(() => overview?.regions ?? [], [overview]);
  const byCell = useMemo(() => regionByCell(regions), [regions]);
  const waitingProjects = useMemo(() => new Set(waiting.map((w) => w.project)), [waiting]);
  // A sub-project waiting on the user glows on its project's tile too (7b.19 review 3), which
  // says so in its own words (the re-review: Enter opens the project's own session).
  const waitingSubs = waitingProjects;
  const inbox = useHive(inboxShown);
  const messages = useMemo(() => byProject(inbox), [inbox]);
  const waitingSessions = useMemo(() => new Set(waiting.map((w) => w.session)), [waiting]);
  const notes = useHive((s) => s.notes);
  const pinnedList = useHive((s) => s.overview?.pinned);
  const pinnedProjects = useMemo(() => new Set(pinnedList ?? []), [pinnedList]);
  const setPinned = useHive((s) => s.setPinned);
  const railHover = useHive((s) => s.railHover);
  const everyCell = useMemo(
    () => [...tiles.map((t) => t.cell), ...regions.flatMap((r) => r.cells)],
    [tiles, regions],
  );

  // What the stable tile handlers and the window listeners read when they run.
  const fitCamera = useCallback(
    () => fit(bounds(everyCell), size.width, size.height),
    [everyCell, size],
  );
  // Until the user pans, zooms or moves a tile, the hive is shown whole.
  const fitted = useMemo(() => fitCamera(), [fitCamera]);
  const cam = camera ?? fitted;

  const cameraRef = useRef<Camera | null>(null);
  const latest = useRef({ tiles, size, paint, place, openProject, openFocus, chosen: camera !== null });
  useLayoutEffect(() => {
    cameraRef.current = cam;
    latest.current = { tiles, size, paint, place, openProject, openFocus, chosen: camera !== null };
  });

  const setCamera = useCallback((next: Camera) => {
    cameraRef.current = next;
    setCameraState(next);
  }, []);

  useEffect(() => {
    const el = fieldRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => {
      const box = entry?.contentRect;
      // A hidden view measures 0; keep the last real size.
      if (box && box.width > 0 && box.height > 0) setSize({ width: box.width, height: box.height });
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const handlers = useMemo<TileHandlers>(() => {
    const local = (e: { clientX: number; clientY: number }): Point => {
      const rect = fieldRef.current?.getBoundingClientRect();
      return { x: e.clientX - (rect?.left ?? 0), y: e.clientY - (rect?.top ?? 0) };
    };
    const current = (): Camera => {
      const { width, height } = latest.current.size;
      return cameraRef.current ?? { x: width / 2, y: height / 2, zoom: 1 };
    };
    const drag: { now: Drag | null; frame: number | null; target: Cell | null; suppressClick: boolean } = {
      now: null,
      frame: null,
      target: null,
      suppressClick: false,
    };
    const follow = (d: Drag) => {
      const w = toWorld(current(), d.pointer);
      const x = w.x - d.offset.x;
      const y = w.y - d.offset.y;
      const home = center(d.from);
      d.el.style.transform = `translate(${x - home.x}px, ${y - home.y}px) scale(1.05)`;
      if (d.glow) d.glow.style.transform = d.el.style.transform;
      const cell = toCell(x, y);
      if (!drag.target || !sameCell(cell, drag.target)) {
        drag.target = cell;
        setTarget(cell);
      }
    };
    const autopan = () => {
      const d = drag.now;
      if (!d || !d.moved) {
        drag.frame = null;
        return;
      }
      const { width, height } = latest.current.size;
      const dx = d.pointer.x < EDGE ? EDGE_SPEED : d.pointer.x > width - EDGE ? -EDGE_SPEED : 0;
      const dy = d.pointer.y < EDGE ? EDGE_SPEED : d.pointer.y > height - EDGE ? -EDGE_SPEED : 0;
      if (dx !== 0 || dy !== 0) {
        const cam = current();
        setCamera({ ...cam, x: cam.x + dx, y: cam.y + dy });
        follow(d);
      }
      drag.frame = requestAnimationFrame(autopan);
    };
    // The view is fitted to the hive until the user first changes it; a tile moved by hand
    // would otherwise refit the view under them, so any edit keeps the view where it is.
    const freeze = () => {
      if (!latest.current.chosen) setCamera(current());
    };
    const focusCell = (cell: Cell | null) => {
      if (!cell) return;
      const tile = latest.current.tiles.find((t) => sameCell(t.cell, cell));
      if (tile) tileElement(fieldRef.current, tile.key)?.focus();
    };
    return {
      onPointerDown(tile, e) {
        // A drag's own click comes right after its release; a later press starts afresh.
        drag.suppressClick = false;
        if (e.button !== 0 || latest.current.paint) return;
        freeze();
        capture(e.currentTarget, e.pointerId);
        const p = local(e);
        const w = toWorld(current(), p);
        const c = center(tile.cell);
        drag.now = {
          key: tile.key,
          from: tile.cell,
          el: e.currentTarget,
          glow: glowElement(fieldRef.current, tile.key),
          pointerId: e.pointerId,
          start: p,
          offset: { x: w.x - c.x, y: w.y - c.y },
          pointer: p,
          moved: false,
        };
      },
      onPointerMove(e) {
        const d = drag.now;
        if (!d || d.pointerId !== e.pointerId) return;
        d.pointer = local(e);
        if (!d.moved) {
          if (Math.hypot(d.pointer.x - d.start.x, d.pointer.y - d.start.y) < DRAG_THRESHOLD) return;
          d.moved = true;
          setDragging(d.key);
          setHover(null);
          drag.frame = requestAnimationFrame(autopan);
        }
        follow(d);
      },
      onPointerUp(e) {
        const d = drag.now;
        if (!d || d.pointerId !== e.pointerId) return;
        drag.now = null;
        if (drag.frame !== null) cancelAnimationFrame(drag.frame);
        drag.frame = null;
        if (!d.moved) return;
        drag.suppressClick = true;
        const to = drag.target;
        drag.target = null;
        setDragging(null);
        setTarget(null);
        setSettling((keys) => new Set(keys).add(d.key));
        const settle = () => {
          d.el.style.transform = "";
          if (d.glow) d.glow.style.transform = "";
          setSettling((keys) => {
            const left = new Set(keys);
            left.delete(d.key);
            return left;
          });
        };
        if (to && !sameCell(to, d.from)) void latest.current.place(d.key, to).finally(settle);
        else settle();
      },
      onPointerCancel(e) {
        // The browser or the system took the pointer: the drag is abandoned, nothing moves.
        const d = drag.now;
        if (!d || d.pointerId !== e.pointerId) return;
        drag.now = null;
        if (drag.frame !== null) cancelAnimationFrame(drag.frame);
        drag.frame = null;
        drag.target = null;
        d.el.style.transform = "";
        if (d.glow) d.glow.style.transform = "";
        setDragging(null);
        setTarget(null);
      },
      onClick(tile, e) {
        if (drag.suppressClick) {
          drag.suppressClick = false;
          e.preventDefault();
          return;
        }
        latest.current.openProject(tile.key);
      },
      onKeyDown(tile, e) {
        const direction = ARROWS[e.key];
        if (direction) {
          e.preventDefault();
          if (e.shiftKey) {
            freeze();
            void latest.current.place(tile.key, step(tile.cell, direction));
          }
          else focusCell(nearestInDirection(tile.cell, latest.current.tiles.map((t) => t.cell), direction));
          return;
        }
        if ((e.key === "f" || e.key === "F") && !e.ctrlKey && !e.altKey && !e.metaKey) {
          e.preventDefault();
          latest.current.openFocus(tile.key);
          return;
        }
        if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
          e.preventDefault();
          const rect = e.currentTarget.getBoundingClientRect();
          const p = local({ clientX: rect.left + rect.width / 2, clientY: rect.top + rect.height / 2 });
          setMenu({ key: tile.key, x: p.x, y: p.y });
        }
      },
      onContextMenu(tile, e) {
        e.preventDefault();
        const p = local(e);
        setMenu({ key: tile.key, x: p.x, y: p.y });
      },
      onHover(key) {
        if (!drag.now?.moved) setHover(key);
      },
    };
  }, [setCamera]);

  // Wheel: scroll pans, Shift + wheel pans sideways, Ctrl + wheel (and a pinch) zooms. React
  // registers wheel listeners as passive, so this one is added by hand to be able to stop the
  // page's own zoom.
  useEffect(() => {
    const el = fieldRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const rect = el.getBoundingClientRect();
      const cam = cameraRef.current ?? { x: rect.width / 2, y: rect.height / 2, zoom: 1 };
      const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? rect.height : 1;
      const dx = e.deltaX * unit;
      const dy = e.deltaY * unit;
      if (e.ctrlKey) {
        const p = { x: e.clientX - rect.left, y: e.clientY - rect.top };
        setCamera(zoomAt(cam, p, Math.exp(-dy * 0.0015)));
      } else if (e.shiftKey) {
        setCamera({ ...cam, x: cam.x - (dx || dy) });
      } else {
        setCamera({ ...cam, x: cam.x - dx, y: cam.y - dy });
      }
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [setCamera]);

  // A menu does not outlive the view showing: leaving through the home rail is a press outside the
  // field, which would otherwise leave it open for the return (review RV6).
  const [wasActive, setWasActive] = useState(active);
  if (wasActive !== active) {
    setWasActive(active);
    if (!active) setMenu(null);
  }

  // Keys for the whole view: Ctrl + 0 fits, Ctrl + = and Ctrl + - zoom, Escape closes the menu
  // or stops painting, and Space held while painting pans.
  useEffect(() => {
    if (!active || paletteOpen) return;
    const zoomCentre = (factor: number) => {
      const { width, height } = latest.current.size;
      const cam = cameraRef.current ?? { x: width / 2, y: height / 2, zoom: 1 };
      setCamera(zoomAt(cam, { x: width / 2, y: height / 2 }, factor));
    };
    const onKeyDown = (e: KeyboardEvent) => {
      // A dialog or a menu drawn over the window has the keys while it is open (7b.43): Ctrl +
      // = zoomed the hive under a project's dialog, and Esc there stopped a painting.
      if (previewCovered(useHive.getState())) return;
      const typing = e.target instanceof HTMLInputElement;
      if (e.key === " " && latest.current.paint && !typing) {
        e.preventDefault();
        setSpace(true);
      } else if (e.ctrlKey && e.key === "0") {
        e.preventDefault();
        setCamera(fitCamera());
      } else if (e.ctrlKey && (e.key === "=" || e.key === "+")) {
        e.preventDefault();
        zoomCentre(ZOOM_STEP);
      } else if (e.ctrlKey && e.key === "-") {
        e.preventDefault();
        zoomCentre(1 / ZOOM_STEP);
      } else if (e.key === "Escape") {
        setMenu(null);
        if (!typing) setPaint(null);
      } else if ((e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) && !e.defaultPrevented && !typing) {
        // A tile's own handler takes the key while a tile has the focus; otherwise it opens the
        // field's menu in the middle of the view. Not while painting, where clicks paint.
        if (latest.current.paint) return;
        e.preventDefault();
        const { width, height } = latest.current.size;
        setMenu({ key: null, x: width / 2, y: height / 2 });
      }
    };
    const onKeyUp = (e: KeyboardEvent) => {
      if (e.key === " ") setSpace(false);
    };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
    };
  }, [active, paletteOpen, fitCamera, setCamera]);

  // Esc ends a painting or closes a tile's menu and no more: taken before the window's own handler,
  // which would close the Messages pane on the same press.
  const escHere = menu !== null || paint !== null;
  useEffect(() => {
    if (!active || paletteOpen || !escHere) return;
    const onEsc = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.target instanceof HTMLInputElement || previewCovered(useHive.getState())) return;
      e.preventDefault();
      setMenu(null);
      setPaint(null);
    };
    window.addEventListener("keydown", onEsc, true);
    return () => window.removeEventListener("keydown", onEsc, true);
  }, [active, paletteOpen, escHere]);

  // Ctrl K picked a project: centre it, mark it and focus it.
  useEffect(() => {
    if (!reveal) return;
    const tile = latest.current.tiles.find((t) => t.key === reveal.key);
    if (!tile) return;
    const { width, height } = latest.current.size;
    const zoom = cameraRef.current?.zoom ?? 1;
    const c = center(tile.cell);
    setCamera({ zoom, x: width / 2 - c.x * zoom, y: height / 2 - c.y * zoom });
    setFlash(tile.key);
    tileElement(fieldRef.current, tile.key)?.focus();
    const timer = setTimeout(() => setFlash(null), 1500);
    return () => clearTimeout(timer);
  }, [reveal, setCamera]);

  const pan = useRef<Pan | null>(null);
  const brush = useRef<Stroke | null>(null);

  function local(e: { clientX: number; clientY: number }): Point {
    const rect = fieldRef.current?.getBoundingClientRect();
    return { x: e.clientX - (rect?.left ?? 0), y: e.clientY - (rect?.top ?? 0) };
  }

  /** Keeps the view where it is before an edit changes the hive's bounds (see `freeze`). */
  function freezeView() {
    if (camera === null) setCamera(cam);
  }

  function paintAt(p: Point) {
    const s = brush.current;
    if (!s) return;
    const w = toWorld(cam, p);
    const cell = toCell(w.x, w.y);
    const key = cellKey(cell);
    if (s.last === key) return;
    s.last = key;
    setPaint((prev) => (prev ? stroke(prev, cell, s.erase) : prev));
  }

  function onFieldPointerDown(e: PointerEvent<HTMLDivElement>) {
    if (!(e.target as Element).closest(".menu")) setMenu(null);
    if ((e.target as Element).closest(".tile, .region-tag, .paint-bar, .menu")) return;
    freezeView();
    const p = local(e);
    if (e.button === 1) e.preventDefault();
    if (paint && e.button === 0 && !space) {
      capture(e.currentTarget, e.pointerId);
      brush.current = { pointerId: e.pointerId, erase: e.shiftKey || e.altKey, last: null };
      paintAt(p);
    } else if (e.button === 1 || (e.button === 0 && (space || !paint))) {
      capture(e.currentTarget, e.pointerId);
      pan.current = { pointerId: e.pointerId, start: p, camera: cam };
      setPanning(true);
    }
  }

  /** A right click away from any tile opens the field's menu; a tile's own menu handles its own. */
  function onFieldContextMenu(e: MouseEvent<HTMLDivElement>) {
    e.preventDefault();
    if (paint || (e.target as Element).closest(".tile, .region-tag, .paint-bar, .menu")) return;
    const p = local(e);
    setMenu({ key: null, x: p.x, y: p.y });
  }

  function onFieldPointerMove(e: PointerEvent<HTMLDivElement>) {
    const p = local(e);
    const moving = pan.current;
    if (moving && moving.pointerId === e.pointerId) {
      setCamera({
        ...moving.camera,
        x: moving.camera.x + p.x - moving.start.x,
        y: moving.camera.y + p.y - moving.start.y,
      });
    } else if (brush.current?.pointerId === e.pointerId) {
      paintAt(p);
    }
  }

  function onFieldPointerUp(e: PointerEvent<HTMLDivElement>) {
    if (pan.current?.pointerId === e.pointerId) {
      pan.current = null;
      setPanning(false);
    }
    if (brush.current?.pointerId === e.pointerId) brush.current = null;
  }

  async function savePaint() {
    if (!paint) return;
    freezeView();
    const cells = [...paint.cells.values()];
    const saved =
      paint.id === null
        ? await createRegion(paint.name, cells)
        : await updateRegion(paint.id, paint.name, cells);
    if (saved) setPaint(null);
  }

  async function deletePainted() {
    if (!paint?.id) return;
    freezeView();
    await deleteRegion(paint.id);
    setPaint(null);
  }

  const showGrid = dragging !== null || paint !== null;
  const gridCells = showGrid && size.width > 0 ? cellsIn(visible(cam, size.width, size.height)) : [];
  const hotRegion = target ? byCell.get(cellKey(target))?.id : undefined;
  const hovered = hover && !dragging && !paint ? tiles.find((t) => t.key === hover) : undefined;
  const menuTile: TileData | undefined = menu?.key ? tiles.find((t) => t.key === menu.key) : undefined;
  const outside = tiles.filter((t) => !byCell.has(cellKey(t.cell))).length;

  let card = null;
  if (hovered) {
    const s = toScreen(cam, center(hovered.cell));
    const reach = (TILE_W / 2 + 10) * cam.zoom;
    const right = s.x + reach + CARD_W <= size.width || size.width === 0;
    const top = Math.max(8, Math.min(s.y - (TILE_H / 2) * cam.zoom, size.height - 240));
    const region = byCell.get(cellKey(hovered.cell));
    card = (
      <HoverCard
        tile={hovered}
        regionName={region?.name ?? null}
        waitingSessions={waitingSessions}
        notes={notes?.[hovered.key]?.text}
        now={now}
        left={right ? s.x + reach : s.x - reach - CARD_W}
        top={top}
      />
    );
  }

  // Dragging a region by its tag moves it with its tiles (Phase 7b.1); a press without a drag is
  // still a click, which opens it for editing. Core refuses a landing on another region or on a
  // tile off it, and the region goes back where it was.
  const fieldPoint = (e: { clientX: number; clientY: number }): Point => {
    const rect = fieldRef.current?.getBoundingClientRect();
    return { x: e.clientX - (rect?.left ?? 0), y: e.clientY - (rect?.top ?? 0) };
  };
  const onTagPointerDown = (region: Region, e: PointerEvent<HTMLButtonElement>) => {
    tagDragged.current = false;
    if (e.button !== 0 || paint) return;
    const field = fieldRef.current;
    capture(e.currentTarget, e.pointerId);
    const floor = [...(field?.querySelectorAll<HTMLElement>(`[data-region="${region.id}"]`) ?? [])];
    const onIt = tilesIn(region, tiles).flatMap((t) => [tileElement(field, t.key), glowElement(field, t.key)].filter((el) => el !== undefined));
    regionDrag.current = {
      region,
      pointerId: e.pointerId,
      start: fieldPoint(e),
      els: [e.currentTarget, ...floor, ...onIt],
      moved: false,
      offset: { q: 0, r: 0 },
    };
  };
  const onTagPointerMove = (e: PointerEvent<HTMLButtonElement>) => {
    const d = regionDrag.current;
    if (!d || d.pointerId !== e.pointerId) return;
    const p = fieldPoint(e);
    if (!d.moved) {
      if (Math.hypot(p.x - d.start.x, p.y - d.start.y) < DRAG_THRESHOLD) return;
      d.moved = true;
      // As a tile's move does, the edit keeps the view where it is.
      if (camera === null) setCamera(cam);
    }
    const delta = { x: (p.x - d.start.x) / cam.zoom, y: (p.y - d.start.y) / cam.zoom };
    for (const el of d.els) {
      // The tag is centred on its spot by a transform of its own.
      const base = el === d.els[0] ? "translateX(-50%) " : "";
      el.style.transform = `${base}translate(${delta.x}px, ${delta.y}px)`;
    }
    const offset = regionOffset(d.region, delta);
    if (!sameCell(offset, d.offset)) {
      d.offset = offset;
      const still = offset.q === 0 && offset.r === 0;
      setLanding(still ? null : { cells: movedCells(d.region, offset), blocked: landsBlocked(d.region, offset, regions, tiles) });
    }
  };
  const endTagDrag = (e: PointerEvent<HTMLButtonElement>, dropped: boolean) => {
    const d = regionDrag.current;
    if (!d || d.pointerId !== e.pointerId) return;
    regionDrag.current = null;
    if (!d.moved) return;
    tagDragged.current = dropped;
    setLanding(null);
    const back = () => {
      for (const el of d.els) el.style.transform = "";
    };
    if (!dropped || (d.offset.q === 0 && d.offset.r === 0)) back();
    else void moveRegion(d.region.id, d.offset).finally(back);
  };

  const className = ["field", panning ? "panning" : "", paint ? "painting" : "", space ? "space" : ""]
    .filter(Boolean)
    .join(" ");

  return (
    <>
      <div
        ref={fieldRef}
        className={className}
        onPointerDown={onFieldPointerDown}
        onPointerMove={onFieldPointerMove}
        onPointerUp={onFieldPointerUp}
        onPointerCancel={onFieldPointerUp}
        onContextMenu={onFieldContextMenu}
        aria-label="Projects"
      >
        <div className="world" style={{ transform: `translate(${cam.x}px, ${cam.y}px) scale(${cam.zoom})` }}>
          {regions.map((region) => {
            if (paint?.id === region.id) return null;
            const tint = regionTint(region);
            return region.cells.map((cell) => {
              const c = center(cell);
              return (
                <span
                  key={`${region.id} ${cellKey(cell)}`}
                  data-region={region.id}
                  className="floor"
                  style={{
                    left: c.x - FLOOR_W / 2,
                    top: c.y - FLOOR_H / 2,
                    background: region.id === hotRegion ? tint.hot : tint.floor,
                  }}
                />
              );
            });
          })}
          {gridCells.map((cell) => {
            const c = center(cell);
            return (
              <span
                key={`grid ${cellKey(cell)}`}
                className="grid-cell"
                style={{ left: c.x - TILE_W / 2, top: c.y - TILE_H / 2 }}
              />
            );
          })}
          {paint &&
            [...paint.cells.values()].map((cell) => {
              const c = center(cell);
              return (
                <span
                  key={`paint ${cellKey(cell)}`}
                  className="paint-cell"
                  style={{ left: c.x - TILE_W / 2, top: c.y - TILE_H / 2 }}
                />
              );
            })}
          {target && (
            <span
              className="ghost"
              style={{ left: center(target).x - TILE_W / 2, top: center(target).y - TILE_H / 2 }}
            />
          )}
          {landing?.cells.map((cell) => (
            <span
              key={`landing ${cellKey(cell)}`}
              className={`ghost${landing.blocked ? " blocked" : ""}`}
              style={{ left: center(cell).x - TILE_W / 2, top: center(cell).y - TILE_H / 2 }}
            />
          ))}
          {tiles.map((tile) => {
            const waiting = waitingProjects.has(tile.key);
            const inside = subs.get(tile.key) ?? [];
            const live = tile.live > 0 || inside.some((s) => s.live > 0);
            const asks = waiting || inside.some((s) => waitingProjects.has(s.key));
            return live || asks ? <TileGlow key={`glow ${tile.key}`} tile={tile} waiting={asks} /> : null;
          })}
          {tiles.map((tile) => (
            <Tile
              key={tile.key}
              tile={tile}
              subs={subs.get(tile.key)}
              subsWaiting={waitingSubs}
              now={now}
              lifted={(hover === tile.key || railHover === tile.key) && !dragging}
              waiting={waitingProjects.has(tile.key)}
              messages={[tile, ...(subs.get(tile.key) ?? [])].reduce((n, t) => n + (messages.get(t.key) ?? 0), 0)}
              pinned={pinnedProjects.has(tile.key)}
              flash={flash === tile.key}
              dragging={dragging === tile.key || settling.has(tile.key)}
              handlers={handlers}
            />
          ))}
          {regions.map((region) => {
            if (paint?.id === region.id) return null;
            const tint = regionTint(region);
            const at = tagPosition(region.cells);
            const inside = tilesIn(region, tiles);
            const live = inside.reduce((sum, t) => sum + t.live, 0);
            return (
              <button
                type="button"
                key={`tag ${region.id}`}
                className="region-tag"
                style={{
                  left: at.x,
                  top: at.y,
                  background: tint.labelBg,
                  color: tint.labelFg,
                  borderColor: region.id === hotRegion ? tint.labelFg : tint.labelEdge,
                }}
                title="Drag to move this region; click to edit it"
                disabled={paint !== null}
                onPointerDown={(e) => onTagPointerDown(region, e)}
                onPointerMove={onTagPointerMove}
                onPointerUp={(e) => endTagDrag(e, true)}
                onPointerCancel={(e) => endTagDrag(e, false)}
                onClick={(e) => {
                  if (tagDragged.current) {
                    tagDragged.current = false;
                    e.preventDefault();
                    return;
                  }
                  setPaint(editPaint(region));
                }}
              >
                {region.name}
                <span className="count">
                  {inside.length}
                  {live > 0 ? ` · ${live} live` : ""}
                </span>
              </button>
            );
          })}
        </div>
        {card}
        {menu && menuTile && (
          <div className="menu" role="menu" style={{ left: menu.x, top: menu.y }}>
            <button
              type="button"
              role="menuitem"
              autoFocus
              onClick={() => {
                setMenu(null);
                openProject(menuTile.key);
              }}
            >
              Open latest session
            </button>
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setMenu(null);
                openFocus(menuTile.key);
              }}
            >
              Focus project <kbd>F</kbd>
            </button>
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setMenu(null);
                void setPinned(menuTile.key, !pinnedProjects.has(menuTile.key));
              }}
            >
              {pinnedProjects.has(menuTile.key) ? "Unpin from the rail" : "Pin to the top of the rail"}
            </button>
            <ProjectItems project={menuTile.key} sub={false} first={false} onDone={() => setMenu(null)} />
            {(subs.get(menuTile.key) ?? []).map((s) => (
              <button
                key={s.key}
                type="button"
                role="menuitem"
                onClick={() => {
                  setMenu(null);
                  void setParent(s.key, null);
                }}
              >
                Take {s.name} out
              </button>
            ))}
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setMenu(null);
                freezeView();
                void setHidden(menuTile.key, true);
              }}
            >
              Hide project
            </button>
          </div>
        )}
        {menu && menu.key === null && (
          <div className="menu" role="menu" aria-label="Projects view" style={{ left: menu.x, top: menu.y }}>
            <button
              type="button"
              role="menuitem"
              autoFocus
              onClick={() => {
                setMenu(null);
                setCamera(fitCamera());
              }}
            >
              Fit <kbd>Ctrl 0</kbd>
            </button>
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setMenu(null);
                void useHive.getState().addProject();
              }}
            >
              Add project
            </button>
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setMenu(null);
                setPaint(newPaint());
              }}
            >
              New region
            </button>
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setMenu(null);
                void tidy();
              }}
            >
              Tidy by activity
            </button>
          </div>
        )}
        {paint && (
          <PaintBar
            editing={paint.id !== null}
            name={paint.name}
            cells={paint.cells.size}
            onName={(name) => setPaint({ ...paint, name })}
            onSave={() => void savePaint()}
            onCancel={() => setPaint(null)}
            onDelete={() => void deletePainted()}
          />
        )}
        {overview === null && loadError === null && <p className="empty">Reading your projects…</p>}
        {overview !== null && tiles.length === 0 && (
          <p className="empty">
            {overview.hidden.length > 0
              ? `All ${plural(overview.hidden.length, "project is", "projects are")} hidden.`
              : "No Claude Code projects yet. A project appears here once the CLI has run a session in it."}
          </p>
        )}
      </div>
      <HiveFooter
        outside={outside}
        hidden={overview?.hidden ?? []}
        painting={paint !== null}
        onShow={(key) => {
          freezeView();
          void setHidden(key, false);
        }}
        onNewRegion={() => setPaint(newPaint())}
        onTidy={() => void tidy()}
        onFit={() => setCamera(fitCamera())}
        onAddProject={() => void useHive.getState().addProject()}
      />
    </>
  );
}

/** Keeps a pointer's events coming to `el` while it is pressed, where the browser allows it. */
function capture(el: Element, pointerId: number) {
  try {
    el.setPointerCapture?.(pointerId);
  } catch {
    // A pointer the browser does not know (a synthetic one) cannot be captured; the drag still
    // follows its events.
  }
}

function tileElement(field: HTMLElement | null, key: string): HTMLButtonElement | undefined {
  const tiles = field?.querySelectorAll<HTMLButtonElement>(".tile") ?? [];
  return [...tiles].find((el) => el.dataset.key === key);
}

function glowElement(field: HTMLElement | null, key: string): HTMLElement | undefined {
  const glows = field?.querySelectorAll<HTMLElement>(".glow") ?? [];
  return [...glows].find((el) => el.dataset.glow === key);
}
