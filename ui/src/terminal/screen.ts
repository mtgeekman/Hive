// xterm.js, loaded only when a terminal first shows (launch does not pay for it): this module
// is imported dynamically, with its CSS. WebGL renders the terminal. xterm's DOM renderer adds
// `<style>` elements, which Hive's CSP (`style-src 'self'`) refuses, so it is never used: a window
// without WebGL says so rather than draw unstyled, and a lost WebGL context is made again at once
// (spike at the Phase 7 open; reviews R2, R7, RR1).

import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { WebglAddon } from "@xterm/addon-webgl";
import { type IWindowsPty, Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import type { Screen } from "./terminals";

/** Hive's palette (spec Defaults, visual system) on the dark ground. */
const THEME = {
  background: "#0d1015",
  foreground: "#d5dbe4",
  cursor: "#f2b33d",
  cursorAccent: "#1d1505",
  selectionBackground: "#2b3a4d",
  black: "#1c232d",
  red: "#e98a73",
  green: "#7fb59a",
  yellow: "#f2b33d",
  blue: "#6ab7ff",
  magenta: "#c39ad6",
  cyan: "#6fc3c3",
  white: "#d5dbe4",
  brightBlack: "#5b6676",
  brightRed: "#f0a492",
  brightGreen: "#9fcdb4",
  brightYellow: "#ffc65a",
  brightBlue: "#9ccfff",
  brightMagenta: "#d7b6e6",
  brightCyan: "#93d8d8",
  brightWhite: "#e7eaef",
};

const FONT = '"IBM Plex Mono", ui-monospace, monospace';
const FONT_SIZE = 13;

/** Whether this window gives a canvas a WebGL2 context, which xterm's WebGL renderer needs. */
function webgl2(): boolean {
  const context = document.createElement("canvas").getContext("webgl2");
  context?.getExtension("WEBGL_lose_context")?.loseContext();
  return context !== null;
}

export async function makeScreen(openLink: (url: string) => void, pty?: IWindowsPty): Promise<Screen> {
  // xterm measures its cells when it opens: the bundled face must be ready by then.
  await document.fonts.load(`${FONT_SIZE}px "IBM Plex Mono"`);
  const term = new Terminal({
    fontFamily: FONT,
    fontSize: FONT_SIZE,
    theme: THEME,
    scrollback: 5000,
    cursorBlink: true,
    allowProposedApi: false,
    // The ConPTY the shell runs on, so a resize does not draw lines twice (item 257).
    ...(pty ? { windowsPty: pty } : {}),
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.loadAddon(new WebLinksAddon((_event, uri) => openLink(uri)));
  const element = document.createElement("div");
  element.className = "terminal-screen";
  let opened = false;
  /** The WebGL renderer cannot draw this screen: no WebGL2, or it did not start as xterm opened. */
  let failed = !webgl2();
  let gl: WebglAddon | null = null;

  /** Starts the WebGL renderer; false when it cannot start. */
  function render(): boolean {
    const addon = new WebglAddon();
    try {
      addon.onContextLoss(() => {
        addon.dispose();
        gl = null;
        // Without it xterm draws with its DOM renderer, which the CSP leaves unstyled: a screen in
        // view gets a new context at once, not at its next show (review R2).
        setTimeout(() => {
          if (gl === null && element.isConnected) render();
        }, 0);
      });
      term.loadAddon(addon);
      gl = addon;
      return true;
    } catch {
      // xterm keeps an addon that failed to start; let it go (re-review RR2). A screen whose
      // context could not be made again says so at its next show, which tries again.
      addon.dispose();
      return false;
    }
  }

  // Loaded before the terminal opens, WebGL draws from the start, so xterm never makes its DOM
  // renderer, whose two `<style>` elements the CSP would refuse (the addon starts when xterm
  // opens). The scrollbar's theme `<style>` is refused all the same; terminal.css carries it.
  if (!failed) render();

  return {
    element,
    get cols() {
      return term.cols;
    },
    get rows() {
      return term.rows;
    },
    show() {
      if (failed) return false;
      if (!opened) {
        term.open(element);
        opened = true;
        // xterm 6 catches an addon failing as the terminal opens, so nothing throws when the
        // renderer does not start: it draws on a canvas of its own, and without one the terminal
        // is on the unstyled DOM renderer (re-review RR1; review R7 assumed a throw).
        if (element.querySelector("canvas") === null) {
          failed = true;
          gl?.dispose();
          gl = null;
          return false;
        }
      }
      return gl !== null || render();
    },
    fit() {
      const before = `${term.cols}x${term.rows}`;
      fit.fit();
      return `${term.cols}x${term.rows}` !== before;
    },
    write: (data, done) => term.write(data, done),
    onData: (handler) => {
      term.onData(handler);
    },
    onKey: (handler) => term.attachCustomKeyEventHandler(handler),
    selection: () => term.getSelection(),
    clearSelection: () => term.clearSelection(),
    focus: () => term.focus(),
    refresh: () => term.refresh(0, term.rows - 1),
    // Its addons too: the WebGL renderer's context goes with it (7b.23 review finding 1).
    dispose: () => term.dispose(),
  };
}
