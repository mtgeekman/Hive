// Phase 7b.23, the question card: what the user picked and typed outlives a switch of session
// (item 237).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { NOTHING_PICKED, pick, typeOther } from "./chat/live";
import { createFake, type Fake } from "./fake";
import { SAMPLE_QUESTIONS } from "./fake-live";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

const card = () => screen.findByRole("region", { name: "Claude asks you" });
const answers = () => fake.calls.filter((c) => c.startsWith("answer"));

/** Opens cinder's newest session with a question card waiting on it; gives the project's key. */
async function questionCard(): Promise<string> {
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
  act(() => void fake.live.askQuestions("cinder-s0", SAMPLE_QUESTIONS));
  await card();
  const view = useHive.getState().view;
  if (view.kind !== "session") throw new Error("no session open");
  return view.project;
}

/** To cinder's other session and back. */
async function away(project: string) {
  act(() => useHive.getState().openSession(project, "cinder-s1"));
  await waitFor(() => expect(screen.queryByRole("region", { name: "Claude asks you" })).toBeNull());
  act(() => useHive.getState().openSession(project, "cinder-s0"));
}

describe("a question card's picks across a switch of session (item 237)", () => {
  test("an option picked, a box ticked and an answer typed are still there", async () => {
    const project = await questionCard();
    let c = await card();
    fireEvent.click(within(c).getByRole("radio", { name: /Blue/ }));
    fireEvent.click(within(c).getByRole("checkbox", { name: /Large/ }));
    fireEvent.change(within(c).getByRole("textbox", { name: "Your own answer to Pick sizes" }), { target: { value: "Tiny" } });
    await away(project);
    c = await card();
    expect((within(c).getByRole("radio", { name: /Blue/ }) as HTMLInputElement).checked).toBe(true);
    expect((within(c).getByRole("checkbox", { name: /Large/ }) as HTMLInputElement).checked).toBe(true);
    expect((within(c).getByRole("textbox", { name: "Your own answer to Pick sizes" }) as HTMLInputElement).value).toBe("Tiny");
    fireEvent.click(within(c).getByRole("button", { name: "Submit" }));
    await waitFor(() =>
      expect(answers()).toEqual([`answer cinder-s0 req-1 answers {"Pick a color":"Blue","Pick sizes":"Large, Tiny"}`]),
    );
  });

  test("a note is kept too", async () => {
    const project = await questionCard();
    let c = await card();
    fireEvent.click(within(c).getAllByRole("button", { name: "Add a note" })[0]!);
    fireEvent.change(within(c).getByRole("textbox", { name: "Your note on Pick a color" }), { target: { value: "Navy?" } });
    await away(project);
    c = await card();
    expect((within(c).getByRole("textbox", { name: "Your note on Pick a color" }) as HTMLInputElement).value).toBe("Navy?");
  });

  test("a new card starts with nothing picked once the last one is answered", async () => {
    await questionCard();
    let c = await card();
    fireEvent.click(within(c).getByRole("radio", { name: /Blue/ }));
    fireEvent.click(within(c).getByRole("button", { name: "Skip" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Claude asks you" })).toBeNull());
    expect(useHive.getState().cardPicks).toEqual({});
    act(() => void fake.live.askQuestions("cinder-s0", SAMPLE_QUESTIONS));
    c = await card();
    expect((within(c).getByRole("radio", { name: /Blue/ }) as HTMLInputElement).checked).toBe(false);
  });
});

describe("a note beside a question's answer (item 239)", () => {
  test("opens from Add a note and goes with the answers", async () => {
    await questionCard();
    const c = await card();
    expect(within(c).queryByRole("textbox", { name: "Your note on Pick a color" })).toBeNull();
    fireEvent.click(within(c).getAllByRole("button", { name: "Add a note" })[0]!);
    const note = within(c).getByRole("textbox", { name: "Your note on Pick a color" });
    // Typing it in the box picks nothing, and Submit still waits for an answer.
    fireEvent.change(note, { target: { value: "Blue, but darker" } });
    const submit = within(c).getByRole("button", { name: "Submit" }) as HTMLButtonElement;
    fireEvent.click(within(c).getByRole("checkbox", { name: /Small/ }));
    expect(submit.disabled).toBe(true);
    fireEvent.click(within(c).getByRole("radio", { name: /Blue/ }));
    // A pick keeps the note, and the other question's link stays a link.
    expect((note as HTMLInputElement).value).toBe("Blue, but darker");
    expect(within(c).getAllByRole("button", { name: "Add a note" })).toHaveLength(1);
    fireEvent.click(submit);
    await waitFor(() =>
      expect(answers()).toEqual([
        `answer cinder-s0 req-1 answers {"Pick a color":"Blue","Pick sizes":"Small"} notes {"Pick a color":"Blue, but darker"}`,
      ]),
    );
  });

  test("a box left blank sends no note", async () => {
    await questionCard();
    const c = await card();
    fireEvent.click(within(c).getAllByRole("button", { name: "Add a note" })[1]!);
    fireEvent.change(within(c).getByRole("textbox", { name: "Your note on Pick sizes" }), { target: { value: "   " } });
    fireEvent.click(within(c).getByRole("radio", { name: /Red/ }));
    fireEvent.click(within(c).getByRole("checkbox", { name: /Large/ }));
    fireEvent.click(within(c).getByRole("button", { name: "Submit" }));
    await waitFor(() => expect(answers()).toEqual([`answer cinder-s0 req-1 answers {"Pick a color":"Red","Pick sizes":"Large"}`]));
  });

  test("a pick and an answer typed keep the note", () => {
    const [color, sizes] = SAMPLE_QUESTIONS as [(typeof SAMPLE_QUESTIONS)[0], (typeof SAMPLE_QUESTIONS)[0]];
    const noted = { ...NOTHING_PICKED, note: "n" };
    expect(pick(color, noted, "Blue").note).toBe("n");
    expect(pick(color, noted, null).note).toBe("n");
    expect(typeOther(color, noted, "Mauve").note).toBe("n");
    expect(pick(sizes, noted, "Large").note).toBe("n");
    expect(typeOther(sizes, noted, "Tiny").note).toBe("n");
  });
});
