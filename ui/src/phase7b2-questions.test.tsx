// Phase 7b.2, a question's previews (enhancement question-previews; probe p33): the option in
// focus shows its preview, as Markdown, beside the options; the arrow keys move between the
// options of a multiSelect question too; the answer is still the option's label (core adds the
// preview chosen, as the CLI's own picker does).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { PREVIEW_QUESTIONS, SAMPLE_QUESTIONS } from "./fake-live";
import type { Question } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

/** Opens cinder's newest session with a card asking `questions`. */
async function questionCard(questions: Question[]) {
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
  act(() => void fake.live.askQuestions("cinder-s0", questions));
  return screen.findByRole("region", { name: "Claude asks you" });
}

const preview = (card: HTMLElement) => within(card).getByRole("region", { name: /^Preview of / });

describe("a question's previews", () => {
  test("the first option's preview shows beside the options, as Markdown", async () => {
    const card = await questionCard(PREVIEW_QUESTIONS);
    const shown = preview(card);
    expect(shown.getAttribute("aria-label")).toBe("Preview of Grid");
    expect(within(shown).getByRole("heading", { name: "Grid" })).toBeDefined();
    expect(within(shown).getByRole("table")).toBeDefined();
  });

  test("the option in focus, or pointed at, shows its preview", async () => {
    const card = await questionCard(PREVIEW_QUESTIONS);
    fireEvent.focus(within(card).getByRole("radio", { name: /List/ }));
    expect(preview(card).getAttribute("aria-label")).toBe("Preview of List");
    expect(within(preview(card)).getByText("Second item")).toBeDefined();
    fireEvent.mouseEnter(within(card).getByText("Grid", { selector: ".option-label" }));
    expect(preview(card).getAttribute("aria-label")).toBe("Preview of Grid");
    fireEvent.focus(within(card).getByRole("radio", { name: /Cards/ }));
    expect(within(preview(card)).getByText("No preview for this option.")).toBeDefined();
  });

  test("an option picked keeps its preview, and the answer is its label", async () => {
    const card = await questionCard(PREVIEW_QUESTIONS);
    fireEvent.click(within(card).getByRole("radio", { name: /List/ }));
    fireEvent.mouseLeave(within(card).getByText("List", { selector: ".option-label" }));
    expect(preview(card).getAttribute("aria-label")).toBe("Preview of List");
    fireEvent.click(within(card).getByRole("button", { name: "Submit" }));
    await waitFor(() =>
      expect(fake.calls.filter((c) => c.startsWith("answer"))).toEqual([`answer cinder-s0 req-1 answers {"Pick a layout":"List"}`]),
    );
  });

  test("a question with no previews shows none", async () => {
    const card = await questionCard(SAMPLE_QUESTIONS);
    expect(within(card).queryByRole("region", { name: /^Preview of / })).toBeNull();
  });
});

describe("the arrow keys", () => {
  test("move between a multiSelect question's options, round from the last to the first", async () => {
    const card = await questionCard(SAMPLE_QUESTIONS);
    const small = within(card).getByRole("checkbox", { name: /Small/ });
    const large = within(card).getByRole("checkbox", { name: /Large/ });
    const other = within(card).getAllByRole("checkbox", { name: "Other" })[0]!;
    small.focus();
    fireEvent.keyDown(small, { key: "ArrowDown" });
    expect(document.activeElement).toBe(large);
    fireEvent.keyDown(large, { key: "ArrowDown" });
    expect(document.activeElement).toBe(other);
    fireEvent.keyDown(other, { key: "ArrowDown" });
    expect(document.activeElement).toBe(small);
    fireEvent.keyDown(small, { key: "ArrowUp" });
    expect(document.activeElement).toBe(other);
    // Moving checks nothing.
    expect((small as HTMLInputElement).checked || (large as HTMLInputElement).checked).toBe(false);
  });
});
