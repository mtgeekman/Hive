// Folding a run of tool calls to one line (7b.51, the user's request of 2026-12-26), so what an
// agent writes is not lost among its calls. Everything between two pieces of a session's text
// (its calls and its thinking) is one group, across the replies it spans; a group of one call
// stays as it is, folding it would save nothing. The newest stays open while the turn works. An
// open group's rows are the chat's own rows under its line, so a long one stays virtualized.

import type { Item, ReplyBlock, Settings, ToolCall } from "../generated/core";
import { mcpName } from "./calls";
import type { Row } from "./rows";

/** The blocks of a reply a row shows, `to` left out. */
export type Part = { from: number; to: number };

/** The fewest calls a group folds. */
const FOLD_FROM = 2;

/** Whether the chat folds in `session`: as last picked in it, else in its project, else folded. */
export function foldsIn(settings: Pick<Settings, "toolFolds"> | null | undefined, project: string | null, session: string): boolean {
  const kept = settings?.toolFolds;
  return kept?.sessions[session] ?? (project === null ? undefined : kept?.projects[project]) ?? true;
}

/** Whether a block is work to fold: thinking and calls, but not what a call asked the user or found for them. */
function isWork(block: ReplyBlock): boolean {
  if (block.kind === "thinking") return true;
  if (block.kind === "text") return block.text.trim() === "";
  if (block.kind !== "tool") return false;
  const detail = block.result?.detail?.kind;
  return detail !== "answers" && detail !== "findings" && detail !== "sent";
}

type Piece = { item: Item } & Part;

function blocksOf(piece: Piece): ReplyBlock[] {
  return piece.item.body.kind === "reply" ? piece.item.body.blocks.slice(piece.from, piece.to) : [];
}

/** A piece as a row: the item's own when it is the whole of it. */
function rowOf({ item, from, to }: Piece): Row {
  const whole = from === 0 && (item.body.kind !== "reply" || to === item.body.blocks.length);
  return whole ? { kind: "item", item } : { kind: "item", item, part: { from, to } };
}

/**
 * `rows` with each group of calls folded. `opened`: whether the user opened (or closed) the group
 * with this id, undefined where they did neither; `working`: the turn runs, so its last group is open.
 */
export function foldRows(rows: Row[], opened: (id: string) => boolean | undefined, working: boolean): Row[] {
  const out: Row[] = [];
  // The last piece put out, which the next one of the same item joins.
  let last: Piece | null = null;
  const put = (piece: Piece) => {
    if (last && last.item === piece.item && last.to === piece.from) {
      last = { ...last, to: piece.to };
      out[out.length - 1] = rowOf(last);
    } else {
      last = piece;
      out.push(rowOf(piece));
    }
  };
  let group: Piece[] = [];
  const flush = (newest: boolean) => {
    const calls = group.flatMap(blocksOf).filter((b): b is { kind: "tool" } & ToolCall => b.kind === "tool");
    if (calls.length < FOLD_FROM) group.forEach(put);
    else {
      const id = `fold:${calls[0]!.id}`;
      const open = opened(id) ?? (newest && working);
      out.push({ kind: "fold", id, items: group.map((p) => p.item), calls, open });
      last = null;
      if (open) group.forEach(put);
    }
    group = [];
  };
  for (const row of rows) {
    if (row.kind !== "item" || row.item.body.kind !== "reply" || row.item.body.apiError !== null || row.item.body.blocks.length === 0) {
      flush(false);
      last = null;
      out.push(row);
      continue;
    }
    const { item } = row;
    row.item.body.blocks.forEach((block, i) => {
      const piece = { item, from: i, to: i + 1 };
      if (isWork(block)) {
        const before = group[group.length - 1];
        if (before?.item === item) before.to = i + 1;
        else group.push(piece);
      } else {
        flush(false);
        put(piece);
      }
    });
  }
  flush(true);
  return out;
}

/** What a folded group's line says: its calls by name, how many failed and how many files they changed. */
export function foldLine(calls: ToolCall[]): { names: string; failed: number; files: number } {
  const counts = new Map<string, number>();
  const files = new Set<string>();
  for (const call of calls) {
    const name = mcpName(call.name)?.tool ?? call.name;
    counts.set(name, (counts.get(name) ?? 0) + 1);
    if (call.result?.detail?.kind === "patch") files.add(call.subject ?? call.id);
  }
  const names = [...counts].map(([name, n]) => (n > 1 ? `${name} ×${n}` : name)).join(", ");
  return { names, failed: calls.filter((c) => c.result?.isError).length, files: files.size };
}

/** The row holding what the row keyed `key` showed, once folding moved it; -1 when none does. */
export function rowHolding(rows: Row[], key: string): number {
  const id = key.replace(/#\d+$/, "");
  const call = id.startsWith("fold:") ? id.slice("fold:".length) : null;
  const holds = (item: Item, part?: Part) =>
    call === null
      ? item.id === id
      : item.body.kind === "reply" && item.body.blocks.slice(part?.from, part?.to).some((b) => b.kind === "tool" && b.id === call);
  return rows.findIndex((row) => (row.kind === "item" ? holds(row.item, row.part) : "items" in row && row.items.some((i) => holds(i))));
}

/**
 * The row a search's match in `itemId` is in. A reply split by folding is in more than one: the
 * piece whose text holds the words, else a closed group of its calls, else a piece with calls.
 */
export function rowOfMatch(rows: Row[], itemId: string, query: string): number {
  const at = rows.flatMap((row, i) => {
    const items = row.kind === "item" ? [row.item] : "items" in row && !(row.kind === "fold" && row.open) ? row.items : [];
    return items.some((item) => item.id === itemId) ? [i] : [];
  });
  if (at.length < 2) return at[0] ?? -1;
  const words = query.toLowerCase();
  const shown = (i: number): ReplyBlock[] => {
    const row = rows[i]!;
    return row.kind === "item" && row.item.body.kind === "reply" ? row.item.body.blocks.slice(row.part?.from, row.part?.to) : [];
  };
  return (
    at.find((i) => shown(i).some((b) => b.kind === "text" && b.text.toLowerCase().includes(words))) ??
    at.find((i) => rows[i]!.kind === "fold") ??
    at.find((i) => shown(i).some((b) => b.kind === "tool")) ??
    at[0]!
  );
}
