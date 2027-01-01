// The bench mode's script (`HIVE_BENCH=1`; the shell says whether it is on). It times what the
// spec's targets name, in the real window: launch to the first painted frame of the populated
// hive; cold opens, to the painted frame that shows the session's newest row; switches between
// the Hive view and sessions already in memory to the next painted frame; the largest session's
// cold open (the worst case); Hive's memory with those sessions open; and, for the
// drag-performance risk, frame times while a tile is dragged across the hive and while a drag
// holds the view panning at its edge at the smallest zoom, and (Phase 7) while a session is
// dragged in the Focus view of the project with the most sessions. It also checks that a row in
// view stays in place when earlier rows arrive above it, and reports the window's size (the
// launch bench can run at the screen's work area) and, with each memory reading, every process read. Each result goes to the shell, which prints
// it for `cargo xtask launch-bench`; the script also reports whether the page was styled and
// whether each drag engaged, so a number from a page that did nothing is not counted.

import { invoke } from "@tauri-apps/api/core";
import { type Counters, FOCUS_NEWEST, type Tile } from "./generated/core";
import { MIN_ZOOM, ZOOM_STEP } from "./hive/camera";
import { ipc } from "./ipc";
import { useHive } from "./store";

type Memory = {
  bytes: number;
  processes: number;
  gone: number;
  rootBytes: number;
  each: { pid: number; name: string; bytes: number; part: string }[];
};

/** V8's heap as Chromium reports it, rounded, and the document's nodes, beside a memory reading. */
function pageNow() {
  const heap = (performance as unknown as { memory?: { usedJSHeapSize: number; totalJSHeapSize: number } }).memory;
  return {
    jsHeapUsed: heap?.usedJSHeapSize ?? null,
    jsHeapTotal: heap?.totalJSHeapSize ?? null,
    nodes: document.getElementsByTagName("*").length,
  };
}

/** What each of the store's fields would take as JSON, largest first; read after the last reading. */
function storeSizes(): { field: string; chars: number }[] {
  return Object.entries(useHive.getState())
    .filter(([, value]) => typeof value !== "function")
    .map(([field, value]) => ({ field, chars: JSON.stringify(value)?.length ?? 0 }))
    .sort((a, b) => b.chars - a.chars);
}

/**
 * The largest session shown, of `candidates` (largest first): the bench opens it cold on its
 * own, as the spec's worst case. One in a hidden project is not shown, so the next is taken.
 */
export function chooseLargest(tiles: Tile[], candidates: string[]): { project: string; session: string } | null {
  for (const session of candidates) {
    const tile = tiles.find((t) => t.sessions.some((s) => s.id === session));
    if (tile) return { project: tile.key, session };
  }
  return null;
}

/**
 * The sessions the bench opens cold: the latest of each of the first `count` projects that have
 * one, leaving out the largest session, which is opened cold on its own; a project whose latest
 * session is the largest is skipped.
 */
export function chooseSessions(tiles: Tile[], largest: string | null, count: number): { project: string; session: string }[] {
  return tiles
    .filter((t) => t.sessions.length > 0 && t.sessions[0]!.id !== largest)
    .slice(0, count)
    .map((t) => ({ project: t.key, session: t.sessions[0]!.id }));
}

/** Projects whose sessions the switches go between. */
const PROJECTS = 10;
const SWITCHES = 100;
const DRAG_FRAMES = 120;
/** A pause long enough for a live poll already starting to have started. */
const SETTLE_MS = 300;

/** Resolves after the next frame has been painted. */
function nextPaint(): Promise<number> {
  return new Promise((resolve) =>
    requestAnimationFrame(() => requestAnimationFrame(() => resolve(performance.now()))),
  );
}

function frame(): Promise<number> {
  return new Promise((resolve) => requestAnimationFrame(resolve));
}

function until(ready: () => boolean): Promise<void> {
  return new Promise((resolve) => {
    if (ready()) return resolve();
    const off = useHive.subscribe(() => {
      if (ready()) {
        off();
        resolve();
      }
    });
  });
}

