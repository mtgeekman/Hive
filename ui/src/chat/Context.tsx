// The context, and what fills it (Phase 7b.3, decided 2026-10-24): the right panel's Context row
// opens into the breakdown the session's process gives (`get_context_usage`), asked when the row
// opens and again as each turn ends while it is open, never by itself. A session with no process
// running shows the transcript's total only: opening the row never starts a process (pillar 2).

import { useEffect, useState } from "react";
import { Tip } from "../chrome/Tip";
import type { ContextBreakdown, ContextPart, LiveState } from "../generated/core";
import { errorText } from "../ipc";
import { type ContextList, useHive } from "../store";
import { compactMark, compactSuggested } from "./compact";
import { LISTS } from "./ContextDialog";
import { tokens } from "./format";

/** A part's share of the context's room, in words: "1.5%", "<0.1%". */
export function share(part: number, max: number): string {
  if (max <= 0) return "";
  const percent = (part / max) * 100;
  if (percent > 0 && percent < 0.1) return "<0.1%";
  return `${percent < 10 ? percent.toFixed(1).replace(/\.0$/, "") : Math.round(percent)}%`;
}

/** The Context fact: the transcript's total, opening into the breakdown. */
export function ContextFact({ session, total, live }: { session: string; total: number | null; live: LiveState | undefined }) {
  const [open, setOpen] = useState(false);
  const breakdown = useHive((s) => s.contexts[session]);
  const readContext = useHive((s) => s.readContext);
  const send = useHive((s) => s.send);
  const [problem, setProblem] = useState<string | null>(null);
  // Past the mark set in Settings, Compact stands out (item 192); it is only ever suggested.
  const compactAt = useHive((s) => s.settings?.compactAt ?? null);
  const suggested = compactSuggested(total, compactAt);
  // A process that has answered `initialize`, as p34 asked it.
  const running = live?.process.kind === "live" && live.info !== null;
  // Compact (Phase 7b.7, item 42, decided 2026-10-28): only while the session's process runs and
  // no turn does, and with no confirmation; `/compact` goes as a message, as typed.
  const compactable = live?.process.kind === "live" && live.turn.kind === "idle";
  const turns = live?.turns ?? 0;
  // Asked when it opens, when a process starts while it is open, and as each turn ends.
  useEffect(() => {
    if (!open || !running) return;
    let current = true;
    readContext(session).then(
      () => {
        if (current) setProblem(null);
      },
      (e: unknown) => {
        if (current) setProblem(errorText(e));
      },
    );
    return () => {
      current = false;
    };
  }, [open, running, turns, session, readContext]);
  return (
    <>
      <dt>Context</dt>
      <dd className="context-row">
        <Tip text="What fills the context">
          <button type="button" className="context-toggle" aria-expanded={open} aria-label={`Context: ${total !== null ? tokens(total) : "unknown"}`} onClick={() => setOpen(!open)}>
            {total !== null ? tokens(total) : "Unknown"}
          </button>
        </Tip>
        <Tip
          text={`${suggested ? `Past ${compactMark(compactAt!)} tokens, the mark in Settings: compacting is suggested. ` : ""}${compactable ? "Sends /compact to the session" : "While the session's process runs and no turn does"}`}
        >
          <button
            type="button"
            className={`panel-more context-compact${suggested ? " suggested" : ""}`}
            aria-description={suggested ? "Suggested: the context is past the mark in Settings" : undefined}
            disabled={!compactable}
            onClick={() => void send(session, "/compact", [])}
          >
            Compact
          </button>
        </Tip>
      </dd>
      {open && (
        <dd className="context-detail">
          {!running ? (
            <p className="panel-empty">Hive reads what fills the context from the session's process, and none is running.</p>
          ) : problem || live.contextFailed ? (
            <p className="panel-empty">Hive could not read what fills the context: {problem ?? live.contextFailed}</p>
          ) : breakdown ? (
            <Breakdown breakdown={breakdown} />
          ) : (
            <p className="panel-empty">Reading the context{"…"}</p>
          )}
        </dd>
      )}
    </>
  );
}

function Breakdown({ breakdown }: { breakdown: ContextBreakdown }) {
  const { total, max, parts } = breakdown;
  return (
    <>
      <p className="context-total">
        {tokens(total)} of {tokens(max).replace(" tokens", "")} ({share(total, max)})
        {breakdown.autoCompactAt !== null && <span className="context-note"> · compacts at {tokens(breakdown.autoCompactAt).replace(" tokens", "")}</span>}
      </p>
      <div className="context-bar" aria-hidden="true">
        {/* What is in the context only: deferred tools load when asked for, and the buffer is
            room kept free (review RV4). */}
        {parts
          .filter((p) => p.kind === "used")
          .map((p, i) => (
            <span key={i} className={`context-seg ${p.kind}`} style={{ width: `${(p.tokens / Math.max(1, max)) * 100}%` }} />
          ))}
      </div>
      <ul className="context-parts" aria-label="What fills the context">
        {parts.map((p, i) => (
          <li key={i}>
            <Row part={p} max={max} />
            {p.name === "Messages" && breakdown.messages.length > 0 && (
              <ul className="context-sub" aria-label="The messages, by kind">
                {breakdown.messages.map((m, j) => (
                  <li key={j}>
                    <Row part={m} max={max} />
                  </li>
                ))}
              </ul>
            )}
          </li>
        ))}
      </ul>
      <Listed session={breakdown.session} list="skills" label="The skills listed" items={breakdown.skills} max={max} />
      <Listed session={breakdown.session} list="memoryFiles" label="The memory files" items={breakdown.memoryFiles} max={max} />
      <Listed session={breakdown.session} list="mcpTools" label="The MCP tools" items={breakdown.mcpTools} max={max} />
      <Listed session={breakdown.session} list="agents" label="The agents" items={breakdown.agents} max={max} />
    </>
  );
}

/** A list the breakdown names and folds, shown only when it has anything in it; Details opens it whole. */
function Listed({ session, list, label, items, max }: { session: string; list: ContextList; label: string; items: ContextPart[]; max: number }) {
  const [open, setOpen] = useState(false);
  const openContextList = useHive((s) => s.openContextList);
  if (items.length === 0) return null;
  const name = LISTS[list].title;
  return (
    <div className="context-listed">
      <button type="button" className="panel-more" aria-expanded={open} onClick={() => setOpen(!open)}>
        {name} ({items.length})
      </button>
      <Tip text={`${name} whole, with a filter and what the CLI says of each`}>
        <button type="button" className="panel-more context-details" aria-label={`Details: ${name}`} onClick={() => openContextList(session, list)}>
          Details
        </button>
      </Tip>
      {open && (
        <ul className="context-sub" aria-label={label}>
          {items.map((item, i) => (
            <li key={i}>
              <Row part={item} max={max} />
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function Row({ part, max }: { part: ContextPart; max: number }) {
  return (
    <span className={`context-row ${part.kind}`}>
      <span className={`context-key ${part.kind}`} aria-hidden="true" />
      <span className="context-name">{part.name}</span>
      <span className="context-tokens mono">{tokens(part.tokens).replace(" tokens", "")}</span>
      <span className="context-share mono">{share(part.tokens, max)}</span>
    </span>
  );
}
