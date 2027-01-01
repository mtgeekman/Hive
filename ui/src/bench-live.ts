// The bench mode's live scenario (`cargo xtask live-bench`): the scripted run of the real app
// that the chat verifier names (decided at the Phase 5 open). Against fake-claude and a scratch
// Claude root, it drives two new sessions through the real window: one streams a long reply,
// which Esc stops before another message goes through; the other asks for a permission, which a
// click on Allow once answers. Then (Phase 7) the project's terminal: Ctrl+` starts the real shell
// in the project's folder, a pasted command prints thousands of lines into the screen, and End
// ends it. It reports the frame times while the reply streams and while the terminal prints,
// whether each step happened, any notice the sessions or the window showed, and anything the
// page's CSP refused (xterm.js must draw without the inline styles the CSP forbids; its
// scrollbar's theme style is counted apart).

import { invoke } from "@tauri-apps/api/core";
import { onTheirWay, unlanded } from "./chat/live";
import { useHive } from "./store";
import { input, type Screen, setScreenMaker } from "./terminal/terminals";

/** Prints 4,000 lines, then a word the typed line itself does not hold. */
const PRINT = '1..4000 | ForEach-Object { "hive line $_" }; "hive-" + "done"';

const STEP_MS = 20_000;

function frame(): Promise<number> {
  return new Promise((resolve) => requestAnimationFrame(resolve));
}

/** Resolves true on the first frame `ready` holds, or false after `ms`. */
async function untilFrame(ready: () => boolean, ms = STEP_MS): Promise<boolean> {
  const end = performance.now() + ms;
  while (!ready()) {
    if (performance.now() > end) return false;
    await frame();
  }
  return true;
}

function viewed(): string {
  const view = useHive.getState().view;
  return view.kind === "session" ? view.session : "";
}

/** Whether nothing of the session's last turn is still waiting for its line. */
function settled(session: string): boolean {
  const s = useHive.getState();
  const items = s.sessions[session]?.items ?? [];
  return (
    items.length > 0 &&
    onTheirWay(s.live[session], items, s.sessions[session]?.sentBefore).length === 0 &&
    unlanded(s.overlays[session], items).length === 0 &&
    s.live[session]?.turn.kind === "idle"
  );
}

function replyText(session: string): string {
  const items = useHive.getState().sessions[session]?.items ?? [];
  return items
    .flatMap((item) => (item.body.kind === "reply" ? item.body.blocks : []))
    .map((block) => (block.kind === "text" ? block.text : ""))
    .join(" ");
}

/** Frame times from now until `stop` resolves. */
function timeFrames(stop: Promise<unknown>): Promise<number[]> {
  const frames: number[] = [];
  let watching = true;
  void stop.finally(() => (watching = false));
  return (async () => {
    let last = await frame();
    while (watching) {
      const now = await frame();
      frames.push(now - last);
      last = now;
    }
    return frames;
  })();
}

/** The real xterm.js screen, with what it is given to print kept for the script to read. */
function recording(into: { printed: string }): void {
  const decoder = new TextDecoder();
  setScreenMaker(async (openLink) => {
    const real = await (await import("./terminal/screen")).makeScreen(openLink);
    const screen: Screen = {
      element: real.element,
      get cols() {
        return real.cols;
      },
      get rows() {
        return real.rows;
      },
      show: () => real.show(),
      fit: () => real.fit(),
      write: (data, done) => {
        into.printed += typeof data === "string" ? data : decoder.decode(data, { stream: true });
        real.write(data, done);
      },
      onData: (handler) => real.onData(handler),
      onKey: (handler) => real.onKey(handler),
      selection: () => real.selection(),
      clearSelection: () => real.clearSelection(),
      focus: () => real.focus(),
      refresh: () => real.refresh(),
      dispose: () => real.dispose(),
    };
    return screen;
  });
}

