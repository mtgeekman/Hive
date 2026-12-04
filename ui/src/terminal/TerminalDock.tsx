// The terminal dock under the chat and the Focus view (decided at the Phase 7 open): the terminal
// of the project in view. Closed, it is a bar; open, a resizable panel. Switching view or project
// moves the screen out and starts nothing (pillar 2): a terminal starts only on Start, Restart,
// the dock's key (Ctrl+` unless the settings page chose another) when the project has none, or a
// command's Run in terminal (Phase 7b.7) when none runs. A project's dock holds tabs, each a shell
// of its own (item 233, decided 2026-11-06): a Run goes to the tab shown, at most eight, none kept
// across a restart, and closing one asks first only while its shell runs a command. A tab runs a
// shell of the user's choice (item 243, decided 2026-11-07): + opens one in the default the
// Settings page sets, the arrow beside it in any shell found, and each tab shows its shell's short
// name in that shell's colour.

import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Tip } from "../chrome/Tip";
import type { TerminalInfo } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { DOCK_MIN, projectFolder, projectName, shellOfTab, shellShort, shellToStart, TERM_TABS_MAX, termTabsOf, useHive } from "../store";
import { GitSummary } from "./GitPane";
import { keyLabel, terminalKey } from "./shortcut";
import { attach, fit, focus, forget, hide, NO_WEBGL, run as runLine, show, start } from "./terminals";
import "./terminal.css";

function stateLabel(info: TerminalInfo | undefined): string {
  if (!info) return "not started";
  if (info.state.kind === "running") return "running";
  return info.state.code === null ? "ended" : `ended, exit code ${info.state.code}`;
}

/** Starts one of the project's terminals in `host` and gives it the keys; why it could not, or null. */
async function launch(project: string, tab: number, shell: string | null, cwd: string, host: HTMLElement): Promise<string | null> {
  try {
    if (!(await show(project, tab, host))) return NO_WEBGL;
    await start(project, tab, shell, cwd);
    await focus(project, tab);
    return null;
  } catch (e) {
    return errorText(e);
  }
}

/**
 * The arrow beside +: a menu of the shells found, each opening a new tab in it (item 243). Esc
 * closes it before anything under it sees the key, as the Commands quick menu does.
 */
function ShellMenu({ project }: { project: string }) {
  const shells = useHive((s) => s.shells);
  const addTermTab = useHive((s) => s.addTermTab);
  const setQuickMenu = useHive((s) => s.setQuickMenu);
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLSpanElement>(null);
  const arrow = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    setQuickMenu(open);
    if (!open) return;
    box.current?.querySelector<HTMLButtonElement>("[role=menuitem]")?.focus();
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      // Taken: App's Esc, which would stop a turn or leave the session, passes a prevented key by.
      e.preventDefault();
      setOpen(false);
      arrow.current?.focus();
    };
    const away = (e: PointerEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    window.addEventListener("keydown", key, true);
    window.addEventListener("pointerdown", away, true);
    return () => {
      window.removeEventListener("keydown", key, true);
      window.removeEventListener("pointerdown", away, true);
      setQuickMenu(false);
    };
  }, [open, setQuickMenu]);
  const move = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const items = [...(box.current?.querySelectorAll<HTMLButtonElement>("[role=menuitem]") ?? [])];
    const i = items.indexOf(document.activeElement as HTMLButtonElement);
    items[(i + (e.key === "ArrowDown" ? 1 : items.length - 1)) % items.length]?.focus();
    e.preventDefault();
  };
  return (
    <span className="shell-menu" ref={box}>
      <Tip text="A new terminal in another shell">
        <button ref={arrow} type="button" className="terminal-tab-add split-arrow" aria-label="New terminal in a shell" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
          ▾
        </button>
      </Tip>
      {open && (
        <div className="shell-menu-list" role="menu" aria-label="Shells" onKeyDown={move}>
          {shells.map((s) => (
            <button
              key={s.id}
              type="button"
              role="menuitem"
              className={`shell-${s.id}`}
              onClick={() => {
                setOpen(false);
                addTermTab(project, s.id);
              }}
            >
              {s.label}
            </button>
          ))}
          <button
            type="button"
            role="menuitem"
            className="shell-menu-settings"
            onClick={() => {
              setOpen(false);
              useHive.getState().openSettingsAt("terminal");
            }}
          >
            Default shell…
          </button>
        </div>
      )}
    </span>
  );
}

/** How long the dock's size holds still before the screen and the shell take it (7b.45). */
const RESIZE_SETTLE_MS = 150;

