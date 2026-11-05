// Phase 7b.21, the user's check of item 200 in the skills editor: (1) beside the diff, the editor
// kept the skills pane's own `height: 0` and shrank to its least height; (2) a skill's front matter
// rendered as a heading in the Formatted diff (Markdown reads its closing `---` under a paragraph as
// a heading's underline), so the whole description showed as one huge bold block.

import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, test } from "vitest";
import notesCss from "./chrome/notes.css?raw";
import { blocksOf } from "./chat/diffRows";
import { ProposalRow } from "./chat/LiveRows";
import type { ProposalCard } from "./generated/core";

afterEach(() => cleanup());

/** Every rule for `selector` in the stylesheet, in order, the last one winning at equal weight. */
function rulesFor(css: string, selector: string): string[] {
  const out: string[] = [];
  const re = /([^{}]+)\{([^}]*)\}/g;
  css = css.replace(/\/\*[\s\S]*?\*\//g, "");
  for (let m = re.exec(css); m; m = re.exec(css)) {
    if (m[1]!.split(",").some((s) => s.trim() === selector)) out.push(m[2]!);
  }
  return out;
}

describe("the editor beside the diff, in the skills pane", () => {
  test("takes its full height: a rule as weighty as the skills pane's, after it, gives height auto", () => {
    const skills = rulesFor(notesCss, ".claude-md-pane .skills-open .claude-md-edit");
    expect(skills.at(-1)).toContain("height: 0");
    const split = rulesFor(notesCss, ".claude-md-pane .draft-split > .claude-md-edit");
    expect(split.at(-1)).toContain("height: auto");
    expect(notesCss.lastIndexOf(".claude-md-pane .draft-split > .claude-md-edit")).toBeGreaterThan(notesCss.lastIndexOf(".claude-md-pane .skills-open .claude-md-edit"));
  });
});

describe("a skill's front matter in the Formatted diff", () => {
  const before = "---\nname: wiki-docs\ndescription: Keep the wiki.\n---\n\n# wiki-docs\n\nBody.\n";
  const after = "---\nname: wiki-docs\ndescription: Keep the wiki well.\n---\n\n# test-docs\n\nBody.\n";

  test("is one block, its delimiters included", () => {
    expect(blocksOf(before)[0]).toBe("---\nname: wiki-docs\ndescription: Keep the wiki.\n---");
    expect(blocksOf(before)[1]).toBe("# wiki-docs");
  });

  test("shows as its text, never as a heading", () => {
    const card: ProposalCard = {
      requestId: "r1",
      project: "E:/p",
      change: { kind: "skill", file: { scope: "global", skill: "wiki-docs", path: "SKILL.md" }, whole: true, what: "the whole of", before, after, start: 0 },
      summary: null,
      sinceMs: 0,
    };
    render(<ProposalRow session="s" card={card} />);
    const grid = screen.getByLabelText("The change, formatted");
    const changed = grid.querySelectorAll('[data-kind="changed"]')[0]!;
    const shown = changed.querySelector(".after")!;
    expect(shown.querySelector("h1, h2")).toBeNull();
    expect(shown.querySelector("pre.front-matter")?.textContent).toBe("---\nname: wiki-docs\ndescription: Keep the wiki well.\n---");
    expect([...shown.querySelectorAll("mark.diff-word")].map((m) => m.textContent)).toEqual(["well"]);
  });
});
