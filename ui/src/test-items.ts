// For the UI tests: a session's rows as the store holds them. The chat is virtualized, so rows
// above the one the reader is looking at are not in the DOM until scrolled to; a test about
// which rows were loaded reads them here.

import type { Item } from "./generated/core";
import { useHive } from "./store";

/** The first line a row shows: a prompt's text, or a reply's first text block. */
function firstLine(item: Item): string {
  const body = item.body;
  if (body.kind === "prompt") return body.text.split("\n")[0]!;
  if (body.kind === "reply") {
    const text = body.blocks.find((b) => b.kind === "text");
    return text?.kind === "text" ? text.text.split("\n")[0]! : "";
  }
  return "";
}

export function loaded(session: string): string[] {
  return (useHive.getState().sessions[session]?.items ?? []).map(firstLine);
}
