// Phase 7b.1 review findings in the UI: a picker's first entry taken as a choice (RV2).

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

/** Opens cinder's newest session, which no process runs. */
async function openCinder() {
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /^cinder,/ }));
  await screen.findByText("Reply 119");
  return "cinder-s0";
}

const warm = (session: string) =>
  act(() => void fake.live.warm({ session, cwd: "E:\\dev\\cinder", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));

describe("RV2: a picker's first entry is no choice", () => {
  test("asleep, it clears the effort and the model chosen, so neither goes with the next start", async () => {
    const session = await openCinder();
    const effort = screen.getByRole("combobox", { name: "Effort" });
    fireEvent.change(effort, { target: { value: "low" } });
    fireEvent.change(effort, { target: { value: "" } });
    act(() => useHive.getState().setModel(session, "opus"));
    act(() => useHive.getState().setModel(session, ""));
    expect(useHive.getState().choices[session]).toMatchObject({ effort: null, model: null });
  });

  test("running, it tells the process nothing", async () => {
    const session = await openCinder();
    warm(session);
    await waitFor(() => expect((screen.getByRole("combobox", { name: "Effort" }) as HTMLSelectElement).value).toBe("high"));
    act(() => useHive.getState().setEffort(session, ""));
    act(() => useHive.getState().setModel(session, ""));
    expect(fake.calls.filter((c) => c.startsWith("setEffort") || c.startsWith("setModel"))).toEqual([]);
  });
});
