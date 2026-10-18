// The bench mode's script (`HIVE_BENCH=1`; the shell says whether it is on). It times what the
// spec's targets name, in the real window: launch to the first painted frame of the populated
// hive, switches between the Hive view and sessions already in memory to the next painted frame,
// and, for the drag-performance risk, frame times while a tile is dragged across the hive. Cold
// opens are timed too, for reference (their budget is Phase 5's). Each result goes to the shell,
// which prints it for `cargo xtask launch-bench`.

import { invoke } from "@tauri-apps/api/core";
import type { Counters } from "./generated/core";
import { ipc } from "./ipc";
import { useHive } from "./store";

/** Projects whose sessions the switches go between. */
const PROJECTS = 10;
const SWITCHES = 100;
const DRAG_FRAMES = 120;

/** Resolves after the next frame has been painted. */
function nextPaint(): Promise<number> {
  return new Promise((resolve) =>
    requestAnimationFrame(() => requestAnimationFrame(() => resolve(performance.now()))),
  );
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

async function dragFrames(): Promise<number[]> {
  const tile = document.querySelector<HTMLButtonElement>(".tile");
  if (!tile) return [];
  const box = tile.getBoundingClientRect();
  const x0 = box.left + box.width / 2;
  const y0 = box.top + box.height / 2;
  const at = (x: number, y: number) => ({ clientX: x, clientY: y, pointerId: 99, button: 0, bubbles: true });
  tile.dispatchEvent(new PointerEvent("pointerdown", at(x0, y0)));
  const frames: number[] = [];
  let last = await nextPaint();
  for (let i = 1; i <= DRAG_FRAMES; i++) {
    const angle = (i / DRAG_FRAMES) * Math.PI * 2;
    tile.dispatchEvent(new PointerEvent("pointermove", at(x0 + Math.sin(angle) * 500, y0 + Math.sin(angle * 2) * 200)));
    const now = await new Promise<number>((resolve) => requestAnimationFrame(resolve));
    frames.push(now - last);
    last = now;
  }
  // Back where it started, so the release places nothing.
  tile.dispatchEvent(new PointerEvent("pointermove", at(x0, y0)));
  tile.dispatchEvent(new PointerEvent("pointerup", at(x0, y0)));
  return frames;
}

export async function runBench(): Promise<void> {
  const store = useHive;
  await until(() => (store.getState().overview?.tiles.length ?? 0) > 0);
  await nextPaint();
  const tiles = store.getState().overview!.tiles;
  await line({ event: "interactive", tiles: tiles.length });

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

  const dragFrameMs = await dragFrames();
  await line({ event: "done", coldOpenMs, switchMs, dragFrameMs, before, after }, true);
}
