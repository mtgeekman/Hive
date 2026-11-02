// The terminal dock under the chat and the Focus view (decided at the Phase 7 open): the terminal
// of the project in view. Closed, it is a bar; open, a resizable panel. Switching view or project
// moves the screen out and starts nothing (pillar 2): a terminal starts only on Start, Restart,
// the dock's key (Ctrl+` unless the settings page chose another) when the project has none, or a
// command's Run in terminal (Phase 7b.7) when none runs.

import { useCallback, useEffect, useRef, useState } from "react";
import { Tip } from "../chrome/Tip";
import type { TerminalInfo } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { DOCK_MIN, projectFolder, projectName, useHive } from "../store";
import { keyLabel, terminalKey } from "./shortcut";
import { attach, fit, focus, hide, NO_WEBGL, run as runLine, show, start } from "./terminals";
import "./terminal.css";

function stateLabel(info: TerminalInfo | undefined): string {
  if (!info) return "not started";
  if (info.state.kind === "running") return "running";
  return info.state.code === null ? "ended" : `ended, exit code ${info.state.code}`;
}

/** Starts the project's terminal in `host` and gives it the keys; why it could not, or null. */
async function launch(project: string, cwd: string, host: HTMLElement): Promise<string | null> {
  try {
    if (!(await show(project, host))) return NO_WEBGL;
    await start(project, cwd);
    await focus(project);
    return null;
  } catch (e) {
    return errorText(e);
  }
}

