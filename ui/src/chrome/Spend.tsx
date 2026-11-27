// What a project has spent (item 158): dollars in the project's header, with the tokens by model one
// click away. Core reads each session's last figure from its transcript when the project is looked
// at, a fork counted for what it adds; a session Hive runs may have reported newer, so its growth is
// added here, a new fork's from its parent's figure, which its total holds.

import { useEffect, useState } from "react";
import { dollars } from "../chat/live";
import type { ProjectSpends } from "../generated/core";
import { ipc } from "../ipc";
import { holders } from "../chats";
import { useHive } from "../store";
import { Tip } from "./Tip";

const NONE: ProjectSpends = { spend: { micros: 0, models: [], counted: 0, leftOut: 0 }, sessions: [] };

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

/** What several projects' reads add up to: the chats' folders (7b.40) are read one by one. */
export function addSpends(all: ProjectSpends[]): ProjectSpends {
  const models = new Map<string, ProjectSpends["spend"]["models"][number]>();
  for (const m of all.flatMap((s) => s.spend.models)) {
    const had = models.get(m.model);
    models.set(
      m.model,
      had
        ? { ...had, micros: had.micros + m.micros, input: had.input + m.input, output: had.output + m.output, cacheRead: had.cacheRead + m.cacheRead, cacheCreation: had.cacheCreation + m.cacheCreation }
        : m,
    );
  }
  return {
    spend: {
      micros: all.reduce((n, s) => n + s.spend.micros, 0),
      models: [...models.values()],
      counted: all.reduce((n, s) => n + s.spend.counted, 0),
      leftOut: all.reduce((n, s) => n + s.spend.leftOut, 0),
    },
    sessions: all.flatMap((s) => s.sessions),
  };
}

/**
 * The spend of `projects`: one project's, or every chat folder's for the chat view (7b.40), whose
 * `whose` names them in the words shown.
 */
export function Spend({ projects, whose = "this project's", what = "this project has" }: { projects: string[]; whose?: string; what?: string }) {
  const key = projects.join("\n");
  // Read again as any of them grows: a chat folder has no tile, so `holders` gives its time too.
  const active = useHive((s) => {
    let newest = 0;
    for (const h of holders(s.overview)) {
      if (projects.includes(h.key)) newest = Math.max(newest, h.lastActiveMs);
    }
    return newest;
  });
  const [read, setRead] = useState(NONE);
  const [open, setOpen] = useState(false);
  // A session's total lands in its file as its process ends, so read again as the project's grow.
  useEffect(() => {
    let current = true;
    Promise.all(key.split("\n").filter(Boolean).map((p) => ipc().projectSpend(p)))
      .then(addSpends)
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
  }, [key, active]);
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
      <Tip text={`What ${whose} sessions have spent, as the API would charge it`}>
        <button type="button" className="button mono" aria-expanded={open} onClick={() => setOpen(!open)}>
          {dollars(micros / 1e6)}
        </button>
      </Tip>
      {open && (
        <div className="spend-more" role="group" aria-label={`What ${what} spent`} tabIndex={-1}>
          <p>The CLI's own figures from {whose} transcripts, for all time: what the API would charge, not your plan's bill.</p>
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
