// Phase 7b.45 (the user's request of 2026-12-04): WebView2's own right-click menu (Back, Refresh,
// Save as, Print) never shows over Hive's page, but for a text box (Cut, Copy, Paste) and
// selected text (Copy). The preview is a page of its own, which this does not reach.

import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { browserMenuWanted } from "./browserMenu";
import { createFake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();

beforeEach(() => {
  useHive.setState(initial, true);
  setIpc(createFake({ now: Date.now() }));
});

afterEach(() => {
  cleanup();
  window.getSelection()?.removeAllRanges();
});

function rightClick(target: Element): boolean {
  const e = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2 });
  target.dispatchEvent(e);
  return e.defaultPrevented;
}

describe("the browser's right-click menu", () => {
  test("a text box, an editable region and selected text keep it; anything else has none", () => {
    const input = document.createElement("input");
    const area = document.createElement("textarea");
    const editable = document.createElement("div");
    editable.setAttribute("contenteditable", "true");
    const inside = document.createElement("span");
    editable.appendChild(inside);
    const plain = document.createElement("div");
    const button = document.createElement("button");
    const disabled = document.createElement("input");
    disabled.disabled = true;
    expect(browserMenuWanted(input, "")).toBe(true);
    expect(browserMenuWanted(area, "")).toBe(true);
    expect(browserMenuWanted(inside, "")).toBe(true);
    expect(browserMenuWanted(plain, "")).toBe(false);
    expect(browserMenuWanted(button, "")).toBe(false);
    expect(browserMenuWanted(disabled, "")).toBe(false);
    const check = document.createElement("input");
    check.type = "checkbox";
    expect(browserMenuWanted(check, "")).toBe(false);
    const search = document.createElement("input");
    search.type = "search";
    expect(browserMenuWanted(search, "")).toBe(true);
    expect(browserMenuWanted(plain, "some text")).toBe(true);
    expect(browserMenuWanted(plain, "   ")).toBe(false);
    expect(browserMenuWanted(null, "")).toBe(false);
  });

  test("over Hive's page it is suppressed but for text boxes", async () => {
    render(<App />);
    const header = await screen.findByRole("banner");
    expect(rightClick(header)).toBe(true);
    const box = document.body.appendChild(document.createElement("textarea"));
    expect(rightClick(box)).toBe(false);
    box.remove();
  });
});
