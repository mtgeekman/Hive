// Phase 7b.17, item 163: a review's report reads as a list, not as the call's JSON.

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { ToolRow } from "./chat/ToolRow";
import type { Finding, ToolCall } from "./generated/core";
import { useHive } from "./store";

const initial = useHive.getState();

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

function finding(extra: Partial<Finding>): Finding {
  return {
    file: "crates/a.rs",
    line: 56,
    shortSummary: "The guard is bypassed",
    summary: "The whole summary",
    failureScenario: "What goes wrong",
    category: "correctness",
    verdict: null,
    outcome: null,
    ...extra,
  };
}

function call(findings: Finding[], leftOut = 0): ToolCall {
  return {
    id: "t",
    name: "ReportFindings",
    subject: null,
    agent: null,
    background: false,
    job: null,
    jobState: null,
    time: null,
    input: { text: '{"raw":"json"}', fullLen: 14, source: { offset: 0, len: 14, block: 0 } },
    reports: [],
    result: {
      text: { text: "2 findings reported.", fullLen: 20, source: { offset: 3, len: 20, block: 0 } },
      isError: false,
      images: [],
      time: null,
      detail: { kind: "findings", level: "high", findings, leftOut },
      launched: false,
      task: null,
    },
  };
}

const ROOT = "E:/dev/atlas";

describe("a review's report", () => {
  test("lists its findings as ranked, and shows no JSON", () => {
    render(<ToolRow session="s" call={call([finding({ shortSummary: "First" }), finding({ shortSummary: "Second" })])} root={ROOT} />);
    expect(screen.getByRole("button", { name: /Review 2 findings · high/ })).toBeDefined();
    const items = screen.getAllByRole("listitem");
    expect(items.map((item) => item.textContent?.slice(0, 5))).toEqual(["First", "Secon"]);
    expect(screen.queryByText(/raw/)).toBeNull();
  });

  test("keeps the detail a click away", () => {
    render(<ToolRow session="s" call={call([finding({ verdict: "CONFIRMED" })])} root={ROOT} />);
    expect(screen.queryByText("What goes wrong")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "The guard is bypassed" }));
    expect(screen.getByText("The whole summary")).toBeDefined();
    expect(screen.getByText("What goes wrong")).toBeDefined();
    expect(screen.getByText("correctness · CONFIRMED")).toBeDefined();
  });

  test("says how each went, and adds them up in the row's head", () => {
    render(
      <ToolRow
        session="s"
        call={call([
          finding({ outcome: "fixed" }),
          finding({ outcome: "fixed" }),
          finding({ outcome: "skipped" }),
          finding({ outcome: "no_change_needed" }),
          finding({ outcome: "something_new" }),
          finding({}),
        ])}
        root={ROOT}
      />,
    );
    expect(screen.getByText("2 fixed, 1 skipped, 1 not needed, 1 something_new")).toBeDefined();
    expect(screen.getAllByText("Fixed")).toHaveLength(2);
    expect(screen.getByText("Not needed")).toBeDefined();
    expect(screen.getByText("something_new")).toBeDefined();
  });

  test("opens a file in the project in the source sheet, at its relative path", () => {
    render(<ToolRow session="s" call={call([finding({ file: "E:/dev/atlas/crates/a.rs" })])} root={ROOT} />);
    fireEvent.click(screen.getByRole("button", { name: "crates/a.rs:56" }));
    // Since 7b.22's item 228 the sheet also takes the finding's line.
    expect(useHive.getState().sheet).toEqual({ session: "s", kind: "source", root: ROOT, path: "crates/a.rs", line: 56 });
  });

  test.each(["E:/other/b.rs", "/etc/passwd", "../outside.rs", "crates/../../outside.rs"])("gives no link to %s", (file) => {
    render(<ToolRow session="s" call={call([finding({ file, line: null })])} root={ROOT} />);
    expect(screen.getByText(file).tagName).toBe("SPAN");
  });

  test("gives no link without a project, and takes a finding with no file or line", () => {
    render(<ToolRow session="s" call={call([finding({}), finding({ file: null, line: null, shortSummary: "No file" })])} root={null} />);
    expect(screen.getByText("crates/a.rs:56").tagName).toBe("SPAN");
    expect(screen.getByRole("button", { name: "No file" })).toBeDefined();
  });

  test("a finding with only a summary shows it, with nothing more to open", () => {
    render(<ToolRow session="s" call={call([finding({ shortSummary: null, failureScenario: null, category: null })])} root={ROOT} />);
    expect(screen.getByText("The whole summary").tagName).toBe("SPAN");
  });

  test("says when some findings could not be read, and counts them", () => {
    render(<ToolRow session="s" call={call([finding({})], 2)} root={ROOT} />);
    expect(screen.getByRole("button", { name: /Review 3 findings/ })).toBeDefined();
    expect(screen.getByText(/2 more could not be read/)).toBeDefined();
  });
});

describe("the 7b.17 review's findings", () => {
  test("rv6: a clean review reads as a review with nothing found, and no empty list", () => {
    render(<ToolRow session="s" call={call([])} root={ROOT} />);
    expect(screen.getByRole("button", { name: /Review 0 findings · high/ })).toBeDefined();
    expect(screen.queryByRole("list")).toBeNull();
  });

  test("rv10: a finding with only a category still opens to show it", () => {
    render(<ToolRow session="s" call={call([finding({ summary: null, failureScenario: null })])} root={ROOT} />);
    fireEvent.click(screen.getByRole("button", { name: "The guard is bypassed" }));
    expect(screen.getByText("correctness")).toBeDefined();
  });
});
