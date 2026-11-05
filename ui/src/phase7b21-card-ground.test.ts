// Phase 7b.21 item 201: a CLAUDE.md or skill proposal card's diff sits on the conversation's own
// background. Without one of its own it showed the card's honey ground, where the formatted
// Markdown's yellow and white text was hard to read.

import { describe, expect, test } from "vitest";
import liveCss from "./chat/live.css?raw";

function ruleOf(css: string, selector: string): string {
  const at = css.indexOf(`\n${selector} {`);
  expect(at, `no rule for ${selector}`).toBeGreaterThanOrEqual(0);
  return css.slice(at, css.indexOf("}", at));
}

describe("item 201: the proposal diff's background", () => {
  test("is the conversation's background, else the app's", () => {
    expect(ruleOf(liveCss, ".proposal-diff")).toContain("background: var(--chat-ground, var(--ground));");
  });

  test("the card around it keeps its honey ground", () => {
    expect(ruleOf(liveCss, ".permission-card")).toContain("background: var(--honey-ground);");
  });
});
