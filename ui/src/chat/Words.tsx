// A command in plain words (Phase 7b.50, the user's request of 2026-12-22). The button beside Open
// on a command's row swaps the command for the description its agent wrote, labelled as the
// agent's own; Explain, only on a click, asks the local model Settings picked what the command
// does. A permission card offers Explain too, with its command always in view. Both are words
// about a command, never read by anything in Hive: no permission is decided on them.
//
// What a model answers is kept until Hive closes (the user's choice), by the command itself, so a
// card's answer is on its row later and a command run twice is explained once.

import { Tip } from "../chrome/Tip";
import type { ToolCall } from "../generated/core";
import { explainKey, useHive } from "../store";
import { useWhole } from "./whole";

/** The tools whose input is a shell command: Claude Code's, Codex's (as Hive names it) and Antigravity's. */
const COMMAND_TOOLS = new Set(["Bash", "PowerShell", "Monitor", "run_command"]);

export function isCommand(tool: string): boolean {
  return COMMAND_TOOLS.has(tool);
}

export type Command = { command: string; shell: string | null; description: string | null };

/** The command in a tool call's whole input; null when it holds none, or was cut. */
export function commandIn(tool: string, input: string): Command | null {
  if (!isCommand(tool)) return null;
  try {
    const value = JSON.parse(input) as Record<string, unknown> | null;
    const command = value?.command ?? value?.CommandLine;
    if (typeof command !== "string" || !command.trim()) return null;
    const description = typeof value?.description === "string" && value.description.trim() ? value.description.trim() : null;
    // Codex's commands are named Bash whatever shell they run in, and carry their folder.
    const known = (tool === "Bash" && !("cwd" in value!)) || tool === "PowerShell";
    return { command, shell: known ? tool : null, description };
  } catch {
    return null;
  }
}

export type Words = {
  /** The command, once its whole input is read. */
  found: Command | null;
  /** Its input is still being read. */
  reading: boolean;
  /** What stands in the command's place on its row: the agent's words, else the model's first line. */
  line: string | null;
};

/** What a call's command says in words, while `on`; its input is read whole only then. */
export function useWords(session: string, call: ToolCall, on: boolean): Words {
  const whole = useWhole(session, on ? call.input : null);
  const found = on && whole.text !== null ? commandIn(call.name, whole.text) : null;
  const kept = useHive((s) => (found ? s.explained[explainKey(found.shell, found.command)] : undefined));
  const said = kept?.state === "done" ? (kept.text.split("\n")[0] ?? null) : null;
  return { found, reading: on && whole.text === null && whole.problem === null, line: found?.description ?? said };
}

/** Swaps a row's command for its words, and back. */
export function WordsButton({ on, onClick }: { on: boolean; onClick: () => void }) {
  return (
    <Tip text={on ? "Show the command again" : "Show what this command does, in words"}>
      <button type="button" className="tool-words" onClick={onClick}>
        {on ? "Command" : "Describe"}
      </button>
    </Tip>
  );
}

/** Under a row showing its words: whose they are, and Explain. */
export function InWords({ words }: { words: Words }) {
  const { found, reading } = words;
  return (
    <div className="in-words-body">
      {reading ? (
        <p className="in-words-from">Reading the command…</p>
      ) : !found ? (
        <p className="in-words-from">The command could not be read.</p>
      ) : (
        <>
          <p className="in-words-from">{found.description === null ? "The agent gave no description." : "The description is the agent's own."}</p>
          <Explain shell={found.shell} command={found.command} />
        </>
      )}
    </div>
  );
}

/** The model's answer to a command, the button that asks for it, or why there is none. */
export function Explain({ shell, command }: { shell: string | null; command: string }) {
  const key = explainKey(shell, command);
  const kept = useHive((s) => s.explained[key]);
  const explain = useHive((s) => s.explain);
  const cancel = useHive((s) => s.cancelExplain);
  const openSettingsAt = useHive((s) => s.openSettingsAt);
  const server = useHive((s) => s.settings?.localServers.find((k) => k.id === s.settings?.explainServer) ?? null);
  const ask = (label: string) => (
    <Tip text={`Ask ${server?.name ?? "a local model"} what this command does`}>
      <button type="button" className="button" onClick={() => void explain(shell, command)}>
        {label}
      </button>
    </Tip>
  );
  if (kept?.state === "working")
    return (
      <div className="explain" role="status">
        <span className="in-words-from">{kept.by} is reading the command…</span>
        <button type="button" className="button" onClick={() => cancel(key)}>
          Cancel
        </button>
      </div>
    );
  if (kept?.state === "done")
    return (
      <div className="explained" role="group" aria-label={`Explained by ${kept.by}`}>
        <Explanation text={kept.text} />
        {kept.again !== undefined && (
          <span className="tool-error" role="alert">
            {kept.again}
          </span>
        )}
        <div className="explain">
          <span className="in-words-from">Explained by {kept.by}. A model can be wrong; the command is what runs.</span>
          {server && ask("Explain again")}
        </div>
      </div>
    );
  if (!server)
    return (
      <div className="explain">
        <span className="in-words-from">Pick a local model in Settings to have commands explained.</span>
        <button type="button" className="button" onClick={() => openSettingsAt("local")}>
          Open Settings
        </button>
      </div>
    );
  return (
    <div className="explain">
      {kept?.state === "failed" && (
        <span className="tool-error" role="alert">
          {kept.why}
        </span>
      )}
      {ask(kept?.state === "failed" ? "Try again" : "Explain")}
    </div>
  );
}

/** The answer as plain text: its lines, its bullets, and what the command changes set apart. */
function Explanation({ text }: { text: string }) {
  const lines = text.split("\n").map((l) => l.trim()).filter(Boolean);
  return (
    <>
      {lines.map((line, i) => {
        const bullet = /^[-*•]\s+/.exec(line);
        const kind = bullet ? "explained-step" : /^\**changes\b/i.test(line) ? "explained-changes" : undefined;
        return (
          <p key={i} className={kind}>
            {bullet ? line.slice(bullet[0].length) : line}
          </p>
        );
      })}
    </>
  );
}
