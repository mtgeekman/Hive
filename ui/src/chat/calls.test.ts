// Phase 7b.2, tool call tracking: the rules the inspector, the table and the timeline share.

import { describe, expect, test } from "vitest";
import type { CallRecord } from "../generated/core";
import { axis, drawnNear, frontMatter, lanes, layoutOf, mcpName, shapeOf, totals, WHOLE } from "./calls";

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

describe("the timeline on thousands of calls (item 98)", () => {
  // A call of 1 s every 2 s, a long pause every 100 calls.
  const many = Array.from({ length: 5000 }, (_, i) => {
    const start = i * 2 + Math.floor(i / 100) * 1000;
    return call(`c${i}`, "Read", start, start + 1);
  });
  const placed = lanes(many, 0, null);
  const { x, timeAt, width, gaps } = axis(placed, 10, 40);

  test("each call sits where the stretches before it put it", () => {
    for (const i of [0, 1, 99, 100, 101, 2500, 4999]) {
      // 20 px for each call before it, and each pause before it drawn 40 px, not 10.
      const pauses = Math.floor(i / 100);
      const start = i * 2 + pauses * 1000;
      expect(x(Date.parse(at(start)))).toBeCloseTo(i * 20 + pauses * 30, 6);
    }
    expect(gaps).toHaveLength(49);
    expect(width).toBeCloseTo(x(Date.parse(at(4999 * 2 + 49 * 1000 + 1))), 6);
  });

  test("a time and a place are found from each other, in calls and in gaps", () => {
    for (const px of [0, 5, 19, 20, 1990, 2015, 2031, 50000, width]) {
      expect(x(timeAt(px))).toBeCloseTo(px, 3);
    }
  });

  test("a time before the first call and one after the last read on from the nearest stretch", () => {
    const first = Date.parse(at(0));
    expect(x(first - 1000)).toBeCloseTo(-10, 6);
    const last = Date.parse(at(4999 * 2 + 49 * 1000 + 1));
    expect(x(last + 1000)).toBeCloseTo(width + 10, 6);
    expect(timeAt(-10)).toBeCloseTo(first - 1000, 3);
  });

  test("no calls sit at nothing", () => {
    const none = axis([], 10, 40);
    expect(none.x(5)).toBe(0);
    expect(none.timeAt(5)).toBe(0);
    expect(none.width).toBe(0);
  });

  test("calls made together at one moment sit at one place", () => {
    const together = lanes([call("a", "Read", 0, 0), call("b", "Read", 0, 0), call("c", "Read", 5, 6)], 0, null);
    const { x: at0, timeAt: time0 } = axis(together, 10, 100);
    expect(at0(Date.parse(at(0)))).toBe(0);
    expect(at0(Date.parse(at(5)))).toBe(50);
    expect(time0(50)).toBe(Date.parse(at(5)));
  });
});

describe("what the timeline draws around its view (item 98)", () => {
  test("a view past the view each way", () => {
    expect(drawnNear(null, 1000, 800)).toEqual({ from: 200, to: 2600 });
  });

  test("the same stretch while the view is half a view inside it", () => {
    const drawn = { from: 200, to: 2600 };
    expect(drawnNear(drawn, 1000, 800)).toBe(drawn);
    expect(drawnNear(drawn, 600, 800)).toBe(drawn);
    expect(drawnNear(drawn, 1400, 800)).toBe(drawn);
  });

  test("anew once it comes nearer an edge than that", () => {
    const drawn = { from: 200, to: 2600 };
    expect(drawnNear(drawn, 599, 800)).toEqual({ from: -201, to: 2199 });
    expect(drawnNear(drawn, 1401, 800)).toEqual({ from: 601, to: 3001 });
  });

  test("a wider view asks for more", () => {
    expect(drawnNear({ from: 200, to: 2600 }, 1000, 1400)).toEqual({ from: -400, to: 3800 });
  });

  test("a view of no width is not laid out: all of it", () => {
    expect(drawnNear(null, 0, 0)).toBe(WHOLE);
    expect(drawnNear({ from: 0, to: 10 }, 5000, 0)).toBe(WHOLE);
  });

  test("all of it is let go once the view has a width", () => {
    expect(drawnNear(WHOLE, 1000, 800)).toEqual({ from: 200, to: 2600 });
  });
});
