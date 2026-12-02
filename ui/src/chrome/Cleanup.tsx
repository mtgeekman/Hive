// Cleaning up a project's old sessions (item 169): the sessions picked go to the Recycle Bin, where
// the user can restore them. Pillar 1's amendment of 2026-11-02 covers it, and core refuses a live
// session whatever this dialog shows. Opened for one session it picks that one; otherwise the ones
// older than the age chosen.

import { useMemo, useState } from "react";
import { useNow } from "../clock";
import { sessionName } from "../chat/Tabs";
import type { SessionSummary } from "../generated/core";
import { ago } from "../hive/fade";
import { useHive } from "../store";

const DAY_MS = 24 * 60 * 60 * 1000;
const AGES = [7, 30, 90] as const;

/** The sessions older than `days` that can go: a live one, or one of unknown state, cannot. */
export function olderThan(sessions: SessionSummary[], days: number, now: number): string[] {
  return sessions.filter((s) => s.live === "notLive" && now - s.modifiedMs > days * DAY_MS).map((s) => s.id);
}

export function CleanupDialog({ project, sessions }: { project: string; sessions: SessionSummary[] }) {
  const asked = useHive((s) => (s.cleanup?.project === project ? s.cleanup : null));
  if (!asked) return null;
  // A Codex session's rollout is Codex's file, which Hive never moves (pillar 1; 7b.28 review),
  // and an Antigravity conversation is agy's (7b.38).
  return <Dialog project={project} sessions={sessions.filter((s) => (s.engine ?? "claude") === "claude")} only={asked.session} />;
}

function Dialog({ project, sessions, only }: { project: string; sessions: SessionSummary[]; only: string | null }) {
  const close = useHive((s) => s.closeCleanup);
  const deleteSessions = useHive((s) => s.deleteSessions);
  const now = useNow();
  // The age whose button looks pressed: none once the pick is no age's (one session, Pick all,
  // Pick none), so the pressed button always says what was picked (7b.44).
  const [days, setDays] = useState<number | null>(only !== null ? null : 30);
  const [picked, setPicked] = useState<Set<string>>(() => new Set(only !== null ? [only] : olderThan(sessions, 30, Date.now())));
  const [moving, setMoving] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const known = useMemo(() => new Set(sessions.filter((s) => s.live === "notLive").map((s) => s.id)), [sessions]);
  // One that went live since it was picked does not go.
  const going = [...picked].filter((id) => known.has(id));

  const toggle = (id: string) => {
    setDays(null);
    setPicked((was) => {
      const next = new Set(was);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  };

  return (
    <div className="dialog-backdrop">
      <section className="dialog commands-dialog cleanup" role="dialog" aria-modal="true" aria-label="Clean up sessions">
        <div className="commands-head">
          <h2>Clean up sessions</h2>
          <button type="button" className="button commands-close" onClick={close}>
            Close <kbd>Esc</kbd>
          </button>
        </div>
        <div className="cleanup-pick">
          <span>Pick those older than</span>
          {AGES.map((age) => (
            <button
              key={age}
              type="button"
              className="button"
              aria-pressed={days === age}
              onClick={() => {
                setDays(age);
                setPicked(new Set(olderThan(sessions, age, now)));
              }}
            >
              {age} days
            </button>
          ))}
          <button
            type="button"
            className="button bare"
            onClick={() => {
              setDays(null);
              setPicked(new Set(known));
            }}
          >
            Pick all
          </button>
          <button
            type="button"
            className="button bare"
            onClick={() => {
              setDays(null);
              setPicked(new Set());
            }}
          >
            Pick none
          </button>
        </div>
        <ul className="cleanup-list" aria-label="Sessions">
          {sessions.map((s) => {
            const can = known.has(s.id);
            return (
              <li key={s.id} className={can ? undefined : "cleanup-live"}>
                <label>
                  <input type="checkbox" checked={can && picked.has(s.id)} disabled={!can} onChange={() => toggle(s.id)} />
                  <span className="cleanup-name">{sessionName(s)}</span>
                  <span className="cleanup-ago mono">{can ? ago(s.modifiedMs, now) : "live"}</span>
                </label>
              </li>
            );
          })}
        </ul>
        {problem && <p className="notes-problem">{problem}</p>}
        <div className="cleanup-foot">
          <span className="cleanup-note">You can restore them from the Recycle Bin. Windows asks first if one would be gone for good.</span>
          <button type="button" className="button" onClick={close}>
            Cancel
          </button>
          <button
            type="button"
            className="button accent"
            disabled={going.length === 0 || moving}
            onClick={() => {
              setMoving(true);
              setProblem(null);
              void deleteSessions(project, going).then((failed) => {
                setMoving(false);
                if (failed === null) close();
                else setProblem(failed);
              });
            }}
          >
            {moving ? "Moving…" : `Move ${going.length} to the Recycle Bin`}
          </button>
        </div>
      </section>
    </div>
  );
}