/** Resolves on the first frame `ready` holds, or false after `ms`. */
function untilFrame(ready: () => boolean, ms = 5000): Promise<boolean> {
  const end = performance.now() + ms;
  return new Promise((resolve) => {
    const check = () => {
      if (ready()) resolve(true);
      else if (performance.now() > end) resolve(false);
      else requestAnimationFrame(check);
    };
    check();
  });
}

/** Resolves once the store holds `ready`, or false after `ms`. */
function untilState(ready: () => boolean, ms: number): Promise<boolean> {
  return Promise.race([
    until(ready).then(() => true),
    new Promise<boolean>((resolve) => setTimeout(() => resolve(false), ms)),
  ]);
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/** Whether the conversation's newest row is drawn and inside the scroller's view. */
function tailShown(): boolean {
  const scroller = document.querySelector<HTMLElement>(".chat-scroll");
  const list = document.querySelector<HTMLElement>(".chat-list");
  if (!scroller || !list) return false;
  const count = Number(list.dataset.count ?? 0);
  if (count === 0) return false;
  const last = list.querySelector<HTMLElement>(`.chat-line[data-index="${count - 1}"]`);
  if (!last) return false;
  const view = scroller.getBoundingClientRect();
  const row = last.getBoundingClientRect();
  return row.bottom <= view.bottom + 1 && row.bottom > view.top;
}

/** The first row whose bottom is inside the scroller's view, below the head. */
function firstShown(): { key: string; top: number } | null {
  const scroller = document.querySelector<HTMLElement>(".chat-scroll");
  if (!scroller) return null;
  const top = scroller.getBoundingClientRect().top;
  const rows = [...document.querySelectorAll<HTMLElement>(".chat-line")]
    .map((row) => ({ key: row.dataset.key ?? "", top: row.getBoundingClientRect().top, bottom: row.getBoundingClientRect().bottom }))
    .filter((row) => row.bottom > top + 1)
    .sort((a, b) => a.top - b.top);
  return rows[0] ? { key: rows[0].key, top: rows[0].top } : null;
}

/** Opens `project`'s session `session` and times it to the painted frame showing its newest row. */
async function coldOpen(project: string, session: string): Promise<number | null> {
  const store = useHive;
  const t0 = performance.now();
  store.getState().openSession(project, session);
  if (!(await untilState(() => store.getState().sessions[session]?.loading === false, 10_000))) return null;
  if (!(await untilFrame(tailShown))) return null;
  return (await nextPaint()) - t0;
}

/** Pixels from the top within which the chat asks for its earlier page (Transcript's `EARLIER_AT`). */
const NEAR_TOP = 400;
/** Times the anchoring probe sets its scroll before saying it did not hold. */
const SCROLL_TRIES = 5;

/**
 * Scrolls near the top of an open session whose earlier page is not loaded yet, holds that page
 * back until the row at the top of the view has been noted, then checks the row is still there,
 * at the same place, once the page is in.
 */
async function anchorCheck(session: string): Promise<{ kept: boolean; shiftPx: number | null; why: string | null }> {
  const store = useHive;
  const io = ipc();
  const real = io.earlier;
  let release!: () => void;
  const gate = new Promise<void>((resolve) => (release = resolve));
  let asked = 0;
  io.earlier = async (s, before) => {
    asked += 1;
    await gate;
    return real(s, before);
  };
  try {
    const scroller = document.querySelector<HTMLElement>(".chat-scroll")!;
    const before = store.getState().sessions[session]?.items.length ?? 0;
    const topBefore = scroller.scrollTop;
    // The list can put a fresh scroll back at the end before it has seen it: a row drawn at the end
    // changing size in that frame, TanStack Virtual's end anchoring still holds its old offset and
    // writes it back. Seen in about 5% of runs at the 7b.4 close; the scroll is set again until it
    // holds, a few times at most, and a scroll that never holds is said as such.
    let tries = 0;
    do {
      scroller.scrollTop = 200;
      tries += 1;
      await nextPaint();
      await nextPaint();
    } while (scroller.scrollTop >= NEAR_TOP && tries < SCROLL_TRIES);
    if (scroller.scrollTop >= NEAR_TOP) {
      return { kept: false, shiftPx: null, why: `the view did not stay where the probe scrolled it (${tries} tries; scrollTop ${Math.round(scroller.scrollTop)})` };
    }
    const noted = firstShown();
    release();
    const grew = await untilState(
      () => (store.getState().sessions[session]?.items.length ?? 0) > before && !store.getState().sessions[session]?.loading,
      5000,
    );
    await nextPaint();
    await nextPaint();
    if (!noted) return { kept: false, shiftPx: null, why: "no row was in view before the page came" };
    if (!grew) {
      // What the session looked like, so a miss says why (the probe asked, the store was busy, ...).
      const now = store.getState().sessions[session];
      const seen = `asked ${asked} time(s); scrollTop ${Math.round(topBefore)} -> ${Math.round(scroller.scrollTop)} of ${scroller.scrollHeight - scroller.clientHeight}; items ${before} -> ${now?.items.length ?? 0}; loading ${now?.loading}, more ${now?.more}, waiting ${now?.waiting}, complete ${now?.complete}`;
      return { kept: false, shiftPx: null, why: `no earlier page came within 5 s (${seen})` };
    }
    const row = document.querySelector<HTMLElement>(`.chat-line[data-key="${CSS.escape(noted.key)}"]`);
    if (!row) return { kept: false, shiftPx: null, why: "the row was no longer drawn" };
    const shiftPx = row.getBoundingClientRect().top - noted.top;
    const kept = Math.abs(shiftPx) <= 2;
    return { kept, shiftPx, why: kept ? null : "the row moved" };
  } finally {
    io.earlier = real;
    release();
  }
}

function line(fields: Record<string, unknown>, last = false): Promise<void> {
  return invoke("bench_line", { line: fields, last });
}

type Drag = { frames: number[]; engaged: boolean };

function pointer(x: number, y: number) {
  return { clientX: x, clientY: y, pointerId: 99, button: 0, bubbles: true };
}

/** A tile dragged in a loop across the hive. */
async function dragAcross(tile: HTMLElement): Promise<Drag> {
  const box = tile.getBoundingClientRect();
  const x0 = box.left + box.width / 2;
  const y0 = box.top + box.height / 2;
  tile.dispatchEvent(new PointerEvent("pointerdown", pointer(x0, y0)));
  const frames: number[] = [];
  let engaged = false;
  let last = await nextPaint();
  for (let i = 1; i <= DRAG_FRAMES; i++) {
    const angle = (i / DRAG_FRAMES) * Math.PI * 2;
    tile.dispatchEvent(
      new PointerEvent("pointermove", pointer(x0 + Math.sin(angle) * 500, y0 + Math.sin(angle * 2) * 200)),
    );
    const now = await frame();
    frames.push(now - last);
    last = now;
    engaged ||= document.querySelector(".ghost") !== null && tile.style.transform !== "";
  }
  tile.dispatchEvent(new PointerEvent("pointercancel", pointer(x0, y0)));
  return { frames, engaged };
}

/** The project with the most sessions: its Focus view shows the most clusters to redraw. */
export function busiest(tiles: Tile[]): Tile | null {
  return tiles.reduce<Tile | null>((most, t) => (most && most.sessions.length >= t.sessions.length ? most : t), null);
}

/**
 * A session dragged in a loop across the busiest project's Focus view: every cluster may redraw
 * on each move (deferred review RV6 asked for this measurement before any change).
 */
async function dragFocus(tiles: Tile[]): Promise<Drag & { sessions: number }> {
  const project = busiest(tiles);
  if (!project) return { frames: [], engaged: false, sessions: 0 };
  useHive.getState().openFocus(project.key);
  const cores = () => document.querySelectorAll<HTMLElement>(".focus-view button[data-session]");
  const shown = Math.min(project.sessions.length, FOCUS_NEWEST);
  if (!(await untilFrame(() => cores().length >= shown, 10_000))) {
    useHive.getState().back();
    return { frames: [], engaged: false, sessions: cores().length };
  }
  await nextPaint();
  const core = cores()[0]!;
  const box = core.getBoundingClientRect();
  const x0 = box.left + box.width / 2;
  const y0 = box.top + box.height / 2;
  core.dispatchEvent(new PointerEvent("pointerdown", pointer(x0, y0)));
  const frames: number[] = [];
  let engaged = false;
  let last = await nextPaint();
  for (let i = 1; i <= DRAG_FRAMES; i++) {
    const angle = (i / DRAG_FRAMES) * Math.PI * 2;
    core.dispatchEvent(new PointerEvent("pointermove", pointer(x0 + Math.sin(angle) * 300, y0 + Math.sin(angle * 2) * 150)));
    const now = await frame();
    frames.push(now - last);
    last = now;
    engaged ||= document.querySelector(".ghost-hex") !== null && core.closest(".cluster")?.classList.contains("dragging") === true;
  }
  core.dispatchEvent(new PointerEvent("pointercancel", pointer(x0, y0)));
  const sessions = cores().length;
  useHive.getState().back();
  await nextPaint();
  return { frames, engaged, sessions };
}

/** A tile held at the field's right edge at the smallest zoom, so the view pans every frame. */
async function dragAtEdge(field: HTMLElement): Promise<Drag> {
  const steps = Math.ceil(Math.log(1 / MIN_ZOOM) / Math.log(ZOOM_STEP)) + 1;
  for (let i = 0; i < steps; i++) {
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "-", ctrlKey: true, bubbles: true }));
  }
  await nextPaint();
  const tile = field.querySelector<HTMLElement>(".tile");
  const world = field.querySelector<HTMLElement>(".world");
  if (!tile || !world) return { frames: [], engaged: false };
  const box = tile.getBoundingClientRect();
  const edge = field.getBoundingClientRect();
  const y = box.top + box.height / 2;
  tile.dispatchEvent(new PointerEvent("pointerdown", pointer(box.left + box.width / 2, y)));
  tile.dispatchEvent(new PointerEvent("pointermove", pointer(edge.right - 10, y)));
  const panned = world.style.transform;
  const frames: number[] = [];
  let last = await frame();
  for (let i = 1; i <= DRAG_FRAMES; i++) {
    tile.dispatchEvent(new PointerEvent("pointermove", pointer(edge.right - 10 - (i % 2), y)));
    const now = await frame();
    frames.push(now - last);
    last = now;
  }
  const engaged = document.querySelector(".ghost") !== null && world.style.transform !== panned;
  tile.dispatchEvent(new PointerEvent("pointercancel", pointer(edge.right - 10, y)));
  return { frames, engaged };
}

