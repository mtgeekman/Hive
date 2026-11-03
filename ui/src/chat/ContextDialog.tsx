// One list of the Context breakdown whole (item 184): the skills listed, the memory files, the MCP
// tools or the agents, each with what the CLI says of it, and a filter. It shows what the last
// breakdown holds and asks the session's process nothing, which only the Context row does (p34).

import { useEffect, useMemo, useRef, useState } from "react";
import type { ContextPart } from "../generated/core";
import { type ContextList, useHive } from "../store";
import { share } from "./Context";
import { tokens } from "./format";

/** Each list's name, and what its group column holds. */
export const LISTS: Record<ContextList, { title: string; group: string }> = {
  skills: { title: "Skills listed", group: "Source" },
  memoryFiles: { title: "Memory files", group: "Type" },
  mcpTools: { title: "MCP tools", group: "Server" },
  agents: { title: "Agents", group: "Source" },
};

/** The entries a filter keeps: each word in the name, group or path, any case. */
export function filtered(items: ContextPart[], filter: string): ContextPart[] {
  const words = filter.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return items;
  return items.filter((item) => {
    const all = [item.name, item.group ?? "", item.path ?? ""].join(" ").toLowerCase();
    return words.every((word) => all.includes(word));
  });
}

export function ContextDialog({ session }: { session: string }) {
  const asked = useHive((s) => (s.contextList?.session === session ? s.contextList.list : null));
  const breakdown = useHive((s) => s.contexts[session]);
  if (asked === null || !breakdown) return null;
  return <Dialog list={asked} items={breakdown[asked]} max={breakdown.max} />;
}

function Dialog({ list, items, max }: { list: ContextList; items: ContextPart[]; max: number }) {
  const close = useHive((s) => s.closeContextList);
  const [filter, setFilter] = useState("");
  const [byName, setByName] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => field.current?.focus(), []);
  const { title, group } = LISTS[list];
  const shown = useMemo(() => {
    const kept = filtered(items, filter);
    return byName ? [...kept].sort((a, b) => a.name.localeCompare(b.name)) : kept;
  }, [items, filter, byName]);
  const total = items.reduce((all, item) => all + item.tokens, 0);
  const groups = items.some((item) => item.group !== null);
  return (
    <div className="dialog-backdrop">
      <section className="dialog commands-dialog context-dialog" role="dialog" aria-modal="true" aria-label={title}>
        <div className="commands-head">
          <h2>{title}</h2>
          <span className="context-note">
            {items.length} · {tokens(total)} ({share(total, max)})
          </span>
          <button type="button" className="button commands-close" onClick={close}>
            Close <kbd>Esc</kbd>
          </button>
        </div>
        <div className="context-dialog-bar">
          <input
            ref={field}
            className="field"
            type="search"
            aria-label={`Filter the ${title.toLowerCase()}`}
            placeholder={`Filter by name${groups ? `, ${group.toLowerCase()}` : ""} or path`}
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          />
          <div role="group" aria-label="Order" className="claude-md-tabs">
            <button type="button" className="button" aria-pressed={!byName} onClick={() => setByName(false)}>
              Largest first
            </button>
            <button type="button" className="button" aria-pressed={byName} onClick={() => setByName(true)}>
              By name
            </button>
          </div>
        </div>
        {shown.length === 0 ? (
          <p className="notes-empty">Nothing matches.</p>
        ) : (
          <table className="context-table">
            <thead>
              <tr>
                <th scope="col">Name</th>
                {groups && <th scope="col">{group}</th>}
                <th scope="col" className="num">
                  Tokens
                </th>
                <th scope="col" className="num">
                  Share
                </th>
              </tr>
            </thead>
            <tbody>
              {shown.map((item, i) => (
                <tr key={`${item.name}-${i}`} className={item.kind}>
                  <td>
                    <span className="mono">{item.name}</span>
                    {item.kind === "deferred" && <span className="context-note"> · not loaded</span>}
                    {item.path !== null && <div className="context-path mono">{item.path}</div>}
                  </td>
                  {groups && <td>{item.group ?? ""}</td>}
                  <td className="num mono">{tokens(item.tokens).replace(" tokens", "")}</td>
                  <td className="num mono">{share(item.tokens, max)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
    </div>
  );
}
