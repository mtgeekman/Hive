// The user's own usage limits (7b.51, the user's request of 2026-12-23): for each engine on this
// machine, the share of its 5-hour and weekly limits at which working sessions are told to wind
// down and no agent starts on it, and a higher one at which running turns are stopped. Core holds
// the sessions to them; this only sets them.

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { EngineLimit, UsageLimits, WindowLimit } from "../generated/core";
import { useHive } from "../store";
import { NO_LIMITS, shareTyped, withShare } from "./limitShares";

const ENGINES: { key: keyof UsageLimits; name: string }[] = [
  { key: "claude", name: "Claude" },
  { key: "codex", name: "Codex" },
  { key: "antigravity", name: "Antigravity" },
];
const WINDOWS: { key: keyof EngineLimit; name: string }[] = [
  { key: "fiveHour", name: "5-hour" },
  { key: "week", name: "Weekly" },
];
const PARTS: { key: keyof WindowLimit; name: string }[] = [
  { key: "windDown", name: "Wind down" },
  { key: "hardStop", name: "Stop" },
];

/**
 * One share's box. It is kept as the box is left, never while it is typed: the 8 on the way to 80
 * would wind every session down at once.
 */
function ShareBox({ label, kept, keep, disabled }: { label: string; kept: number | null; keep: (share: number | null) => boolean; disabled: boolean }) {
  const [typed, setTyped] = useState(kept === null ? "" : String(kept));
  const box = useRef<HTMLInputElement>(null);
  // A limit read or set elsewhere shows, unless the box is being typed in.
  useEffect(() => {
    if (document.activeElement !== box.current) setTyped(kept === null ? "" : String(kept));
  }, [kept]);
  const leave = () => {
    const share = shareTyped(typed);
    if (share === undefined || box.current?.validity?.badInput) setTyped(kept === null ? "" : String(kept));
    else if (share !== kept && !keep(share)) setTyped(kept === null ? "" : String(kept));
  };
  // Closing the page (Esc) takes the box with no blur: what was typed is kept then too.
  const latest = useRef(leave);
  useLayoutEffect(() => {
    latest.current = leave;
  });
  useEffect(() => () => latest.current(), []);
  return (
    <input
      type="number"
      min={1}
      max={100}
      placeholder="off"
      aria-label={label}
      disabled={disabled}
      ref={box}
      value={typed}
      onChange={(e) => setTyped(e.target.value)}
      onBlur={leave}
      onKeyDown={(e) => {
        if (e.key === "Enter") leave();
      }}
    />
  );
}

export function UsageLimitsTable() {
  const limits = useHive((s) => s.settings?.usageLimits ?? NO_LIMITS);
  const codex = useHive((s) => s.codexInstalled);
  const agy = useHive((s) => s.agyInstalled);
  const setUsageLimits = useHive((s) => s.setUsageLimits);
  const [problem, setProblem] = useState<string | null>(null);
  // An engine not on this machine shows only while a limit is still set on it.
  const isSet = (limit: EngineLimit) => limit.fiveHour.windDown !== null || limit.week.windDown !== null;
  const shown = ENGINES.filter(({ key }) => key === "claude" || (key === "codex" ? codex : agy) === true || isSet(limits[key]));
  const keep = (engine: keyof UsageLimits, window: keyof EngineLimit, part: keyof WindowLimit, share: number | null): boolean => {
    // As the settings stand now: a box left as the page closes comes after another's save.
    const now = useHive.getState().settings?.usageLimits ?? NO_LIMITS;
    const next = withShare(now[engine][window], part, share);
    setProblem(typeof next === "string" ? next : null);
    if (typeof next === "string") return false;
    void setUsageLimits({ ...now, [engine]: { ...now[engine], [window]: next } });
    return true;
  };
  return (
    <>
      <div className="settings-prompt">
        <span id="usage-limits">Usage limits to wind down and stop at, in % used</span>
        <table className="usage-limits" aria-labelledby="usage-limits">
          <thead>
            <tr>
              <td />
              {WINDOWS.map((w) => (
                <th key={w.key} scope="colgroup" colSpan={PARTS.length}>
                  {w.name}
                </th>
              ))}
            </tr>
            <tr>
              <td />
              {WINDOWS.flatMap((w) =>
                PARTS.map((p) => (
                  <th key={`${w.key}-${p.key}`} scope="col">
                    {p.name}
                  </th>
                )),
              )}
            </tr>
          </thead>
          <tbody>
            {shown.map((e) => (
              <tr key={e.key}>
                <th scope="row">{e.name}</th>
                {WINDOWS.flatMap((w) =>
                  PARTS.map((p) => (
                    <td key={`${w.key}-${p.key}`}>
                      <ShareBox
                        label={`${e.name}, ${w.name.toLowerCase()} limit, ${p.name.toLowerCase()} at %`}
                        kept={limits[e.key][w.key][p.key]}
                        disabled={p.key === "hardStop" && limits[e.key][w.key].windDown === null}
                        keep={(share) => keep(e.key, w.key, p.key, share)}
                      />
                    </td>
                  )),
                )}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {problem && (
        <p className="settings-note warn" role="alert">
          {problem}
        </p>
      )}
      <p className="settings-note">
        Wind down: Hive tells each working session once to finish its step, save its work and stop, and no agent starts on that engine until the limit resets. Idle sessions are left alone. An Antigravity session can&apos;t be told while it works, so only Stop ends its turn.
      </p>
      <p className="settings-note">
        Stop: Hive stops the turns still running, as Stop does, and closes nothing. A message you send then asks first; Send anyway lets that session work until the limit resets.
      </p>
      <p className="settings-note">
        Only the limits a session&apos;s model uses count for it: Claude&apos;s weekly Fable limit is for sessions on Fable. Hive checks every few minutes, so usage can run a little past the number. A limit
        the engine doesn&apos;t report can&apos;t be checked. Leave a box empty for off.
      </p>
    </>
  );
}
