// Phase 7b.31: on a local server, the Thinking row offers to show the model's reasoning as it
// streams (the user's request, 2026-11-12; p51 found the CLI passes it on). The choice is kept in
// settings, for every session; a session on Claude still shows the Thinking row alone.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import type { LiveState } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const SESSION = "cinder-s0";
const REASONING = "17 times 20 is 340, and 17 times 3 is 51.";

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

async function thinking(local: string | null) {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
  await act(() => fake.live.warm({ session: SESSION, cwd: "E:/dev/cinder", start: { kind: "resume" }, model: null, effort: null, mode: null, resumeUnknown: false }));
  const state: LiveState = {
    ...fake.live.liveState(SESSION)!,
    local,
    turn: { kind: "working", sinceMs: Date.now() },
    overlay: { messageId: "m-think", blocks: [{ index: 0, kind: "thinking", text: REASONING, tool: null }] },
    revision: 6000,
  };
  act(() => fake.live.emitState(state));
  await screen.findByText(/Thinking…/);
  return state;
}

describe("a local model's thinking as it streams", () => {
  test("shows on the toggle, follows the stream, hides again, and the choice is kept", async () => {
    const state = await thinking("qwen");
    expect(screen.queryByLabelText("The model's thinking")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Show thinking" }));
    expect(screen.getByLabelText("The model's thinking").textContent).toBe(REASONING);
    expect(fake.calls).toContain("setShowThinking true");
    expect(useHive.getState().settings?.showThinking).toBe(true);
    // More of it streams in.
    const more = `${REASONING} So 391.`;
    act(() => fake.live.emitState({ ...state, overlay: { messageId: "m-think", blocks: [{ index: 0, kind: "thinking", text: more, tool: null }] }, revision: 6001 }));
    await waitFor(() => expect(screen.getByLabelText("The model's thinking").textContent).toBe(more));
    fireEvent.click(screen.getByRole("button", { name: "Hide thinking" }));
    expect(screen.queryByLabelText("The model's thinking")).toBeNull();
    expect(screen.getByText(/Thinking…/)).toBeTruthy();
    expect(fake.calls).toContain("setShowThinking false");
  });

  test("kept on, the next session's reasoning shows at once", async () => {
    fake.settingsState = { ...fake.settingsState, showThinking: true };
    await thinking("qwen");
    expect(screen.getByLabelText("The model's thinking").textContent).toBe(REASONING);
  });

  test("a session on Claude shows the Thinking row alone, with no toggle", async () => {
    fake.settingsState = { ...fake.settingsState, showThinking: true };
    await thinking(null);
    expect(screen.queryByRole("button", { name: /thinking/ })).toBeNull();
    expect(screen.queryByLabelText("The model's thinking")).toBeNull();
  });
});
