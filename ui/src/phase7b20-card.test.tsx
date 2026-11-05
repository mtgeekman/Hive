// Phase 7b.20 items 188 and 191: a proposed change to a CLAUDE.md or a skill's file shows side by
// side with its changes marked, formatted or raw, under the session's one-sentence summary.

import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, test } from "vitest";
import { blocksOf, changedWords, diff, DIFF_CELLS_MAX, folded, linesOf, rows } from "./chat/diffRows";
import { ProposalRow } from "./chat/LiveRows";
import type { ProposalCard, Proposed } from "./generated/core";

afterEach(() => cleanup());

const card = (change: Proposed, summary: string | null = "Says what changes."): ProposalCard => ({ requestId: "r1", project: "E:/p", change, summary, sinceMs: 0 });
const claudeMd = (before: string, after: string): Proposed => ({ kind: "claudeMd", file: "project", whole: true, what: "the whole of", before, after, start: 0 });
const skill = (path: string, before: string, after: string): Proposed => ({ kind: "skill", file: { scope: "global", skill: "style", path }, whole: true, what: "the whole of", before, after, start: 0 });

describe("item 188: the diff", () => {
  test("keeps what both share and pairs what was taken out with what took its place", () => {
    expect(rows(diff(["a", "b", "c", "d"], ["a", "B", "c", "d", "e"]))).toEqual([
      { kind: "same", before: "a", after: "a" },
      { kind: "changed", before: "b", after: "B" },
      { kind: "same", before: "c", after: "c" },
      { kind: "same", before: "d", after: "d" },
      { kind: "added", before: null, after: "e" },
    ]);
    expect(rows(diff(["a", "x", "y"], ["a"]))).toEqual([
      { kind: "same", before: "a", after: "a" },
      { kind: "removed", before: "x", after: null },
      { kind: "removed", before: "y", after: null },
    ]);
  });

  test("a line moved between others is one taken out and one put in, the rest kept", () => {
    const steps = diff(["1", "2", "3", "4"], ["2", "3", "1", "4"]);
    expect(steps.filter((s) => s.kind === "same").length).toBe(3);
  });

  test("past its table's size it shows all of the old replaced by all of the new", () => {
    const side = Math.ceil(Math.sqrt(DIFF_CELLS_MAX)) + 1;
    const a = Array.from({ length: side }, (_, i) => `a${i}`);
    const b = Array.from({ length: side }, (_, i) => `b${i}`);
    const steps = diff(["same", ...a, "end"], ["same", ...b, "end"]);
    expect(steps[0]).toEqual({ kind: "same", a: "same", b: "same" });
    expect(steps.slice(1, side + 1).every((s) => s.kind === "del")).toBe(true);
    expect(steps.at(-1)).toEqual({ kind: "same", a: "end", b: "end" });
  });

  test("lines, with no empty one for the last line break", () => {
    expect(linesOf("")).toEqual([]);
    expect(linesOf("a\nb\n")).toEqual(["a", "b"]);
    expect(linesOf("a\n\nb")).toEqual(["a", "", "b"]);
  });

  test("paragraphs part at blank lines, and a fenced block stays whole across its blank lines", () => {
    const text = "# Title\n\nOne line\nanother\n\n```sh\nls\n\npwd\n```\n\n- a\n- b\n";
    expect(blocksOf(text)).toEqual(["# Title", "One line\nanother", "```sh\nls\n\npwd\n```", "- a\n- b"]);
    expect(blocksOf("~~~~\n\n```\n\n~~~~\nafter")).toEqual(["~~~~\n\n```\n\n~~~~\nafter"]);
  });

  test("a changed line marks only the words that differ", () => {
    const { before, after } = changedWords("Run cargo test before a commit.", "Run cargo test --workspace before every commit.");
    expect(before.filter((p) => p.changed).map((p) => p.text)).toEqual(["a"]);
    expect(after.filter((p) => p.changed).map((p) => p.text.trim())).toEqual(["--workspace", "every"]);
    expect(before.map((p) => p.text).join("")).toBe("Run cargo test before a commit.");
    expect(after.map((p) => p.text).join("")).toBe("Run cargo test --workspace before every commit.");
  });

  test("long unchanged runs fold, keeping two rows on each side of a change; one opened stays open", () => {
    const all = rows(diff(["0", "1", "2", "3", "4", "5", "6", "7", "8"], ["0", "1", "2", "3", "4", "X", "6", "7", "8"]));
    const shown = folded(all, 2, new Set());
    expect(shown.map((s) => (s.kind === "fold" ? `fold ${s.count}` : s.row.before))).toEqual(["fold 3", "3", "4", "5", "6", "7", "8"]);
    expect(folded(all, 2, new Set([0])).every((s) => s.kind === "row")).toBe(true);
  });
});

