// Phase 7b.35's code review: each test names its finding.

import { describe, expect, test } from "vitest";
import { needsYou } from "./chat/live";
import type { LiveState } from "./generated/core";

/** Only the lists needsYou reads, every one empty. */
const quiet = { cards: [], sites: [], proposals: [], elicitations: [], agentCards: [] } as unknown as LiveState;

describe("7b.35 review", () => {
  test("finding 1: an MCP server's question, or an agent waiting to start, needs the user", () => {
    expect(needsYou(quiet)).toBe(false);
    const asked = { ...quiet, elicitations: [{ requestId: "e1", server: "hive-ask", message: "Which?", fields: [], sinceMs: 1 }] };
    expect(needsYou(asked)).toBe(true);
    // Core counts an agent's start card too (its sibling).
    const agent = { ...quiet, agentCards: [{ requestId: "a1", model: "qwen", mode: "readOnly" as const, task: "t" }] };
    expect(needsYou(agent)).toBe(true);
  });
});
