// The project's sessions as tabs, newest first, as the design canvas draws them: up to
// `TAB_COUNT` tabs, the one showing always among them, and the rest behind "+N older".

import { useEffect, useRef, useState } from "react";
import { useNow } from "../clock";
import type { LiveState, SessionSummary } from "../generated/core";
import { ago } from "../hive/fade";
import { useHive } from "../store";
import { needsYou } from "./live";

export const TAB_COUNT = 6;

/** The tabs shown and the sessions left behind "+N older", for the session showing. */
export function tabsFor(sessions: SessionSummary[], current: string): { shown: SessionSummary[]; older: SessionSummary[] } {
  const shown = sessions.slice(0, TAB_COUNT);
  if (!shown.some((s) => s.id === current)) {
    const showing = sessions.find((s) => s.id === current);
    if (showing) shown.splice(TAB_COUNT - 1, 1, showing);
  }
  const ids = new Set(shown.map((s) => s.id));
  return { shown, older: sessions.filter((s) => !ids.has(s.id)) };
}

export function sessionName(s: SessionSummary): string {
  return s.title ?? s.lastPrompt ?? s.id;
}

/** A tab's dot: waiting on the user, working, live, or idle, from Hive's own process if it runs
 * one, else from the live listing. */
export function tabState(s: SessionSummary, live: LiveState | undefined): "waiting" | "running" | "live" | "idle" {
  if (needsYou(live)) return "waiting";
  if (live?.turn.kind === "working") return "running";
  if (live?.process.kind === "live") return "live";
  return s.live === "busy" ? "running" : s.live === "idle" ? "live" : "idle";
}

export function Tabs({ project, sessions, current }: { project: string; sessions: SessionSummary[]; current: string }) {
  const openSession = useHive((s) => s.openSession);
  const live = useHive((s) => s.live);
  const now = useNow();
  const [menu, setMenu] = useState(false);
  const olderRef = useRef<HTMLDivElement>(null);
  const { shown, older } = tabsFor(sessions, current);

  // A press anywhere outside the menu closes it.
  useEffect(() => {
    if (!menu) return;
    const close = (e: MouseEvent) => {
      if (!olderRef.current?.contains(e.target as Node)) setMenu(false);
    };
    document.addEventListener("mousedown", close);
    return () => document.removeEventListener("mousedown", close);
  }, [menu]);
  return (
    <div className="tabs-bar">
      <div className="tabs" role="tablist" aria-label="Sessions in this project">
        {shown.map((s) => {
          const dot = tabState(s, live[s.id]);
          return (
          <button
            key={s.id}
            type="button"
            role="tab"
            aria-selected={s.id === current}
            className={`tab${s.id === current ? " current" : ""}`}
            title={sessionName(s)}
            onClick={() => openSession(project, s.id)}
          >
            <span className={`tab-dot ${dot}${dot === "running" ? " pulse" : ""}`} aria-hidden="true" />
            <span className="tab-name">{sessionName(s)}</span>
            <span className="tab-ago mono">{dot === "idle" ? ago(s.modifiedMs, now) : dot === "waiting" ? "needs you" : dot}</span>
          </button>
          );
        })}
      </div>
      {older.length > 0 && (
        <div
          className="older"
          ref={olderRef}
          onKeyDown={(e) => {
            // Escape closes the menu here, before the window's Escape leaves the chat.
            if (e.key === "Escape" && menu) {
              e.stopPropagation();
              setMenu(false);
            }
          }}
          onBlur={(e) => {
            // Focus leaving the menu (Tab past its last item) closes it, as a press outside does.
            if (!olderRef.current?.contains(e.relatedTarget as Node | null)) setMenu(false);
          }}
        >
          <button type="button" className="older-button" aria-expanded={menu} onClick={() => setMenu(!menu)}>
            +{older.length} older
          </button>
          {menu && (
            <div className="older-menu" role="menu" aria-label="Older sessions">
              {older.map((s) => (
                <button
                  key={s.id}
                  type="button"
                  role="menuitem"
                  className="older-item"
                  onClick={() => {
                    setMenu(false);
                    openSession(project, s.id);
                  }}
                >
                  <span className="tab-name">{sessionName(s)}</span>
                  <span className="tab-ago mono">{ago(s.modifiedMs, now)}</span>
                </button>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
