// Settings' Hive's tools (the user's request of 2026-12-19): every tool Hive serves its sessions,
// by server, with what it does, who is served it and when, and whether it asks you; each tool's
// description as the model reads it behind "Show MCP description for agent". The list comes from
// core, from the same lists the sessions are served.

import { useEffect, useState } from "react";
import type { Holder, Settings, ToolEntry, ToolServer, ToolSwitch } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { useHive } from "../store";

const HOLDER: Record<Holder, string> = {
  claude: "Claude sessions",
  codex: "Codex sessions",
  antigravity: "Antigravity sessions",
  chat: "Chats",
  agent: "Agents on Codex or Antigravity",
};

const SWITCH: Record<ToolSwitch, string> = {
  preview: "Preview",
  notes: "Notes",
  commands: "Commands",
  tasks: "Task lists",
};

/** Whether the switch a tool is served under is on now. */
export function switchOn(settings: Settings | null, which: ToolSwitch): boolean {
  if (!settings) return true;
  if (which === "tasks") return settings.taskLists;
  return settings.features[which];
}

export function HiveTools() {
  const [servers, setServers] = useState<ToolServer[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let gone = false;
    ipc()
      .toolCatalog()
      .then((list) => !gone && setServers(list))
      .catch((e: unknown) => !gone && setProblem(errorText(e)));
    return () => {
      gone = true;
    };
  }, []);
  if (problem) return <p className="settings-note warn" role="alert">{`The list could not be read: ${problem}`}</p>;
  if (!servers) return <p className="settings-note">Reading the list…</p>;
  const count = servers.reduce((n, s) => n + s.tools.length, 0);
  return (
    <>
      <div className="settings-row">
        <span>Hive's MCP tools</span>
        <span className="settings-value">{`${count} tools on ${servers.length} servers`}</span>
      </div>
      <p className="settings-note">
        The tools Hive gives its sessions over MCP, beside the CLI's own. Who gets each, when, and whether it asks you first. Settings in Features turn some off.
      </p>
      {servers.map((server) => (
        <section key={server.name} className="hive-tools" aria-label={`Tool server ${server.name}`}>
          <h3 className="mono">{server.name}</h3>
          <p className="settings-note">{server.about}</p>
          <ul className="hive-tools-list">
            {server.tools.map((tool) => (
              <ToolRow key={tool.name} tool={tool} />
            ))}
          </ul>
        </section>
      ))}
    </>
  );
}

function ToolRow({ tool }: { tool: ToolEntry }) {
  const [shown, setShown] = useState(false);
  const on = useHive((s) => (tool.switch ? switchOn(s.settings, tool.switch) : true));
  const when = [tool.switch ? `while ${SWITCH[tool.switch]} is on in Features` : null, tool.onlyWhile ? `while ${tool.onlyWhile}` : null].filter(Boolean).join(", and ");
  return (
    <li className={on ? "hive-tool" : "hive-tool off"} aria-label={`Tool ${tool.name}`}>
      <div className="hive-tool-head">
        <span className="mono">{tool.name}</span>
        {!on && tool.switch && <span className="hive-tool-off">{`Off: ${SWITCH[tool.switch]} is off in Features`}</span>}
      </div>
      <p>{tool.plain}</p>
      <dl className="hive-tool-facts">
        <dt>Served to</dt>
        <dd>{`${tool.holders.map((h) => HOLDER[h]).join(", ")}${when ? `, ${when}` : ""}.`}</dd>
        <dt>Asks you</dt>
        <dd>{tool.asks}</dd>
      </dl>
      <button type="button" className="link-button" aria-expanded={shown} onClick={() => setShown((v) => !v)}>
        {shown ? "Hide MCP description for agent" : "Show MCP description for agent"}
      </button>
      {shown && <p className="hive-tool-model">{tool.model}</p>}
    </li>
  );
}