export async function runLive(): Promise<void> {
  const store = useHive;
  const tile = store.getState().overview!.tiles[0]!;
  const cwd = tile.path ?? "";
  const result: Record<string, unknown> = { event: "live" };
  // xterm.js themes its scrollbar with a `<style>` element, which the CSP refuses (terminal.css
  // carries those colours); that one is counted apart. Anything else refused is a problem.
  const refused: string[] = [];
  let scrollbarStyles = 0;
  document.addEventListener("securitypolicyviolation", (e) => {
    const style = e.target instanceof HTMLStyleElement ? e.target.textContent ?? "" : null;
    if (style?.startsWith(".xterm .xterm-scrollable-element > .scrollbar")) scrollbarStyles++;
    else refused.push(`${e.violatedDirective} ${e.blockedURI || "inline"}${style ? `: ${style.slice(0, 60)}` : ""}`);
  });

  // A: a long reply streams; Esc in the window stops it; the next message goes through.
  store.getState().newSession(tile.key, cwd);
  const a = viewed();
  await frame();
  const frames: number[] = [];
  let watching = true;
  void (async () => {
    let last = await frame();
    while (watching) {
      const now = await frame();
      frames.push(now - last);
      last = now;
    }
  })();
  result.sentA = await store.getState().send(a, "Write the numbers from 1 to 400.", []);
  result.streamed = await untilFrame(() => (store.getState().overlays[a]?.blocks[0]?.text.length ?? 0) > 40);
  // Let it stream a while, then stop it the way the user would.
  await new Promise((resolve) => setTimeout(resolve, 600));
  watching = false;
  result.frameMs = frames;
  window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
  result.stopped = await untilFrame(
    () =>
      settled(a) &&
      (store.getState().sessions[a]?.items ?? []).some((i) => i.body.kind === "notice" && i.body.subtype === "interrupt"),
  );
  result.stayedInChat = store.getState().view.kind === "session";
  result.sentAfter = await store.getState().send(a, "Reply with exactly: after", []);
  result.after = await untilFrame(() => settled(a) && replyText(a).includes("after"));

  // B: a permission card, answered with a click.
  store.getState().newSession(tile.key, cwd);
  const b = viewed();
  await frame();
  result.sentB = await store.getState().send(b, "Use the Bash tool to run: touch hive-probe-allow.txt", []);
  result.cardShown = await untilFrame(() => document.querySelector(".permission-card") !== null);
  const allow = [...document.querySelectorAll<HTMLButtonElement>(".permission-card button")].find(
    (button) => button.textContent === "Allow once",
  );
  allow?.click();
  result.answered = await untilFrame(
    () => settled(b) && document.querySelector(".permission-card") === null && replyText(b).includes("done"),
  );
  result.decision = store.getState().live[b]?.decisions[0]?.choice ?? null;

  // C: the project's terminal. Ctrl+` opens the dock and starts the shell; once its start-up
  // output settles, a command is pasted into the screen (xterm hands a paste on as input) and
  // Enter sent; the frames are timed until its last line is printed; End ends it.
  const out = { printed: "" };
  recording(out);
  window.dispatchEvent(new KeyboardEvent("keydown", { key: "`", code: "Backquote", ctrlKey: true }));
  result.terminalStarted = await untilFrame(() => store.getState().terminals[tile.key]?.[0]?.state.kind === "running");
  result.terminalDrawn = await untilFrame(() => document.querySelector(".terminal-screen canvas") !== null);
  let seen = -1;
  await untilFrame(() => {
    const settled = out.printed.length > 0 && out.printed.length === seen;
    seen = out.printed.length;
    return settled;
  });
  const textarea = document.querySelector<HTMLTextAreaElement>(".terminal-screen textarea");
  const paste = new DataTransfer();
  paste.setData("text/plain", PRINT);
  textarea?.dispatchEvent(new ClipboardEvent("paste", { clipboardData: paste, bubbles: true, cancelable: true }));
  const printedDone = untilFrame(() => out.printed.includes("hive-done"));
  const terminalFrames = timeFrames(printedDone);
  await new Promise((resolve) => setTimeout(resolve, 200));
  // Through the screen's input queue, so Enter follows the pasted command (review R12).
  await input(tile.key, 0, "\r");
  result.terminalPrinted = await printedDone;
  result.terminalFrameMs = await terminalFrames;
  store.getState().endTerminal(tile.key, 0);
  result.terminalEnded = await untilFrame(() => store.getState().terminals[tile.key]?.[0]?.state.kind === "exited");
  result.refused = refused;
  result.scrollbarStyles = scrollbarStyles;

  const s = store.getState();
  result.notices = [s.live[a]?.notice, s.live[b]?.notice, s.error, s.sessions[a]?.error, s.sessions[b]?.error].filter(
    (n): n is string => typeof n === "string" && n.length > 0,
  );
  await invoke("bench_line", { line: result, last: true });
}
