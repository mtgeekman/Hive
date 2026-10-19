// The bench mode's script (`HIVE_BENCH=1`; the shell says whether it is on). It times what the
// spec's targets name, in the real window: launch to the first painted frame of the populated
// hive, switches between the Hive view and sessions already in memory to the next painted frame,
// and, for the drag-performance risk, frame times while a tile is dragged across the hive and
// while a drag holds the view panning at its edge at the smallest zoom. Cold opens are timed too,
// for reference (their budget is Phase 5's). Each result goes to the shell, which prints it for
// `cargo xtask launch-bench`; the script also reports whether the page was styled and whether
// each drag engaged, so a number from a page that did nothing is not counted.

import { invoke } from "@tauri-apps/api/core";
import type { Counters } from "./generated/core";
import { MIN_ZOOM, ZOOM_STEP } from "./hive/camera";
import { ipc } from "./ipc";
import { useHive } from "./store";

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
  await nextPaint();
  const tiles = store.getState().overview!.tiles;
  const first = document.querySelector<HTMLElement>(".tile");
  const styled = first !== null && getComputedStyle(first).position === "absolute";
  await line({ event: "interactive", tiles: tiles.length, styled });

  const chosen = tiles.filter((t) => t.sessions.length > 0).slice(0, PROJECTS);
  const coldOpenMs: number[] = [];
  for (const tile of chosen) {
    const session = tile.sessions[0]!.id;
    const t0 = performance.now();
    store.getState().openProject(tile.key);
    await until(() => store.getState().sessions[session]?.loading === false);
    await nextPaint();
    coldOpenMs.push(performance.now() - t0);
    store.getState().back();
    await nextPaint();
  }

  // The live tick starts a process every few seconds on its own; pausing it lets the counter
  // show whether a switch started one.
  await invoke("bench_pause", { paused: true });
  await new Promise((resolve) => setTimeout(resolve, SETTLE_MS));
  const before: Counters = await ipc().counters();
  const switchMs: number[] = [];
  for (let i = 0; i < SWITCHES; i++) {
    const tile = chosen[i % chosen.length]!;
    let t0 = performance.now();
    store.getState().openProject(tile.key);
    switchMs.push((await nextPaint()) - t0);
    t0 = performance.now();
    store.getState().back();
    switchMs.push((await nextPaint()) - t0);
  }
  const after: Counters = await ipc().counters();
  await invoke("bench_pause", { paused: false });

  const field = document.querySelector<HTMLElement>(".field")!;
  const across = await dragAcross(field.querySelector<HTMLElement>(".tile")!);
  const atEdge = await dragAtEdge(field);
  await line(
    {
      event: "done",
      coldOpenMs,
      switchMs,
      dragFrameMs: across.frames,
      dragEngaged: across.engaged,
      edgeFrameMs: atEdge.frames,
      edgeEngaged: atEdge.engaged,
      before,
      after,
    },
    true,
  );
}
