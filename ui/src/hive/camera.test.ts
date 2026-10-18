import { describe, expect, test } from "vitest";
import { fit, MAX_ZOOM, MIN_ZOOM, toScreen, toWorld, visible, zoomAt } from "./camera";

describe("camera", () => {
  test("zooming keeps the point under the pointer still, within the limits", () => {
    const camera = { x: 100, y: 50, zoom: 1 };
    const pointer = { x: 400, y: 300 };
    const before = toWorld(camera, pointer);
    const zoomed = zoomAt(camera, pointer, 1.3);
    expect(zoomed.zoom).toBeCloseTo(1.3);
    const after = toWorld(zoomed, pointer);
    expect(after.x).toBeCloseTo(before.x);
    expect(after.y).toBeCloseTo(before.y);
    expect(zoomAt(camera, pointer, 100).zoom).toBe(MAX_ZOOM);
    expect(zoomAt(camera, pointer, 0.001).zoom).toBe(MIN_ZOOM);
  });

  test("fit centres the hive and never enlarges past 100%", () => {
    const small = fit({ minX: -80, minY: -90, maxX: 80, maxY: 90 }, 1000, 800);
    expect(small.zoom).toBe(1);
    expect(toScreen(small, { x: 0, y: 0 })).toEqual({ x: 500, y: 400 });
    const large = fit({ minX: 0, minY: 0, maxX: 4000, maxY: 1000 }, 1000, 800);
    expect(large.zoom).toBe(MIN_ZOOM);
    const medium = fit({ minX: 0, minY: 0, maxX: 1840, maxY: 900 }, 1000, 800);
    expect(medium.zoom).toBeCloseTo(0.5);
  });

  test("the visible rectangle is the viewport in world units", () => {
    const view = visible({ x: -100, y: 0, zoom: 0.5 }, 400, 200);
    expect(view).toEqual({ minX: 200, minY: 0, maxX: 1000, maxY: 400 });
  });
});