export async function runBench(): Promise<void> {
  const store = useHive;
  await until(() => (store.getState().overview?.tiles.length ?? 0) > 0);
  const painted = await nextPaint();
  const tiles = store.getState().overview!.tiles;
  const first = document.querySelector<HTMLElement>(".tile");
  const styled = first !== null && getComputedStyle(first).position === "absolute";
  // Where the launch went, on the page's own clock (ms since its navigation began): the script
  // loaded and run, the first overview in the store, the hive painted, and this line sent, which
  // the shell stamps with its own clock, so the time before the page began can be told too.
  const mark = (name: string) => performance.getEntriesByName(name)[0]?.startTime ?? null;
  const marks = { script: mark("hive-script"), start: mark("hive-start"), listening: mark("hive-listening"), overview: mark("hive-overview"), painted, sent: performance.now() };
  await line({ event: "interactive", tiles: tiles.length, styled, window: { width: innerWidth, height: innerHeight }, marks });

  const config = await invoke<{ largest: string[]; scenario: string }>("bench_config");
  if (config.scenario === "live") {
    const { runLive } = await import("./bench-live");
    await runLive();
    return;
  }
  const largest = chooseLargest(tiles, config.largest);
  const chosen = chooseSessions(tiles, largest?.session ?? null, PROJECTS);
  const coldOpenMs: number[] = [];
  let tailMissed = 0;
  for (const { project, session } of chosen) {
    const took = await coldOpen(project, session);
    if (took === null) tailMissed++;
    else coldOpenMs.push(took);
    store.getState().back();
    await nextPaint();
  }

  // A session whose earlier page is still to load: does the row in view stay put when it comes?
  const deep = chosen.find((c) => store.getState().sessions[c.session]?.more);
  let anchor: { kept: boolean; shiftPx: number | null; why: string | null } | null = null;
  if (deep) {
    store.getState().openSession(deep.project, deep.session);
    await untilFrame(tailShown);
    // An earlier page asked for while the history is still being read waits for the whole read.
    await untilState(() => store.getState().sessions[deep.session]?.complete === true, 30_000);
    await nextPaint();
    anchor = await anchorCheck(deep.session);
    store.getState().back();
    await nextPaint();
  }

  // Each session's whole history is read behind its first screen: memory read before the last of
  // them is done says how far the reading had come, not what ten open sessions take (7b.55).
  const whole = (session: string) => store.getState().sessions[session]?.complete === true;
  // One that failed to read never gets there.
  const settled = (session: string) => whole(session) || (store.getState().sessions[session]?.error ?? null) !== null;
  await untilState(() => chosen.every((c) => settled(c.session)), 60_000);
  let historiesUnread = chosen.filter((c) => !whole(c.session)).length;
  await sleep(SETTLE_MS);
  const memoryTen = await invoke<Memory>("bench_memory");
  const pageTen = pageNow();

  // The worst case: the largest session on disk, opened cold, then read to its start.
  let largestOpenMs: number | null = null;
  let memoryLargest: Memory | null = null;
  let pageLargest: ReturnType<typeof pageNow> | null = null;
  if (largest) {
    largestOpenMs = await coldOpen(largest.project, largest.session);
    await untilState(() => settled(largest.session), 60_000);
    if (!whole(largest.session)) historiesUnread++;
    store.getState().back();
    await nextPaint();
    await sleep(SETTLE_MS);
    memoryLargest = await invoke<Memory>("bench_memory");
    pageLargest = pageNow();
  }

  // The live tick starts a process every few seconds on its own; pausing it lets the counter
  // show whether a switch started one.
  await invoke("bench_pause", { paused: true });
  await new Promise((resolve) => setTimeout(resolve, SETTLE_MS));
  const before: Counters = await ipc().counters();
  const switchMs: number[] = [];
  for (let i = 0; i < SWITCHES; i++) {
    const { project, session } = chosen[i % chosen.length]!;
    let t0 = performance.now();
    store.getState().openSession(project, session);
    switchMs.push((await nextPaint()) - t0);
    t0 = performance.now();
    store.getState().back();
    switchMs.push((await nextPaint()) - t0);
  }
  const after: Counters = await ipc().counters();
  // Where a switch's time goes, apart from the timed ones: React's render and commit (to the end
  // of the task the change ran in), then the style and layout that the next frame would do.
  const parts = { inRender: [] as number[], inLayout: [] as number[], outRender: [] as number[], outLayout: [] as number[] };
  const timeParts = async (go: () => void, render: number[], layout: number[]) => {
    await nextPaint();
    const t0 = performance.now();
    go();
    await new Promise<void>((resolve) => setTimeout(resolve, 0));
    const t1 = performance.now();
    void document.body.offsetHeight;
    render.push(t1 - t0);
    layout.push(performance.now() - t1);
  };
  for (let i = 0; i < 40; i++) {
    const { project, session } = chosen[i % chosen.length]!;
    await timeParts(() => store.getState().openSession(project, session), parts.inRender, parts.inLayout);
    await timeParts(() => store.getState().back(), parts.outRender, parts.outLayout);
  }
  await invoke("bench_pause", { paused: false });

  const field = document.querySelector<HTMLElement>(".field")!;
  const across = await dragAcross(field.querySelector<HTMLElement>(".tile")!);
  const atEdge = await dragAtEdge(field);
  const inFocus = await dragFocus(tiles);
  await line(
    {
      event: "done",
      coldOpenMs,
      tailMissed,
      historiesUnread,
      anchorKept: anchor?.kept ?? null,
      anchorShiftPx: anchor?.shiftPx ?? null,
      anchorWhy: anchor?.why ?? null,
      memoryTen,
      largest: largest?.session ?? null,
      largestShown: largest !== null,
      largestOpenMs,
      memoryLargest,
      pageTen,
      pageLargest,
      storeSizes: storeSizes(),
      switchMs,
      switchParts: parts,
      dragFrameMs: across.frames,
      dragEngaged: across.engaged,
      edgeFrameMs: atEdge.frames,
      edgeEngaged: atEdge.engaged,
      focusDragFrameMs: inFocus.frames,
      focusDragEngaged: inFocus.engaged,
      focusSessions: inFocus.sessions,
      before,
      after,
    },
    true,
  );
}