export function TerminalDock({ project }: { project: string }) {
  const info = useHive((s) => s.terminals[project]);
  const open = useHive((s) => s.dockOpen);
  const height = useHive((s) => s.dockHeight);
  const asked = useHive((s) => s.terminalAsked);
  const cwd = useHive((s) => projectFolder(s, project));
  const name = useHive((s) => projectName(s, project));
  const setDockOpen = useHive((s) => s.setDockOpen);
  const setDockHeight = useHive((s) => s.setDockHeight);
  const endTerminal = useHive((s) => s.endTerminal);
  const dockKey = useHive((s) => terminalKey(s.settings));
  const host = useRef<HTMLDivElement>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const exists = info !== undefined;
  const running = info?.state.kind === "running";

  // The project's screen shows while the dock is open and the project has a terminal; one made
  // before this page loaded (a reload) is attached to, never started again.
  useEffect(() => {
    const el = host.current;
    if (!open || !exists || !el) return;
    let gone = false;
    void show(project, el)
      .then(async (drawn) => {
        if (gone) return;
        setProblem(drawn ? null : NO_WEBGL);
        await attach(project);
      })
      .catch((e: unknown) => !gone && setProblem(errorText(e)));
    return () => {
      gone = true;
      hide(project, el);
    };
  }, [open, exists, project]);

  /**
   * Starts the project's terminal; what went wrong, or null. A start refused because another
   * start of this terminal won is no problem: core says whether one runs (re-review RR1), and
   * nothing is said over the shell that won (third round T3). A screen that cannot be drawn is a
   * problem whatever runs.
   */
  const begin = useCallback(async () => {
    const el = host.current;
    if (cwd === null || !el) return null;
    let problem = await launch(project, cwd, el);
    if (problem !== null && problem !== NO_WEBGL) {
      const runs = await ipc()
        .terminals()
        .then((all) => all.some((t) => t.project === project && t.state.kind === "running"))
        .catch(() => false);
      if (runs) problem = null;
    }
    setProblem(problem);
    return problem;
  }, [project, cwd]);

  // The dock's key opened the dock: start the project's terminal if none runs, and give it the keys.
  const handled = useRef(asked);
  useEffect(() => {
    if (asked === handled.current) return;
    handled.current = asked;
    if (!open) return;
    if (running) void focus(project);
    else if (!exists && cwd !== null) void begin();
  }, [asked, open, running, exists, cwd, project, begin]);

  // Run in terminal (Phase 7b.7, item 44): the dock is open; the project's terminal starts if none
  // runs, once per run, and the command is typed once the shell runs, as the keyboard types. The
  // run is read from the store as it is now, not as this render saw it: strict mode runs an effect
  // twice on the same render, and a dock shown again must not start or type the run again.
  const run = useHive((s) => (s.terminalRun?.project === project ? s.terminalRun : null));
  const runStarted = useHive((s) => s.runStarted);
  const runDone = useHive((s) => s.runDone);
  const runFailed = useHive((s) => s.runFailed);
  useEffect(() => {
    const now = useHive.getState().terminalRun;
    if (run === null || now === null || now.project !== project || !open) return;
    if (!running) {
      if (!now.started && cwd !== null) {
        runStarted(now.serial);
        // A shell that did not start drops the run: one started later is not typed it (review F4).
        // One that lost to another start of this terminal is no problem, and the run waits for
        // the shell that won (begin).
        const serial = now.serial;
        void begin().then((problem) => problem !== null && runFailed(serial));
      }
      return;
    }
    runDone(now.serial);
    void runLine(project, now.data).then(() => focus(project));
  }, [run, open, running, cwd, project, begin, runStarted, runDone, runFailed]);

  // The shell's size follows the dock's.
  useEffect(() => {
    const el = host.current;
    if (!open || !exists || !el || typeof ResizeObserver === "undefined") return;
    let frame = 0;
    const observer = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        fit(project).catch((e: unknown) => setProblem(errorText(e)));
      });
    });
    observer.observe(el);
    return () => {
      cancelAnimationFrame(frame);
      observer.disconnect();
    };
  }, [open, exists, running, project]);

  const onResizeStart = (e: React.PointerEvent<HTMLDivElement>) => {
    const startY = e.clientY;
    const startHeight = height;
    const handle = e.currentTarget;
    handle.setPointerCapture(e.pointerId);
    const onMove = (m: PointerEvent) => {
      const most = Math.max(DOCK_MIN, window.innerHeight * 0.75);
      setDockHeight(Math.min(most, startHeight + (startY - m.clientY)));
    };
    const onUp = () => {
      handle.removeEventListener("pointermove", onMove);
      handle.removeEventListener("pointerup", onUp);
      handle.removeEventListener("lostpointercapture", onUp);
    };
    handle.addEventListener("pointermove", onMove);
    handle.addEventListener("pointerup", onUp);
    handle.addEventListener("lostpointercapture", onUp);
  };

  const state = stateLabel(info);

  return (
    <section
      className={`terminal-dock${open ? " open" : ""}`}
      aria-label="Terminal"
      style={open ? { height } : undefined}
    >
      {open && (
        <div
          className="terminal-resize"
          role="separator"
          aria-orientation="horizontal"
          aria-label="Resize the terminal"
          onPointerDown={onResizeStart}
        />
      )}
      <header className="terminal-bar">
        <Tip text={`Show or hide the terminal (${keyLabel(dockKey)})`}>
          <button type="button" className="terminal-toggle" aria-expanded={open} onClick={() => setDockOpen(!open)}>
            <span className={`terminal-dot ${running ? "running" : exists ? "ended" : "none"}`} aria-hidden="true" />
            Terminal
          </button>
        </Tip>
        <span className="terminal-where">
          {name}
          {info && <span className="terminal-shell"> · {info.shell}</span>}
          <span className="terminal-state"> · {state}</span>
        </span>
        <span className="terminal-actions">
          {open && exists && !running && cwd !== null && (
            <Tip text="Start a new shell">
              <button type="button" className="button" onClick={() => void begin()}>
                Restart
              </button>
            </Tip>
          )}
          {open && running && (
            <Tip text="End the terminal's shell">
              <button type="button" className="button" onClick={() => endTerminal(project)}>
                End
              </button>
            </Tip>
          )}
          {open && (
            <Tip text="Hide the dock; the terminal keeps running">
              <button type="button" className="button" onClick={() => setDockOpen(false)}>
                Hide
              </button>
            </Tip>
          )}
        </span>
      </header>
      {open && (
        <div className="terminal-body">
          {/* Always laid out, so a screen opened into it measures the dock's size. */}
          <div className="terminal-host" ref={host} />
          {problem && (
            <p className="terminal-problem" role="alert">
              {problem}
            </p>
          )}
          {!exists && (
            <div className="terminal-empty">
              {cwd === null ? (
                <p>Hive does not know this project's folder, so it cannot open a terminal there.</p>
              ) : (
                <>
                  <p>
                    A terminal in <code>{cwd}</code>. It runs until you end it or close Hive.
                  </p>
                  <button type="button" className="button accent" onClick={begin}>
                    Start terminal
                  </button>
                </>
              )}
            </div>
          )}
        </div>
      )}
    </section>
  );
}
