// What a project has spent (item 158): dollars in the project's header, with the tokens by model one
// click away. Core reads each session's last figure from its transcript when the project is looked
// at, a fork counted for what it adds; a session Hive runs may have reported newer, so its growth is
// added here, a new fork's from its parent's figure, which its total holds.

import { useEffect, useState } from "react";
import { dollars } from "../chat/live";
import type { ProjectSpends } from "../generated/core";
import { ipc } from "../ipc";
import { useHive } from "../store";
import { Tip } from "./Tip";

const NONE: ProjectSpends = { spend: { micros: 0, models: [], counted: 0, leftOut: 0 }, sessions: [] };

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

export function Spend({ project }: { project: string }) {
  const active = useHive((s) => s.overview?.tiles.find((t) => t.key === project)?.lastActiveMs ?? 0);
  const [read, setRead] = useState(NONE);
  const [open, setOpen] = useState(false);
  // A session's total lands in its file as its process ends, so read again as the project's grow.
  useEffect(() => {
    let current = true;
    ipc()
      .projectSpend(project)
      .then(
        (spends) => {
          if (current) setRead(spends);
        },
        // Shown as nothing: a figure is a nicety, and a wrong one would be worse.
        () => undefined,
      );
    return () => {
      current = false;
    };
  }, [project, active]);
  const micros = useHive((s) => {
    let sum = read.spend.micros;
    for (const session of read.sessions) {
      const live = s.live[session.id];
      // A session on a local server is not counted (item 261).
      if (!live || live.turns === 0 || live.local != null) continue;
      sum += Math.max(0, Math.round(live.spendUsd * 1e6) - (session.costMicros ?? session.baseMicros ?? 0));
    }
    return sum;
  });
  const spend = read.spend;
  if (micros === 0) return null;
  return (
    <span
      className="spend"
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) setOpen(false);
      }}
    >
      <Tip text="What this project's sessions have spent, as the API would charge it">
        <button type="button" className="button mono" aria-expanded={open} onClick={() => setOpen(!open)}>
          {dollars(micros / 1e6)}
        </button>
      </Tip>
      {open && (
        <div className="spend-more" role="group" aria-label="What this project has spent" tabIndex={-1}>
          <p>The CLI's own figures from this project's transcripts, for all time: what the API would charge, not your plan's bill.</p>
          {spend.models.length > 0 && (
            <table>
              <thead>
                <tr>
                  <th>Cost</th>
                  <th>Input</th>
                  <th>Output</th>
                  <th>Cache read</th>
                  <th>Cache write</th>
                </tr>
              </thead>
              {spend.models.map((m) => (
                <tbody key={m.model}>
                  <tr>
                    <th className="spend-model mono" colSpan={5} scope="rowgroup">
                      {m.model}
                    </th>
                  </tr>
                  <tr>
                    <td className="mono">{dollars(m.micros / 1e6)}</td>
                    <td className="mono">{m.input.toLocaleString()}</td>
                    <td className="mono">{m.output.toLocaleString()}</td>
                    <td className="mono">{m.cacheRead.toLocaleString()}</td>
                    <td className="mono">{m.cacheCreation.toLocaleString()}</td>
                  </tr>
                </tbody>
              ))}
            </table>
          )}
          <p>
            {plural(spend.counted, "session")} counted
            {spend.leftOut > 0 ? `, ${spend.leftOut} left out: the CLI that wrote them wrote no figure.` : "."} A fork counts about what it adds beyond its parent.
          </p>
        </div>
      )}
    </span>
  );
}
