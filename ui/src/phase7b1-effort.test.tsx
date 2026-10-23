// Phase 7b.1, the effort picker beside the model and the mode (probe p30): its levels are the
// session's model's, a running process's level is read and shown, a level set on a running
// process goes to it at once, and one chosen while the session sleeps goes with its next start.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { EFFORTS, effortLabel, effortLevels } from "./chat/live";
import { createFake, type Fake } from "./fake";
import type { ModelChoice } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

const models: ModelChoice[] = [
  { value: "default", label: "Default", description: null, resolved: "claude-opus-5-5", efforts: EFFORTS },
  { value: "sonnet-4-6", label: "Sonnet 4.6", description: null, resolved: "claude-sonnet-4-6", efforts: ["low", "medium", "high", "max"] },
  { value: "haiku-4-5", label: "Haiku 4.5", description: null, resolved: "claude-haiku-4-5", efforts: [] },
];

describe("the levels offered", () => {
  test("are the chosen model's, else the running one's, else every level", () => {
    expect(effortLevels(models, "sonnet-4-6", "claude-opus-5-5")).toEqual(["low", "medium", "high", "max"]);
    expect(effortLevels(models, null, "claude-sonnet-4-6")).toEqual(["low", "medium", "high", "max"]);
    expect(effortLevels(models, "haiku-4-5", null)).toEqual([]);
    expect(effortLevels([], null, null)).toEqual(EFFORTS);
    expect(effortLevels(models, "unknown", "claude-unknown")).toEqual(EFFORTS);
  });

  test("read as words", () => {
    expect(effortLabel("xhigh")).toBe("Extra high effort");
    expect(effortLabel("low")).toBe("Low effort");
  });
});

/** Opens cinder's newest session, which no process runs. */
async function openCinder() {
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /^cinder,/ }));
  await screen.findByText("Reply 119");
  return "cinder-s0";
}

const picker = () => screen.getByRole("combobox", { name: "Effort" }) as HTMLSelectElement;
const calls = (prefix: string) => fake.calls.filter((c) => c.startsWith(prefix));

describe("the effort picker", () => {
  test("asleep, a level chosen goes with the next start", async () => {
    const session = await openCinder();
    expect(picker().value).toBe("");
    fireEvent.change(picker(), { target: { value: "low" } });
    expect(picker().value).toBe("low");
    expect(calls("setEffort"), "no process to tell").toEqual([]);
    fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "hi" } });
    fireEvent.keyDown(screen.getByRole("textbox", { name: "Message" }), { key: "Enter" });
    await waitFor(() => expect(fake.live.liveState(session)?.effort).toBe("low"));
  });

  test("a running process's level is read and shown, and a level set goes to it", async () => {
    const session = await openCinder();
    act(() => void fake.live.warm({ session, cwd: "E:\\dev\\cinder", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
    await waitFor(() => expect(calls("readEffort")).toEqual([`readEffort ${session}`]));
    await waitFor(() => expect(picker().value).toBe("high"));
    fireEvent.change(picker(), { target: { value: "xhigh" } });
    await waitFor(() => expect(calls("setEffort")).toEqual([`setEffort ${session} xhigh`]));
    await waitFor(() => expect(picker().value).toBe("xhigh"));
    // The level is known now: it is not read again.
    expect(calls("readEffort")).toHaveLength(1);
  });

  test("a level the CLI reports that the list lacks is still shown", async () => {
    const session = await openCinder();
    act(() => void fake.live.warm({ session, cwd: "E:\\dev\\cinder", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
    await waitFor(() => expect(picker().value).toBe("high"));
    act(() => fake.live.emitState({ ...fake.live.liveState(session)!, effort: "auto", revision: 1000 }));
    await waitFor(() => expect(picker().value).toBe("auto"));
  });

  test("a model that takes no effort level offers none", async () => {
    const session = await openCinder();
    act(() => void fake.live.warm({ session, cwd: "E:\\dev\\cinder", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
    await waitFor(() => expect(picker().value).toBe("high"));
    fireEvent.change(screen.getByRole("combobox", { name: "Model" }), { target: { value: "haiku" } });
    await waitFor(() => expect(picker().disabled).toBe(true));
  });
});
