// Phase 7b.2, tool call tracking: the rules the inspector, the table and the timeline share.

import { describe, expect, test } from "vitest";
import type { CallRecord } from "../generated/core";
import { axis, frontMatter, lanes, layoutOf, mcpName, shapeOf, totals } from "./calls";

const at = (s: number) => new Date(Date.UTC(2026, 9, 23, 10, 0, 0) + s * 1000).toISOString();

function call(id: string, name: string, start: number, end: number | null, extra: Partial<CallRecord> = {}): CallRecord {
  return {
    id,
    name,
    subject: null,
    item: `reply:${id}`,
    started: at(start),
    ended: end === null ? null : at(end),
    failed: false,
    error: null,
    job: null,
    inputBytes: 10,
    outputBytes: end === null ? null : 20,
    ...extra,
  };
}

describe("a tool's name", () => {
  test("an MCP tool's is its server and tool", () => {
    expect(mcpName("mcp__rustwiki__read_page")).toEqual({ server: "rustwiki", tool: "read_page" });
    expect(mcpName("mcp__webpage-to-markdown__fetch_as_markdown")).toEqual({ server: "webpage-to-markdown", tool: "fetch_as_markdown" });
    expect(mcpName("Bash")).toBeNull();
    expect(mcpName("mcp__broken")).toBeNull();
  });

  test("picks the inspector's layout", () => {
    expect(["Bash", "PowerShell", "Monitor"].map(layoutOf)).toEqual(["shell", "shell", "shell"]);
    expect(["Edit", "MultiEdit", "Write", "Read", "NotebookEdit"].map(layoutOf)).toEqual(["file", "file", "file", "file", "file"]);
    expect(["Grep", "Glob", "WebFetch", "WebSearch"].map(layoutOf)).toEqual(["search", "search", "search", "search"]);
    expect(["Agent", "Task"].map(layoutOf)).toEqual(["agent", "agent"]);
    expect(layoutOf("mcp__rustwiki__write_page")).toBe("rustwiki");
    expect(layoutOf("mcp__codegraph__get_callers")).toBe("mcp");
    expect(layoutOf("TodoWrite")).toBe("other");
  });
});

describe("a response's shape", () => {
  test("JSON, Markdown or text, by what it holds", () => {
    expect(shapeOf('{"a": 1}')).toBe("json");
    expect(shapeOf(" [1, 2]")).toBe("json");
    expect(shapeOf("{not json")).toBe("text");
    expect(shapeOf("# Title\n\nbody")).toBe("markdown");
    expect(shapeOf("Some **bold** text\n\n- a list")).toBe("markdown");
    expect(shapeOf("```rust\nfn main() {}\n```")).toBe("markdown");
    expect(shapeOf("total 40\ndrwxr-xr-x 1 a b 0 .")).toBe("text");
  });

  test("a page's front matter is read apart from its body", () => {
    expect(frontMatter('---\ntitle: "Deferred"\ntags: [a, b]\n---\n\n# Deferred\n')).toEqual({
      fields: [
        ["title", '"Deferred"'],
        ["tags", "[a, b]"],
      ],
      body: "# Deferred\n",
    });
    expect(frontMatter("# No front matter")).toEqual({ fields: [], body: "# No front matter" });
    expect(frontMatter("---\nunclosed: yes\n# Body")).toEqual({ fields: [], body: "---\nunclosed: yes\n# Body" });
  });
});

describe("the table's totals", () => {
  test("per tool: calls, failures and time, the most called first", () => {
    const calls = [
      call("a", "Bash", 0, 2),
      call("b", "Read", 2, 3),
      call("c", "Bash", 3, 7, { failed: true }),
      call("d", "Bash", 8, null),
    ];
    expect(totals(calls)).toEqual([
      { name: "Bash", calls: 3, failed: 1, seconds: 6 },
      { name: "Read", calls: 1, failed: 0, seconds: 1 },
    ]);
  });
});

describe("the timeline", () => {
  test("calls made together take lanes; a lane is reused once its call has ended", () => {
    const calls = [call("a", "Read", 0, 4), call("b", "Grep", 1, 2), call("c", "Glob", 1, 3), call("d", "Bash", 2.5, 5), call("e", "Bash", 6, 7)];
    expect(lanes(calls, Date.parse(at(10)), null).map((p) => [p.call.id, p.lane])).toEqual([
      ["a", 0],
      ["b", 1],
      ["c", 2],
      ["d", 1],
      ["e", 0],
    ]);
  });

  test("a call with no result yet, in the turn still working, runs to now; one with no times is left out", () => {
    const placed = lanes([{ ...call("b", "Bash", 0, 1), started: null }, call("a", "Bash", 0, null)], Date.parse(at(30)), Date.parse(at(0)));
    expect(placed.map((p) => [p.call.id, p.end - p.start])).toEqual([["a", 30_000]]);
  });

  test("time is drawn to scale, and an idle stretch past the gap is cut to it", () => {
    const placed = lanes([call("a", "Read", 0, 2), call("b", "Read", 1, 3), call("c", "Bash", 600, 601)], Date.parse(at(700)), null);
    // 10 px a second; a gap drawn at most 30 px.
    const { x, width, gaps } = axis(placed, 10, 30);
    expect(x(Date.parse(at(0)))).toBe(0);
    expect(x(Date.parse(at(3)))).toBe(30);
    expect(x(Date.parse(at(600)))).toBe(60);
    expect(x(Date.parse(at(601)))).toBe(70);
    expect(width).toBe(70);
    expect(gaps).toEqual([{ x: 30, seconds: 597 }]);
  });

  test("the time at a place is what x puts there, in a call and in a gap drawn short", () => {
    const placed = lanes([call("a", "Read", 0, 3), call("c", "Bash", 600, 601)], Date.parse(at(700)), null);
    const { x, timeAt } = axis(placed, 10, 30);
    expect(timeAt(0)).toBe(Date.parse(at(0)));
    expect(timeAt(20)).toBe(Date.parse(at(2)));
    expect(timeAt(60)).toBe(Date.parse(at(600)));
    expect(timeAt(70)).toBe(Date.parse(at(601)));
    // Halfway across the gap is halfway through the pause it stands for.
    expect(timeAt(45)).toBeCloseTo(Date.parse(at(301.5)), 3);
    expect(x(timeAt(45))).toBeCloseTo(45, 6);
  });
});
