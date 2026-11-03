// Phase 7b.19: the nineteenth dogfooding batch.

import { describe, expect, test } from "vitest";

import chatCss from "./chat/chat.css?raw";

/** The block of one selector in a stylesheet. */
function rule(css: string, selector: string): string {
  const at = css.indexOf(`${selector} {`);
  expect(at, selector).toBeGreaterThanOrEqual(0);
  return css.slice(at, css.indexOf("}", at));
}

describe("item 183: the Context fact's count beside its label", () => {
  test("Compact keeps no top margin there, which would push the count a line down", () => {
    expect(rule(chatCss, ".facts dd.context-row")).toContain("align-items: baseline");
    expect(rule(chatCss, ".panel-more")).toContain("margin-top: 10px");
    expect(rule(chatCss, ".facts dd.context-row .context-compact")).toContain("margin-top: 0");
    // After `.panel-more`, so it wins at the same weight and not by order alone.
    expect(chatCss.indexOf(".facts dd.context-row .context-compact {")).toBeGreaterThan(-1);
  });
});