export function TerminalDock({ project }: { project: string }) {
  const tabs = useHive((s) => termTabsOf(s, project));
  const tab = tabs.shown;
  const open = useHive((s) => s.dockOpen);
  const info = useHive((s) => s.terminals[project]?.[tab]);
  const terminals = useHive((s) => s.terminals[project]);
  const addTermTab = useHive((s) => s.addTermTab);
  const showTermTab = useHive((s) => s.showTermTab);
  const closeTermTab = useHive((s) => s.closeTermTab);
  const shells = useHive((s) => s.shells);
  // What a tab's shell reads: its tabs and terminals (above), the shells found and the default.
  useHive((s) => s.settings?.defaultShell);
  const tabShell = (t: number) => shellOfTab(useHive.getState(), project, t);
  // The tab whose close waits for the user's word: its shell runs a command. Asked only while that
  // tab is still in the strip (7b.23 review finding 10).
  const [closing, setClosing] = useState<number | null>(null);
  // Hiding the dock lets an unanswered question go; × asks again (the user's word, 7b.23 close).
  if (!open && closing !== null) setClosing(null);
  const asking = closing !== null && tabs.tabs.includes(closing) ? closing : null;
  // Esc dismisses the question before anything under it sees the key: a turn stops only when
  // nothing is open (7b.23 review finding 2). What sits over the question takes it first, and a
  // hidden dock's question takes none (re-review RR2). A layout effect, so the listener is there
  // as the question shows: the question comes after core's answer, not the click, so a passive
  // effect ran a moment later, and an Esc in between went to App and left the session (CI's
  // check:windows, 2026-11-09).
  useLayoutEffect(() => {
    if (asking === null || !open) return;
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      const over = useHive.getState();
      // What sits over the window takes Esc first; a pane beside the chat does not sit over the dock.
      if (over.closeAsked || over.image || over.settingsOpen || over.paletteOpen || over.linkMenu || over.projectDialog || over.handoff || over.contextList || over.cleanup || over.commandsOpen || over.quickMenu || over.linkCard) return;
      e.stopPropagation();
      setClosing(null);
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [asking, open]);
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

  // The shown tab's screen shows while the dock is open and the tab has a terminal; one made
  // before this page loaded (a reload) is attached to, never started again.
  useEffect(() => {
    const el = host.current;
    if (!open || !exists || !el) return;
    let gone = false;
    void show(project, tab, el)
      .then(async (drawn) => {
        if (gone) return;
        setProblem(drawn ? null : NO_WEBGL);
        await attach(project, tab);
      })
      .catch((e: unknown) => !gone && setProblem(errorText(e)));
    return () => {
      gone = true;
      hide(project, tab, el);
    };
  }, [open, exists, project, tab]);

  /**
   * Starts the project's terminal; what went wrong, or null. A start refused because another
   * start of this terminal won is no problem: core says whether one runs (re-review RR1), and
   * nothing is said over the shell that won (third round T3). A screen that cannot be drawn is a
   * problem whatever runs.
   */
  const begin = useCallback(async () => {
    const el = host.current;
    if (cwd === null || !el) return null;
    let problem = await launch(project, tab, shellToStart(useHive.getState(), project, tab), cwd, el);
    if (problem !== null && problem !== NO_WEBGL) {
      const runs = await ipc()
        .terminals()
        .then((all) => all.some((t) => t.project === project && t.tab === tab && t.state.kind === "running"))
        .catch(() => false);
      if (runs) problem = null;
    }
    setProblem(problem);
    return problem;
  }, [project, tab, cwd]);

  // The dock's key opened the dock: start the project's terminal if none runs, and give it the keys.
  const handled = useRef(asked);
  useEffect(() => {
    if (asked === handled.current) return;
    handled.current = asked;
    if (!open) return;
    if (running) void focus(project, tab);
    else if (!exists && cwd !== null) void begin();
  }, [asked, open, running, exists, cwd, project, tab, begin]);

  // Run in terminal (Phase 7b.7, item 44): the dock is open; the project's terminal starts if none
  // runs, once per run, and the command is typed once the shell runs, as the keyboard types. The
  // run is read from the store as it is now, not as this render saw it: strict mode runs an effect
  // twice on the same render, and a dock shown again must not start or type the run again.
  const run = useHive((s) => (s.terminalRun?.project === project && s.terminalRun.tab === tab ? s.terminalRun : null));
  const runStarted = useHive((s) => s.runStarted);
  const runDone = useHive((s) => s.runDone);
  const runFailed = useHive((s) => s.runFailed);
  const untype = useHive((s) => s.untype);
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
    const card = now.card;
    void runLine(project, tab, now.data).then((typed) => {
      // A card whose line did not go gets its Run back (item 249).
      if (!typed && card !== undefined) untype(card);
      return focus(project, tab);
    });
  }, [run, open, running, cwd, project, tab, begin, runStarted, runDone, runFailed, untype]);

  // The screen's size, and the shell's, follow the dock's once its resizing has settled (7b.45,
  // t548): ConPTY repaints its whole screen for each size the shell is told, and one landing
  // after the screen had taken the next size, as a drag's sizes did at every frame, left its
  // lines in the scrollback again.
  useEffect(() => {
    const el = host.current;
    if (!open || !exists || !el || typeof ResizeObserver === "undefined") return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const observer = new ResizeObserver(() => {
      clearTimeout(timer);
      timer = setTimeout(() => {
        fit(project, tab).catch((e: unknown) => setProblem(errorText(e)));
      }, RESIZE_SETTLE_MS);
    });
    observer.observe(el);
    return () => {
      clearTimeout(timer);
      observer.disconnect();
    };
  }, [open, exists, running, project, tab]);

  /** Closes tab `t`, asking first while its shell runs a command (one that cannot be read counts). */
  const close = async (t: number, asked = false) => {
    if (!asked && terminals?.[t]?.state.kind === "running") {
      const busy = await ipc()
        .terminalBusy(project, t)
        .catch(() => true);
      if (busy) {
        setClosing(t);
        return;
      }
    }
    setClosing(null);
    await closeTermTab(project, t);
    if (!termTabsOf(useHive.getState(), project).tabs.includes(t)) forget(project, t);
  };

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
      {/* Folded, the whole bar opens the dock (the user's ask, 2026-11-11); the Terminal button stays
          its keyboard way in. */}
      <header className={`terminal-bar${open ? "" : " folded"}`} onClick={open ? undefined : () => setDockOpen(true)}>
        <Tip text={`Show or hide the terminal (${keyLabel(dockKey)})`}>
          <button type="button" className="terminal-toggle" aria-expanded={open} onClick={() => setDockOpen(!open)}>
            <span className={`terminal-dot ${running ? "running" : exists ? "ended" : "none"}`} aria-hidden="true" />
            Terminal
          </button>
        </Tip>
        {open && (
          <span className="terminal-tabs" role="tablist" aria-label="Terminals">
            {tabs.tabs.map((t, i) => {
              const state = terminals?.[t]?.state.kind;
              return (
                <span key={t} className={`terminal-tab${t === tab ? " shown" : ""}`}>
                  <button type="button" role="tab" className={`shell-${tabShell(t) ?? "none"}`} aria-selected={t === tab} aria-label={`Terminal ${i + 1}`} title={shells.find((s) => s.id === tabShell(t))?.label} onClick={() => showTermTab(project, t)}>
                    <span className={`terminal-dot ${state === "running" ? "running" : state ? "ended" : "none"}`} aria-hidden="true" />
                    {shellShort(tabShell(t))} {i + 1}
                  </button>
                  {tabs.tabs.length > 1 && (
                    <Tip text="Close this terminal; its shell ends">
                      <button type="button" className="terminal-tab-close" aria-label={`Close terminal ${i + 1}`} onClick={() => void close(t)}>
                        ×
                      </button>
                    </Tip>
                  )}
                </span>
              );
            })}
            <Tip text={tabs.tabs.length >= TERM_TABS_MAX ? `At most ${TERM_TABS_MAX} terminals` : "A new terminal, a shell of its own"}>
              <button type="button" className="terminal-tab-add" aria-label="New terminal" disabled={tabs.tabs.length >= TERM_TABS_MAX} onClick={() => addTermTab(project)}>
                +
              </button>
            </Tip>
            {shells.length > 1 && tabs.tabs.length < TERM_TABS_MAX && <ShellMenu project={project} />}
          </span>
        )}
        <span className="terminal-where">
          {name}
          {info && <span className="terminal-shell"> · {shells.find((s) => s.id === info.shellId)?.label ?? info.shell}</span>}
          <span className="terminal-state"> · {state}</span>
        </span>
        <span className="terminal-actions">
          {!open && cwd !== null && <GitSummary key={cwd} root={cwd} />}
          {open && exists && !running && cwd !== null && (
            <Tip text="Start a new shell">
              <button type="button" className="button" onClick={() => void begin()}>
                Restart
              </button>
            </Tip>
          )}
          {open && running && (
            <Tip text="End the terminal's shell">
              <button type="button" className="button" onClick={() => endTerminal(project, tab)}>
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
      {open && asking !== null && (
        <div className="terminal-confirm" role="alertdialog" aria-label="Close a terminal that runs a command">
          <span>
            Terminal {tabs.tabs.indexOf(asking) + 1} runs a command. Closing it ends that command.
          </span>
          <button type="button" className="button" onClick={() => setClosing(null)}>
            Keep it
          </button>
          <button type="button" className="button accent" onClick={() => void close(asking, true)}>
            Close it
          </button>
        </div>
      )}
      {open && (
        <div className="terminal-split">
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
        </div>
      )}
    </section>
  );
}
