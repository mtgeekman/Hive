// The user's own usage limits (7b.51, the user's request of 2026-12-23): for each engine on this
// machine, the share of its 5-hour and weekly limits at which working sessions are told to wind
// down and no agent starts on it. Core holds the sessions to them; this only sets them.

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { EngineLimit, UsageLimits } from "../generated/core";
import { useHive } from "../store";
import { NO_LIMITS, shareTyped } from "./limitShares";

const ENGINES: { key: keyof UsageLimits; name: string }[] = [
  { key: "claude", name: "Claude" },
  { key: "codex", name: "Codex" },
  { key: "antigravity", name: "Antigravity" },
];
const WINDOWS: { key: keyof EngineLimit; name: string }[] = [
  { key: "fiveHour", name: "5-hour" },
  { key: "week", name: "Weekly" },
];

/**
 * One share's box. It is kept as the box is left, never while it is typed: the 8 on the way to 80
 * would wind every session down at once.
 */
function ShareBox({ label, kept, keep }: { label: string; kept: number | null; keep: (share: number | null) => void }) {
  const [typed, setTyped] = useState(kept === null ? "" : String(kept));
  const box = useRef<HTMLInputElement>(null);
  // A limit read or set elsewhere shows, unless the box is being typed in.
  useEffect(() => {
    if (document.activeElement !== box.current) setTyped(kept === null ? "" : String(kept));
  }, [kept]);
  const leave = () => {
    const share = shareTyped(typed);
    if (share === undefined || box.current?.validity?.badInput) setTyped(kept === null ? "" : String(kept));
    else if (share !== kept) keep(share);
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
  // An engine not on this machine shows only while a limit is still set on it.
  const isSet = (limit: EngineLimit) => limit.fiveHour.windDown !== null || limit.week.windDown !== null;
  const shown = ENGINES.filter(({ key }) => key === "claude" || (key === "codex" ? codex : agy) === true || isSet(limits[key]));
  const keep = (engine: keyof UsageLimits, window: keyof EngineLimit, windDown: number | null) => {
    // As the settings stand now: a box left as the page closes comes after another's save.
    const now = useHive.getState().settings?.usageLimits ?? NO_LIMITS;
    void setUsageLimits({ ...now, [engine]: { ...now[engine], [window]: { ...now[engine][window], windDown } } });
  };
  return (
    <>
      <table className="usage-limits" aria-label="Wind down at">
        <thead>
          <tr>
            <th scope="col">Wind down at, % used</th>
            {WINDOWS.map((w) => (
              <th key={w.key} scope="col">
                {w.name}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {shown.map((e) => (
            <tr key={e.key}>
              <th scope="row">{e.name}</th>
              {WINDOWS.map((w) => (
                <td key={w.key}>
                  <ShareBox label={`${e.name}, ${w.name.toLowerCase()} limit, wind down at %`} kept={limits[e.key][w.key].windDown} keep={(share) => keep(e.key, w.key, share)} />
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
      <p className="settings-note">
        Past it, Hive tells each working session once to finish its step, save its work and stop, and no agent starts on that engine until the limit resets. Idle sessions are left alone, and you can
        still send any session more. Only the limits a session's model uses count for it: Claude's weekly Fable limit is for sessions on Fable. Hive checks every few minutes, so usage can run a
        little past the number, and a limit the engine doesn't report can't be checked. Leave a box empty for off.
      </p>
    </>
  );
}
