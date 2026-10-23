// Phase 7a review findings on the xterm.js screen (R2, R7, and the re-review's RR1 and RR2), with
// xterm and its addons replaced by stand-ins that behave as xterm 6.0.0 does (jsdom has no
// WebGL): an addon loaded before `open` starts as xterm opens, and xterm catches it failing there
// (`try{this._onWillOpen.fire(this.element)}catch{}`), so `open` never throws; an addon loaded
// after `open` starts at once, and its failure reaches the caller. The WebGL renderer draws on a
// canvas of its own; whether WebGL2 exists is the canvas's `getContext("webgl2")`.

import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

const xterm = vi.hoisted(() => ({
  /** Whether a canvas gets a WebGL2 context. */
  webgl2: true,
  /** Whether the WebGL renderer fails to start though WebGL2 exists (a lost GPU, a blocked page). */
  startFails: false,
  opens: 0,
  webgl: [] as { lost: (() => void) | null; disposed: boolean }[],
}));

vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    cols = 80;
    rows = 24;
    element: HTMLElement | null = null;
    waiting: { activate(term: unknown): void }[] = [];
    loadAddon(addon: { activate?(term: unknown): void }) {
      if (!addon.activate) return;
      if (this.element) addon.activate(this);
      else this.waiting.push(addon as { activate(term: unknown): void });
    }
    open(parent: HTMLElement) {
      xterm.opens++;
      this.element = document.createElement("div");
      parent.append(this.element);
      for (const addon of this.waiting) {
        try {
          addon.activate(this);
        } catch {
          // As xterm 6 does: an addon failing as the terminal opens does not stop it opening.
        }
      }
    }
    write() {}
    onData() {}
    attachCustomKeyEventHandler() {}
    getSelection() {
      return "";
    }
    clearSelection() {}
    focus() {}
    refresh() {}
  },
}));
vi.mock("@xterm/addon-webgl", () => ({
  WebglAddon: class {
    record = { lost: null as (() => void) | null, disposed: false };
    constructor() {
      xterm.webgl.push(this.record);
    }
    activate(term: { element: HTMLElement }) {
      if (!xterm.webgl2 || xterm.startFails) throw new Error("WebGL2 not supported");
      term.element.append(document.createElement("canvas"));
    }
    onContextLoss(handler: () => void) {
      this.record.lost = handler;
    }
    dispose() {
      this.record.disposed = true;
    }
  },
}));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: class { fit() {} } }));
vi.mock("@xterm/addon-web-links", () => ({ WebLinksAddon: class {} }));

import { makeScreen } from "./screen";

beforeEach(() => {
  xterm.webgl2 = true;
  xterm.startFails = false;
  xterm.opens = 0;
  xterm.webgl = [];
  Object.defineProperty(document, "fonts", { value: { load: async () => [] }, configurable: true });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(
    (kind: string) =>
      (kind === "webgl2" && xterm.webgl2 ? ({ getExtension: () => null } as unknown as RenderingContext) : null) as never,
  );
});

afterEach(() => {
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

async function shown() {
  const screen = await makeScreen(() => {});
  document.body.append(screen.element);
  return screen;
}

describe("the xterm.js screen", () => {
  test("R2: a WebGL context lost while the screen shows is made again at once", async () => {
    const screen = await shown();
    expect(screen.show()).toBe(true);
    expect(xterm.webgl).toHaveLength(1);

    xterm.webgl[0]!.lost!();

    await vi.waitFor(() => expect(xterm.webgl).toHaveLength(2));
    expect(xterm.webgl[0]!.disposed).toBe(true);
  });

  test("RR2: a renderer that fails to come back is let go, and the next show says so", async () => {
    const screen = await shown();
    expect(screen.show()).toBe(true);
    xterm.startFails = true;

    xterm.webgl[0]!.lost!();

    await vi.waitFor(() => expect(xterm.webgl).toHaveLength(2));
    expect(xterm.webgl[1]!.disposed).toBe(true);
    expect(screen.show()).toBe(false);
  });

  test("R7, RR1: without WebGL2 the screen says it cannot draw, every time it shows", async () => {
    xterm.webgl2 = false;
    const screen = await shown();

    expect(screen.show()).toBe(false);
    expect(screen.show()).toBe(false);
    // Known before opening, so xterm is never opened onto its unstyled DOM renderer.
    expect(xterm.opens).toBe(0);
  });

  test("RR1: a WebGL renderer that did not start as xterm opened is caught, though nothing threw", async () => {
    xterm.startFails = true;
    const screen = await shown();

    expect(screen.show()).toBe(false);
    expect(xterm.opens).toBe(1);
  });
});
