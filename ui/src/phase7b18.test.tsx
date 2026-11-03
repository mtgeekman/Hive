// Phase 7b.18: the eighteenth dogfooding batch.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import chatCss from "./chat/chat.css?raw";
import { ClaudeMdPane, forgetAway } from "./chrome/ClaudeMd";
import notesCss from "./chrome/notes.css?raw";
import { createFake, type Fake } from "./fake";
import { CLAUDE_MD_WIDTH_DEFAULT } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
const PROJECT = "E:/p";

let fake: Fake;

beforeEach(async () => {
  useHive.setState(initial, true);
  forgetAway();
  fake = createFake();
  setIpc(fake);
  await act(async () => {
    useHive.setState({ settings: fake.settingsState });
    await Promise.resolve();
  });
});

afterEach(() => cleanup());

/** The block of one selector in a stylesheet. */
function rule(css: string, selector: string): string {
  const at = css.indexOf(`${selector} {`);
  expect(at, selector).toBeGreaterThanOrEqual(0);
  return css.slice(at, css.indexOf("}", at));
}

describe("item 175: a code block's Run", () => {
  test("stands one code line high in pixels, not in the ems of its own smaller font", () => {
    const line = rule(chatCss, ".code-block pre");
    expect(line).toContain("font-size: 12.5px");
    expect(line).toContain("line-height: 1.65");
    expect(rule(chatCss, ".code-runs")).toContain("--code-line: calc(12.5px * 1.65)");
    expect(rule(chatCss, ".code-run-none")).toContain("height: var(--code-line)");
  });

  test("is not drawn in the faintest text", () => {
    expect(rule(chatCss, "\n.code-run").match(/color: var\(--([a-z-]+)\)/)?.[1]).toBe("text-muted");
  });
});

describe("item 174: the CLAUDE.md pane's divider", () => {
  const rect = (left: number, width: number) => ({ left, right: left + width, width, top: 0, bottom: 0, height: 0, x: left, y: 0, toJSON: () => ({}) });
  const widths = () => fake.calls.filter((c) => c.startsWith("setClaudeMdWidth"));
  const share = (pane: HTMLElement) => pane.style.getPropertyValue("--claude-md-width");

  async function pane(px = 460) {
    act(() => useHive.setState({ claudeMdOpen: PROJECT, view: { kind: "session", project: PROJECT, session: "s" } }));
    render(
      <div>
        <main />
        <ClaudeMdPane project={PROJECT} name="p" session="s" />
      </div>,
    );
    const section = await screen.findByRole("region", { name: "CLAUDE.md for p" });
    vi.spyOn(section, "getBoundingClientRect").mockReturnValue(rect(1000 - px, px));
    vi.spyOn(section.previousElementSibling!, "getBoundingClientRect").mockReturnValue(rect(0, 1000 - px));
    vi.spyOn(section.parentElement!, "getBoundingClientRect").mockReturnValue(rect(0, 1000));
    return { section, grip: screen.getByRole("separator", { name: "CLAUDE.md width" }) };
  }

  test("opens at core's default, and the stylesheet takes that width", async () => {
    const { section } = await pane();
    expect(share(section)).toBe(`${CLAUDE_MD_WIDTH_DEFAULT / 10}%`);
    expect(rule(notesCss, ".claude-md-pane")).toContain("var(--claude-md-width)");
  });

  test("a drag moves it as it goes and keeps the width at its end", async () => {
    const { section, grip } = await pane();
    fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientX: 540 });
    fireEvent.pointerMove(grip, { buttons: 1, pointerId: 1, clientX: 400 });
    expect(share(section)).toBe("60%");
    expect(widths()).toEqual([]);
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: 400 });
    expect(widths()).toEqual(["setClaudeMdWidth 600"]);
    await waitFor(() => expect(fake.settingsState.claudeMdWidth).toBe(600));
    expect(fake.calls.some((c) => c.startsWith("setPreviewWidth"))).toBe(false);
  });

  test("it keeps its own least width and the conversation's", async () => {
    const { grip } = await pane();
    fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientX: 540 });
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: 990 });
    expect(widths()).toEqual(["setClaudeMdWidth 380"]);
    fireEvent.pointerDown(grip, { button: 0, pointerId: 1, clientX: 540 });
    fireEvent.pointerUp(grip, { pointerId: 1, clientX: 10 });
    expect(widths()).toEqual(["setClaudeMdWidth 380", "setClaudeMdWidth 640"]);
  });

  test("a double click puts the default back, and Left moves it from the keyboard", async () => {
    const { grip } = await pane();
    fireEvent.doubleClick(grip);
    expect(widths()).toEqual(["setClaudeMdWidth null"]);
    fireEvent.keyDown(grip, { key: "ArrowLeft" });
    expect(widths()).toEqual(["setClaudeMdWidth null", "setClaudeMdWidth 480"]);
  });
});
