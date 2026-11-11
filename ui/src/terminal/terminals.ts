// Each terminal's screen, a project's and one of its dock's tabs (item 233), kept outside React for
// the whole run: a view switch moves the
// screen's element out of the dock and back, so its scrollback stays and nothing is sent to the
// shell (pillar 2). A screen is made on first need, which loads xterm.js. Input goes to the shell
// one write at a time, the next carrying whatever was typed meanwhile, so keystrokes keep their
// order across commands. The shell is told the screen's size whenever the screen is fitted and the
// size differs from what it was last told (review R1).

import { ipc } from "../ipc";
import { useHive } from "../store";
import { matches, terminalKey } from "./shortcut";

/** What the dock needs of a terminal screen (xterm.js in the app, a fake in tests). */
export interface Screen {
  readonly element: HTMLElement;
  readonly cols: number;
  readonly rows: number;
  /**
   * Opens the terminal into its element (once, while the element is in the page) and starts its
   * renderer; false when this window cannot render it (no WebGL).
   */
  show(): boolean;
  /** Fits the terminal to its element; whether its size changed. */
  fit(): boolean;
  /** Prints `data`; `done` runs once the terminal has taken it in (and answered any query in it). */
  write(data: Uint8Array | string, done?: () => void): void;
  onData(handler: (data: string) => void): void;
  /** Sees each key event first; false keeps it from the terminal. */
  onKey(handler: (event: KeyboardEvent) => boolean): void;
  selection(): string;
  clearSelection(): void;
  focus(): void;
  refresh(): void;
  /** Lets the terminal go, its renderer and its WebGL context with it: a closed tab's (item 233). */
  dispose(): void;
}

export type ScreenMaker = (openLink: (url: string) => void) => Promise<Screen>;

export const NO_WEBGL = "This window cannot draw the terminal: it needs WebGL, which is turned off or not available.";

let maker: ScreenMaker = async (openLink) => (await import("./screen")).makeScreen(openLink, await ptyHost());

/**
 * What xterm.js is told of the pty it draws (its `windowsPty`, item 257): on Windows a terminal's
 * shell runs on a ConPTY (portable-pty), which redraws its screen itself when the dock is
 * resized; told so, xterm.js leaves rows a resize adds empty rather than drawing lines from the
 * scrollback into them, which ConPTY's redraw then drew again (the user's report, 2026-11-10).
 * Reflow is ConPTY's own from build 21376 on, which xterm.js reads from the build. Off Windows,
 * or with the build unknown, nothing.
 */
export function windowsPty(build: number | null): { backend: "conpty"; buildNumber: number } | undefined {
  return build === null ? undefined : { backend: "conpty", buildNumber: build };
}

let pty: Promise<ReturnType<typeof windowsPty>> | null = null;

/** The pty's word for xterm.js, asked once: a failure is no word (the terminal still draws). */
function ptyHost(): Promise<ReturnType<typeof windowsPty>> {
  pty ??= ipc()
    .windowsBuild()
    .then(windowsPty, () => undefined);
  return pty;
}

/** Swaps in another screen maker (tests: jsdom has no WebGL). */
export function setScreenMaker(next: ScreenMaker): void {
  maker = next;
}

type Instance = {
  project: string;
  tab: number;
  screen: Screen;
  /** Typed and not yet sent. */
  pending: string;
  sending: boolean;
  /** Ends when what was typed has gone. */
  drained: Promise<void>;
  /** The shell's output reaches this screen: it started the terminal or attached to it. */
  wired: boolean;
  /** The size the shell was last told, `colsxrows`; `null` when not known (after an attach). */
  told: string | null;
  /**
   * The screen's input is dropped while a replay is taken in: what the terminal answers to the
   * queries in old output (the shell's start-up cursor query) must not reach the shell (review
   * R3). What `input` types for the user is not.
   */
  muted: boolean;
};

const instances = new Map<string, Promise<Instance>>();

/** A screen's key: its tab, then its project, which may hold any character. */
const keyOf = (project: string, tab: number) => `${tab}:${project}`;

/** Forgets every screen (tests: each starts with none). */
export function forgetScreens(): void {
  instances.clear();
}

function instance(project: string, tab: number): Promise<Instance> {
  const key = keyOf(project, tab);
  let made = instances.get(key);
  if (!made) {
    // A link clicked in a terminal opens in the user's browser, as a transcript's does.
    made = maker((url) => useHive.getState().openLink(url)).then((screen) => {
      const inst: Instance = { project, tab, screen, pending: "", sending: false, drained: Promise.resolve(), wired: false, told: null, muted: false };
      screen.onData((data) => type(inst, data));
      screen.onKey((e) => keep(screen, e));
      return inst;
    });
    // A screen that failed to load is tried again the next time.
    made.catch(() => instances.delete(key));
    instances.set(key, made);
  }
  return made;
}

/**
 * Whether the terminal takes a key. The dock's key (Ctrl+` unless the settings page chose another,
 * Phase 7b.6) belongs to the window, which toggles the dock; Ctrl+C with text selected copies it;
 * Ctrl+V is left to the browser, whose paste the terminal takes. Esc belongs to what sits over the
 * whole window, the close dialog or an image, while one is up: a key the terminal takes never
 * reaches the window (xterm cancels it; 7b.3 re-review RR1).
 */
function keep(screen: Screen, e: KeyboardEvent): boolean {
  if (e.key === "Escape") {
    const over = useHive.getState();
    if (over.closeAsked || over.image) return false;
  }
  if (e.type === "keydown" && matches(e, terminalKey(useHive.getState().settings))) return false;
  if (e.type !== "keydown" || !e.ctrlKey || e.altKey) return true;
  const key = e.key.toLowerCase();
  if (key === "c" && !e.shiftKey && screen.selection()) {
    void navigator.clipboard?.writeText(screen.selection());
    // As Windows Terminal does, so the next Ctrl+C reaches the shell (review R5).
    screen.clearSelection();
    return false;
  }
  return key !== "v";
}

