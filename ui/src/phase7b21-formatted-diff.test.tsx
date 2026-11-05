// Phase 7b.21 item 199: a proposal card's Formatted view marks the changed words inside the
// rendered Markdown, as Raw marks them in the lines. A mark splits at emphasis and link edges; a
// changed inline code span is marked whole; a paragraph with more than half its words changed is
// shown whole, as before.

import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, test } from "vitest";
import { changedRanges } from "./chat/diffRows";
import { ProposalRow } from "./chat/LiveRows";
import type { ProposalCard, Proposed } from "./generated/core";

afterEach(() => cleanup());

const card = (before: string, after: string): ProposalCard => ({
  requestId: "r1",
  project: "E:/p",
  change: { kind: "claudeMd", file: "project", whole: true, what: "the whole of", before, after, start: 0 } satisfies Proposed,
  summary: null,
  sinceMs: 0,
});

/** The changed row's cells, formatted. */
function cells(before: string, after: string) {
  render(<ProposalRow session="s" card={card(before, after)} />);
  const row = screen.getByLabelText("The change, formatted").querySelector('[data-kind="changed"]')!;
  return { before: row.querySelector(".before")!, after: row.querySelector(".after")! };
}

const marked = (cell: Element) => [...cell.querySelectorAll("mark.diff-word")].map((m) => m.textContent);

describe("item 199: the changed words' ranges", () => {
  test("are each side's changed runs, by offset in its own text, with the share of words changed", () => {
    const r = changedRanges("Run cargo test before a commit.", "Run cargo test --workspace before every commit.");
    expect(r.after.map(([s, e]) => "Run cargo test --workspace before every commit.".slice(s, e))).toEqual(["--workspace", "every"]);
    expect(r.before.map(([s, e]) => "Run cargo test before a commit.".slice(s, e))).toEqual(["a"]);
    expect(r.share).toBeCloseTo(3 / 13, 5);
  });

  test("a rewrite has a share past one half", () => {
    expect(changedRanges("The old way of doing it.", "Something else entirely now.").share).toBeGreaterThan(0.5);
  });
});

describe("item 199: the Formatted view", () => {
  test("the user's example: only the changed words of the numbered step are marked", () => {
    const { before, after } = cells(
      "1. Close the phase; the Verification row records the run and its findings.\n",
      "1. Close the phase; the Code review section records the run, its findings, and their dispositions.\n",
    );
    expect(after.querySelector("ol")).not.toBeNull();
    expect(marked(after).join("|")).toBe("Code review section|,|, and their dispositions");
    expect(marked(before).join("|")).toBe("Verification row|and");
    expect(after.querySelector("li")!.textContent).toBe("Close the phase; the Code review section records the run, its findings, and their dispositions.");
  });

  test("a mark inside emphasis or a link stays inside it", () => {
    const { after } = cells("Read **the old guide** at [the wiki](https://w.example/a).\n", "Read **the new guide** at [the team wiki](https://w.example/a).\n");
    expect(after.querySelector("strong mark.diff-word")?.textContent).toBe("new");
    expect(after.querySelector("a mark.diff-word")?.textContent).toBe("team");
    expect(after.querySelector("a")?.getAttribute("href")).toBe("https://w.example/a");
  });

  test("a changed inline code span is marked whole", () => {
    const { before, after } = cells("Run `cargo test` before a commit.\n", "Run `cargo test --workspace` before a commit.\n");
    expect(after.querySelector("mark.diff-word > code")?.textContent).toBe("cargo test --workspace");
    // Words were only added inside it, so the old span has nothing changed of its own.
    expect(before.querySelector("mark.diff-word")).toBeNull();
    cleanup();
    const { before: was } = cells("Run `cargo build` before a commit.\n", "Run `cargo test` before a commit.\n");
    expect(was.querySelector("mark.diff-word > code")?.textContent).toBe("cargo build");
  });

  test("a paragraph more than half rewritten is shown whole, with no word marks", () => {
    const { before, after } = cells("The old way of doing it.\n", "Something else entirely now.\n");
    expect(marked(before)).toEqual([]);
    expect(marked(after)).toEqual([]);
    expect(after.textContent).toBe("Something else entirely now.");
  });
});
