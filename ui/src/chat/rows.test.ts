import { describe, expect, test } from "vitest";
import type { Item } from "../generated/core";
import { inputLine, rows } from "./rows";

function prompt(id: string, abandoned: boolean): Item {
  return {
    id,
    pos: 0,
    time: null,
    abandoned,
    body: { kind: "prompt", text: id, attachments: [], queued: false, source: null },
  };
}

describe("session rows", () => {
  test("a run of abandoned items folds into one row", () => {
    const folded = rows([
      prompt("a", false),
      prompt("b", true),
      prompt("c", true),
      prompt("d", false),
      prompt("e", true),
    ]);
    const label = (r: (typeof folded)[number]) =>
      r.kind === "item" ? r.item.id : r.kind === "abandoned" ? `[${r.items.map((i) => i.id).join("")}]` : r.id;
    expect(folded.map(label)).toEqual([
      "a",
      "[bc]",
      "d",
      "[e]",
    ]);
  });

  test("a tool's input shows its first string field's first line, shortened", () => {
    expect(inputLine('{"command":"ls -la\\npwd","timeout":5}')).toBe("ls -la");
    expect(inputLine('{"path":"' + "x".repeat(200) + '"}', 20)).toBe("x".repeat(19) + "…");
    expect(inputLine('{"command":"cut off')).toBe('{"command":"cut off');
    expect(inputLine("[1,2]")).toBe("[1,2]");
  });
});
