// Pan and zoom (decided at the Phase 4 open): a screen point is a world point times the zoom,
// plus the pan offset.

import type { Point, Rect } from "./geometry";

export type Camera = { x: number; y: number; zoom: number };

export const MIN_ZOOM = 0.4;
export const MAX_ZOOM = 1.5;
/** Ctrl + = and Ctrl + - multiply or divide the zoom by this. */
export const ZOOM_STEP = 1.2;
/** Space left around the hive when it is fitted to the window. */
const FIT_MARGIN = 40;

export function clampZoom(zoom: number): number {
  return Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, zoom));
}

export function toWorld(camera: Camera, screen: Point): Point {
  return { x: (screen.x - camera.x) / camera.zoom, y: (screen.y - camera.y) / camera.zoom };
}

export function toScreen(camera: Camera, world: Point): Point {
  return { x: world.x * camera.zoom + camera.x, y: world.y * camera.zoom + camera.y };
}

/** Zooms by `factor`, keeping the world point under `screen` where it is. */
export function zoomAt(camera: Camera, screen: Point, factor: number): Camera {
  const zoom = clampZoom(camera.zoom * factor);
  const world = toWorld(camera, screen);
  return { zoom, x: screen.x - world.x * zoom, y: screen.y - world.y * zoom };
}

/** Shows all of `rect` centred in a `width` x `height` viewport, at 100% at most. */
export function fit(rect: Rect | null, width: number, height: number): Camera {
  if (!rect || width <= 0 || height <= 0) return { x: width / 2, y: height / 2, zoom: 1 };
  const w = rect.maxX - rect.minX;
  const h = rect.maxY - rect.minY;
  const zoom = clampZoom(Math.min(1, (width - 2 * FIT_MARGIN) / w, (height - 2 * FIT_MARGIN) / h));
  const cx = (rect.minX + rect.maxX) / 2;
  const cy = (rect.minY + rect.maxY) / 2;
  return { zoom, x: width / 2 - cx * zoom, y: height / 2 - cy * zoom };
}

/** The world rectangle a viewport shows. */
export function visible(camera: Camera, width: number, height: number): Rect {
  const a = toWorld(camera, { x: 0, y: 0 });
  const b = toWorld(camera, { x: width, y: height });
  return { minX: a.x, minY: a.y, maxX: b.x, maxY: b.y };
}
