// What a project has spent (item 158): dollars in the project's header, with the tokens by model one
// click away. Core sums the last figure each session's transcript holds, with a fork counted for
// what it adds; a session Hive runs may have reported newer, so its growth is added here.

import { useState } from "react";
import type { ProjectSpend } from "../generated/core";
import { dollars } from "../chat/live";
import { useHive } from "../store";
import { Tip } from "./Tip";

const EMPTY: ProjectSpend = { micros: 0, models: [], counted: 0, leftOut: 0 };

/** The project's sum, with what live sessions have reported since their transcripts said. */
function useTotal(project: string): { spend: ProjectSpend; micros: number } {
  return useHive((s) => {
    const tile = s.overview?.tiles.find((t) => t.key === project);
    const spend = tile?.spend ?? EMPTY;
    let micros = spend.micros;
    for (const session of tile?.sessions ?? []) {
      const live = s.live[session.id];
      if (!live || live.turns === 0) continue;
      micros += Math.max(0, Math.round(live.spendUsd * 1e6) - (session.costMicros ?? 0));
    }
    return cached(project, spend, micros);
  });
}

/** One object per value, so the selector above does not draw on every change of the store. */
const last = new Map<string, { spend: ProjectSpend; micros: number }>();
function cached(project: string, spend: ProjectSpend, micros: number) {
  const was = last.get(project);
  if (was && was.spend === spend && was.micros === micros) return was;
  const now = { spend, micros };
  last.set(project, now);
  return now;
}

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

export function Spend({ project }: { project: string }) {
  const { spend, micros } = useTotal(project);
  const [open, setOpen] = useState(false);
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
            {spend.leftOut > 0 ? `, ${spend.leftOut} left out: an older CLI wrote no figure, or it is too far from the file's end to read.` : "."} A fork counts what it adds beyond its parent.
          </p>
        </div>
      )}
    </span>
  );
}
