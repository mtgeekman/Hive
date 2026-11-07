// Phase 7b.23, the question card: what the user picked and typed outlives a switch of session
// (item 237).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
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
