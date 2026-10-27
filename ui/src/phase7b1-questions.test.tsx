// Phase 7b.1, AskUserQuestion: the question card (options, a multiSelect question, an answer of
// the user's own, Submit and Skip), the rules that turn what was chosen into the CLI's answers
// (probe p29), and the history row of an answered question.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { SKIPPED } from "./chat/LiveRows";
import { answerText, NOTHING_PICKED, pick, typeOther } from "./chat/live";
import { ToolRow } from "./chat/ToolRow";
import { createFake, type Fake } from "./fake";
import { SAMPLE_QUESTIONS } from "./fake-live";
import type { ToolCall } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

const [color, sizes] = SAMPLE_QUESTIONS as [(typeof SAMPLE_QUESTIONS)[0], (typeof SAMPLE_QUESTIONS)[0]];

describe("what was chosen, as the CLI takes it", () => {
  test("one option, or the user's own answer in its place", () => {
    expect(answerText(color, NOTHING_PICKED)).toBeNull();
    const blue = pick(color, NOTHING_PICKED, "Blue");
    expect(answerText(color, blue)).toBe("Blue");
    expect(answerText(color, pick(color, blue, "Red"))).toBe("Red");
    // Other chosen but empty is no answer yet; typing in it replaces the option.
    const other = pick(color, blue, null);
    expect(answerText(color, other)).toBeNull();
    expect(answerText(color, typeOther(color, blue, "Mauve"))).toBe("Mauve");
    expect(answerText(color, typeOther(color, blue, "   "))).toBeNull();
  });

  test("a multiSelect question joins its labels in the options' order, then the user's own", () => {
    const large = pick(sizes, NOTHING_PICKED, "Large");
    const both = pick(sizes, large, "Small");
    expect(answerText(sizes, both)).toBe("Small, Large");
    expect(answerText(sizes, pick(sizes, both, "Large"))).toBe("Small");
    expect(answerText(sizes, typeOther(sizes, both, "Tiny"))).toBe("Small, Large, Tiny");
    // Turning Other off drops what was typed.
    expect(answerText(sizes, pick(sizes, typeOther(sizes, both, "Tiny"), null))).toBe("Small, Large");
  });
});

/** Opens cinder's newest session with a question card waiting on it. */
async function questionCard() {
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
  act(() => void fake.live.askQuestions("cinder-s0", SAMPLE_QUESTIONS));
  return screen.findByRole("region", { name: "Claude asks you" });
}

const answers = () => fake.calls.filter((c) => c.startsWith("answer"));

describe("the question card", () => {
  test("is a question, not a permission, and needs the user", async () => {
    const card = await questionCard();
    expect(within(card).getByText("Claude asks you 2 questions")).toBeDefined();
    expect(within(card).getByText("Pick a color")).toBeDefined();
    expect(within(card).getByText("Cool")).toBeDefined();
    expect(within(card).getByText("choose any")).toBeDefined();
    expect(within(card).queryByRole("button", { name: "Allow once" })).toBeNull();
    expect(screen.queryByText(/not covered by your allow rules/)).toBeNull();
    expect(await screen.findByText("1 needs you")).toBeDefined();
  });

  test("Submit waits for every question, then sends the answers", async () => {
    const card = await questionCard();
    const submit = within(card).getByRole("button", { name: "Submit" }) as HTMLButtonElement;
    expect(submit.disabled).toBe(true);
    fireEvent.click(within(card).getByRole("radio", { name: /Blue/ }));
    expect(submit.disabled).toBe(true);
    fireEvent.click(within(card).getByRole("checkbox", { name: /Large/ }));
    fireEvent.click(within(card).getByRole("checkbox", { name: /Small/ }));
    expect(submit.disabled).toBe(false);
    fireEvent.click(submit);
    await waitFor(() =>
      expect(answers()).toEqual([
        `answer cinder-s0 req-1 answers {"Pick a color":"Blue","Pick sizes":"Small, Large"}`,
      ]),
    );
    await waitFor(() => expect(screen.queryByRole("region", { name: "Claude asks you" })).toBeNull());
    expect(screen.queryByText("1 needs you")).toBeNull();
  });

  test("an answer of the user's own takes the place of the options", async () => {
    const card = await questionCard();
    fireEvent.click(within(card).getByRole("radio", { name: /Red/ }));
    fireEvent.change(within(card).getByRole("textbox", { name: "Your own answer to Pick a color" }), {
      target: { value: "Mango" },
    });
    expect((within(card).getByRole("radio", { name: /Red/ }) as HTMLInputElement).checked).toBe(false);
    fireEvent.click(within(card).getByRole("checkbox", { name: /Small/ }));
    fireEvent.click(within(card).getByRole("button", { name: "Submit" }));
    await waitFor(() =>
      expect(answers()).toEqual([`answer cinder-s0 req-1 answers {"Pick a color":"Mango","Pick sizes":"Small"}`]),
    );
  });

  test("Skip declines, telling Claude so", async () => {
    const card = await questionCard();
    fireEvent.click(within(card).getByRole("button", { name: "Skip" }));
    await waitFor(() => expect(answers()).toEqual([`answer cinder-s0 req-1 deny ${SKIPPED}`]));
  });
});

describe("an answered question in the history", () => {
  const call: ToolCall = {
    id: "toolu_q",
    name: "AskUserQuestion",
    subject: "Pick a color",
    agent: null,
    background: false,
    job: null,
    jobState: null,
    time: null,
    input: { text: "{}", fullLen: 2, source: { offset: 0, len: 2, block: 0 } },
    reports: [],
    result: {
      text: { text: "Your questions have been answered", fullLen: 33, source: { offset: 3, len: 33, block: 0 } },
      isError: false,
      images: [],
      time: null,
      detail: {
        kind: "answers",
        answers: [
          { question: "Pick a color", answer: "Blue" },
          { question: "Pick sizes", answer: "Small, Large" },
        ],
      },
      launched: false,
      task: null,
    },
  };

  test("shows each question and its answer", () => {
    render(<ToolRow session="s" call={call} root={null} />);
    expect(screen.getByRole("button", { name: /Asked Pick a color/ })).toBeDefined();
    expect(screen.getByText("Pick sizes")).toBeDefined();
    expect(screen.getByText("Small, Large")).toBeDefined();
  });
});