describe("item 188: the card", () => {
  const before = "# Rules\n\nRun cargo test before a commit.\n\n## Layout\n\nCore holds the rules.\n";
  const after = "# Rules\n\nRun cargo test --workspace before every commit.\n\n## Layout\n\nCore holds the rules.\n";

  test("opens formatted, a changed paragraph on each side (its words marked since 7b.21 item 199)", () => {
    render(<ProposalRow session="s" card={card(claudeMd(before, after))} />);
    const views = screen.getByRole("group", { name: "Show the change" });
    expect(within(views).getByRole("button", { name: "Formatted" }).getAttribute("aria-pressed")).toBe("true");
    const grid = screen.getByLabelText("The change, formatted");
    const changed = grid.querySelectorAll('[data-kind="changed"]');
    expect(changed.length).toBe(1);
    expect(changed[0]!.querySelector(".before")!.textContent).toBe("Run cargo test before a commit.");
    expect(changed[0]!.querySelector(".after")!.textContent).toBe("Run cargo test --workspace before every commit.");
    // Formatted: the heading is drawn as a heading, not as its hashes.
    expect(within(grid).getAllByRole("heading", { name: "Rules" }).length).toBe(2);
  });

  test("Raw shows the lines, the changed words marked", () => {
    render(<ProposalRow session="s" card={card(claudeMd(before, after))} />);
    fireEvent.click(screen.getByRole("button", { name: "Raw" }));
    const grid = screen.getByLabelText("The change, raw");
    expect(grid.textContent).toContain("# Rules");
    const marks = [...grid.querySelectorAll(".after mark")].map((m) => m.textContent?.trim());
    expect(marks).toEqual(["--workspace", "every"]);
    expect([...grid.querySelectorAll(".before mark")].map((m) => m.textContent)).toEqual(["a"]);
  });

  test("a skill's script shows raw only", () => {
    render(<ProposalRow session="s" card={card(skill("run.sh", "echo a\n", "echo b\n"))} />);
    expect(screen.queryByRole("group", { name: "Show the change" })).toBeNull();
    expect(screen.getByLabelText("The change, raw")).toBeDefined();
  });

  test("a skill's Markdown opens formatted as a CLAUDE.md does", () => {
    render(<ProposalRow session="s" card={card(skill("SKILL.md", before, after))} />);
    expect(screen.getByLabelText("The change, formatted")).toBeDefined();
  });

  test("unchanged paragraphs far from the change fold, and a click shows them", () => {
    const many = (mid: string) => ["# T", "p1", "p2", "p3", "p4", "p5", mid, "p7"].join("\n\n") + "\n";
    render(<ProposalRow session="s" card={card(claudeMd(many("old"), many("new")))} />);
    const fold = screen.getByRole("button", { name: "Show 4 unchanged paragraphs" });
    fireEvent.click(fold);
    expect(screen.queryByRole("button", { name: /unchanged/ })).toBeNull();
    expect(screen.getByLabelText("The change, formatted").textContent).toContain("p1");
  });

  test("the notes' card keeps its two panes", () => {
    render(<ProposalRow session="s" card={card({ kind: "notes", before: "# Old", after: "# New" }, null)} />);
    expect(screen.getByLabelText("Now").textContent).toBe("# Old");
    expect(screen.queryByLabelText("The change, formatted")).toBeNull();
  });
});

describe("item 191: the summary", () => {
  test("shows above the change", () => {
    render(<ProposalRow session="s" card={card(claudeMd("a\n", "b\n"), "Says b where it said a.")} />);
    const region = screen.getByRole("region", { name: /CLAUDE\.md\?/ });
    const summary = within(region).getByText("Says b where it said a.");
    const grid = within(region).getByLabelText("The change, formatted");
    expect(summary.compareDocumentPosition(grid) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  test("a card with none shows no empty line for it", () => {
    const { container } = render(<ProposalRow session="s" card={card({ kind: "notes", before: "a", after: "b" }, null)} />);
    expect(container.querySelector(".proposal-summary")).toBeNull();
  });
});
