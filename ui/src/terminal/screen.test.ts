// Phase 7a review findings on the xterm.js screen (R2, R7), with xterm and its addons replaced
// by stand-ins: jsdom has no WebGL. Each stand-in records what the screen did with it.

import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

const xterm = vi.hoisted(() => ({
  /**
   * Whether the first `open` throws, as it does when the WebGL renderer it starts finds no WebGL;
   * a second `open` of the half-opened terminal does not start the renderer again, so it does not.
   */
  openThrows: false,
  opens: 0,
  webgl: [] as { lost: (() => void) | null; disposed: boolean }[],
}));

vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    cols = 80;
    rows = 24;
    loadAddon() {}
    open() {
      xterm.opens++;
      if (xterm.openThrows && xterm.opens === 1) throw new Error("WebGL2 is not supported");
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
  xterm.openThrows = false;
  xterm.opens = 0;
  xterm.webgl = [];
  Object.defineProperty(document, "fonts", { value: { load: async () => [] }, configurable: true });
});

afterEach(() => {
  document.body.replaceChildren();
});

describe("the xterm.js screen", () => {
  test("R2: a WebGL context lost while the screen shows is made again at once", async () => {
    const screen = await makeScreen(() => {});
    document.body.append(screen.element);
    expect(screen.show()).toBe(true);
    expect(xterm.webgl).toHaveLength(1);

    xterm.webgl[0]!.lost!();

    await vi.waitFor(() => expect(xterm.webgl).toHaveLength(2));
    expect(xterm.webgl[0]!.disposed).toBe(true);
  });

  test("R7: a screen whose WebGL failed as it opened keeps saying it cannot draw", async () => {
    xterm.openThrows = true;
    const screen = await makeScreen(() => {});
    document.body.append(screen.element);

    expect(screen.show()).toBe(false);
    expect(screen.show()).toBe(false);
    expect(xterm.opens).toBe(1);
  });
});
