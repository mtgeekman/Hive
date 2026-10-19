import { describe, expect, test } from "vitest";
import { HIGHLIGHT_LINE_MAX, highlight } from "./code";

describe("code highlighting", () => {
  // highlight.js is quadratic on one very long token: 20,000 characters of one identifier took
  // 232 ms and 50,000 about 1.5 s (2026-10-19), freezing the chat while a block drew.
  test("a block with a line too long to highlight cheaply shows as plain text", () => {
    const blob = `const data = "${"A".repeat(HIGHLIGHT_LINE_MAX)}";`;
    expect(highlight(blob, "typescript")).toBeNull();
    expect(highlight(`fn main() {\n    let x = 1;\n}`, "rust")).toContain("hljs-keyword");
  });
});
