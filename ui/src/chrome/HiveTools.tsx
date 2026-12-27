// Settings' Hive's tools (the user's request of 2026-12-19; laid out by purpose in 7b.50, since the
// flat list read as a wall of text): every tool Hive serves its sessions, in closed groups that say
// once who is served them and when. A tool is one line, with a label only when it asks; opened, it
// says when it asks, its server and the description the model reads. The list comes from core, from
// the same lists the sessions are served.

import { useEffect, useState } from "react";
import type { Asks, Holder, Settings, ToolEntry, ToolGroup, ToolSwitch } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { useHive } from "../store";

const HOLDER: Record<Holder, string> = {
  claude: "Claude sessions",
  codex: "Codex sessions",
  antigravity: "Antigravity sessions",
  chat: "chats",
  agent: "agents",
};

const SWITCH: Record<ToolSwitch, string> = {
  preview: "Preview",
  notes: "Notes",
  commands: "Commands",
  tasks: "Task lists",
  inbox: "Messages from sessions",
};

const ASKS: Record<Asks, string | null> = { never: null, sometimes: "Asks sometimes", always: "Always asks" };

/** Whether the switch a tool is served under is on now. */
export function switchOn(settings: Settings | null, which: ToolSwitch): boolean {
  if (!settings) return true;
  if (which === "tasks") return settings.taskLists;
  return settings.features[which];
}

/** Who is served, in words: the three kinds of session in a project read as one. */
export function served(holders: Holder[]): string {
  const sessions: Holder[] = ["claude", "codex", "antigravity"];
  const every = sessions.every((h) => holders.includes(h));
  const words = [...(every ? ["project sessions"] : []), ...holders.filter((h) => !every || !sessions.includes(h)).map((h) => HOLDER[h])];
  const text = words.join(", ").replace(/, ([^,]*)$/, " and $1");
  return `${text.charAt(0).toUpperCase()}${text.slice(1)}`;
}

/** What a group's head says of its tools: how many, and how many ask. */
export function tally(tools: ToolEntry[]): string {
  const asking = tools.filter((t) => t.asks !== "never");
  const all = `${tools.length} ${tools.length === 1 ? "tool" : "tools"}`;
  if (asking.length === 0) return all;
  return `${all} · ${asking.length} ${asking.some((t) => t.asks === "sometimes") ? "can ask" : asking.length === 1 ? "asks" : "ask"}`;
}

export function HiveTools() {
  const [groups, setGroups] = useState<ToolGroup[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [asking, setAsking] = useState(false);
  const [open, setOpen] = useState<string[]>([]);
  useEffect(() => {
    let gone = false;
    ipc()
      .toolCatalog()
      .then((list) => !gone && setGroups(list))
      .catch((e: unknown) => !gone && setProblem(errorText(e)));
    return () => {
      gone = true;
    };
  }, []);
  if (problem) return <p className="settings-note warn" role="alert">{`The list could not be read: ${problem}`}</p>;
  if (!groups) return <p className="settings-note">Reading the list…</p>;
  const count = groups.reduce((n, g) => n + g.tools.length, 0);
  const words = query.trim().toLowerCase();
  const filtered = words !== "" || asking;
  const shown = groups
    .map((group) => ({
      group,
      tools: group.tools.filter((t) => (!asking || t.asks !== "never") && `${group.name}\n${t.name}\n${t.plain}`.toLowerCase().includes(words)),
    }))
    .filter(({ tools }) => tools.length > 0);
  return (
    <>
      <div className="settings-row">
        <span>Hive's MCP tools</span>
        <span className="settings-value">{`${count} tools in ${groups.length} groups`}</span>
      </div>
      <p className="settings-note">The tools Hive gives its sessions over MCP, beside the CLI's own.</p>
      <div className="hive-tools-find">
        <input type="search" className="settings-search" aria-label="Search Hive's tools" placeholder="Search tools" value={query} onChange={(e) => setQuery(e.target.value)} />
        <label>
          <input type="checkbox" checked={asking} onChange={(e) => setAsking(e.target.checked)} />
          Only ones that ask me
        </label>
      </div>
      {shown.length === 0 && <p className="settings-note">No tool matches.</p>}
      {shown.map(({ group, tools }) => (
        <Group
          key={group.name}
          group={group}
          tools={tools}
          // What a search finds shows at once; the groups the user opened are kept for after it.
          open={filtered || open.includes(group.name)}
          onToggle={filtered ? null : () => setOpen((was) => (was.includes(group.name) ? was.filter((n) => n !== group.name) : [...was, group.name]))}
        />
      ))}
    </>
  );
}

function Group({ group, tools, open, onToggle }: { group: ToolGroup; tools: ToolEntry[]; open: boolean; onToggle: (() => void) | null }) {
  const on = useHive((s) => (group.switch ? switchOn(s.settings, group.switch) : true));
  const when = group.switch ? `on while ${SWITCH[group.switch]} is on in Features` : group.onlyWhile ? `while ${group.onlyWhile}` : null;
  return (
    <section className={on ? "hive-tools" : "hive-tools off"} aria-label={group.name}>
      <button type="button" className="hive-tools-head" aria-expanded={open} disabled={onToggle === null} onClick={() => onToggle?.()}>
        <span className="hive-tools-name">{group.name}</span>
        {!on && <span className="hive-tools-off">Off in Features</span>}
        <span className="hive-tools-tally">{tally(group.tools)}</span>
      </button>
      {open && (
        <>
          <p className="settings-note">
            {`${served(group.holders)}${when ? ` · ${when}` : ""}.`}
            {group.note && ` ${group.note}`}
          </p>
          <ul className="hive-tools-list">
            {tools.map((tool) => (
              <ToolRow key={tool.name} tool={tool} group={group} />
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

function ToolRow({ tool, group }: { tool: ToolEntry; group: ToolGroup }) {
  const [open, setOpen] = useState(false);
  const label = ASKS[tool.asks];
  return (
    <li className="hive-tool" aria-label={`Tool ${tool.name}`}>
      <button type="button" className="hive-tool-head" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span className="hive-tool-name mono">{tool.name}</span>
        <span className="hive-tool-plain">{tool.plain}</span>
        {label && <span className={`hive-tool-asks ${tool.asks}`}>{label}</span>}
      </button>
      {open && (
        <dl className="hive-tool-facts">
          <dt>Asks you</dt>
          <dd>{tool.asksWhen}</dd>
          {/* The group says who is served its tools; only one that differs says its own. */}
          {tool.holders.length !== group.holders.length && (
            <>
              <dt>Served to</dt>
              <dd>{`${served(tool.holders)} only.`}</dd>
            </>
          )}
          <dt>Server</dt>
          <dd className="mono">{tool.server}</dd>
          <dt>MCP description for the agent</dt>
          <dd className="hive-tool-model">{tool.model}</dd>
        </dl>
      )}
    </li>
  );
}
