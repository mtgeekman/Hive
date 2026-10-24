import { describe, expect, test } from "vitest";
import type { ToolCall } from "../generated/core";
import { duration, headLines, relativePath, shortName, span, tokens, toolMeta } from "./format";

const at = (s: number) => new Date(Date.UTC(2026, 9, 19, 10, 0, 0) + s * 1000).toISOString();

describe("format", () => {
  test("durations read in seconds, then minutes, then hours", () => {
    expect(duration(at(0), at(4.2))).toBe("4.2s");
    expect(duration(at(0), at(42))).toBe("42s");
    expect(duration(at(0), at(72))).toBe("1m 12s");
    expect(duration(at(0), at(3780))).toBe("1h 3m");
  });

  test("a length is rounded before its unit is chosen (re-review RR6)", () => {
    expect(span(9.94)).toBe("9.9s");
    expect(span(9.97)).toBe("10s");
    expect(span(59.6)).toBe("1m 0s");
    expect(span(119.7)).toBe("2m 0s");
    expect(span(3599.6)).toBe("1h 0m");
    expect(span(0)).toBe("0.0s");
  });

  test("a missing or backwards time gives no duration", () => {
    expect(duration(null, at(1))).toBeNull();
    expect(duration(at(1), null)).toBeNull();
    expect(duration(at(5), at(1))).toBeNull();
    expect(duration("not a time", at(1))).toBeNull();
  });

  test("token counts shorten to k and M", () => {
    expect(tokens(999)).toBe("999 tokens");
    expect(tokens(1200)).toBe("1.2k tokens");
    expect(tokens(41_003)).toBe("41k tokens");
    expect(tokens(2_000_000)).toBe("2M tokens");
  });

  test("a path inside the project shows relative to it, whatever the slashes and case", () => {
    expect(relativePath("E:\\dev\\atlas\\src\\a.rs", "E:\\dev\\atlas")).toBe("src/a.rs");
    expect(relativePath("e:/DEV/atlas/src/a.rs", "E:\\dev\\atlas\\")).toBe("src/a.rs");
    expect(relativePath("E:\\dev\\atlas-two\\a.rs", "E:\\dev\\atlas")).toBe("E:\\dev\\atlas-two\\a.rs");
    expect(relativePath("C:\\x.rs", null)).toBe("C:\\x.rs");
  });

  test("short names take two initials, else two letters", () => {
    expect(shortName("GitMeteor")).toBe("GM");
    expect(shortName("votv-vr")).toBe("vv");
    expect(shortName("hermes_agent")).toBe("ha");
    expect(shortName("hive")).toBe("hi");
  });

  test("a tool row's meta comes from its result's detail", () => {
    const call = (detail: NonNullable<ToolCall["result"]>["detail"]): ToolCall => ({
      id: "t",
      name: "Read",
      subject: null,
      agent: null,
      background: false,
      job: null,
      jobState: null,
      time: null,
      input: { text: "", fullLen: 0, source: { offset: 0, len: 0, block: 0 } },
      reports: [],
      result: {
        text: { text: "", fullLen: 0, source: { offset: 0, len: 0, block: 0 } },
        isError: false,
        images: [],
        time: null,
        detail,
        launched: false,
        task: null,
      },
    });
    expect(toolMeta(call({ kind: "lines", lines: 186, total: 186 }))).toBe("186 lines");
    expect(toolMeta(call({ kind: "lines", lines: 50, total: 400 }))).toBe("50 of 400 lines");
    expect(toolMeta(call({ kind: "matches", files: 6, lines: 23 }))).toBe("23 matches · 6 files");
    expect(toolMeta(call({ kind: "matches", files: 1, lines: null }))).toBe("1 file");
    expect(toolMeta(call(null))).toBeNull();
    expect(toolMeta({ ...call(null), result: null })).toBeNull();
  });

  test("output is cut to its first lines, counting the rest", () => {
    expect(headLines("a\nb\nc\n", 2)).toEqual({ lines: ["a", "b"], more: 1 });
    expect(headLines("a", 5)).toEqual({ lines: ["a"], more: 0 });
  });
});