/**
 * Types `data` into the project's terminal, in order with what the screen typed. It is not the
 * screen's answer to old output, so a replay being taken in does not drop it (review F5).
 */
export async function input(project: string, tab: number, data: string): Promise<void> {
  queue(await instance(project, tab), data);
}

/**
 * The user's Run in terminal: as `input`, but core first clears a line left unsent at the prompt,
 * so a Run never runs on with it (item 152). Not for what must follow what is at the prompt.
 */
export async function run(project: string, tab: number, data: string): Promise<boolean> {
  const inst = await instance(project, tab);
  await inst.drained;
  try {
    await ipc().terminalRun(project, tab, data);
    return true;
  } catch {
    // The terminal has ended (the dock says so), as in `send`; the line was not typed.
    return false;
  }
}

/** What the screen typed: dropped while muted. */
function type(inst: Instance, data: string) {
  if (inst.muted) return;
  queue(inst, data);
}

function queue(inst: Instance, data: string) {
  inst.pending += data;
  if (!inst.sending) inst.drained = send(inst);
}

async function send(inst: Instance) {
  inst.sending = true;
  while (inst.pending) {
    const data = inst.pending;
    inst.pending = "";
    try {
      await ipc().terminalWrite(inst.project, inst.tab, data);
    } catch {
      // The terminal has ended (the dock says so); what was typed into it goes nowhere.
      inst.pending = "";
    }
  }
  inst.sending = false;
}

/**
 * Puts the project's screen in `host` and draws it; false when it cannot be drawn. Its output
 * reaches it once it is started or attached.
 */
export async function show(project: string, tab: number, host: HTMLElement): Promise<boolean> {
  const inst = await instance(project, tab);
  const { screen } = inst;
  if (screen.element.parentElement !== host) host.replaceChildren(screen.element);
  if (!screen.show()) return false;
  screen.fit();
  screen.refresh();
  await tell(inst);
  return true;
}

/** Tells a running shell the screen's size when it differs from what it was last told. */
async function tell(inst: Instance): Promise<void> {
  const { cols, rows } = inst.screen;
  const size = `${cols}x${rows}`;
  if (inst.told === size || useHive.getState().terminals[inst.project]?.[inst.tab]?.state.kind !== "running") return;
  inst.told = size;
  await ipc().terminalResize(inst.project, inst.tab, cols, rows);
}

/** Takes the terminal's screen out of `host`, if it is there. */
export function hide(project: string, tab: number, host: HTMLElement): void {
  void instances.get(keyOf(project, tab))?.then(({ screen }) => {
    if (screen.element.parentElement === host) screen.element.remove();
  });
}

/** Lets a closed tab's screen go, with its scrollback (item 233): the tab's number is never used again. */
export function forget(project: string, tab: number): void {
  const key = keyOf(project, tab);
  // Disposed, not only taken out of the page: each screen holds a WebGL context, of which the
  // browser keeps few (7b.23 review finding 1).
  void instances.get(key)?.then(({ screen }) => {
    screen.element.remove();
    screen.dispose();
  });
  instances.delete(key);
}

/** Starts the project's terminal in `cwd` at its screen's size; its output goes to the screen. */
export async function start(project: string, tab: number, shell: string | null, cwd: string): Promise<void> {
  const inst = await instance(project, tab);
  const wired = inst.wired;
  if (wired) inst.screen.write("\r\n");
  const { cols, rows } = inst.screen;
  // Set before the command answers: its terminal-state event can come first and show the
  // screen again (re-review RR3). A new shell's output is live, so nothing of an old replay
  // mutes what the screen answers it (RR5).
  inst.wired = true;
  inst.told = `${cols}x${rows}`;
  inst.muted = false;
  try {
    await ipc().terminalStart(project, tab, shell, cwd, cols, rows, (bytes) => inst.screen.write(bytes));
  } catch (e) {
    // Nothing started: an attach, or the size, is still to come (RR4).
    inst.wired = wired;
    inst.told = null;
    throw e;
  }
}

/**
 * Sends a running or ended terminal's output, from what core kept, to this page's screen:
 * after a reload, the shell's terminal outlives the page's screen.
 */
export async function attach(project: string, tab: number): Promise<void> {
  const inst = await instance(project, tab);
  if (inst.wired) return;
  inst.wired = true;
  // The replay comes first on the channel, before or after the command answers how long it is;
  // input stays muted until the terminal has taken in that many bytes.
  inst.muted = true;
  let received = 0;
  let taken = 0;
  let replay: number | null = null;
  const unmute = () => {
    if (replay !== null && taken >= replay) inst.muted = false;
  };
  try {
    replay = await ipc().terminalAttach(project, tab, (bytes) => {
      const end = (received += bytes.length);
      inst.screen.write(bytes, () => {
        taken = Math.max(taken, end);
        unmute();
      });
    });
    unmute();
  } catch (e) {
    // Tried again the next time the screen shows (review R10).
    inst.wired = false;
    inst.muted = false;
    throw e;
  }
}

/** Fits the screen to its host and tells the shell a new size. */
export async function fit(project: string, tab: number): Promise<void> {
  const made = instances.get(keyOf(project, tab));
  if (!made) return;
  const inst = await made;
  inst.screen.fit();
  await tell(inst);
}

export async function focus(project: string, tab: number): Promise<void> {
  (await instances.get(keyOf(project, tab)))?.screen.focus();
}
