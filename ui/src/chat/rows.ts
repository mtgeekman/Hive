// How the chat groups items: a run of abandoned items (a rewind, an edited prompt, a retried
// reply) folds into one "earlier attempt" row, as the user decided for the render model in
// Phase 3, and so does a run of the parent session's messages the CLI copied into a subagent's
// transcript (Phase 7b.50). After the items read from the transcript come the live rows (Phase 5b): messages on
// their way, the reply being written, permission cards, preview site cards (Phase 7b.6) and
// proposals to change the project's notes (Phase 7b.7).

import type {
  Item,
  LiveState,
  Overlay,
  OverlayBlock,
  PermissionCard,
  ProposalCard,
  SentPrompt,
  SiteCard,
  AgentCard,
  ElicitationCard,
  ToolCall,
} from "../generated/core";
import type { Part } from "./folds";
import { onTheirWay, unlanded } from "./live";

export type Row =
  // `part`: the reply's blocks it shows, when folding split it (7b.51); the whole without one.
  | { kind: "item"; item: Item; part?: Part }
  | { kind: "fold"; id: string; items: Item[]; calls: ToolCall[]; open: boolean }
  | { kind: "abandoned"; id: string; items: Item[] }
  | { kind: "background"; id: string; items: Item[] }
  | { kind: "sent"; id: string; prompt: SentPrompt }
  | { kind: "streaming"; id: string; blocks: OverlayBlock[] }
  | { kind: "card"; id: string; card: PermissionCard }
  | { kind: "site"; id: string; card: SiteCard }
  | { kind: "proposal"; id: string; card: ProposalCard }
  | { kind: "elicitation"; id: string; card: ElicitationCard }
  | { kind: "agent"; id: string; card: AgentCard };

/** The rows a live session adds below its transcript's, each gone once its line is read. */
export function liveRows(live: LiveState | undefined, overlay: Overlay | null | undefined, items: Item[], before?: readonly string[]): Row[] {
  const out: Row[] = onTheirWay(live, items, before).map((prompt) => ({ kind: "sent", id: `sent:${prompt.uuid}`, prompt }));
  const blocks = unlanded(overlay, items);
  if (blocks.length > 0) out.push({ kind: "streaming", id: `streaming:${overlay?.messageId ?? ""}`, blocks });
  for (const card of live?.cards ?? []) out.push({ kind: "card", id: `card:${card.requestId}`, card });
  for (const card of live?.sites ?? []) out.push({ kind: "site", id: `site:${card.requestId}`, card });
  for (const card of live?.proposals ?? []) out.push({ kind: "proposal", id: `proposal:${card.requestId}`, card });
  for (const card of live?.elicitations ?? []) out.push({ kind: "elicitation", id: `elicitation:${card.requestId}`, card });
  for (const card of live?.agentCards ?? []) out.push({ kind: "agent", id: `agent:${card.requestId}`, card });
  return out;
}

export function rows(items: Item[]): Row[] {
  const out: Row[] = [];
  for (const item of items) {
    // A subagent's report shows on the row of the call that started it, once that is read.
    if (item.body.kind === "handback" && item.body.call !== null) continue;
    const last = out[out.length - 1];
    const fold = item.abandoned ? "abandoned" : item.body.kind === "background" ? "background" : null;
    if (fold === null) out.push({ kind: "item", item });
    else if (last?.kind === fold) last.items.push(item);
    else out.push({ kind: fold, id: `${fold}:${item.id}`, items: [item] });
  }
  return out;
}

/** The first line of a tool's input, shortened for a one-line row. */
export function inputLine(text: string, max = 120): string {
  let shown = text;
  try {
    const value: unknown = JSON.parse(text);
    if (value && typeof value === "object" && !Array.isArray(value)) {
      const first = Object.values(value as Record<string, unknown>).find((v) => typeof v === "string");
      if (typeof first === "string") shown = first;
    }
  } catch {
    // A cut preview is not whole JSON; show it as it is.
  }
  const line = shown.split("\n")[0] ?? "";
  return line.length > max ? `${line.slice(0, max - 1)}…` : line;
}
